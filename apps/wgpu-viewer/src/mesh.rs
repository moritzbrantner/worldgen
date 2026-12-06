//! CPU-side chunk meshes, built and packed into the viewer's compact vertex
//! layout ([`CompactMesh`], #76) on the generation threads, so the main
//! thread only creates GPU buffers.

use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use worldgen_core::{ChunkSnapshot, ValleyDetailMesh};

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 3],
}

/// One chunk's renderable mesh with its world-space bounds.
#[derive(Debug, Default)]
pub struct MeshData {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub min: Vec3,
    pub max: Vec3,
    /// Triangles added by [`MeshData::add_skirts`]; not source geometry.
    pub skirt_triangles: u32,
}

impl MeshData {
    pub fn from_chunk(chunk: &ChunkSnapshot) -> Self {
        Self::from_channels(
            &chunk.positions,
            &chunk.normals,
            &chunk.colors,
            chunk.indices.clone(),
        )
    }

    pub fn from_valley(mesh: ValleyDetailMesh) -> Self {
        Self::from_channels(&mesh.positions, &mesh.normals, &mesh.colors, mesh.indices)
    }

    fn from_channels(
        positions: &[f32],
        normals: &[f32],
        colors: &[f32],
        indices: Vec<u32>,
    ) -> Self {
        let vertices: Vec<Vertex> = positions
            .as_chunks::<3>()
            .0
            .iter()
            .zip(normals.as_chunks::<3>().0)
            .zip(colors.as_chunks::<3>().0)
            .map(|((position, normal), color)| Vertex {
                position: *position,
                normal: *normal,
                color: *color,
            })
            .collect();
        let (min, max) = bounds(&vertices);
        Self {
            vertices,
            indices,
            min,
            max,
            skirt_triangles: 0,
        }
    }

    #[cfg(test)]
    pub fn triangles(&self) -> u64 {
        (self.indices.len() / 3) as u64
    }

    /// Hangs a vertical skirt of `depth` metres under the four borders of a
    /// row-major `(resolution + 1)^2` vertex grid. Neighbouring chunks of
    /// different LOD share every coarse border vertex but not the finer
    /// side's in-between ones; the skirt covers the T-junction slivers.
    pub fn add_skirts(&mut self, resolution: u32, depth: f32) {
        let side = resolution + 1;
        if self.vertices.len() != (side * side) as usize {
            return;
        }
        let before = self.indices.len();
        for edge in skirt_edges(resolution) {
            for &index in &edge {
                let mut vertex = self.vertices[index as usize];
                vertex.position[1] -= depth;
                self.vertices.push(vertex);
            }
        }
        push_skirt_indices(&mut self.indices, resolution, side * side);
        self.skirt_triangles += ((self.indices.len() - before) / 3) as u32;
        self.min.y -= depth;
    }
}

/// The four border rows of a `(resolution + 1)^2` grid, in skirt order.
fn skirt_edges(resolution: u32) -> [Vec<u32>; 4] {
    let side = resolution + 1;
    [
        (0..side).collect(),
        (0..side).map(|column| resolution * side + column).collect(),
        (0..side).map(|row| row * side).collect(),
        (0..side).map(|row| row * side + resolution).collect(),
    ]
}

/// Two triangles per border segment between each edge and its lowered copy,
/// the copies following the grid from `first_lowered` on.
fn push_skirt_indices(indices: &mut Vec<u32>, resolution: u32, first_lowered: u32) {
    let side = resolution + 1;
    for (number, edge) in skirt_edges(resolution).iter().enumerate() {
        let first = first_lowered + number as u32 * side;
        for (offset, pair) in edge.windows(2).enumerate() {
            let lowered = first + offset as u32;
            indices.extend_from_slice(&[pair[0], lowered, pair[1], pair[1], lowered, lowered + 1]);
        }
    }
}

