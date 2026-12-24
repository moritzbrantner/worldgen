//! One terrain chunk: its address and configuration, and its snapshot composed from the final
//! surface, the settlements' ways and buildings, and the scenery, from its world-space address
//! alone.

use std::{error::Error, fmt};

use serde::{Deserialize, Serialize};

use crate::{
    BuildingPlacement, NormalMap, SeededWorld, TerrainSurface, WorldInstance, building_massing,
    chunk_buildings, derive_seed,
    ground::{GroundVertex, ROAD_GRAVEL, bank_wetness, drawn_height, ground_layers, ground_vertex},
    scenery::{PlantLattice, adjacent_trees, scenery},
    seeds, settlements,
    surface::WaterMemo,
    tended_layer,
};

const DEFAULT_SIZE: f32 = 240.0;

const DEFAULT_RESOLUTION: u32 = 128;

/// An integer address for one terrain chunk in the world grid.
///
/// Chunk `(0, 0)` is centred on the world origin, which preserves the finite
/// demo's existing coordinate system. Positive coordinates extend east and
/// south; negative coordinates extend west and north.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChunkCoord {
    pub x: i32,
    pub z: i32,
}

impl ChunkCoord {
    pub const ORIGIN: Self = Self { x: 0, z: 0 };

    /// Index owning a finite world position along one axis of a positive,
    /// finite chunk grid. The lower edge belongs to a chunk, the upper edge
    /// to its neighbour. Indices saturate at the limits of the grid.
    pub fn axis_index(position: f32, size: f32) -> i32 {
        // Adding half a chunk in f32 can round the last interior point up
        // to the next boundary, even for the 64 m grid.
        (f64::from(position) / f64::from(size) + 0.5).floor() as i32
    }

    pub const fn new(x: i32, z: i32) -> Self {
        Self { x, z }
    }
}

/// World-wide generation inputs shared by every chunk: one seed for every
/// layer and area. [`SeedSpec::from_world_config`] is the same world as a
/// hierarchical seed spec, which can then pin seeds per area and layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorldConfig {
    /// The 64-bit key every layer and area reads.
    pub seed: u64,
}

impl WorldConfig {
    pub const fn new(seed: u64) -> Self {
        Self { seed }
    }

    pub fn from_seed_text(seed_text: &str) -> Self {
        Self::new(derive_seed(0, "text", seed_text))
    }
}

/// Per-chunk mesh and scenery density inputs.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChunkConfig {
    pub size: f32,
    pub resolution: u32,
}

impl ChunkConfig {
    pub const DEMO: Self = Self {
        size: DEFAULT_SIZE,
        resolution: DEFAULT_RESOLUTION,
    };

    pub fn new(size: f32, resolution: u32) -> Result<Self, ChunkGenerationError> {
        let config = Self { size, resolution };
        config.validate()?;
        Ok(config)
    }

    pub(crate) fn validate(self) -> Result<(), ChunkGenerationError> {
        if !self.size.is_finite() || self.size <= 0.0 {
            return Err(ChunkGenerationError::InvalidSize);
        }
        if self.resolution == 0 {
            return Err(ChunkGenerationError::ZeroResolution);
        }
        Ok(())
    }
}

impl Default for ChunkConfig {
    fn default() -> Self {
        Self::DEMO
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChunkGenerationError {
    InvalidSize,
    ZeroResolution,
    /// A detail mesh resolution would overflow its `u32` index range.
    DetailResolutionTooLarge,
}

impl fmt::Display for ChunkGenerationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSize => {
                formatter.write_str("chunk size must be finite and greater than zero")
            }
            Self::ZeroResolution => {
                formatter.write_str("chunk resolution must be greater than zero")
            }
            Self::DetailResolutionTooLarge => {
                formatter.write_str("detail mesh resolution exceeds the supported maximum")
            }
        }
    }
}

impl Error for ChunkGenerationError {}

