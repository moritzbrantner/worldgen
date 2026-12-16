//! The geological valley surface source ([`crate::SurfaceSource::GeologicalValley`]).
//!
//! The valley is a relief of the shared final-surface sampler
//! ([`crate::TerrainSurface::geological_valley`]), shaped from the shared
//! natural field: rims follow [`terrain_height`], the graded floor descends, climate is
//! unchanged, and every quantity is a pure function of the world-space
//! position and the seeds. Its own shapes (axis, strata, gullies, scree,
//! detail) read the world's [`Layer::Valley`] seed, so they vary
//! independently of every other layer. That gives two layers:
//!
//! - [`sample`] and [`water`] — the natural relief and river the sampler
//!   carves into the final surface, which the chunk heightfield (and therefore
//!   the near-field collision) samples: valley floor, terraced strata walls,
//!   erosion gullies and scree aprons.
//! - [`generate_valley_detail`] — a separate, high-density visual mesh per
//!   chunk that adds geometry a heightfield cannot express: strata ledges and
//!   fractured cliff blocks displaced horizontally (overhangs), joints,
//!   rubble on the scree and rough channel beds.
//!
//! Detail vertices are evaluated at global grid indices, so neighbouring
//! chunks of the same detail resolution share bit-identical border vertices
//! and normals, and generation order cannot affect any chunk.

use std::f32::consts::TAU;

use hash_kernels::stream_key;
use serde::Serialize;

use crate::{
    ChunkConfig, ChunkCoord, ChunkGenerationError, Layer, TerrainSurface, WaterSample, WorldConfig,
    fbm, hash_2d, lerp, seeds::SeedField, smooth, surface::carve_wet, terrain_height, value_noise,
    vertex_world_coordinate,
};

/// World-space x of the valley axis before meandering. It is the centre line
/// of the benchmark scene ([`valley_scene_coords`]).
const AXIS_X: f32 = -120.0;
/// Largest meander of the axis from [`AXIS_X`]: the sine's and the noise's amplitudes.
const AXIS_MEANDER: f32 = 34.0 + 40.0;
/// World-space x range the valley axis stays inside.
pub(crate) const AXIS_RANGE: [f32; 2] = [AXIS_X - AXIS_MEANDER, AXIS_X + AXIS_MEANDER];
pub(super) fn river_width(z: f32, seed: u64) -> f32 {
    crate::surface::channel_width(z, axis_x(z, seed), 6., |row| axis_x(row, seed))
}
const FLOOR_HALF_WIDTH: f32 = 34.0;
const WALL_WIDTH: f32 = 72.0;
const STRATUM_THICKNESS: f32 = 5.0;
const GULLY_DEPTH: f32 = 4.0;
const SCREE_HEIGHT: f32 = 3.5;
/// Keeps `(resolution + 1)^2` vertex indices well inside `u32`.
const MAX_DETAIL_RESOLUTION: u32 = 16_384;

/// Benchmark scene width in chunks (across the valley).
pub const VALLEY_SCENE_CHUNKS_X: i32 = 4;
/// Benchmark scene length in chunks (along the valley).
pub const VALLEY_SCENE_CHUNKS_Z: i32 = 16;

/// The coarse valley surface at one world position.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ValleySample {
    /// Collision-surface height, before the river channel is cut.
    pub height: f32,
    /// Index of the rock stratum this position belongs to.
    pub band: i32,
    /// Position inside the stratum: 0 at its bench, 1 at its cliff top.
    pub band_fraction: f32,
    /// 0 for soft (shale-like) strata, 1 for hard (cliff-forming) strata.
    pub hardness: f32,
    /// Weight of the terraced cliff walls, 0 on the floor and plateau.
    pub cliff: f32,
    /// Weight of the scree apron at the wall foot.
    pub scree: f32,
    /// Weight of an erosion gully.
    pub channel: f32,
    /// Weight of the plateau above the rim.
    pub plateau: f32,
    /// -1 west of the axis, +1 east of it.
    pub side: f32,
}

pub(super) fn axis_x(z: f32, seed: u64) -> f32 {
    let z = crate::surface::reach_z(z);
    let phase = hash_2d(0, 0, seed, 0x7a11_0001) * TAU;
    AXIS_X
        + (z * 0.0045 + phase).sin() * 34.0
        + fbm(z * 0.0021, 19.0, stream_key(seed, 0x7a11_0002), 3) * 40.0
}