fn bounds(vertices: &[Vertex]) -> (Vec3, Vec3) {
    vertices.iter().fold(
        (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
        |(min, max), vertex| {
            let position = Vec3::from_array(vertex.position);
            (min.min(position), max.max(position))
        },
    )
}

/// Grid quantum of compact positions, metres: a power of two, so a world
/// coordinate on the grid is exact in `f32` and neighbouring chunks, which
/// share border vertices, decode them to the same bits.
pub const POSITION_QUANTUM: f32 = 1.0 / 128.0;

/// The viewer's resident vertex (#76): 16 bytes instead of [`Vertex`]'s 36.
/// The position is a count of [`CompactMesh::quantum`] steps from the
/// chunk's origin on each axis, the normal is octahedral, and the colour is
/// sRGB-encoded (decoded in the shader).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable)]
pub struct CompactVertex {
    pub position: [u16; 4],
    pub normal: [i16; 2],
    pub color: [u8; 4],
}

/// A row-major `(resolution + 1)^2` vertex grid of two triangles per cell,
/// with or without [`MeshData::add_skirts`]'s skirts. Every chunk with the
/// same topology has the same indices, so the renderer keeps one index buffer
/// per topology instead of one per chunk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GridTopology {
    pub resolution: u32,
    pub skirts: bool,
}

impl GridTopology {
    pub fn indices(self) -> Vec<u32> {
        let resolution = self.resolution;
        let side = resolution + 1;
        let mut indices = Vec::with_capacity(resolution as usize * resolution as usize * 6);
        for row in 0..resolution {
            for column in 0..resolution {
                let a = row * side + column;
                let b = a + 1;
                let c = a + side;
                let d = c + 1;
                indices.extend_from_slice(&[a, c, b, b, c, d]);
            }
        }
        if self.skirts {
            push_skirt_indices(&mut indices, resolution, side * side);
        }
        indices
    }
}

/// How a compact chunk's triangles are indexed.
#[derive(Debug)]
pub enum ChunkIndices {
    /// The shared indices of a grid topology.
    Grid(GridTopology),
    /// The chunk's own indices.
    Own(Vec<u32>),
}

/// A chunk mesh as the renderer keeps it (#76): compact vertices, their
/// decoding origin and quantum, and shared or own indices.
#[derive(Debug)]
pub struct CompactMesh {
    pub vertices: Vec<CompactVertex>,
    pub indices: ChunkIndices,
    /// World position of quantised position zero, on the quantum grid.
    pub origin: Vec3,
    pub quantum: f32,
    pub index_count: u32,
    pub min: Vec3,
    pub max: Vec3,
    pub skirt_triangles: u32,
}

impl CompactMesh {
    pub fn triangles(&self) -> u64 {
        u64::from(self.index_count / 3)
    }

    pub fn is_empty(&self) -> bool {
        self.index_count == 0
    }

    /// Bytes of the chunk's own buffers (vertices, own indices, origin).
    pub fn own_bytes(&self) -> u64 {
        let indices = match &self.indices {
            ChunkIndices::Grid(_) => 0,
            ChunkIndices::Own(indices) => size_of_val(indices.as_slice()),
        };
        (size_of_val(self.vertices.as_slice()) + indices + 16) as u64
    }

    /// The world position of vertex `index`, as the shader decodes it.
    #[cfg(test)]
    pub fn position(&self, index: usize) -> Vec3 {
        let [x, y, z, _] = self.vertices[index].position;
        self.origin + Vec3::new(f32::from(x), f32::from(y), f32::from(z)) * self.quantum
    }
}