/// A self-contained, deterministic logical representation of one terrain chunk.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChunkSnapshot {
    pub coord: ChunkCoord,
    pub config: ChunkConfig,
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    pub colors: Vec<f32>,
    pub biomes: Vec<u8>,
    pub temperatures: Vec<f32>,
    pub moistures: Vec<f32>,
    pub continentalness: Vec<f32>,
    pub indices: Vec<u32>,
    pub water_positions: Vec<f32>,
    pub water_indices: Vec<u32>,
    pub water_depths: Vec<f32>,
    /// Per lattice vertex, [`WATER_ATTRIBUTES`] floats for drawing the water
    /// surface (#124): flow-plane u (downstream) and v (across), the local
    /// current and the foam the shore allows ([`ShoreSample`]). Empty when the
    /// chunk has no water triangles. Presentation only.
    pub water_attributes: Vec<f32>,
    /// Per lattice vertex, how wet the ground is in `0..=1` (#127): 1 under
    /// water, fading over the bank up to a metre above the waterline beside it.
    /// The renderers read it as render-engine's wetness mask. Presentation only.
    pub wetness: Vec<f32>,
    /// Per lattice vertex, two bytes in `0..=255` (#127): how much of the
    /// ground is exposed rock, then how much is bank gravel, from the slope,
    /// height and shore its colour comes from ([`ground_layers`]); a road or
    /// street is gravel (#259). The renderers blend the terrain's textures by
    /// them. Presentation only.
    pub ground: Vec<u8>,
    /// Per lattice vertex, how far people tend the ground in `0..=255` (#255, [`tended_layer`]):
    /// the gardens, house plots and village greens the settlements' lawn rule names, where the
    /// grass is a mown lawn. Empty where nothing tends the chunk. Presentation only.
    pub tended: Vec<u8>,
    /// Per lattice vertex, how far people grow flowers there in `0..=255` (#268, [`tended_layer`]
    /// of [`SettlementPlan::flower_areas`]): the front gardens the settlements' flowers rule
    /// names, where the meadow blooms on the lawn. Empty where none grow. Presentation only.
    pub flowers: Vec<u8>,
    /// Per lattice vertex, how much of the ground people keep bare in `0..=255` (#259,
    /// [`SettlementPlan::bare_at`]): the roads and streets, and the houses' clearings, whichever
    /// chunk owns the house. No grass grows there. Empty where none is. Presentation only.
    pub bare: Vec<u8>,
    /// The ways' own surfaces over the ground (#266, [`settlements::ribbons`]): one mesh per
    /// surface, on this chunk's drawn triangles and cut at its border. Empty where no way
    /// crosses it. Presentation only: collision is the levelled ground's.
    pub ways: Vec<settlements::WayMesh>,
    pub cave_positions: Vec<f32>,
    pub cave_indices: Vec<u32>,
    /// The houses whose centre lies in the chunk (#126, #259): the renderers
    /// assemble the kit's composition there; `cave_*` is their collision.
    pub buildings: Vec<BuildingPlacement>,
    /// Neighbouring trunks whose crowns can reach this chunk. Never draw them twice.
    #[serde(skip)]
    pub adjacent_trees: Vec<WorldInstance>,
    pub trees: Vec<WorldInstance>,
    pub shrubs: Vec<WorldInstance>,
    pub rocks: Vec<WorldInstance>,
    /// The drawn ground's object-space normal map over the chunk (#158), for a level of detail
    /// coarser than its heights ([`TerrainSurface::generate_chunk_mapped`]); `None` unless asked.
    /// Presentation only.
    #[serde(skip)]
    pub normal_map: Option<NormalMap>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorldSnapshot {
    #[serde(serialize_with = "seeds::serialize_key")]
    pub seed: u64,
    pub size: f32,
    pub resolution: u32,
    pub positions: Vec<f32>,
    pub colors: Vec<f32>,
    pub indices: Vec<u32>,
    pub trees: Vec<WorldInstance>,
    pub rocks: Vec<WorldInstance>,
    pub spawn: [f32; 3],
}