fn smoothstep(edge0: f32, edge1: f32, value: f32) -> f32 {
    smooth(((value - edge0) / (edge1 - edge0)).clamp(0.0, 1.0))
}

/// Everything in [`sample`] and [`water`] that depends on `z` alone: the axis,
/// the floor under it, the floor's half width and the scree noise. A detail
/// chunk evaluates it once per grid row instead of at every vertex (#29); the
/// expressions are the same, so every value is bit-identical.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ValleyRow {
    z: f32,
    seed: u64,
    axis: f32,
    river_width: f32,
    floor: f32,
    half_width: f32,
    scree_noise: f32,
}

impl ValleyRow {
    pub(crate) fn at(z: f32, field: &SeedField) -> Self {
        let seed = field.shared(Layer::Valley);
        let axis = axis_x(z, seed);
        Self {
            z,
            seed,
            axis,
            river_width: river_width(z, seed),
            floor: crate::surface::river_grade(z) - 5.0,
            half_width: FLOOR_HALF_WIDTH
                + fbm(z * 0.006 + 11.0, 3.0, stream_key(seed, 0x7a11_0003), 2) * 10.0,
            scree_noise: value_noise(z * 0.05, 5.0, stream_key(seed, 0x7a11_0007)),
        }
    }
}

/// The valley's natural relief at one point, before the river is carved.
pub(crate) fn sample(x: f32, z: f32, field: &SeedField) -> ValleySample {
    sample_in_row(x, &ValleyRow::at(z, field), field)
}

fn sample_in_row(x: f32, row: &ValleyRow, field: &SeedField) -> ValleySample {
    let (z, seed, axis, floor, half_width) = (row.z, row.seed, row.axis, row.floor, row.half_width);
    let offset = x - axis;
    let side = if offset < 0.0 { -1.0 } else { 1.0 };
    let distance = offset.abs();
    let base = terrain_height(x, z, field);

    // Valley cross-section: a gently bowled floor, walls rising to a rim, and
    // mountains climbing away from the rim.
    let t = ((distance - half_width) / WALL_WIDTH).clamp(0.0, 1.0);
    let beyond = (distance - half_width - WALL_WIDTH).max(0.0);
    let plateau_height = 44.0 + base * 1.2 + beyond * 0.18;
    let bowl = floor + (distance / half_width).min(1.0).powi(2) * 1.5;
    let linear = lerp(bowl, plateau_height, smooth(t));

    // Coherent tilted strata: hard bands form cliffs over soft benches.
    let dip = x * 0.018
        + z * 0.026
        + fbm(
            x * 0.004 - 31.0,
            z * 0.004 + 17.0,
            stream_key(seed, 0x7a11_0004),
            3,
        ) * 4.0;
    let u = (linear + dip) / STRATUM_THICKNESS;
    let band = u.floor();
    let band_fraction = u - band;
    let band = band as i32;
    let hardness = hash_2d(band, 0, seed, 0x7a11_0005);
    let exponent = 1.4 + hardness * 6.0;
    let terraced = (band as f32 + band_fraction.powf(exponent)) * STRATUM_THICKNESS - dip;
    let terrace_weight = smoothstep(0.0, 0.12, t);
    let mut height = lerp(linear, terraced, terrace_weight);

    // Erosion gullies cut down the walls at a warped spacing along the axis.
    let gully = z * 0.045 + fbm(x * 0.02, z * 0.02, stream_key(seed, 0x7a11_0006), 2) * 1.2;
    let phase = gully - gully.floor();
    let groove = (1.0 - (phase - 0.5).abs() * 2.0 / 0.3).max(0.0);
    let channel = groove * groove * smoothstep(0.05, 0.3, t) * (1.0 - smoothstep(0.85, 1.0, t));
    height -= channel * GULLY_DEPTH * (0.6 + 0.4 * t);

    // Scree aprons collect at the wall foot.
    let apron = (distance - half_width + 12.0) / 22.0;
    let scree = if (0.0..=1.0).contains(&apron) {
        (apron * (1.0 - apron) * 4.0).min(1.0)
    } else {
        0.0
    };
    height += scree * SCREE_HEIGHT * (0.7 + 0.3 * row.scree_noise);

    ValleySample {
        height,
        band,
        band_fraction,
        hardness,
        cliff: terrace_weight * (1.0 - smoothstep(0.92, 1.0, t)),
        scree,
        channel,
        plateau: smoothstep(0.92, 1.0, t),
        side,
    }
}

