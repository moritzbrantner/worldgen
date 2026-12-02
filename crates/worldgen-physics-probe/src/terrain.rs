//! One near-field chunk's collision geometry, prepared once for Physics Engine.
//!
//! The ground is the chunk's own generated lattice (`ChunkSnapshot::positions`) as a
//! [`PreparedHeightfield`]: one height per lattice vertex, row-major with Z rows and X columns,
//! exactly the order `worldgen-core` emits. Physics Engine splits every cell along the `b`–`c`
//! diagonal (`HeightfieldDiagonal3::Fixed`, parry's split), which is the triangulation of the
//! chunk's `indices` and of `worldgen_core::interpolate_cell`, so the collision surface is the
//! drawn and sampled surface, triangle for triangle. The chunk's overhang (`cave_positions` /
//! `cave_indices`) is admitted unchanged as a [`PreparedTriangleMesh`]. Units are world metres on
//! both sides; this module is the one place that converts indexing.

use physics_engine::approximate::{
    HeightfieldDesc, Material, PreparedHeightfield, PreparedTriangleMesh, Real, Vector as V,
};

use crate::ProbeError;

/// Largest accepted departure of a vertex from the regular lattice, relative to `1 + |coord|`.
/// Worldgen computes lattice coordinates in `f32` from a global index, so vertices sit within a
/// few ulps of the regular grid; anything further is not a chunk lattice and fails closed.
const LATTICE_TOLERANCE: f32 = 1.0e-5;

/// Chunk coordinates whose shape keys stay unique (31 bits per axis).
pub const CHUNK_COORDINATE_LIMIT: i32 = 1 << 30;

/// Ground friction of terrain and overhangs, as the former box columns used.
const TERRAIN_FRICTION: Real = 0.9;

/// The generated geometry of one chunk, borrowed from its snapshot.
#[derive(Clone, Copy, Debug)]
pub struct ChunkGeometry<'a> {
    pub chunk_x: i32,
    pub chunk_z: i32,
    pub resolution: u32,
    /// `ChunkSnapshot::positions`: `(resolution + 1)²` world-space vertices, row-major.
    pub positions: &'a [f32],
    /// `ChunkSnapshot::cave_positions`: world-space overhang vertices (may be empty).
    pub overhang_positions: &'a [f32],
    /// `ChunkSnapshot::cave_indices`: overhang triangles (may be empty).
    pub overhang_indices: &'a [u32],
}

/// A chunk's prepared, immutable collision geometry. Admitting it into a world runs no
/// preparation; the same preparation is reused when the chunk returns unchanged.
#[derive(Clone, Debug)]
pub struct PreparedChunk {
    pub chunk_x: i32,
    pub chunk_z: i32,
    /// Identity of the generated geometry (FNV-1a over resolution, vertices and indices).
    pub fingerprint: u64,
    pub resolution: u32,
    pub heightfield: PreparedHeightfield,
    pub overhang: Option<PreparedTriangleMesh>,
    pub overhang_triangles: u32,
}

impl PreparedChunk {
    pub fn new(chunk: ChunkGeometry<'_>) -> Result<Self, ProbeError> {
        check_coordinates(chunk.chunk_x, chunk.chunk_z)?;
        let desc = heightfield_desc(chunk.resolution, chunk.positions)?;
        let heightfield = PreparedHeightfield::new(&desc)?;
        let (overhang, overhang_triangles) =
            overhang_mesh(chunk.overhang_positions, chunk.overhang_indices)?;
        Ok(Self {
            chunk_x: chunk.chunk_x,
            chunk_z: chunk.chunk_z,
            fingerprint: fingerprint(chunk),
            resolution: chunk.resolution,
            heightfield,
            overhang,
            overhang_triangles,
        })
    }

    /// Triangles of the ground heightfield.
    pub fn ground_triangles(&self) -> u32 {
        self.resolution
            .saturating_mul(self.resolution)
            .saturating_mul(2)
    }
}

pub(crate) fn check_coordinates(chunk_x: i32, chunk_z: i32) -> Result<(), ProbeError> {
    let range = -CHUNK_COORDINATE_LIMIT..CHUNK_COORDINATE_LIMIT;
    if range.contains(&chunk_x) && range.contains(&chunk_z) {
        Ok(())
    } else {
        Err(ProbeError::ChunkOutOfRange { chunk_x, chunk_z })
    }
}