/// Generates one chunk exclusively from its world-space address and inputs.
/// Calling this function in any order produces the same output for an address.
pub fn generate_chunk(
    world: WorldConfig,
    coord: ChunkCoord,
    config: ChunkConfig,
) -> Result<ChunkSnapshot, ChunkGenerationError> {
    generate_surface_chunk(&TerrainSurface::new(world), coord, config, None)
}

impl TerrainSurface {
    /// Generates one chunk of this surface exclusively from its world-space
    /// address; like [`generate_chunk`], independent of call order. The
    /// heightfield is the near-field collision surface.
    pub fn generate_chunk(
        &self,
        coord: ChunkCoord,
        config: ChunkConfig,
    ) -> Result<ChunkSnapshot, ChunkGenerationError> {
        generate_surface_chunk(self, coord, config, None)
    }

    /// [`Self::generate_chunk`] with the drawn ground's object-space normal map at
    /// `normal_texel` metres, when given (#158, [`ChunkSnapshot::normal_map`]): from the heights
    /// of the ground as the finest level draws it (levelled under the ways), for a coarser one.
    pub fn generate_chunk_mapped(
        &self,
        coord: ChunkCoord,
        config: ChunkConfig,
        normal_texel: Option<f32>,
    ) -> Result<ChunkSnapshot, ChunkGenerationError> {
        generate_surface_chunk(self, coord, config, normal_texel)
    }
}

impl SeededWorld {
    /// The final surface of this world.
    pub fn surface(&self) -> TerrainSurface {
        TerrainSurface::seeded(self)
    }

    /// Generates one chunk exclusively from its world-space address and the
    /// resolved seeds; like [`generate_chunk`], independent of call order.
    pub fn generate_chunk(
        &self,
        coord: ChunkCoord,
        config: ChunkConfig,
    ) -> Result<ChunkSnapshot, ChunkGenerationError> {
        generate_surface_chunk(&self.surface(), coord, config, None)
    }

    /// [`TerrainSurface::generate_chunk_mapped`] of this world.
    pub fn generate_chunk_mapped(
        &self,
        coord: ChunkCoord,
        config: ChunkConfig,
        normal_texel: Option<f32>,
    ) -> Result<ChunkSnapshot, ChunkGenerationError> {
        generate_surface_chunk(&self.surface(), coord, config, normal_texel)
    }
}

