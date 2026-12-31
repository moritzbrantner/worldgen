//! Deterministic world generation, independent of any renderer, browser or engine.
//!
//! The public API is re-exported here; each module's own documentation says what it owns.

mod acceptance;
mod amplify;
mod areas;
mod asset_collision;
mod biomes;
mod buildings;
mod chunk;
mod ecology;
mod erosion;
mod far;
mod ground;
mod imported;
mod interiors;
mod land_use;
mod landform;
mod map;
mod math;
mod noise;
mod normal_map;
mod region;
mod relief;
mod review;
mod rocks;
mod route;
mod rules;
mod scatter;
mod scenery;
mod seeds;
pub mod settlements;
mod spawn;
mod surface;
#[cfg(feature = "synthetic")]
pub mod synthetic;
#[cfg(test)]
mod tests;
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
pub use areas::{AREA_SPACING, AreaId, AreaKind};
pub use asset_collision::{building_massing, building_solids, interior_assets, module_pose};
pub use biomes::{AlpineRules, BiomeRules, DrylandsRules, ForestRules, TundraRules};
pub use buildings::{
    ATTACHED_REACH, BuildingPlacement, BuildingPlan, CHIMNEY_DEPTH, CHIMNEY_HALF_WIDTH,
    CHIMNEY_TOP, MAX_TREADS, RoofVariant, SOCLE_MIN, STEP_GOING, STEP_LANDING, STEP_RISE,
    STEP_WIDTH, WALL_TOP, chunk_buildings, in_clearing,
};
pub use chunk::{
    ChunkConfig, ChunkCoord, ChunkGenerationError, ChunkSnapshot, WATER_ATTRIBUTES, WorldConfig,
    WorldSnapshot, generate_chunk, generate_overhang_mesh, generate_world,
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
pub use ground::SNOW_LINE;
pub use imported::{
    FixtureEdge, FixtureHydrology, FixtureLake, FixtureLayers, FixtureProtection, FixtureRiver,
    FixtureRoad, FixtureSeed, FixtureSeeds, FixtureSubject, FixtureWindow,
    GEOGRAPHY_FIXTURE_FORMAT, GEOGRAPHY_FIXTURE_VERSION, GeographyFixture, ImportError,
    ImportedGeography, Protection,
};
pub use interiors::{Fixture, Furnishing};
pub use land_use::{TendedArea, lobed, tended_at, tended_layer};
pub use map::{MAP_TILE_PIXELS, MapCover, MapGrid, MapTile, map_tile};
pub use normal_map::{CHUNK_NORMAL_TEXEL, FAR_NORMAL_TEXELS_PER_STEP, NormalMap};
pub use region::{
    REGION_REVISION, RegionContext, RegionId, RegionNode, RegionSample, RegionSettings,
    RegionSettingsError, RegionStats, RegionTile,
};
pub use relief::{Biome, Climate};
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
pub use scenery::{CROWN_REACH, TreeSpecies, WorldInstance, generate_instances, tree_species};
pub use seeds::{
    ARTIFACT_REVISION, ArtifactKey, Bounds, ChangedRegion, Fingerprint, Layer, ResolvedNode,
    ResolvedSeed, SEED_BLEND_BAND, SEED_SPEC_VERSION, Scale, SeedNode, SeedOrigin, SeedSpec,
    SeedSpecError, SeedTree, SeedValue, SeededWorld, changed_regions, derive_seed,
};
pub use settlements::{SettlementPlan, SettlementRules, chunk_plan};
pub use spawn::{SPAWN_CLEARANCE, SPAWN_FOOTPRINT, spawn_point};
pub use surface::{
    FinalSurface, GRADIENT_EPSILON, HEIGHT_QUANTUM, RIVER_SPEED, ShoreSample, SurfaceGradient,
    SurfaceSample, SurfaceSource, TerrainSurface, WaterSample, dequantize_height, interpolate_cell,
    lattice_coordinate, quantize_height, river_fall,
};
pub use valley::{
    VALLEY_SCENE_CHUNKS_X, VALLEY_SCENE_CHUNKS_Z, ValleyDensityTier, ValleyDetailMesh,
    ValleyMaterial, generate_valley_detail, generate_valley_detail_unless, valley_scene_coords,
    valley_source_triangles,
};
