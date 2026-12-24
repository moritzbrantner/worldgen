use std::{error::Error, fmt};

use serde::{Deserialize, Serialize};

mod acceptance;
mod amplify;
mod asset_collision;
pub use asset_collision::{building_massing, interior_assets, module_pose};
mod biomes;
mod buildings;
mod interiors;
pub use interiors::{Fixture, Furnishing};
mod ecology;
mod erosion;
mod far;
mod imported;
mod land_use;
mod landform;
mod map;
mod normal_map;
mod region;
mod review;
mod rocks;
mod route;
mod rules;
mod scatter;
mod seeds;
pub mod settlements;
mod spawn;
mod surface;
#[cfg(feature = "synthetic")]
pub mod synthetic;
use surface::WaterMemo;
mod valley;

pub use acceptance::{
    ACCEPTANCE_NEARBY_RADIUS, ACCEPTANCE_VIEWS, AcceptanceView, acceptance_views, building_views,
    review_view, review_view_above,
};
pub use amplify::{
    AMPLIFIED_FORMAT, AMPLIFIED_VERSION, AMPLIFY_REVISION, AmplifiedGrid, AmplifiedHeader,
    AmplifiedSample, AmplifiedTerrain, AmplifyError, AmplifySettings, AreaSeed,
    AuthoredConstraints, CONSTRAINT_FREE, CONSTRAINT_OVERRIDDEN, CONSTRAINT_PRESERVED,
    CONSTRAINT_WEIGHTED, Claim, ConflictKind, ConflictReport, ConstraintConflict, ContinuityReport,
    ContinuityStats, FindingKind, HeightOverride, ProfileOverride, SampleLattice, SampleRect,
    SourceFinding, SourceInfo, TerrainProfile, WaterLevels,
};
pub use biomes::{AlpineRules, BiomeRules, DrylandsRules, ForestRules, TundraRules};
pub use buildings::{
    ATTACHED_REACH, BuildingPlacement, BuildingPlan, CHIMNEY_DEPTH, CHIMNEY_HALF_WIDTH,
    CHIMNEY_TOP, MAX_TREADS, RoofVariant, SOCLE_MIN, STEP_GOING, STEP_LANDING, STEP_RISE,
    STEP_WIDTH, WALL_TOP, chunk_buildings, in_clearing,
};
pub use erosion::{
    CatchmentStage, D8, ERODED_FORMAT, ERODED_VERSION, EROSION_BOUNDARY, EROSION_CHANGED,
    EROSION_CHANNEL, EROSION_CORRECTED, EROSION_FREE, EROSION_PROTECTED, EROSION_REVISION,
    EROSION_WATER, EROSION_WEIGHTED, ErodedArtifact, ErodedArtifactHeader, ErodedHeader,
    ErodedTerrain, ErodedTile, ErosionChecks, ErosionError, ErosionProfile, ErosionProfileOverride,
    ErosionSettings, ErosionSource, ErosionWorkbench, FLOW_OUTLET, InputSurface, KeptDepression,
};
pub use far::{
    CANOPY_COLOR, FAR_WATER_COLOR, FarKey, FarRing, FarTerrain, FarTerrainMesh, ShownChunk,
};
pub use imported::{
    FixtureEdge, FixtureHydrology, FixtureLake, FixtureLayers, FixtureProtection, FixtureRiver,
    FixtureRoad, FixtureSeed, FixtureSeeds, FixtureSubject, FixtureWindow,
    GEOGRAPHY_FIXTURE_FORMAT, GEOGRAPHY_FIXTURE_VERSION, GeographyFixture, ImportError,
    ImportedGeography, Protection,
};
pub use land_use::{TendedArea, lobed, tended_at, tended_layer};
pub use map::{MAP_TILE_PIXELS, MapCover, MapGrid, MapTile, map_tile};
pub use normal_map::{CHUNK_NORMAL_TEXEL, FAR_NORMAL_TEXELS_PER_STEP, NormalMap};
pub use region::{
    REGION_REVISION, RegionContext, RegionId, RegionNode, RegionSample, RegionSettings,
    RegionSettingsError, RegionStats, RegionTile,
};
pub use review::{
    AcceptedArtifact, ArtifactStatus, Candidate, EditReview, ImpactChange, ImpactEntry, PlanEntry,
    REVIEW_LEDGER_VERSION, RegenerationPlan, RegenerationScope, ReviewError, ReviewLedger,
    apply_edit, plan_regeneration, preview_impact, review_edit,
};
pub use rocks::{
    ROCK_CELL, ROCK_CLEARANCE, RockForm, RockKind, RockShape, generate_rocks, rock_extent,
};
pub use route::{
    RIVER_ROUTE_FPS, RIVER_ROUTE_SECONDS, RIVER_ROUTE_STILLS, RoutePose, river_route,
    river_route_over,
};
pub use rules::RulesError;
pub use scatter::{
    Band, CanopySettings, Collision, ConflictKind as ScatterConflictKind, Corridor,
    DEFAULT_SOIL_SCALE, DEFAULT_SUN, DEFAULT_SUN_REACH, GrassCoverage, GrassSettings,
    GrassSpeciesCoverage, GrassSpeciesSettings, GroundSource, GuideBridge, GuideEdit,
    GuideHydrology, GuideLayer, GuidePoint, GuideProtection, GuideRule, GuideRuleLayer, GuideSite,
    LayerDiff, LayerSeeds, LayerSettings, Placement, PlacementKind, PlacementOrigin, PointKind,
    SCATTER_CHANNELS, SCATTER_FORMAT, SCATTER_REVISION, SCATTER_SETTINGS_VERSION, SCATTER_UNITS,
    SCATTER_VERSION, ScatterCandidate, ScatterChannels, ScatterChecks, ScatterConflict,
    ScatterError, ScatterGround, ScatterGuideSource, ScatterGuides, ScatterHeader, ScatterRect,
    ScatterSettings, ScatterSource, ScatterSpeciesCoverage, ScatterSpeciesSettings,
    ScatterWorkbench, SpeciesSettings, placement_diff, sort_placements,
};
pub use seeds::{
    ARTIFACT_REVISION, ArtifactKey, Bounds, ChangedRegion, Fingerprint, Layer, ResolvedNode,
    ResolvedSeed, SEED_BLEND_BAND, SEED_SPEC_VERSION, Scale, SeedNode, SeedOrigin, SeedSpec,
    SeedSpecError, SeedTree, SeedValue, SeededWorld, changed_regions, derive_seed,
};
pub use settlements::{SettlementPlan, SettlementRules, chunk_plan};
pub use spawn::{SPAWN_CLEARANCE, SPAWN_FOOTPRINT, spawn_point};
pub use surface::{
    FinalSurface, GRADIENT_EPSILON, HEIGHT_QUANTUM, ShoreSample, SurfaceGradient, SurfaceSample,
    SurfaceSource, TerrainSurface, WaterSample, dequantize_height, interpolate_cell,
    lattice_coordinate, quantize_height, river_fall,
};
pub use valley::{
    VALLEY_SCENE_CHUNKS_X, VALLEY_SCENE_CHUNKS_Z, ValleyDensityTier, ValleyDetailMesh,
    ValleyMaterial, generate_valley_detail, generate_valley_detail_unless, valley_scene_coords,
    valley_source_triangles,
};

use hash_kernels::{cell_hash2, stream_key, unit_f32};
use noise_kernels::{Lattice, value2_f32};
use seeds::SeedField;

const DEFAULT_SIZE: f32 = 240.0;
const DEFAULT_RESOLUTION: u32 = 128;
const TREE_SPACING: f32 = 9.0;
/// How far beyond a building's footprint, chimney and steps trees, shrubs
/// and rocks keep clear of it (#146): a crown's reach, a bush's, a stone's.
const TREE_CLEARANCE: f32 = 3.0;
const SHRUB_CLEARANCE: f32 = 1.5;
/// How far beyond a plot, the green, a road or a street the lattice's trees
/// and shrubs keep (#259): a crown's reach over the edge, a bush's.
const TREE_GROUND: f32 = 1.5;
const SHRUB_GROUND: f32 = 0.3;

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

    fn validate(self) -> Result<(), ChunkGenerationError> {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[repr(u8)]
pub enum Biome {
    Plains = 0,
    Forest = 1,
    Drylands = 2,
    Alpine = 3,
    Tundra = 4,
}

/// Climate fields of the natural terrain at one point, each roughly in `-1..=1`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Climate {
    pub temperature: f32,
    pub moisture: f32,
    pub continentalness: f32,
    pub ruggedness: f32,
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

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorldInstance {
    pub position: [f32; 3],
    pub rotation: f32,
    pub scale: f32,
    /// What grows there, for a tree (#155); `None` for shrubs and rocks.
    /// Presentation only: the viewers pick the kit's model by it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub species: Option<TreeSpecies>,
    /// What lies there, for a rock (`docs/rocks.md`): its kind, its piece and
    /// the up direction it is turned to; `None` for trees and shrubs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rock: Option<RockForm>,
}

/// The tree species of the ordinary world (#155), from the ground's ecology
/// at the tree ([`tree_species`]). Presentation only: placement, scale and
/// collision do not depend on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum TreeSpecies {
    Oak,
    Beech,
    Alder,
    Birch,
    ScotsPine,
    Spruce,
}