/// The heightfield description of a chunk lattice: origin at its first vertex, one cell per
/// lattice step, heights read in the snapshot's own row-major order.
pub fn heightfield_desc(resolution: u32, positions: &[f32]) -> Result<HeightfieldDesc, ProbeError> {
    if resolution == 0 {
        return Err(ProbeError::InvalidResolution);
    }
    let side = resolution as usize + 1;
    let expected = side
        .checked_mul(side)
        .and_then(|value| value.checked_mul(3))
        .ok_or(ProbeError::InvalidResolution)?;
    if positions.len() != expected {
        return Err(ProbeError::InvalidPositionsLength {
            expected,
            actual: positions.len(),
        });
    }
    if positions.iter().any(|value| !value.is_finite()) {
        return Err(ProbeError::NonFinitePosition);
    }
    let vertex = |row: usize, column: usize| {
        let index = (row * side + column) * 3;
        [positions[index], positions[index + 1], positions[index + 2]]
    };
    let [x0, _, z0] = vertex(0, 0);
    let [x1, _, _] = vertex(0, side - 1);
    let [_, _, z1] = vertex(side - 1, 0);
    let dx = covering_step(x0, x1, resolution)?;
    let dz = covering_step(z0, z1, resolution)?;

    let mut heights = Vec::with_capacity(side * side);
    for row in 0..side {
        let z = z0 + dz * row as f32;
        for column in 0..side {
            let x = x0 + dx * column as f32;
            let [vx, vy, vz] = vertex(row, column);
            if !on_lattice(vx, x) || !on_lattice(vz, z) {
                return Err(ProbeError::NotALattice { row, column });
            }
            heights.push(vy);
        }
    }
    Ok(HeightfieldDesc {
        origin: V(x0, 0.0, z0),
        cell_size: (dx, dz),
        columns: side,
        rows: side,
        heights,
        removed_cells: None,
        material: terrain_material(),
    })
}

/// The cell size whose last column reaches at least `end`: Physics Engine places column `i` at
/// `start + step * i` in `f64`, so rounding the step up closes any sub-micrometre gap to the
/// neighbouring chunk's first column (they overlap by at most a few ulps instead).
fn covering_step(start: f32, end: f32, resolution: u32) -> Result<Real, ProbeError> {
    let span = f64::from(end) - f64::from(start);
    let mut step = (span / f64::from(resolution)) as f32;
    if !(step.is_finite() && step > 0.0) {
        return Err(ProbeError::InvalidColumnExtents);
    }
    while f64::from(start) + f64::from(step) * f64::from(resolution) < f64::from(end) {
        step = step.next_up();
    }
    Ok(step)
}

fn on_lattice(actual: f32, expected: f32) -> bool {
    (actual - expected).abs() <= LATTICE_TOLERANCE * (1.0 + expected.abs())
}

fn overhang_mesh(
    positions: &[f32],
    indices: &[u32],
) -> Result<(Option<PreparedTriangleMesh>, u32), ProbeError> {
    if positions.is_empty() && indices.is_empty() {
        return Ok((None, 0));
    }
    if !positions.len().is_multiple_of(3) || !indices.len().is_multiple_of(3) || indices.is_empty()
    {
        return Err(ProbeError::InvalidOverhangMesh);
    }
    if positions.iter().any(|value| !value.is_finite()) {
        return Err(ProbeError::NonFinitePosition);
    }
    let vertices = positions
        .as_chunks::<3>()
        .0
        .iter()
        .map(|p| V(p[0], p[1], p[2]))
        .collect::<Vec<_>>();
    let triangles = indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| [t[0], t[1], t[2]])
        .collect::<Vec<_>>();
    let count = u32::try_from(triangles.len()).map_err(|_| ProbeError::InvalidOverhangMesh)?;
    let mesh = PreparedTriangleMesh::new(&vertices, triangles)?;
    Ok((Some(mesh), count))
}

pub(crate) fn terrain_material() -> Material {
    Material {
        friction: TERRAIN_FRICTION,
        ..Material::default()
    }
}

pub(crate) fn fingerprint(chunk: ChunkGeometry<'_>) -> u64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut hash = OFFSET;
    let mut feed = |word: u32| {
        for byte in word.to_le_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(PRIME);
        }
    };
    feed(chunk.resolution);
    for slice in [chunk.positions, chunk.overhang_positions] {
        feed(slice.len() as u32);
        slice.iter().for_each(|value| feed(value.to_bits()));
    }
    feed(chunk.overhang_indices.len() as u32);
    chunk.overhang_indices.iter().copied().for_each(&mut feed);
    hash
}