fn generate_surface_chunk(
    surface: &TerrainSurface,
    coord: ChunkCoord,
    config: ChunkConfig,
    normal_texel: Option<f32>,
) -> Result<ChunkSnapshot, ChunkGenerationError> {
    config.validate()?;

    let vertices_per_side = config.resolution + 1;
    let step = config.size / config.resolution as f32;
    let vertex_count = (vertices_per_side * vertices_per_side) as usize;
    let mut positions = Vec::with_capacity(vertex_count * 3);
    let mut normals = Vec::with_capacity(vertex_count * 3);
    let mut colors = Vec::with_capacity(vertex_count * 3);
    let mut biomes = Vec::with_capacity(vertex_count);
    let mut temperatures = Vec::with_capacity(vertex_count);
    let mut moistures = Vec::with_capacity(vertex_count);
    let mut continentalness = Vec::with_capacity(vertex_count);
    let mut water_positions = Vec::with_capacity(vertex_count * 3);
    let mut water_depths = Vec::with_capacity(vertex_count);
    let mut shores = Vec::with_capacity(vertex_count);
    let mut wetness = Vec::with_capacity(vertex_count);
    let mut ground = Vec::with_capacity(vertex_count * 2);
    let mut bare = Vec::with_capacity(vertex_count);
    // The settlements reaching the chunk (#259): its roads and streets are
    // bare gravel on the ground, its houses' clearings bare.
    let plan = settlements::chunk_plan(surface, coord, config.size);
    let settled = !plan.settlements.is_empty() || !plan.roads.is_empty();
    // The mesh is a consumer of the final surface: every vertex, normal,
    // colour and water depth comes from the same sample.
    let mut water = WaterMemo::default();
    for row in 0..vertices_per_side {
        let z = vertex_world_coordinate(coord.z, row, config.resolution, step, config.size);
        for column in 0..vertices_per_side {
            let x = vertex_world_coordinate(coord.x, column, config.resolution, step, config.size);
            let GroundVertex {
                sample,
                gradient,
                shore,
                height,
                normal,
                color,
                way,
                ford,
                bare: kept_bare,
            } = ground_vertex(surface, settled.then_some(&plan), [x, z], &mut water);
            let depth = sample.water_depth();
            bare.push((kept_bare * 255.0).round() as u8);
            positions.extend_from_slice(&[x, height, z]);
            normals.extend_from_slice(&normal);
            colors.extend_from_slice(&color);
            biomes.push(sample.biome as u8);
            temperatures.push(sample.climate.temperature);
            moistures.push(sample.climate.moisture);
            continentalness.push(sample.climate.continentalness);
            // Wet vertices carry their body's level; a dry one (a shore
            // vertex of a water quad) its nearest body's, kept just under
            // its ground, so the ground cuts the surface along the true
            // waterline instead of the lattice's cells (#124).
            let level = if sample.water.is_wet() {
                sample.water.surface
            } else {
                shore.level.min(height - SHORE_DIP)
            };
            water_positions.extend_from_slice(&[x, level, z]);
            water_depths.push(depth);
            shores.push(shore);
            wetness.push(bank_wetness(sample.height, depth, &shore));
            let [rock, gravel] = ground_layers(sample.height, gradient.slope, depth, &shore);
            // A ford is gravel on the bed, whatever the rock or bank under it
            // (#259, #263); no rock shows through a way.
            ground.extend(
                [rock * (1.0 - way), gravel.max(ford * ROAD_GRAVEL)]
                    .map(|share| (share * 255.0).round() as u8),
            );
        }
    }
    if bare.iter().all(|&value| value == 0) {
        bare = Vec::new();
    }

    let mut water_indices = Vec::new();
    for row in 0..config.resolution {
        for column in 0..config.resolution {
            let a = (row * vertices_per_side + column) as usize;
            let b = a + 1;
            let c = a + vertices_per_side as usize;
            let d = c + 1;
            // Every cell with water at a corner: the shore cells too.
            if [a, b, c, d]
                .iter()
                .any(|&corner| water_depths[corner] > 0.0)
            {
                water_indices.extend_from_slice(&[
                    a as u32, c as u32, b as u32, b as u32, c as u32, d as u32,
                ]);
            }
        }
    }

    let water_attributes = if water_indices.is_empty() {
        Vec::new()
    } else {
        shores
            .iter()
            .flat_map(|shore| {
                let [u, v] = shore.flow_uv;
                [u, v, shore.current, shore.foam]
            })
            .collect()
    };

    let mut indices = Vec::with_capacity((config.resolution * config.resolution * 6) as usize);
    for row in 0..config.resolution {
        for column in 0..config.resolution {
            let a = row * vertices_per_side + column;
            let b = a + 1;
            let c = a + vertices_per_side;
            let d = c + 1;
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }

    let buildings = plan.owned_buildings(coord, config.size);
    let (cave_positions, cave_indices) = massing(&buildings);
    let tended = tended_layer(&positions, &plan.tended_areas());
    let flowers = tended_layer(&positions, &plan.flower_areas());
    // The ways' own surfaces (#266), on the drawn ground.
    let ways = if settled {
        settlements::ribbons(
            plan.surfaces(),
            &settlements::Ground {
                origin: [
                    vertex_world_coordinate(coord.x, 0, config.resolution, step, config.size),
                    vertex_world_coordinate(coord.z, 0, config.resolution, step, config.size),
                ],
                step,
                resolution: config.resolution,
                positions: &positions,
                normals: &normals,
                wetness: &wetness,
            },
        )
    } else {
        Vec::new()
    };
    // The drawn ground's normals for a coarse level (#158), from the heights the finest draws.
    let normal_map = normal_texel.map(|texel| {
        let mut memo = WaterMemo::default();
        let plan = settled.then_some(&plan);
        NormalMap::bake(
            chunk_origin(coord, config.size),
            [config.size; 2],
            texel,
            |x, z| drawn_height(surface, plan, [x, z], &mut memo),
        )
    });
    let mut lattice = PlantLattice::new(surface, config);
    lattice.remember_plan(coord, plan);
    let (trees, shrubs, rocks) = scenery(coord, &mut lattice);

    Ok(ChunkSnapshot {
        coord,
        config,
        positions,
        normals,
        colors,
        biomes,
        temperatures,
        moistures,
        continentalness,
        indices,
        water_positions,
        water_indices,
        water_depths,
        water_attributes,
        wetness,
        ground,
        tended,
        flowers,
        bare,
        ways,
        cave_positions,
        cave_indices,
        buildings,
        adjacent_trees: adjacent_trees(coord, &mut lattice),
        trees,
        shrubs,
        rocks,
        normal_map,
    })
}

/// The collision trimesh stage of [`generate_chunk`]: its `cave_positions` and
/// `cave_indices`, the massing of the houses the chunk owns ([`chunk_buildings`],
/// #126, #259; overhang arches before). Public so consumers and benchmarks can
/// measure or stage it (#38); `generate_chunk` composes the same functions.
pub fn generate_overhang_mesh(
    coord: ChunkCoord,
    config: ChunkConfig,
    surface: &TerrainSurface,
) -> (Vec<f32>, Vec<u32>) {
    massing(&chunk_buildings(coord, config, surface))
}

/// The closed massings of `buildings` in one trimesh, in their order.
fn massing(buildings: &[BuildingPlacement]) -> (Vec<f32>, Vec<u32>) {
    let (mut positions, mut indices) = (Vec::new(), Vec::new());
    for building in buildings {
        let (p, i) = building_massing(building);
        let first = (positions.len() / 3) as u32;
        positions.extend(p);
        indices.extend(i.into_iter().map(|index| index + first));
    }
    (positions, indices)
}

/// Compatibility path for the original finite demo. It renders the origin
/// chunk using the original dimensions and spawn point.
pub fn generate_world(seed_text: &str) -> WorldSnapshot {
    let world = WorldConfig::from_seed_text(seed_text);
    let config = ChunkConfig::DEMO;
    let chunk = generate_chunk(world, ChunkCoord::ORIGIN, config)
        .unwrap_or_else(|error| panic!("the built-in demo chunk config must be valid: {error}"));
    let spawn_y = TerrainSurface::new(world).height(0.0, 0.0) + 4.0;

    WorldSnapshot {
        seed: world.seed,
        size: config.size,
        resolution: config.resolution,
        positions: chunk.positions,
        colors: chunk.colors,
        indices: chunk.indices,
        trees: chunk.trees,
        rocks: chunk.rocks,
        spawn: [0.0, spawn_y, 0.0],
    }
}

pub(crate) fn chunk_origin(coord: ChunkCoord, size: f32) -> [f32; 2] {
    [
        coord.x as f32 * size - size * 0.5,
        coord.z as f32 * size - size * 0.5,
    ]
}

pub(crate) fn vertex_world_coordinate(
    chunk_coordinate: i32,
    vertex_index: u32,
    resolution: u32,
    step: f32,
    size: f32,
) -> f32 {
    let world_vertex_index =
        i64::from(chunk_coordinate) * i64::from(resolution) + i64::from(vertex_index);
    world_vertex_index as f32 * step - size * 0.5
}

/// Floats per vertex of [`ChunkSnapshot::water_attributes`].
pub const WATER_ATTRIBUTES: usize = 4;

/// How far under a dry shore vertex's ground its water surface vertex sits,
/// metres: enough that the ground hides it, little enough that the water
/// meets the bank inside the cell.
pub(crate) const SHORE_DIP: f32 = 0.05;