impl TreeSpecies {
    pub const ALL: [Self; 6] = [
        Self::Oak,
        Self::Beech,
        Self::Alder,
        Self::Birch,
        Self::ScotsPine,
        Self::Spruce,
    ];

    /// Its name, as it crosses to the browser.
    pub fn name(self) -> &'static str {
        match self {
            Self::Oak => "oak",
            Self::Beech => "beech",
            Self::Alder => "alder",
            Self::Birch => "birch",
            Self::ScotsPine => "scots-pine",
            Self::Spruce => "spruce",
        }
    }

    pub fn is_conifer(self) -> bool {
        matches!(self, Self::ScotsPine | Self::Spruce)
    }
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
    lattice.plans.insert(coord, std::sync::Arc::new(plan));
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

/// How far (m) either side of a vertex the levelled ground's slope is
/// measured: the finest lattice's step (#268), so the normal is the slope of
/// the drawn triangles round it at every level of detail that grows grass.
/// Finer (0.5 m before), it caught the 1 m shoulder at a way's edge as a bank
/// too steep for grass (to 38°), which the 2 m lattice draws at about 20°:
/// the grass thinned there and a pale band of ground showed along the
/// streets, in front of the houses that stand at them.
const LEVEL_PROBE: f32 = 2.0;

/// One vertex of the drawn ground: what a chunk's lattice and the far
/// terrain's seams along it both draw there (#266), so the two meshes meet.
pub(crate) struct GroundVertex {
    pub sample: SurfaceSample,
    pub gradient: SurfaceGradient,
    pub shore: ShoreSample,
    /// The ground's height and normal, levelled under the ways.
    pub height: f32,
    pub normal: [f32; 3],
    pub color: [f32; 3],
    /// How much of it a way's surface covers ([`SettlementPlan::surface_at`]).
    pub way: f32,
    /// The same under water: a ford, its gravel on the bed (#263).
    pub ford: f32,
    /// How much of it people keep bare ([`SettlementPlan::bare_at`]).
    pub bare: f32,
}

/// The drawn ground at `point` with the settlements' `plan` reaching it, if
/// any: the land's sample, levelled under the ways, its colour worn where
/// people keep it bare. On dry ground a way draws its own surface over it
/// (#266, `ChunkSnapshot::ways`).
pub(crate) fn ground_vertex(
    surface: &TerrainSurface,
    plan: Option<&SettlementPlan>,
    point: [f32; 2],
    memo: &mut WaterMemo,
) -> GroundVertex {
    let [x, z] = point;
    let sample = surface.sample_with(x, z, memo);
    let gradient = surface.gradient_with(x, z, memo);
    let shore = surface.shore_with(x, z, memo);
    let (worn_surface, way) = plan
        .and_then(|plan| plan.surface_at(point))
        .map_or((ROAD, 0.0), |(surface, share)| (surface, share));
    let ford = if sample.water.is_wet() { way } else { 0.0 };
    let house = plan.map_or(0.0, |plan| plan.house_bare(point));
    let bare = house.max(way);
    let (height, normal) = match plan {
        Some(plan) => levelled_ground(surface, plan, point, &sample, &gradient, &shore, memo),
        None => (sample.height, gradient.normal),
    };
    // Worn ground takes the colour of what wears it (#268): a way's or a bed's
    // surface, trodden earth round a house.
    let worn_color = if way >= house { worn_surface } else { ROAD }.color();
    let color = mix(
        shore_color(
            terrain_color(sample.height, gradient.slope, sample.biome),
            sample.height,
            sample.water_depth(),
            &shore,
        ),
        worn_color,
        worn(bare),
    );
    GroundVertex {
        sample,
        gradient,
        shore,
        height,
        normal,
        color,
        way,
        ford,
        bare,
    }
}

/// The ground at lattice vertex `point` where the settlements' ways level it
/// (#266, [`SettlementPlan::levelled`]): its height and normal. Not under
/// water nor on a bank within a metre of it, so fords and shores keep their
/// beds; elsewhere the land's (`sample`, `gradient`) where no way levels it.
/// The chunks and the far terrain's seams share it, so their vertices agree.
pub(crate) fn levelled_ground(
    surface: &TerrainSurface,
    plan: &SettlementPlan,
    point: [f32; 2],
    sample: &SurfaceSample,
    gradient: &SurfaceGradient,
    shore: &ShoreSample,
    memo: &mut WaterMemo,
) -> (f32, [f32; 3]) {
    let natural = (sample.height, gradient.normal);
    if sample.water.is_wet() {
        return natural;
    }
    let dry = smoothstep(0.3, 1.2, shore.bank_height(sample.height));
    if dry <= 0.0 {
        return natural;
    }
    let level = |p: [f32; 2], land: f32| land + (plan.levelled(p, land) - land) * dry;
    let height = level(point, sample.height);
    if height == sample.height {
        return natural;
    }
    let [x, z] = point;
    let mut at = |dx: f32, dz: f32| {
        let p = [x + dx, z + dz];
        level(p, surface.sample_with(p[0], p[1], memo).height)
    };
    let gx = (at(LEVEL_PROBE, 0.0) - at(-LEVEL_PROBE, 0.0)) / (2.0 * LEVEL_PROBE);
    let gz = (at(0.0, LEVEL_PROBE) - at(0.0, -LEVEL_PROBE)) / (2.0 * LEVEL_PROBE);
    let length = (gx * gx + 1.0 + gz * gz).sqrt();
    (height, [-gx / length, 1.0 / length, -gz / length])
}

/// The height of the drawn ground at `point`, [`ground_vertex`]'s (levelled under `plan`'s
/// ways), without the rest of the vertex.
pub(crate) fn drawn_height(
    surface: &TerrainSurface,
    plan: Option<&SettlementPlan>,
    point: [f32; 2],
    memo: &mut WaterMemo,
) -> f32 {
    let [x, z] = point;
    let Some(plan) = plan else {
        return surface.height_with(x, z, memo);
    };
    let sample = surface.sample_with(x, z, memo);
    if sample.water.is_wet() {
        return sample.height;
    }
    let shore = surface.shore_with(x, z, memo);
    let dry = smoothstep(0.3, 1.2, shore.bank_height(sample.height));
    if dry <= 0.0 {
        return sample.height;
    }
    sample.height + (plan.levelled(point, sample.height) - sample.height) * dry
}

/// What the ground round a house is worn to (#259, #268): trodden earth, in
/// its colour ([`settlements::WaySurface::color`]). A way's ground takes its
/// own surface's colour.
const ROAD: settlements::WaySurface = settlements::WaySurface::Earth;
/// How far worn ground takes its wearer's colour.
const ROAD_TINT: f32 = 0.85;
/// The share of bare ground (`ChunkSnapshot::bare`) from which it is
/// coloured as a road in full (#263): where the grass thins out at a road's
/// verge, round a house's walls and on its path, the ground under it is
/// already trodden earth, not the pale green of grass-coloured ground
/// without its blades.
const WORN_FULL: f32 = 0.6;

/// How far ground kept `bare` (0 to 1) takes [`ROAD`]'s colour.
fn worn(bare: f32) -> f32 {
    ROAD_TINT * smoothstep(0.0, WORN_FULL, bare)
}
/// How much of a road's ground is gravel in the ground's layers.
const ROAD_GRAVEL: f32 = 0.9;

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

fn chunk_origin(coord: ChunkCoord, size: f32) -> [f32; 2] {
    [
        coord.x as f32 * size - size * 0.5,
        coord.z as f32 * size - size * 0.5,
    ]
}