/// The valley's river runs along its axis on the floor.
pub(crate) fn water(x: f32, z: f32, field: &SeedField) -> WaterSample {
    water_in_row(x, &ValleyRow::at(z, field))
}

fn water_in_row(x: f32, row: &ValleyRow) -> WaterSample {
    WaterSample {
        surface: row.floor - 0.3,
        channel_depth: crate::surface::river_section(x - row.axis, row.z, row.river_width).1 * 2.0,
    }
}

/// Surface material of a detail vertex.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[repr(u8)]
pub enum ValleyMaterial {
    Floor = 0,
    Strata = 1,
    Scree = 2,
    Channel = 3,
    Plateau = 4,
}

/// The visual detail mesh of one valley chunk. It is not collision geometry:
/// near-field collision uses the profile chunk heightfield.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ValleyDetailMesh {
    pub coord: ChunkCoord,
    pub size: f32,
    /// Grid cells per chunk side; the mesh has `2 * resolution^2` triangles.
    pub resolution: u32,
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    pub colors: Vec<f32>,
    /// One [`ValleyMaterial`] per vertex.
    pub materials: Vec<u8>,
    pub indices: Vec<u32>,
}

impl ValleyDetailMesh {
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    pub fn vertex_count(&self) -> usize {
        self.positions.len() / 3
    }
}

/// One detail vertex: the collision sample plus horizontal and vertical
/// geometric detail.
fn detail_point(
    x: f32,
    row: &ValleyRow,
    field: &SeedField,
) -> ([f32; 3], [f32; 3], ValleyMaterial) {
    let (z, seed) = (row.z, row.seed);
    let surface = sample_in_row(x, row, field);
    // The final surface height: the relief carved by the river, exactly as
    // the sampler computes it.
    let mut y = carve_wet(surface.height, water_in_row(x, row));

    // Fractured cliffs: each stratum is broken into blocks along the axis.
    // The upper part of a block's cliff face leans out toward the valley,
    // so harder strata overhang the softer bench below, and joints between
    // blocks are recessed.
    let along = z / 6.5 + fbm(x * 0.05, z * 0.05, stream_key(seed, 0x7a11_0008), 2) * 0.6;
    let cell = along.floor();
    let cell_fraction = along - cell;
    let block = hash_2d(cell as i32, surface.band, seed, 0x7a11_0009);
    let ledge = smoothstep(0.55, 0.98, surface.band_fraction);
    let protrusion = (0.35 + 0.65 * surface.hardness) * (0.5 + block) * 2.4 * ledge;
    let joint = 1.0 - smoothstep(0.0, 0.08, cell_fraction.min(1.0 - cell_fraction));
    let rough = fbm(
        x * 0.45,
        z * 0.45 + surface.band as f32 * 3.1,
        stream_key(seed, 0x7a11_000a),
        3,
    );
    let outward = ((protrusion * (1.0 - joint) - joint * 0.7) + rough * 0.35) * surface.cliff;

    // Rubble on scree, rock texture on walls and plateau, rough gully beds.
    // Their noise is evaluated only where its weight is not zero (#29).
    let rubble = if surface.scree == 0.0 {
        0.0
    } else {
        surface.scree
            * (fbm(x * 1.1, z * 1.1, stream_key(seed, 0x7a11_000b), 3).abs() * 1.4
                + value_noise(x * 3.1, z * 3.1, stream_key(seed, 0x7a11_000c)) * 0.15)
    };
    let rock = (surface.cliff + surface.plateau).min(1.0) * rough * 0.25;
    let bed = if surface.channel == 0.0 {
        0.0
    } else {
        surface.channel * fbm(x * 0.8, z * 0.8, stream_key(seed, 0x7a11_000d), 2) * 0.3
    };
    y += rubble + rock - bed;

    let material = if surface.channel > 0.25 {
        ValleyMaterial::Channel
    } else if surface.scree > 0.35 {
        ValleyMaterial::Scree
    } else if surface.cliff > 0.4 {
        ValleyMaterial::Strata
    } else if surface.plateau > 0.5 {
        ValleyMaterial::Plateau
    } else {
        ValleyMaterial::Floor
    };
    let color = match material {
        ValleyMaterial::Floor => [0.30, 0.42, 0.20],
        ValleyMaterial::Scree => [0.50, 0.48, 0.45],
        ValleyMaterial::Channel => [0.33, 0.30, 0.27],
        ValleyMaterial::Plateau => [0.46, 0.44, 0.38],
        ValleyMaterial::Strata => {
            let limestone = [0.74, 0.69, 0.58];
            let shale = [0.55, 0.36, 0.27];
            let tint = 0.9 + block * 0.1;
            [
                lerp(shale[0], limestone[0], surface.hardness) * tint,
                lerp(shale[1], limestone[1], surface.hardness) * tint,
                lerp(shale[2], limestone[2], surface.hardness) * tint,
            ]
        }
    };

    ([x - surface.side * outward, y, z], color, material)
}