impl MeshData {
    /// Packs the mesh into [`CompactVertex`]es. `grid` names the mesh's
    /// topology when its indices are exactly that topology's, so the
    /// renderer can share them.
    pub fn compact(self, grid: Option<GridTopology>) -> CompactMesh {
        let index_count = self.indices.len() as u32;
        if self.vertices.is_empty() {
            return CompactMesh {
                vertices: Vec::new(),
                indices: ChunkIndices::Own(Vec::new()),
                origin: Vec3::ZERO,
                quantum: POSITION_QUANTUM,
                index_count: 0,
                min: self.min,
                max: self.max,
                skirt_triangles: 0,
            };
        }
        // The smallest power-of-two quantum (from POSITION_QUANTUM up) whose
        // 16-bit range covers the chunk; with one quantum for every chunk,
        // shared borders decode identically.
        let span = (self.max - self.min).max_element();
        let mut quantum = POSITION_QUANTUM;
        while span / quantum > f32::from(u16::MAX) - 2.0 {
            quantum *= 2.0;
        }
        let q = f64::from(quantum);
        let origin = self
            .min
            .to_array()
            .map(|value| (f64::from(value) / q).floor() * q);
        let quantise = |value: f32, axis: usize| {
            ((f64::from(value) - origin[axis]) / q)
                .round()
                .clamp(0.0, f64::from(u16::MAX)) as u16
        };
        let vertices = self
            .vertices
            .iter()
            .map(|vertex| CompactVertex {
                position: [
                    quantise(vertex.position[0], 0),
                    quantise(vertex.position[1], 1),
                    quantise(vertex.position[2], 2),
                    0,
                ],
                normal: octahedral(vertex.normal),
                color: [
                    srgb8(vertex.color[0]),
                    srgb8(vertex.color[1]),
                    srgb8(vertex.color[2]),
                    255,
                ],
            })
            .collect();
        let indices = match grid {
            Some(grid) => {
                debug_assert_eq!(self.indices, grid.indices(), "{grid:?}");
                ChunkIndices::Grid(grid)
            }
            None => ChunkIndices::Own(self.indices),
        };
        CompactMesh {
            vertices,
            indices,
            origin: Vec3::from_array(origin.map(|value| value as f32)),
            quantum,
            index_count,
            min: self.min,
            max: self.max,
            skirt_triangles: self.skirt_triangles,
        }
    }
}