fn vertex_world_coordinate(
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

/// The scenery stage of [`generate_chunk`]: its `trees`, `shrubs` and `rocks`.
/// Placement does not depend on `config.resolution`. Public so consumers and
/// benchmarks can measure or stage it (#38).
///
/// Trees and shrubs grow one per jittered cell across the full chunk, and more bushes along
/// the forests' edges, the fields' hedgerows and round the houses
/// (`hedges`); rocks lie where their
/// geology puts them, in world space and clear of the trunks
/// ([`generate_rocks`], `docs/rocks.md`).
pub fn generate_instances(
    coord: ChunkCoord,
    config: ChunkConfig,
    surface: &TerrainSurface,
) -> (Vec<WorldInstance>, Vec<WorldInstance>, Vec<WorldInstance>) {
    scenery(coord, &mut PlantLattice::new(surface, config))
}

fn scenery(
    coord: ChunkCoord,
    lattice: &mut PlantLattice<'_>,
) -> (Vec<WorldInstance>, Vec<WorldInstance>, Vec<WorldInstance>) {
    let (surface, config) = (lattice.surface, lattice.config);
    let mut trees = Vec::new();
    let mut shrubs = Vec::new();
    let mut water_memo = WaterMemo::default();
    // The settlements keep their ground clear (#146, #259): no tree, shrub or
    // rock stands in a house's walls, chimney or steps, on a plot, the green,
    // a road or a street.
    let plan = lattice.plan(coord);
    let cells = PlantLattice::cells(config);
    for row in 0..cells {
        for column in 0..cells {
            let plant = lattice_plant(
                coord,
                config,
                surface,
                Some(&plan),
                [column, row],
                &mut water_memo,
            );
            lattice.cells.insert((coord, [column, row]), plant);
            match plant {
                Some(LatticePlant::Tree(tree)) => trees.push(tree),
                Some(LatticePlant::Shrub(shrub)) => shrubs.push(shrub),
                None => {}
            }
        }
    }
    // The plots' broadleaf garden trees (#268), owned by the chunk holding
    // their trunks.
    let [origin_x, origin_z] = chunk_origin(coord, config.size);
    trees.extend(settlements::garden_trees(
        &plan,
        surface,
        origin_x..origin_x + config.size,
        origin_z..origin_z + config.size,
    ));
    let rocks = rocks::rocks_of(coord, lattice, &mut water_memo);
    // Then the hedges the settlement rules place: along the gardens' edges,
    // the fields' borders and the forests' edges, after the lattice's shrubs.
    shrubs.extend(settlements::hedge_shrubs(
        coord,
        &plan,
        &rocks,
        lattice,
        &mut water_memo,
    ));
    (trees, shrubs, rocks)
}

/// Maximum radius of ground litter around a tree, shared with the planting layer.
pub const CROWN_REACH: f32 = 5.5;

// Query just the neighbouring cells that can cover our edge. Same ownership,
// house clearance, water and ecology as the owner, independent of load order.
fn adjacent_trees(coord: ChunkCoord, lattice: &mut PlantLattice<'_>) -> Vec<WorldInstance> {
    let config = lattice.config;
    let [ox, oz] = chunk_origin(coord, config.size);
    let n = PlantLattice::cells(config);
    if n == 0 {
        return vec![];
    }
    let ring = (CROWN_REACH / PlantLattice::pitch(config)).ceil() as i32;
    let mut memo = WaterMemo::default();
    let mut trees = Vec::new();
    for row in -ring..n + ring {
        for col in -ring..n + ring {
            if (0..n).contains(&row) && (0..n).contains(&col) {
                continue;
            }
            let owner = ChunkCoord::new(coord.x + col.div_euclid(n), coord.z + row.div_euclid(n));
            let cell = [col.rem_euclid(n), row.rem_euclid(n)];
            // Most surrounding cells cast no litter here. Defer the owner's
            // building search until a tree actually reaches this chunk.
            let plant = lattice
                .cells
                .get(&(owner, cell))
                .copied()
                .unwrap_or_else(|| {
                    lattice_plant(owner, config, lattice.surface, None, cell, &mut memo)
                });
            if let Some(LatticePlant::Tree(tree)) = plant {
                let [x, _, z] = tree.position;
                if (x - x.clamp(ox, ox + config.size)).abs() <= CROWN_REACH
                    && (z - z.clamp(oz, oz + config.size)).abs() <= CROWN_REACH
                    && !lattice
                        .plan(owner)
                        .clears([x, z], TREE_CLEARANCE, TREE_GROUND)
                {
                    trees.push(tree);
                }
            }
        }
    }
    // The neighbours' garden trees (#268): the chunk's plan reaches
    // `PLAN_MARGIN` beyond it, farther than any crown.
    let plan = lattice.plan(coord);
    let (near_x, near_z) = (
        ox - CROWN_REACH..ox + config.size + CROWN_REACH,
        oz - CROWN_REACH..oz + config.size + CROWN_REACH,
    );
    trees.extend(
        settlements::garden_trees(&plan, lattice.surface, near_x, near_z)
            .into_iter()
            .filter(|tree| {
                let [x, _, z] = tree.position;
                !((ox..ox + config.size).contains(&x) && (oz..oz + config.size).contains(&z))
            }),
    );
    trees
}

/// What one cell of the scenery lattice grows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum LatticePlant {
    Tree(WorldInstance),
    Shrub(WorldInstance),
}

/// The tree or shrub of lattice cell `[column, row]` of chunk `coord`, or
/// none: a pure function of the world, the chunk and the cell, so the rocks
/// can ask about the cells of any chunk ([`PlantLattice`]).
pub(crate) fn lattice_plant(
    coord: ChunkCoord,
    config: ChunkConfig,
    surface: &TerrainSurface,
    plan: Option<&SettlementPlan>,
    [column, row]: [i32; 2],
    water_memo: &mut WaterMemo,
) -> Option<LatticePlant> {
    let [origin_x, origin_z] = chunk_origin(coord, config.size);
    let pitch = PlantLattice::pitch(config);
    let cells = PlantLattice::cells(config);
    let world_cell_x = coord.x * cells + column;
    let world_cell_z = coord.z * cells + row;
    let base_x = origin_x + (column as f32 + 0.5) * pitch;
    let base_z = origin_z + (row as f32 + 0.5) * pitch;
    // The area owning the cell centre chooses the instance (ecology)
    // and its cosmetic rotation and scale (scatter).
    let [_, _, seed, scatter, _, _] = surface.field.local(base_x, base_z);
    // One cell hash per stream: its lanes are independent values.
    let [jitter_x, jitter_z, choice, kind] =
        cell_units(world_cell_x, world_cell_z, seed, 0x51ed_270b);
    let [turn, size, pick, _] = cell_units(world_cell_x, world_cell_z, scatter, 0x243f_6a88);
    let jitter_x = (jitter_x - 0.5) * pitch * 0.78;
    let jitter_z = (jitter_z - 0.5) * pitch * 0.78;
    let x = base_x + jitter_x;
    let z = base_z + jitter_z;
    let clear = |house: f32, ground: f32| plan.is_some_and(|p| p.clears([x, z], house, ground));
    // Instances are rooted on the final, carved surface.
    let sample = surface.sample_with(x, z, water_memo);
    let y = sample.height;
    let slope = surface.gradient_with(x, z, water_memo).slope;
    let biome = sample.biome;
    let water = sample.water;
    let shore = surface.shore_with(x, z, water_memo);
    let above = shore.bank_height(y);
    let near_water = water.is_wet() || above.abs() < 1.2;
    // Use the far canopy field at the real planting point. Saplings and
    // understory cluster at grove margins and along the dry bank.
    let stand = far::stand_density(x, z, seed);
    let bank = !water.is_wet() && above.is_finite() && above > 0.;
    let threshold = (tree_threshold(biome) - 0.65 * stand).clamp(0.05, 0.98);
    let riverside = bank && above > 0.42 && slope < 0.42 && kind < 0.35;
    if (riverside || !near_water) && slope < 0.95 && choice > threshold {
        if clear(TREE_CLEARANCE, TREE_GROUND) || shore.outside < 1.5 {
            return None;
        }
        return Some(LatticePlant::Tree(WorldInstance {
            position: [x, y, z],
            rotation: turn * std::f32::consts::TAU,
            scale: 0.58 + size * if biome == Biome::Forest { 1.2 } else { 0.72 },
            species: Some(if riverside {
                TreeSpecies::Alder
            } else {
                tree_species(&sample, slope, above, kind, pick)
            }),
            rock: None,
        }));
    }
    if (bank || !near_water)
        && slope < 1.25
        && choice > if bank { 0.08 } else { 0.34 - stand * 0.32 }
    {
        if clear(SHRUB_CLEARANCE, SHRUB_GROUND) {
            return None;
        }
        return Some(LatticePlant::Shrub(WorldInstance {
            position: [x, y, z],
            rotation: turn * std::f32::consts::TAU,
            scale: 0.24 + size * if bank { 0.68 } else { 0.48 },
            species: None,
            rock: None,
        }));
    }
    None
}

/// The scenery lattice of every chunk, asked cell by cell and remembered:
/// which trees stand near a point, whichever chunk owns them, so a rock near
/// a chunk border keeps clear of the neighbour's trunks as well as its own.
pub(crate) struct PlantLattice<'a> {
    pub(crate) surface: &'a TerrainSurface,
    pub(crate) config: ChunkConfig,
    plans: std::collections::HashMap<ChunkCoord, std::sync::Arc<SettlementPlan>>,
    cells: std::collections::HashMap<(ChunkCoord, [i32; 2]), Option<LatticePlant>>,
}