/// Generates the visual detail mesh of one valley chunk. `detail.size` must
/// equal the profile chunk size; `detail.resolution` is the detail density
/// (cells per side), independent of the collision heightfield resolution.
pub fn generate_valley_detail(
    world: WorldConfig,
    coord: ChunkCoord,
    detail: ChunkConfig,
) -> Result<ValleyDetailMesh, ChunkGenerationError> {
    generate_valley_detail_unless(world, coord, detail, || false)
        .map(|mesh| mesh.expect("generation without cancellation completes"))
}

/// [`generate_valley_detail`] that gives up when `cancelled` returns true,
/// checked once per grid row, and then returns `Ok(None)`. A streaming
/// adapter uses it to stop work its scheduler no longer wants (#37). A
/// completed mesh is identical to [`generate_valley_detail`]'s.
pub fn generate_valley_detail_unless(
    world: WorldConfig,
    coord: ChunkCoord,
    detail: ChunkConfig,
    cancelled: impl Fn() -> bool,
) -> Result<Option<ValleyDetailMesh>, ChunkGenerationError> {
    detail.validate()?;
    if detail.resolution > MAX_DETAIL_RESOLUTION {
        return Err(ChunkGenerationError::DetailResolutionTooLarge);
    }
    let field = TerrainSurface::new(world).geological_valley().field;
    let resolution = detail.resolution;
    let step = detail.size / resolution as f32;
    let side = resolution as usize + 1;
    // A one-vertex apron outside the chunk, evaluated at the neighbours'
    // global grid indices, gives border normals that match the neighbours.
    let padded = side + 2;
    let mut grid = Vec::with_capacity(padded * padded);
    let mut colors = Vec::with_capacity(side * side * 3);
    let mut materials = Vec::with_capacity(side * side);
    for row in 0..padded {
        if cancelled() {
            return Ok(None);
        }
        let z = padded_world_coordinate(coord.z, row, resolution, step, detail.size);
        let valley_row = ValleyRow::at(z, &field);
        let inner_row = (1..=side).contains(&row);
        for column in 0..padded {
            let x = padded_world_coordinate(coord.x, column, resolution, step, detail.size);
            let (position, color, material) = detail_point(x, &valley_row, &field);
            grid.push(position);
            if inner_row && (1..=side).contains(&column) {
                colors.extend_from_slice(&color);
                materials.push(material as u8);
            }
        }
    }

    let mut positions = Vec::with_capacity(side * side * 3);
    let mut normals = Vec::with_capacity(side * side * 3);
    for row in 1..=side {
        for column in 1..=side {
            positions.extend_from_slice(&grid[row * padded + column]);
            let east = grid[row * padded + column + 1];
            let west = grid[row * padded + column - 1];
            let south = grid[(row + 1) * padded + column];
            let north = grid[(row - 1) * padded + column];
            let along_x = [east[0] - west[0], east[1] - west[1], east[2] - west[2]];
            let along_z = [
                south[0] - north[0],
                south[1] - north[1],
                south[2] - north[2],
            ];
            normals.extend_from_slice(&unit_cross(along_z, along_x));
        }
    }

    let mut indices = Vec::with_capacity(resolution as usize * resolution as usize * 6);
    let side = side as u32;
    for row in 0..resolution {
        for column in 0..resolution {
            let a = row * side + column;
            let b = a + 1;
            let c = a + side;
            let d = c + 1;
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }

    Ok(Some(ValleyDetailMesh {
        coord,
        size: detail.size,
        resolution,
        positions,
        normals,
        colors,
        materials,
        indices,
    }))
}

/// World coordinate of padded grid index `padded_index` (index 0 is one step
/// before the chunk's first vertex).
fn padded_world_coordinate(
    chunk_coordinate: i32,
    padded_index: usize,
    resolution: u32,
    step: f32,
    size: f32,
) -> f32 {
    match padded_index {
        0 => vertex_world_coordinate(chunk_coordinate - 1, resolution - 1, resolution, step, size),
        index => {
            vertex_world_coordinate(chunk_coordinate, index as u32 - 1, resolution, step, size)
        }
    }
}

fn unit_cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    let normal = [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ];
    let length = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
    if length > f32::EPSILON {
        [normal[0] / length, normal[1] / length, normal[2] / length]
    } else {
        [0.0, 1.0, 0.0]
    }
}