/// A unit normal as two snorm16 octahedral coordinates.
fn octahedral(normal: [f32; 3]) -> [i16; 2] {
    let [x, y, z] = normal;
    let length = x.abs() + y.abs() + z.abs();
    if length == 0.0 {
        return [0, i16::MAX];
    }
    let (mut u, mut v) = (x / length, z / length);
    if y < 0.0 {
        (u, v) = ((1.0 - v.abs()) * u.signum(), (1.0 - u.abs()) * v.signum());
    }
    let snorm = |value: f32| (value.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round() as i16;
    [snorm(u), snorm(v)]
}

/// The decoding the shader applies to [`octahedral`].
#[cfg(test)]
fn decode_octahedral(encoded: [i16; 2]) -> Vec3 {
    let u = f32::from(encoded[0]) / f32::from(i16::MAX);
    let v = f32::from(encoded[1]) / f32::from(i16::MAX);
    let y = 1.0 - u.abs() - v.abs();
    let t = (-y).max(0.0);
    let x = u - if u >= 0.0 { t } else { -t };
    let z = v - if v >= 0.0 { t } else { -t };
    Vec3::new(x, y, z).normalize()
}

/// A linear colour channel as an sRGB-encoded byte.
fn srgb8(linear: f32) -> u8 {
    let linear = linear.clamp(0.0, 1.0);
    let encoded = if linear <= 0.003_130_8 {
        linear * 12.92
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    };
    (encoded * 255.0).round() as u8
}

/// The decoding the shader applies to [`srgb8`].
#[cfg(test)]
fn linear_from_srgb8(byte: u8) -> f32 {
    let encoded = f32::from(byte) / 255.0;
    if encoded <= 0.040_45 {
        encoded / 12.92
    } else {
        ((encoded + 0.055) / 1.055).powf(2.4)
    }
}

#[cfg(test)]
mod tests {
    use worldgen_core::{ChunkConfig, ChunkCoord, WorldConfig, generate_valley_detail};

    use super::*;

    #[test]
    fn valley_detail_keeps_its_triangles_and_bounds() {
        let world = WorldConfig::from_seed_text("geological valley");
        let config = ChunkConfig::new(ChunkConfig::DEMO.size, 12).unwrap();
        let detail = generate_valley_detail(world, ChunkCoord::new(-1, 0), config).unwrap();
        let triangles = detail.triangle_count() as u64;
        let mesh = MeshData::from_valley(detail);

        assert_eq!(mesh.triangles(), triangles);
        assert_eq!(mesh.vertices.len(), 13 * 13);
        assert!(mesh.min.cmple(mesh.max).all());
        assert!(mesh.max.x - mesh.min.x >= ChunkConfig::DEMO.size);
    }

    #[test]
    fn skirts_add_two_triangles_per_border_segment_below_the_border() {
        let world = WorldConfig::from_seed_text("geological valley");
        let config = ChunkConfig::new(ChunkConfig::DEMO.size, 6).unwrap();
        let mut mesh = MeshData::from_valley(
            generate_valley_detail(world, ChunkCoord::ORIGIN, config).unwrap(),
        );
        let source = mesh.triangles();
        let lowest = mesh.min.y;
        mesh.add_skirts(6, 5.0);

        assert_eq!(mesh.triangles(), source + 4 * 6 * 2);
        assert_eq!(u64::from(mesh.skirt_triangles), 4 * 6 * 2);
        assert_eq!(mesh.vertices.len(), 7 * 7 + 4 * 7);
        assert_eq!(mesh.min.y, lowest - 5.0);
        // The first skirt vertex hangs under the grid's first vertex.
        let corner = mesh.vertices[0].position;
        let lowered = mesh.vertices[49].position;
        assert_eq!([lowered[0], lowered[1] + 5.0, lowered[2]], corner);
    }

    fn valley(coord: ChunkCoord, resolution: u32) -> MeshData {
        let world = WorldConfig::from_seed_text("geological valley");
        let config = ChunkConfig::new(ChunkConfig::DEMO.size, resolution).unwrap();
        MeshData::from_valley(generate_valley_detail(world, coord, config).unwrap())
    }

    #[test]
    fn grid_topologies_index_valley_meshes_exactly() {
        let mut mesh = valley(ChunkCoord::ORIGIN, 10);
        let grid = GridTopology {
            resolution: 10,
            skirts: false,
        };
        assert_eq!(mesh.indices, grid.indices());
        mesh.add_skirts(10, 6.0);
        assert_eq!(
            mesh.indices,
            GridTopology {
                skirts: true,
                ..grid
            }
            .indices()
        );
    }

    #[test]
    fn compact_vertices_decode_within_half_a_quantum_and_keep_shading() {
        let mesh = valley(ChunkCoord::new(-1, 2), 16);
        let source = mesh.vertices.clone();
        let compact = mesh.compact(None);
        assert_eq!(compact.quantum, POSITION_QUANTUM);
        assert_eq!(size_of::<CompactVertex>(), 16);
        for (index, vertex) in source.iter().enumerate() {
            let error = (compact.position(index) - Vec3::from_array(vertex.position)).abs();
            assert!(
                error.max_element() <= POSITION_QUANTUM * 0.5 + 1e-4,
                "{error}"
            );
            let packed = compact.vertices[index];
            let normal = decode_octahedral(packed.normal);
            assert!(normal.dot(Vec3::from_array(vertex.normal)) > 0.999_99);
            for channel in 0..3 {
                let linear = linear_from_srgb8(packed.color[channel]);
                assert!((linear - vertex.color[channel]).abs() < 0.01, "{linear}");
            }
        }
    }

    #[test]
    fn neighbouring_compact_chunks_decode_identical_borders() {
        let resolution = 12;
        let side = resolution as usize + 1;
        let west = valley(ChunkCoord::new(-1, 0), resolution).compact(None);
        let east = valley(ChunkCoord::ORIGIN, resolution).compact(None);
        assert_ne!(west.origin, east.origin);
        for row in 0..side {
            let shared = west.position(row * side + side - 1);
            assert_eq!(
                shared.to_array().map(f32::to_bits),
                east.position(row * side).to_array().map(f32::to_bits)
            );
        }
    }

    #[test]
    fn every_valley_scene_chunk_fits_the_finest_quantum() {
        for coord in worldgen_core::valley_scene_coords() {
            let mut mesh = valley(coord, 8);
            mesh.add_skirts(8, 6.0);
            assert_eq!(mesh.compact(None).quantum, POSITION_QUANTUM, "{coord:?}");
        }
    }
}