impl<'a> PlantLattice<'a> {
    pub(crate) fn new(surface: &'a TerrainSurface, config: ChunkConfig) -> Self {
        Self {
            surface,
            config,
            plans: Default::default(),
            cells: Default::default(),
        }
    }

    fn cells(config: ChunkConfig) -> i32 {
        (config.size / TREE_SPACING).round() as i32
    }

    fn pitch(config: ChunkConfig) -> f32 {
        config.size / Self::cells(config).max(1) as f32
    }

    /// The chunk owning world coordinate `value` along one axis.
    pub(crate) fn chunk_of(&self, value: f32) -> i32 {
        ChunkCoord::axis_index(value, self.config.size)
    }

    /// The settlement plan of chunk `coord` and its margin (#259), remembered:
    /// everything its cells keep clear of.
    pub(crate) fn plan(&mut self, coord: ChunkCoord) -> std::sync::Arc<SettlementPlan> {
        let (surface, config) = (self.surface, self.config);
        self.plans
            .entry(coord)
            .or_insert_with(|| std::sync::Arc::new(chunk_plan(surface, coord, config.size)))
            .clone()
    }

    /// Whether any tree of any chunk stands within `radius` of `(x, z)`, or
    /// any shrub within `shrubs`.
    pub(crate) fn plant_within(
        &mut self,
        x: f32,
        z: f32,
        radius: f32,
        shrubs: f32,
        memo: &mut WaterMemo,
    ) -> bool {
        let config = self.config;
        let cells = Self::cells(config);
        let pitch = Self::pitch(config);
        // A cell's plant stands up to 0.39 of a cell from its centre.
        let reach = radius.max(shrubs) + pitch * 0.4;
        for cz in self.chunk_of(z - reach)..=self.chunk_of(z + reach) {
            for cx in self.chunk_of(x - reach)..=self.chunk_of(x + reach) {
                let coord = ChunkCoord::new(cx, cz);
                let [origin_x, origin_z] = chunk_origin(coord, config.size);
                let range = |centre: f32, origin: f32| {
                    let first = ((centre - reach - origin) / pitch - 0.5).ceil();
                    let last = ((centre + reach - origin) / pitch - 0.5).floor();
                    (first.max(0.0) as i32)..=(last.min((cells - 1) as f32) as i32)
                };
                for row in range(z, origin_z) {
                    for column in range(x, origin_x) {
                        let key = (coord, [column, row]);
                        let plant = match self.cells.get(&key) {
                            Some(plant) => *plant,
                            None => {
                                let plan = self.plan(coord);
                                let plant = lattice_plant(
                                    coord,
                                    config,
                                    self.surface,
                                    Some(&plan),
                                    [column, row],
                                    memo,
                                );
                                self.cells.insert(key, plant);
                                plant
                            }
                        };
                        let (position, within) = match plant {
                            Some(LatticePlant::Tree(tree)) => (tree.position, radius),
                            Some(LatticePlant::Shrub(shrub)) => (shrub.position, shrubs),
                            None => continue,
                        };
                        let [px, _, pz] = position;
                        if (px - x).powi(2) + (pz - z).powi(2) <= within * within {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }
}

/// What grows at a tree (#155) from the ground's ecology: conifers on thin
/// soil (steep or rugged ground), in the cold, the mountains and the
/// drylands; broadleaves on deeper soil. Scots pines take the dry and the
/// thinnest ground, spruces the cold and damp; alders the low banks a few
/// metres above the water, birches the poorer and colder ground, beeches the
/// forests' deep soil and oaks the open country. `kind` and `pick` are
/// uniform in `0..1` (the cell's ecology and scatter lanes), so species mix
/// at the edges of their grounds instead of following one contour.
pub fn tree_species(
    sample: &SurfaceSample,
    slope: f32,
    above_water: f32,
    kind: f32,
    pick: f32,
) -> TreeSpecies {
    let climate = sample.climate;
    // Soil thins on steep and rugged ground.
    let thin = smoothstep(0.25, 0.7, slope).max(smoothstep(0.1, 0.6, climate.ruggedness));
    let cold = smoothstep(-0.1, -0.45, climate.temperature);
    let dry = smoothstep(-0.05, -0.35, climate.moisture);
    let conifers = match sample.biome {
        Biome::Alpine => 0.75,
        Biome::Tundra => 0.6,
        Biome::Drylands => 0.45,
        Biome::Forest => 0.25,
        Biome::Plains => 0.1,
    } + 0.4 * thin
        + 0.3 * cold;
    if kind < conifers.min(0.95) {
        return if pick < 0.3 + 0.6 * dry.max(thin) - 0.3 * cold {
            TreeSpecies::ScotsPine
        } else {
            TreeSpecies::Spruce
        };
    }
    // Damp ground: the wettest, or low banks just above or below the nearest
    // water's level.
    let wet = smoothstep(0.4, 0.65, climate.moisture)
        .max(smoothstep(3.0, 1.2, above_water.abs()) * smoothstep(0.0, 0.3, climate.moisture));
    if pick < 0.6 * wet {
        TreeSpecies::Alder
    } else if pick > 0.85 - 0.45 * thin.max(cold) {
        TreeSpecies::Birch
    } else if sample.biome == Biome::Forest && pick < 0.6 * wet + 0.55 {
        TreeSpecies::Beech
    } else {
        TreeSpecies::Oak
    }
}

/// A tree cell grows a tree when its choice exceeds this (and the ground is
/// dry and not too steep): the share of cells with a tree is one minus it.
/// The far terrain's forest impression reads the same share (#152).
pub(crate) fn tree_threshold(biome: Biome) -> f32 {
    match biome {
        Biome::Forest => 0.18,
        Biome::Plains => 0.58,
        Biome::Tundra => 0.72,
        Biome::Drylands => 0.84,
        Biome::Alpine => 0.9,
    }
}

fn terrain_height(x: f32, z: f32, field: &SeedField) -> f32 {
    let climate = climate_at(x, z, field.shared(Layer::Terrain));
    terrain_height_with_climate(x, z, field, climate)
}

/// Climate, domain warp and continental swell are shared world context; the
/// relief (broad hills, detail, ridges, biome texture) is local terrain,
/// blended across area borders (`docs/seeds.md`).
fn terrain_height_with_climate(x: f32, z: f32, field: &SeedField, climate: Climate) -> f32 {
    let shared = field.shared(Layer::Terrain);
    let warp_x = fbm(x * 0.006, z * 0.006, stream_key(shared, 0x85eb_ca6b), 3) * 22.0;
    let warp_z = fbm(
        x * 0.006 + 73.0,
        z * 0.006 - 41.0,
        stream_key(shared, 0xc2b2_ae35),
        3,
    ) * 22.0;
    let wx = x + warp_x;
    let wz = z + warp_z;

    let weights = field.biomes.weights(climate);
    let [broad, detail, ridges, texture] = field.terrain_relief(x, z, |seed| {
        let broad = fbm(wx * 0.008, wz * 0.008, seed, 5) * 8.5;
        let detail = fbm(wx * 0.026, wz * 0.026, stream_key(seed, 0x27d4_eb2f), 4) * 2.6;
        let ridge_noise = fbm(
            wx * 0.013 - 80.0,
            wz * 0.013 + 110.0,
            stream_key(seed, 0x1656_67b1),
            4,
        );
        let ridges = (1.0 - ridge_noise.abs()).powi(3) * 7.0 - 2.2;
        // A climate interior only pays for its own detail field.
        let mut texture = 0.;
        for (biome, weight) in weights {
            if weight == 0. {
                continue;
            }
            texture += weight
                * match biome {
                    Biome::Plains => fbm(x * 0.035, z * 0.035, stream_key(seed, 0xa1), 2) * 0.8,
                    Biome::Forest => fbm(x * 0.022, z * 0.022, stream_key(seed, 0xb2), 3) * 1.5,
                    Biome::Drylands => fbm(x * 0.075, z * 0.018, stream_key(seed, 0xc3), 2) * 2.0,
                    Biome::Alpine => 0.0,
                    Biome::Tundra => fbm(x * 0.012, z * 0.012, stream_key(seed, 0xd4), 2) * 1.2,
                };
        }
        [broad, detail, ridges, texture]
    });
    let continental = value_noise(x * 0.0035, z * 0.0035, stream_key(shared, 0xd3a2_646c)) * 4.5;

    let base = broad + detail + ridges + continental;
    let relief: f32 = weights
        .into_iter()
        .map(|(biome, weight)| {
            weight
                * match biome {
                    Biome::Plains => base * 0.62,
                    Biome::Forest => base * 0.82,
                    Biome::Drylands => base * 0.48,
                    Biome::Alpine => base * (1.35 + climate.ruggedness * 0.45) + ridges.abs() * 5.0,
                    Biome::Tundra => base * 0.9,
                }
        })
        .sum();
    relief + texture
}

fn climate_at(x: f32, z: f32, seed: u64) -> Climate {
    Climate {
        temperature: fbm(
            x * 0.0018 + 130.0,
            z * 0.0018 - 90.0,
            stream_key(seed, 0x6d2b_79f5),
            4,
        ),
        moisture: fbm(
            x * 0.0022 - 210.0,
            z * 0.0022 + 70.0,
            stream_key(seed, 0x9e37_79b9),
            4,
        ),
        continentalness: fbm(x * 0.0013, z * 0.0013, stream_key(seed, 0xd3a2_646c), 4),
        ruggedness: fbm(
            x * 0.0031 + 55.0,
            z * 0.0031 - 30.0,
            stream_key(seed, 0x27d4_eb2f),
            3,
        ),
    }
}

/// Floats per vertex of [`ChunkSnapshot::water_attributes`].
pub const WATER_ATTRIBUTES: usize = 4;

/// How far under a dry shore vertex's ground its water surface vertex sits,
/// metres: enough that the ground hides it, little enough that the water
/// meets the bank inside the cell.
const SHORE_DIP: f32 = 0.05;

/// Exposed gravel along the waterline and on shallow beds (#124).
const GRAVEL: [f32; 3] = [0.40, 0.37, 0.31];
/// Silt on the deeper bed.
const SILT: [f32; 3] = [0.30, 0.27, 0.20];

fn smoothstep(edge0: f32, edge1: f32, value: f32) -> f32 {
    let t = ((value - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

/// The ground's colour where it meets water (#124): the bed is silt, turning
/// to gravel as it shallows; above the waterline a gravel margin, then wet,
/// darker soil, both fading within a few metres of the water.
/// How wet the ground is at a vertex (#127): soaked under water, and on a bank
/// near water up to a metre above its level, where [`shore_color`] lays wet
/// gravel and darkens the ground.
fn bank_wetness(height: f32, water_depth: f32, shore: &ShoreSample) -> f32 {
    if water_depth > 0.0 {
        return 1.0;
    }
    smoothstep(4.0, 0.5, shore.outside) * smoothstep(1.0, 0.1, height - shore.level)
}

/// What the ground at a vertex is made of besides soil and grass (#127), each
/// in `0..=1`: exposed rock where [`terrain_color`] paints rock (steep slopes
/// and the heights), and bank gravel where [`shore_color`] lays gravel (the
/// bed, the waterline), each softened across its
/// threshold so the textures blend.
fn ground_layers(height: f32, slope: f32, water_depth: f32, shore: &ShoreSample) -> [f32; 2] {
    if water_depth > 0.0 {
        return [0.0, 1.0];
    }
    let rock = smoothstep(1.0, 1.4, slope).max(smoothstep(7.0, 8.5, height));
    let near = smoothstep(4.0, 0.5, shore.outside);
    let gravel = smoothstep(0.5, 0.05, height - shore.level) * near;
    [rock * (1.0 - gravel), gravel]
}

fn shore_color(color: [f32; 3], height: f32, water_depth: f32, shore: &ShoreSample) -> [f32; 3] {
    if water_depth > 0.0 {
        return mix(SILT, GRAVEL, smoothstep(1.2, 0.2, water_depth));
    }
    let near = smoothstep(4.0, 0.5, shore.outside);
    if near <= 0.0 {
        return color;
    }
    let above = height - shore.level;
    let gravel = smoothstep(0.35, 0.05, above) * near;
    let wet = smoothstep(0.8, 0.25, above) * near * (1.0 - gravel);
    mix(color, GRAVEL, gravel).map(|channel| channel * (1.0 - 0.4 * wet))
}

fn terrain_color(height: f32, slope: f32, biome: Biome) -> [f32; 3] {
    bare_ground_color(height, slope).unwrap_or_else(|| biome_ground_color(biome))
}

/// The colour of ground no biome covers: snow on the heights, rock on them
/// and on steep slopes. Beaches follow local shore distance.
fn bare_ground_color(height: f32, slope: f32) -> Option<[f32; 3]> {
    if height > 12.0 {
        return Some([0.72, 0.73, 0.70]);
    }
    if height > 8.0 || slope > 1.35 {
        return Some([0.39, 0.38, 0.34]);
    }
    None
}

fn biome_ground_color(biome: Biome) -> [f32; 3] {
    match biome {
        Biome::Plains => [0.32, 0.52, 0.22],
        Biome::Forest => [0.12, 0.36, 0.16],
        Biome::Drylands => [0.55, 0.42, 0.18],
        Biome::Alpine => [0.36, 0.38, 0.34],
        Biome::Tundra => [0.42, 0.52, 0.46],
    }
}

/// Most octaves any [`fbm`] call sums.
const FBM_OCTAVES: usize = 5;

/// Octave lattices of the fbm keys this thread used last, by key: deriving them
/// costs two `stream_key`s per octave, a third of sampling the octave. A
/// pure memo, so results never depend on it.
fn octave_lattices(key: u64) -> [Lattice; FBM_OCTAVES] {
    type Slots = [Option<(u64, [Lattice; FBM_OCTAVES])>; 64];
    thread_local! {
        static SLOTS: std::cell::RefCell<Slots> = const { std::cell::RefCell::new([None; 64]) };
    }
    let slot = (key.wrapping_mul(hash_kernels::GOLDEN_GAMMA) >> 58) as usize;
    SLOTS.with_borrow_mut(|slots| match slots[slot] {
        Some((cached, lattices)) if cached == key => lattices,
        _ => {
            let root = Lattice::new(key);
            let lattices = std::array::from_fn(|octave| root.octave(octave as u32));
            slots[slot] = Some((key, lattices));
            lattices
        }
    })
}

fn fbm(mut x: f32, mut z: f32, key: u64, octaves: u32) -> f32 {
    debug_assert!(octaves as usize <= FBM_OCTAVES);
    let lattices = octave_lattices(key);
    let mut amplitude = 0.5;
    let mut total = 0.0;
    let mut normalization = 0.0;

    for octave in 0..octaves {
        total += value2_f32(&lattices[octave as usize], x, z) * amplitude;
        normalization += amplitude;
        x *= 2.03;
        z *= 2.03;
        amplitude *= 0.5;
    }

    total / normalization
}

/// Ridged multifractal in `0..1` (Musgrave, *Texturing and Modeling*, ch. 16):
/// sharp crests where the noise crosses zero, each octave weighted by the one
/// before so detail gathers on the ridges and the valleys stay smooth.
fn ridged_fbm(mut x: f32, mut z: f32, key: u64, octaves: u32) -> f32 {
    debug_assert!(octaves as usize <= FBM_OCTAVES);
    let lattices = octave_lattices(key);
    let (mut total, mut normalization) = (0.0, 0.0);
    let (mut amplitude, mut weight) = (0.5, 1.0_f32);
    for octave in 0..octaves {
        let crest = 1.0 - value2_f32(&lattices[octave as usize], x, z).abs();
        let signal = crest * crest * weight;
        total += signal * amplitude;
        normalization += amplitude;
        weight = (signal * 2.0).clamp(0.0, 1.0);
        x *= 2.03;
        z *= 2.03;
        amplitude *= 0.5;
    }
    total / normalization
}

/// Value noise in `-1..1` on the lattice of `key` (rust-kernels' `value2_f32`).
fn value_noise(x: f32, z: f32, key: u64) -> f32 {
    value2_f32(&Lattice::new(key), x, z)
}

/// Four independent uniform values in `0..1` for integer cell `(x, z)` in
/// `stream` of `key`: the lanes of rust-kernels' `cell_hash2`.
fn cell_units(x: i32, z: i32, key: u64, stream: u32) -> [f32; 4] {
    cell_hash2(key, x, z, stream).map(unit_f32)
}

/// One uniform value in `0..1` for integer cell `(x, z)` in `stream` of `key`.
fn hash_2d(x: i32, z: i32, key: u64, stream: u32) -> f32 {
    cell_units(x, z, key, stream)[0]
}

fn smooth(value: f32) -> f32 {
    value * value * (3.0 - 2.0 * value)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> ChunkConfig {
        ChunkConfig::new(64.0, 16).unwrap()
    }

    fn world() -> WorldConfig {
        WorldConfig::from_seed_text("same seed")
    }

    #[test]
    fn chunk_generation_is_exactly_deterministic() {
        let first = generate_chunk(world(), ChunkCoord::new(3, -2), config()).unwrap();
        let second = generate_chunk(world(), ChunkCoord::new(3, -2), config()).unwrap();

        assert_eq!(first, second);
    }

    #[test]
    fn neighbouring_chunks_share_identical_terrain_borders() {
        let config = ChunkConfig::new(37.5, 7).unwrap();
        let west = generate_chunk(world(), ChunkCoord::new(-1, 4), config).unwrap();
        let east = generate_chunk(world(), ChunkCoord::new(0, 4), config).unwrap();
        let vertices_per_side = (config.resolution + 1) as usize;

        for row in 0..vertices_per_side {
            let west_edge = (row * vertices_per_side + config.resolution as usize) * 3;
            let east_edge = row * vertices_per_side * 3;
            assert_eq!(
                &west.positions[west_edge..west_edge + 3],
                &east.positions[east_edge..east_edge + 3],
            );
            assert_eq!(
                &west.colors[west_edge..west_edge + 3],
                &east.colors[east_edge..east_edge + 3],
            );
        }
    }

    #[test]
    fn neighbouring_chunks_share_identical_terrain_border_normals() {
        let fine_config = ChunkConfig::new(64.0, 32).unwrap();
        let coarse_config = ChunkConfig::new(64.0, 16).unwrap();
        let west = generate_chunk(world(), ChunkCoord::new(-1, 4), fine_config).unwrap();
        let east = generate_chunk(world(), ChunkCoord::new(0, 4), coarse_config).unwrap();
        let west_side = (fine_config.resolution + 1) as usize;
        let east_side = (coarse_config.resolution + 1) as usize;

        assert_eq!(west.normals.len(), west.positions.len());
        assert_eq!(east.normals.len(), east.positions.len());
        for east_row in 0..east_side {
            let west_row = east_row * 2;
            let west_edge = (west_row * west_side + fine_config.resolution as usize) * 3;
            let east_edge = east_row * east_side * 3;
            assert_eq!(
                &west.positions[west_edge..west_edge + 3],
                &east.positions[east_edge..east_edge + 3],
            );
            assert_eq!(
                &west.normals[west_edge..west_edge + 3],
                &east.normals[east_edge..east_edge + 3],
            );
        }
    }

    #[test]
    fn chunk_edges_belong_to_the_higher_index() {
        for size in [0.125_f32, 64.0, 120.0, 240.0] {
            for index in -128..=128 {
                let edge = (index as f32 + 0.5) * size;
                assert_eq!(ChunkCoord::axis_index(edge.next_down(), size), index);
                assert_eq!(ChunkCoord::axis_index(edge, size), index + 1);
                assert_eq!(ChunkCoord::axis_index(edge.next_up(), size), index + 1);
            }
        }
    }

    #[test]
    fn negative_chunk_coordinates_have_the_expected_world_space_origin() {
        let config = config();
        let chunk = generate_chunk(world(), ChunkCoord::new(-2, -3), config).unwrap();

        assert_eq!(&chunk.positions[..3], &[-160.0, chunk.positions[1], -224.0]);
    }

    #[test]
    fn generation_order_does_not_change_any_chunk() {
        let config = config();
        let target = ChunkCoord::new(2, -1);
        let before = generate_chunk(world(), target, config).unwrap();

        for coord in [
            ChunkCoord::new(-3, 2),
            ChunkCoord::new(0, 0),
            ChunkCoord::new(1, 4),
            ChunkCoord::new(-2, -3),
        ] {
            let _ = generate_chunk(world(), coord, config).unwrap();
        }

        let after = generate_chunk(world(), target, config).unwrap();
        assert_eq!(before, after);
    }

    #[test]
    fn different_seeds_change_chunk_output() {
        let coordinate = ChunkCoord::new(1, 1);
        let alpha =
            generate_chunk(WorldConfig::from_seed_text("alpha"), coordinate, config()).unwrap();
        let beta =
            generate_chunk(WorldConfig::from_seed_text("beta"), coordinate, config()).unwrap();

        assert_ne!(alpha.positions, beta.positions);
    }

    #[test]
    fn climate_fields_and_biomes_are_deterministic_across_chunk_borders() {
        let config = ChunkConfig::new(64.0, 16).unwrap();
        let west = generate_chunk(world(), ChunkCoord::new(-1, 2), config).unwrap();
        let east = generate_chunk(world(), ChunkCoord::new(0, 2), config).unwrap();
        let side = (config.resolution + 1) as usize;

        for row in 0..side {
            let west_index = row * side + config.resolution as usize;
            let east_index = row * side;
            assert_eq!(west.biomes[west_index], east.biomes[east_index]);
            assert_eq!(west.temperatures[west_index], east.temperatures[east_index]);
            assert_eq!(west.moistures[west_index], east.moistures[east_index]);
            assert_eq!(
                west.continentalness[west_index],
                east.continentalness[east_index]
            );
        }
    }

    #[test]
    fn green_hills_dryland_to_tundra_is_walkable_across_the_old_scarp() {
        let surface = TerrainSurface::new(WorldConfig::from_seed_text("green hills"));
        let mut crossings = 0;
        for z in -235..-130 {
            for x in 385..465 {
                let a = surface.sample(x as f32, z as f32);
                if a.biome != Biome::Drylands {
                    continue;
                }
                let b = surface.sample(x as f32 + 1., z as f32);
                if b.biome == Biome::Tundra {
                    crossings += 1;
                    assert!((a.height - b.height).abs() < 0.5, "step at {x},{z}");
                }
            }
        }
        assert!(crossings >= 100);
    }

    #[test]
    fn climate_thresholds_do_not_step_the_ground() {
        for overrides in [
            serde_json::json!({}),
            // Each threshold moved.
            serde_json::json!({
                "tundra": { "maxTemperature": 0.1 },
                "alpine": { "minContinentalness": -0.15, "minRuggedness": 0.2 },
                "drylands": { "maxMoisture": -0.45 },
                "forest": { "minMoisture": 0.3 },
            }),
            // No plains between the drylands and the forest.
            serde_json::json!({
                "drylands": { "maxMoisture": 0.05 },
                "forest": { "minMoisture": 0.05 },
            }),
        ] {
            let rules = BiomeRules::DEFAULT.overridden(&overrides).unwrap();
            let mut field = SeedField::uniform(world().seed);
            field.biomes = rules;
            let cold = rules.tundra.max_temperature;
            let continental = rules.alpine.min_continentalness;
            let rugged = rules.alpine.min_ruggedness;
            let (dry, wet) = (rules.drylands.max_moisture, rules.forest.min_moisture);
            // Zero in every field under the default rules.
            let climate = Climate {
                temperature: cold + 0.28,
                moisture: dry + 0.2,
                continentalness: continental - 0.22,
                ruggedness: rugged + 0.05,
            };
            let across: [(&str, &dyn Fn(f32) -> Climate); 5] = [
                ("cold", &|offset| Climate {
                    temperature: cold + offset,
                    moisture: dry - 0.2,
                    ..climate
                }),
                ("dry", &|offset| Climate {
                    moisture: dry + offset,
                    ..climate
                }),
                ("wet", &|offset| Climate {
                    moisture: wet + offset,
                    ..climate
                }),
                ("continental", &|offset| Climate {
                    continentalness: continental + offset,
                    ..climate
                }),
                ("rugged", &|offset| Climate {
                    ruggedness: rugged + offset,
                    continentalness: continental + 0.28,
                    ..climate
                }),
            ];
            for (threshold, at) in across {
                let (a, b) = (at(-0.00001), at(0.00001));
                assert_ne!(rules.biome(a), rules.biome(b), "{threshold} {overrides}");
                for (x, z) in [(436., -176.), (-220., 170.), (100., 240.)] {
                    let height = |c| terrain_height_with_climate(x, z, &field, c);
                    let step = (height(a) - height(b)).abs();
                    assert!(
                        step < 0.01,
                        "{threshold} threshold of {overrides} at {x},{z} steps {step} metres"
                    );
                }
            }
        }
    }

    #[test]
    fn climate_model_produces_multiple_biomes_over_world_space() {
        let mut biomes = std::collections::BTreeSet::new();
        for z in -24..=24 {
            for x in -24..=24 {
                let climate = climate_at(x as f32 * 64.0, z as f32 * 64.0, world().seed);
                biomes.insert(BiomeRules::DEFAULT.biome(climate) as u8);
            }
        }
        assert!(
            biomes.len() >= 4,
            "expected at least four generated biome types"
        );
    }

    #[test]
    fn hydrology_is_deterministic_and_continuous_at_chunk_borders() {
        let config = ChunkConfig::new(64.0, 16).unwrap();
        let west = generate_chunk(world(), ChunkCoord::new(-1, 0), config).unwrap();
        let east = generate_chunk(world(), ChunkCoord::new(0, 0), config).unwrap();
        let side = (config.resolution + 1) as usize;
        for row in 0..side {
            let west_index = row * side + config.resolution as usize;
            let east_index = row * side;
            assert_eq!(
                west.water_positions[west_index * 3..west_index * 3 + 3],
                east.water_positions[east_index * 3..east_index * 3 + 3]
            );
            assert_eq!(west.water_depths[west_index], east.water_depths[east_index]);
        }
    }

    #[test]
    fn dry_land_is_not_lowered_or_flooded_by_an_inactive_watercourse() {
        let config = ChunkConfig::new(64.0, 16).unwrap();
        let world = WorldConfig::from_seed_text("green hills");
        let chunk = generate_chunk(world, ChunkCoord::ORIGIN, config).unwrap();
        let mut dry_vertex_count = 0;

        for (vertex_index, position) in chunk.positions.as_chunks::<3>().0.iter().enumerate() {
            let &[x, generated_y, z] = position;
            let surface = TerrainSurface::new(world);
            if !surface.water(x, z).is_wet() {
                dry_vertex_count += 1;
                assert_eq!(generated_y, surface.natural_height(x, z));
                assert_eq!(chunk.water_depths[vertex_index], 0.0);
            }
        }

        assert!(
            dry_vertex_count > 0,
            "the fixture must exercise dry terrain"
        );
    }

    #[test]
    fn ecology_is_deterministic_and_keeps_instances_inside_chunk_ownership() {
        let config = ChunkConfig::new(64.0, 16).unwrap();
        let coord = ChunkCoord::new(3, -2);
        let first = generate_chunk(world(), coord, config).unwrap();
        let second = generate_chunk(world(), coord, config).unwrap();
        assert_eq!(first.trees, second.trees);
        assert_eq!(first.shrubs, second.shrubs);
        assert_eq!(first.rocks, second.rocks);
        let [origin_x, origin_z] = chunk_origin(coord, config.size);
        for instance in first.trees.iter().chain(&first.shrubs) {
            let [x, _, z] = instance.position;
            assert!((origin_x..origin_x + config.size).contains(&x));
            assert!((origin_z..origin_z + config.size).contains(&z));
        }
        // Rocks lie in world space (`docs/rocks.md`): anywhere the chunk
        // owns, up to its borders.
        assert!(!first.rocks.is_empty());
        for rock in &first.rocks {
            let [x, _, z] = rock.position;
            assert!((origin_x..origin_x + config.size).contains(&x));
            assert!((origin_z..origin_z + config.size).contains(&z));
        }
    }

    #[test]
    fn dry_banks_carry_alder_and_understory_without_planting_the_channel() {
        let surface = TerrainSurface::new(world());
        let config = ChunkConfig::new(64.0, 32).unwrap();
        let mut counts = [0; 2];
        for z in -3..=3 {
            for x in -2..=2 {
                let (trees, shrubs, _) =
                    generate_instances(ChunkCoord::new(x, z), config, &surface);
                for plant in trees.iter().chain(&shrubs) {
                    let [x, y, z] = plant.position;
                    let shore = surface.shore(x, z);
                    if shore.outside < 5.0 && y > shore.level && y - shore.level < 1.2 {
                        assert!(!surface.water(x, z).is_wet());
                        if plant.species == Some(TreeSpecies::Alder) {
                            counts[0] += 1;
                        }
                        if plant.species.is_none() {
                            counts[1] += 1;
                        }
                    }
                }
            }
        }
        assert!(counts[0] > 2 && counts[1] > 15, "{counts:?}");
    }

    /// Every tree has a species and nothing else does (#155); over the river
    /// route's ground every species grows, conifers more on steep and cold
    /// ground than on the plains, and broadleaves still lead the plains.
    #[test]
    fn trees_take_their_species_from_the_ground() {
        let world = WorldConfig::from_seed_text("green hills");
        let surface = TerrainSurface::new(world);
        let config = ChunkConfig::new(64.0, 16).unwrap();
        let mut counts = std::collections::BTreeMap::<TreeSpecies, u32>::new();
        // Conifers and trees on the plains, and on steep (slope over 0.5) ground.
        let (mut plains, mut steep) = ([0u32; 2], [0u32; 2]);
        for z in -12..12 {
            for x in -12..12 {
                let chunk = generate_chunk(world, ChunkCoord::new(x, z), config).unwrap();
                assert!(
                    chunk
                        .shrubs
                        .iter()
                        .chain(&chunk.rocks)
                        .all(|i| i.species.is_none())
                );
                for tree in &chunk.trees {
                    let species = tree.species.expect("a tree has a species");
                    *counts.entry(species).or_default() += 1;
                    let [x, _, z] = tree.position;
                    let sample = surface.sample(x, z);
                    let conifer = u32::from(species.is_conifer());
                    if sample.biome == Biome::Plains {
                        plains[0] += conifer;
                        plains[1] += 1;
                    }
                    if surface.gradient(x, z).slope > 0.5 {
                        steep[0] += conifer;
                        steep[1] += 1;
                    }
                }
            }
        }
        eprintln!("species {counts:?}, plains conifers {plains:?}, steep conifers {steep:?}");
        for species in TreeSpecies::ALL {
            assert!(counts.get(&species).is_some_and(|&n| n > 0), "{species:?}");
        }
        let share = |[conifers, all]: [u32; 2]| f64::from(conifers) / f64::from(all.max(1));
        assert!(share(plains) < 0.5, "{plains:?}");
        assert!(share(steep) > share(plains), "{steep:?} {plains:?}");
    }

    #[test]
    fn hybrid_overhangs_are_deterministic_and_have_closed_trimesh_faces() {
        let config = ChunkConfig::new(64.0, 16).unwrap();
        let mut found = None;
        for z in -8..=8 {
            for x in -8..=8 {
                let chunk = generate_chunk(world(), ChunkCoord::new(x, z), config).unwrap();
                if !chunk.cave_indices.is_empty() {
                    found = Some((ChunkCoord::new(x, z), chunk));
                    break;
                }
            }
            if found.is_some() {
                break;
            }
        }
        let (coord, first) = found.expect("reference seed must produce an overhang");
        let second = generate_chunk(world(), coord, config).unwrap();
        assert_eq!(first.cave_positions, second.cave_positions);
        assert_eq!(first.cave_indices, second.cave_indices);
        assert!(!first.cave_positions.is_empty());
        assert_eq!(first.cave_indices.len() % 3, 0);
    }

    #[test]
    fn chunk_mesh_has_the_requested_shape() {
        let config = config();
        let chunk = generate_chunk(world(), ChunkCoord::ORIGIN, config).unwrap();
        let vertices_per_side = config.resolution + 1;

        assert_eq!(
            chunk.positions.len(),
            (vertices_per_side * vertices_per_side * 3) as usize
        );
        assert_eq!(chunk.colors.len(), chunk.positions.len());
        assert_eq!(chunk.normals.len(), chunk.positions.len());
        for normal in chunk.normals.as_chunks::<3>().0 {
            let length_squared =
                normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2];
            assert!((length_squared - 1.0).abs() < 0.000_01);
            assert!(normal[1] > 0.0);
        }
        assert_eq!(
            chunk.indices.len(),
            (config.resolution * config.resolution * 6) as usize
        );
    }

    #[test]
    fn compatibility_world_uses_the_origin_chunk() {
        let seed = "finite demo";
        let compatibility = generate_world(seed);
        let world = WorldConfig::from_seed_text(seed);
        let chunk = generate_chunk(world, ChunkCoord::ORIGIN, ChunkConfig::DEMO).unwrap();

        assert_eq!(compatibility.positions, chunk.positions);
        assert_eq!(compatibility.colors, chunk.colors);
        assert_eq!(compatibility.indices, chunk.indices);
        assert_eq!(compatibility.trees, chunk.trees);
        assert_eq!(compatibility.rocks, chunk.rocks);
    }

    #[test]
    fn invalid_chunk_config_is_rejected() {
        assert_eq!(
            ChunkConfig::new(0.0, 16),
            Err(ChunkGenerationError::InvalidSize)
        );
        assert_eq!(
            ChunkConfig::new(32.0, 0),
            Err(ChunkGenerationError::ZeroResolution)
        );
    }

    fn fnv1a(hash: &mut u64, bytes: &[u8]) {
        for byte in bytes {
            *hash ^= u64::from(*byte);
            *hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    fn hash_floats(hash: &mut u64, values: &[f32]) {
        for value in values {
            fnv1a(hash, &value.to_bits().to_le_bytes());
        }
    }

    /// Positions, climate, biomes, water and topology: the channels the final
    /// surface sampler (#86) must not change anywhere.
    fn surface_hash(chunk: &ChunkSnapshot) -> u64 {
        let mut hash = 0xcbf2_9ce4_8422_2325;
        hash_floats(&mut hash, &chunk.positions);
        fnv1a(&mut hash, &chunk.biomes);
        hash_floats(&mut hash, &chunk.temperatures);
        hash_floats(&mut hash, &chunk.moistures);
        hash_floats(&mut hash, &chunk.continentalness);
        for index in chunk.indices.iter().chain(&chunk.water_indices) {
            fnv1a(&mut hash, &index.to_le_bytes());
        }
        hash_floats(&mut hash, &chunk.water_positions);
        hash_floats(&mut hash, &chunk.water_depths);
        hash
    }

    /// The ground channels: everything but the colours and the water surface
    /// mesh (#124).
    fn ground_hash(chunk: &ChunkSnapshot) -> u64 {
        let mut hash = 0xcbf2_9ce4_8422_2325;
        hash_floats(&mut hash, &chunk.positions);
        hash_floats(&mut hash, &chunk.normals);
        fnv1a(&mut hash, &chunk.biomes);
        hash_floats(&mut hash, &chunk.temperatures);
        hash_floats(&mut hash, &chunk.moistures);
        hash_floats(&mut hash, &chunk.continentalness);
        for index in &chunk.indices {
            fnv1a(&mut hash, &index.to_le_bytes());
        }
        hash_floats(&mut hash, &chunk.water_depths);
        for index in &chunk.cave_indices {
            fnv1a(&mut hash, &index.to_le_bytes());
        }
        hash_floats(&mut hash, &chunk.cave_positions);
        for instance in chunk.trees.iter().chain(&chunk.shrubs).chain(&chunk.rocks) {
            hash_floats(&mut hash, &instance.position);
            hash_floats(&mut hash, &[instance.rotation, instance.scale]);
        }
        hash
    }

    /// Ground, collision and scenery after river grading and furnishing.
    #[test]
    fn ground_channels_match_both_profiles() {
        for (&(seed, coord, size, resolution), expected) in GOLDEN_CHUNKS.iter().zip([
            (0x6fe9_df78_6f2c_25e9, 0xdef2_1547_d22a_a54e),
            (0x0570_5f59_8cd4_d68b, 0xe9ab_fd0e_8232_c5cc),
            (0x232c_a6f0_dfdf_542a, 0xf288_5880_0479_8dd0),
            (0x80e2_66e7_1cd2_9ab1, 0x104e_2871_a065_a5df),
            (0x57fc_4bd1_d8fa_a118, 0x6bec_259b_1c90_da50),
            (0x670e_2b5e_69d5_3d0a, 0xbdca_2baf_95b1_215f),
        ]) {
            let world = WorldConfig::from_seed_text(seed);
            let coord = ChunkCoord::new(coord.0, coord.1);
            let config = ChunkConfig::new(size, resolution).unwrap();
            let default = ground_hash(&generate_chunk(world, coord, config).unwrap());
            let valley = ground_hash(
                &TerrainSurface::new(world)
                    .geological_valley()
                    .generate_chunk(coord, config)
                    .unwrap(),
            );
            assert_eq!((default, valley), expected, "{seed} {coord:?}");
        }
    }

    /// Every channel, including the normals, colours, overhangs and instances
    /// that #86 deliberately corrected where water carves the ground.
    fn snapshot_hash(chunk: &ChunkSnapshot) -> u64 {
        let mut hash = surface_hash(chunk);
        hash_floats(&mut hash, &chunk.normals);
        hash_floats(&mut hash, &chunk.colors);
        for index in &chunk.cave_indices {
            fnv1a(&mut hash, &index.to_le_bytes());
        }
        hash_floats(&mut hash, &chunk.cave_positions);
        for instance in chunk.trees.iter().chain(&chunk.shrubs).chain(&chunk.rocks) {
            hash_floats(&mut hash, &instance.position);
            hash_floats(&mut hash, &[instance.rotation, instance.scale]);
        }
        hash
    }

    /// Surface and complete snapshots across seeds, sizes and resolutions.
    #[test]
    fn reference_samples_match_the_graded_world() {
        for (seed, coord, size, resolution, surface, whole) in [
            (
                "same seed",
                (3, -2),
                64.0,
                16,
                0x8275_3a72_af44_4d28,
                Some(0x609a_c733_8a05_93b8),
            ),
            (
                "same seed",
                (-1, 4),
                37.5,
                7,
                0x4aff_e27a_45d4_215f,
                Some(0x34c9_6631_442f_48c3),
            ),
            (
                "finite demo",
                (0, 0),
                240.0,
                128,
                0xddc1_59e4_488e_28f9,
                None,
            ),
            (
                "green hills",
                (2, 5),
                120.0,
                48,
                0x3c2e_9c0d_e176_5645,
                Some(0xf9e7_b2f0_4f98_fd32),
            ),
            ("same seed", (6, 3), 64.0, 16, 0x92b2_bb53_e963_3730, None),
            ("same seed", (-6, -3), 64.0, 16, 0x9654_32eb_de7b_fd29, None),
        ] {
            let chunk = generate_chunk(
                WorldConfig::from_seed_text(seed),
                ChunkCoord::new(coord.0, coord.1),
                ChunkConfig::new(size, resolution).unwrap(),
            )
            .unwrap();
            assert_eq!(surface_hash(&chunk), surface, "{seed} {coord:?}");
            if let Some(whole) = whole {
                assert_eq!(snapshot_hash(&chunk), whole, "{seed} {coord:?}");
            }
        }
    }

    /// The chunks both golden tests hash: (seed, coord, size, resolution).
    const GOLDEN_CHUNKS: [(&str, (i32, i32), f32, u32); 6] = [
        ("same seed", (3, -2), 64.0, 16),
        ("same seed", (-1, 4), 37.5, 7),
        ("finite demo", (0, 0), 240.0, 128),
        ("green hills", (2, 5), 120.0, 48),
        ("same seed", (6, 3), 64.0, 16),
        ("same seed", (-6, -3), 64.0, 16),
    ];

    fn golden_hashes(
        generate: impl Fn(WorldConfig, ChunkCoord, ChunkConfig) -> ChunkSnapshot,
    ) -> Vec<u64> {
        GOLDEN_CHUNKS
            .iter()
            .map(|&(seed, coord, size, resolution)| {
                snapshot_hash(&generate(
                    WorldConfig::from_seed_text(seed),
                    ChunkCoord::new(coord.0, coord.1),
                    ChunkConfig::new(size, resolution).unwrap(),
                ))
            })
            .collect()
    }

    /// Complete graded terrain, water, vegetation and building snapshots.
    #[test]
    fn default_output_matches_its_golden_hash() {
        let hashes =
            golden_hashes(|world, coord, config| generate_chunk(world, coord, config).unwrap());
        assert_eq!(
            hashes,
            [
                0x609a_c733_8a05_93b8,
                0x34c9_6631_442f_48c3,
                0x575f_d1d3_dc2e_7d81,
                0xf9e7_b2f0_4f98_fd32,
                0xb8c8_dc04_93e6_49b8,
                0x8ffa_d468_8a77_121f,
            ],
            "default chunk output drifted from its fixture"
        );
        let demo = generate_world("finite demo");
        let mut hash = 0xcbf2_9ce4_8422_2325;
        hash_floats(&mut hash, &demo.positions);
        hash_floats(&mut hash, &demo.colors);
        hash_floats(&mut hash, &demo.spawn);
        assert_eq!(
            hash, 0xf81d_70f3_65e8_fa80,
            "default demo world drifted from its fixture"
        );
    }

    /// Pins the opt-in geological valley's output: its chunks (every channel)
    /// and its visual detail meshes.
    #[test]
    fn valley_output_matches_its_golden_hash() {
        let chunks = golden_hashes(|world, coord, config| {
            TerrainSurface::new(world)
                .geological_valley()
                .generate_chunk(coord, config)
                .unwrap()
        });
        assert_eq!(
            chunks,
            [
                0x5d84_2c09_7a64_0319,
                0x6089_53b9_201b_bf48,
                0x2f99_b87a_7519_823e,
                0xb8f9_a875_4bd8_be29,
                0xc273_7fad_d526_4770,
                0x55ec_c946_7abb_e85f
            ],
            "valley chunk output changed"
        );

        let mut hash = 0xcbf2_9ce4_8422_2325;
        for (seed, coord) in [("same seed", (-1, 0)), ("green hills", (0, -3))] {
            let mesh = generate_valley_detail(
                WorldConfig::from_seed_text(seed),
                ChunkCoord::new(coord.0, coord.1),
                ChunkConfig::new(ChunkConfig::DEMO.size, 24).unwrap(),
            )
            .unwrap();
            hash_floats(&mut hash, &mesh.positions);
            hash_floats(&mut hash, &mesh.normals);
            hash_floats(&mut hash, &mesh.colors);
            fnv1a(&mut hash, &mesh.materials);
            for index in &mesh.indices {
                fnv1a(&mut hash, &index.to_le_bytes());
            }
        }
        assert_eq!(hash, 0x1f8c_b20f_c2f2_df1a, "valley detail output changed");
    }
}