/// Source-density benchmark tiers over the bounded valley scene of
/// [`valley_scene_coords`] (64 chunks of [`ChunkConfig::DEMO`] size).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum ValleyDensityTier {
    /// About 1M source triangles (detail resolution 88: 991,232 triangles).
    OneMillion,
    /// About 10M source triangles (detail resolution 280: 10,035,200 triangles).
    TenMillion,
    /// About 100M source triangles (detail resolution 884: 100,026,368
    /// triangles). Benchmark/example only; never generated in CI.
    HundredMillion,
}

impl ValleyDensityTier {
    pub const ALL: [Self; 3] = [Self::OneMillion, Self::TenMillion, Self::HundredMillion];

    /// Detail grid cells per chunk side for this tier.
    pub const fn detail_resolution(self) -> u32 {
        match self {
            Self::OneMillion => 88,
            Self::TenMillion => 280,
            Self::HundredMillion => 884,
        }
    }

    /// The tier's nominal source triangle budget.
    pub const fn nominal_triangles(self) -> u64 {
        match self {
            Self::OneMillion => 1_000_000,
            Self::TenMillion => 10_000_000,
            Self::HundredMillion => 100_000_000,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::OneMillion => "1m",
            Self::TenMillion => "10m",
            Self::HundredMillion => "100m",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|tier| tier.name() == name)
    }

    /// Exact source triangles this tier generates over the benchmark scene.
    pub fn source_triangles(self) -> u64 {
        valley_source_triangles(self.detail_resolution())
    }
}

/// The bounded benchmark scene: [`VALLEY_SCENE_CHUNKS_X`] chunks across the
/// valley (x = -2..=1, centred on its axis) by [`VALLEY_SCENE_CHUNKS_Z`]
/// chunks along it (z = -8..=7), in row-major order.
pub fn valley_scene_coords() -> Vec<ChunkCoord> {
    let half_x = VALLEY_SCENE_CHUNKS_X / 2;
    let half_z = VALLEY_SCENE_CHUNKS_Z / 2;
    (-half_z..half_z)
        .flat_map(|z| (-half_x..half_x).map(move |x| ChunkCoord::new(x, z)))
        .collect()
}

/// Source triangles of the benchmark scene at a detail resolution:
/// `chunks * 2 * resolution^2`.
pub fn valley_source_triangles(detail_resolution: u32) -> u64 {
    let chunks = (VALLEY_SCENE_CHUNKS_X * VALLEY_SCENE_CHUNKS_Z) as u64;
    chunks * 2 * u64::from(detail_resolution) * u64::from(detail_resolution)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FinalSurface, SurfaceSource, generate_chunk};

    /// Largest horizontal offset of a detail vertex from its collision sample.
    const MAX_DETAIL_HORIZONTAL_OFFSET: f32 = 4.4;
    /// Largest vertical offset of a detail vertex from its collision sample.
    const MAX_DETAIL_VERTICAL_OFFSET: f32 = 2.2;

    fn world() -> WorldConfig {
        WorldConfig::from_seed_text("same seed")
    }

    fn valley_surface() -> TerrainSurface {
        TerrainSurface::new(world()).geological_valley()
    }

    fn detail(resolution: u32) -> ChunkConfig {
        ChunkConfig::new(ChunkConfig::DEMO.size, resolution).unwrap()
    }

    #[test]
    fn detail_generation_is_independent_of_generation_order() {
        let coords = [
            ChunkCoord::new(-1, 0),
            ChunkCoord::new(0, 0),
            ChunkCoord::new(-1, 1),
            ChunkCoord::new(0, -3),
        ];
        let forward: Vec<_> = coords
            .iter()
            .map(|&coord| generate_valley_detail(world(), coord, detail(12)).unwrap())
            .collect();
        let mut reverse: Vec<_> = coords
            .iter()
            .rev()
            .map(|&coord| generate_valley_detail(world(), coord, detail(12)).unwrap())
            .collect();
        reverse.reverse();
        assert_eq!(forward, reverse);

        let profile_forward: Vec<_> = coords
            .iter()
            .map(|&coord| valley_surface().generate_chunk(coord, detail(8)).unwrap())
            .collect();
        let profile_reverse: Vec<_> = coords
            .iter()
            .rev()
            .map(|&coord| valley_surface().generate_chunk(coord, detail(8)).unwrap())
            .collect();
        assert!(profile_forward.iter().eq(profile_reverse.iter().rev()));
    }

    #[test]
    fn cancelled_detail_generation_stops_and_completed_output_is_unchanged() {
        let coord = ChunkCoord::new(-1, 0);
        let checks = std::cell::Cell::new(0);
        let completed = generate_valley_detail_unless(world(), coord, detail(12), || {
            checks.set(checks.get() + 1);
            false
        })
        .unwrap();
        // One check per padded grid row.
        assert_eq!(checks.get(), 12 + 3);
        assert_eq!(
            completed,
            Some(generate_valley_detail(world(), coord, detail(12)).unwrap())
        );

        let checks = std::cell::Cell::new(0);
        let cancelled = generate_valley_detail_unless(world(), coord, detail(12), || {
            checks.set(checks.get() + 1);
            checks.get() > 4
        })
        .unwrap();
        assert_eq!(cancelled, None);
        assert_eq!(checks.get(), 5);
    }

    #[test]
    fn neighbouring_detail_chunks_share_identical_border_vertices_and_normals() {
        let resolution = 24;
        let side = resolution as usize + 1;
        // East-west neighbours across the valley axis.
        let west =
            generate_valley_detail(world(), ChunkCoord::new(-1, 2), detail(resolution)).unwrap();
        let east =
            generate_valley_detail(world(), ChunkCoord::new(0, 2), detail(resolution)).unwrap();
        for row in 0..side {
            let w = (row * side + side - 1) * 3;
            let e = row * side * 3;
            assert_eq!(west.positions[w..w + 3], east.positions[e..e + 3]);
            assert_eq!(west.normals[w..w + 3], east.normals[e..e + 3]);
            assert_eq!(west.colors[w..w + 3], east.colors[e..e + 3]);
        }
        // North-south neighbours.
        let north =
            generate_valley_detail(world(), ChunkCoord::new(-1, 1), detail(resolution)).unwrap();
        for column in 0..side {
            let n = ((side - 1) * side + column) * 3;
            let s = column * 3;
            assert_eq!(north.positions[n..n + 3], west.positions[s..s + 3]);
            assert_eq!(north.normals[n..n + 3], west.normals[s..s + 3]);
        }
    }

    #[test]
    fn coarse_detail_border_vertices_lie_on_the_finer_neighbour_border() {
        let coarse = generate_valley_detail(world(), ChunkCoord::new(-1, 0), detail(10)).unwrap();
        let fine = generate_valley_detail(world(), ChunkCoord::new(0, 0), detail(20)).unwrap();
        let coarse_side = 11;
        let fine_side = 21;
        for row in 0..coarse_side {
            let c = (row * coarse_side + coarse_side - 1) * 3;
            let f = row * 2 * fine_side * 3;
            assert_eq!(coarse.positions[c..c + 3], fine.positions[f..f + 3]);
        }
    }

    #[test]
    fn detail_mesh_shape_and_triangle_count_follow_the_resolution() {
        for resolution in [1, 7, 16] {
            let mesh = generate_valley_detail(world(), ChunkCoord::new(-1, 0), detail(resolution))
                .unwrap();
            let side = (resolution + 1) as usize;
            assert_eq!(mesh.vertex_count(), side * side);
            assert_eq!(mesh.normals.len(), mesh.positions.len());
            assert_eq!(mesh.colors.len(), mesh.positions.len());
            assert_eq!(mesh.materials.len(), mesh.vertex_count());
            assert_eq!(
                mesh.triangle_count(),
                2 * (resolution * resolution) as usize
            );
            assert!(
                mesh.indices
                    .iter()
                    .all(|&index| (index as usize) < mesh.vertex_count())
            );
            for normal in mesh.normals.as_chunks::<3>().0 {
                let length = normal.iter().map(|value| value * value).sum::<f32>();
                assert!((length - 1.0).abs() < 1e-4);
            }
        }
    }

    #[test]
    fn density_tiers_scale_source_triangles_as_documented() {
        assert_eq!(valley_scene_coords().len(), 64);
        let mut previous = 0;
        for tier in ValleyDensityTier::ALL {
            let triangles = tier.source_triangles();
            let resolution = u64::from(tier.detail_resolution());
            assert_eq!(triangles, 64 * 2 * resolution * resolution);
            let nominal = tier.nominal_triangles();
            assert!(
                triangles.abs_diff(nominal) * 100 <= nominal,
                "{} tier has {triangles} triangles, more than 1% off nominal",
                tier.name()
            );
            assert!(triangles > previous * 9);
            previous = triangles;
            assert_eq!(ValleyDensityTier::from_name(tier.name()), Some(tier));
        }
        // A generated chunk of the smallest tier matches the per-chunk budget.
        let tier = ValleyDensityTier::OneMillion;
        let mesh = generate_valley_detail(
            world(),
            valley_scene_coords()[0],
            detail(tier.detail_resolution()),
        )
        .unwrap();
        assert_eq!(mesh.triangle_count() as u64 * 64, tier.source_triangles());
    }

    #[test]
    fn detail_stays_within_a_bounded_offset_of_the_collision_surface() {
        let resolution = 32;
        for coord in [ChunkCoord::new(-1, 0), ChunkCoord::new(0, 3)] {
            let mesh = generate_valley_detail(world(), coord, detail(resolution)).unwrap();
            let side = resolution as usize + 1;
            let step = ChunkConfig::DEMO.size / resolution as f32;
            for row in 0..side {
                let z = vertex_world_coordinate(
                    coord.z,
                    row as u32,
                    resolution,
                    step,
                    ChunkConfig::DEMO.size,
                );
                for column in 0..side {
                    let x = vertex_world_coordinate(
                        coord.x,
                        column as u32,
                        resolution,
                        step,
                        ChunkConfig::DEMO.size,
                    );
                    let base = valley_surface().height(x, z);
                    let index = (row * side + column) * 3;
                    let [dx, dy, dz] = [
                        mesh.positions[index] - x,
                        mesh.positions[index + 1] - base,
                        mesh.positions[index + 2] - z,
                    ];
                    assert!(dx.abs() <= MAX_DETAIL_HORIZONTAL_OFFSET, "dx {dx}");
                    assert!(dy.abs() <= MAX_DETAIL_VERTICAL_OFFSET, "dy {dy}");
                    assert_eq!(dz, 0.0);
                }
            }
        }
    }

    #[test]
    fn valley_has_strata_cliffs_overhangs_channels_and_scree() {
        let mut materials = std::collections::BTreeSet::new();
        let mut overhanging_triangles = 0;
        for coord in [ChunkCoord::new(-1, 0), ChunkCoord::new(0, 0)] {
            let mesh = generate_valley_detail(world(), coord, detail(160)).unwrap();
            materials.extend(mesh.materials.iter().copied());
            for triangle in mesh.indices.as_chunks::<3>().0 {
                let vertex = |i: u32| {
                    let i = i as usize * 3;
                    [
                        mesh.positions[i],
                        mesh.positions[i + 1],
                        mesh.positions[i + 2],
                    ]
                };
                let [a, b, c] = [
                    vertex(triangle[0]),
                    vertex(triangle[1]),
                    vertex(triangle[2]),
                ];
                let normal = unit_cross(
                    [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
                    [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
                );
                // The grid winding (a, c, b) faces up on a heightfield, so a
                // downward-facing triangle can only come from an overhang.
                if normal[1] < -0.2 {
                    overhanging_triangles += 1;
                }
            }
        }
        for material in [
            ValleyMaterial::Floor,
            ValleyMaterial::Strata,
            ValleyMaterial::Scree,
            ValleyMaterial::Channel,
            ValleyMaterial::Plateau,
        ] {
            assert!(
                materials.contains(&(material as u8)),
                "missing {material:?}"
            );
        }
        assert!(
            overhanging_triangles > 100,
            "expected strata overhangs, found {overhanging_triangles}"
        );
    }

    #[test]
    fn valley_source_reshapes_the_collision_heightfield_from_shared_fields() {
        let coord = ChunkCoord::new(-1, 0);
        let config = ChunkConfig::new(ChunkConfig::DEMO.size, 32).unwrap();
        let default_chunk = generate_chunk(world(), coord, config).unwrap();
        let surface = valley_surface();
        assert_eq!(surface.source(), SurfaceSource::GeologicalValley);
        assert_eq!(
            TerrainSurface::new(world()).source(),
            SurfaceSource::SeedDemo
        );
        let valley = surface.generate_chunk(coord, config).unwrap();
        assert_eq!(
            TerrainSurface::new(world())
                .generate_chunk(coord, config)
                .unwrap(),
            default_chunk
        );
        assert_ne!(valley.positions, default_chunk.positions);
        // Climate fields are shared, not regenerated per surface source.
        assert_eq!(valley.biomes, default_chunk.biomes);
        assert_eq!(valley.temperatures, default_chunk.temperatures);
        assert!(valley.cave_indices.is_empty());
        let heights: Vec<f32> = valley
            .positions
            .iter()
            .skip(1)
            .step_by(3)
            .copied()
            .collect();
        let low = heights.iter().copied().fold(f32::INFINITY, f32::min);
        let high = heights.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        assert!(high - low > 30.0, "valley relief {low}..{high}");
    }

    #[test]
    fn the_axis_stays_inside_its_declared_range() {
        let [west, east] = AXIS_RANGE;
        for seed in ["same seed", "green hills", "canyon"] {
            let seed = WorldConfig::from_seed_text(seed).seed;
            for step in -2000..2000 {
                let axis = axis_x(step as f32 * 7.3, seed);
                assert!((west..=east).contains(&axis), "axis {axis}");
            }
        }
    }

    #[test]
    fn the_valley_layer_seed_varies_only_the_valley() {
        use crate::{Layer, SeedSpec, SeedValue, SeededWorld};

        let spec = SeedSpec::world("world", 0x5eed_0001);
        let mut pinned = spec.clone();
        pinned.world.layers.insert(Layer::Valley, SeedValue(7));
        let (base, pinned) = (
            SeededWorld::new(&spec).unwrap(),
            SeededWorld::new(&pinned).unwrap(),
        );
        let config = detail(12);
        for coord in [ChunkCoord::new(-1, 0), ChunkCoord::new(0, 2)] {
            // Every other layer, and so the default output, is unchanged.
            assert_eq!(
                base.generate_chunk(coord, config).unwrap(),
                pinned.generate_chunk(coord, config).unwrap()
            );
            assert_ne!(
                base.surface()
                    .geological_valley()
                    .generate_chunk(coord, config)
                    .unwrap()
                    .positions,
                pinned
                    .surface()
                    .geological_valley()
                    .generate_chunk(coord, config)
                    .unwrap()
                    .positions
            );
        }
    }

    #[test]
    fn a_single_seed_spec_generates_the_single_seed_valley() {
        use crate::{SeedSpec, SeededWorld};

        let seeded = SeededWorld::new(&SeedSpec::from_world_config(world())).unwrap();
        let coord = ChunkCoord::new(-1, 1);
        assert_eq!(
            seeded
                .surface()
                .geological_valley()
                .generate_chunk(coord, detail(10))
                .unwrap(),
            valley_surface().generate_chunk(coord, detail(10)).unwrap()
        );
    }

    #[test]
    fn oversized_detail_resolution_is_rejected() {
        assert_eq!(
            generate_valley_detail(
                world(),
                ChunkCoord::ORIGIN,
                detail(MAX_DETAIL_RESOLUTION + 1)
            ),
            Err(ChunkGenerationError::DetailResolutionTooLarge)
        );
    }
}
