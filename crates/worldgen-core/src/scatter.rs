//! Ecological scattering over the final terrain (#90, campaign
//! moenarch-games/mmorpg#1392): a reviewable, offline candidate of trees,
//! rocks, shrubs, debris and grass coverage for an imported geography, with
//! stable world-space identities.
//!
//! The candidate reads the final surface of the eroded candidate
//! ([`ScatterGround::from_eroded`], `docs/erosion.md`) or, without one, the
//! amplified grid ([`ScatterGround::from_amplified`]); the authored exclusion
//! guides come from the geography fixture's scatter and cosmetic protection,
//! its rule bits, hand placements, gameplay sites, crossings, roads and rivers
//! ([`ScatterGuides`]). Accepted placements are kept exactly.
//!
//! # Contract (`docs/scatter.md`)
//!
//! Every layer places its candidates with rust-kernels' bounded-rounds
//! priority dart throwing (`point-process-kernels`): square cells of side
//! `r / √2`, where `r` is the layer's smallest spacing plus 2 cm, addressed
//! globally from world `(0, 0)` whatever window, tile or chunk asks for them.
//! Each cell holds `candidates` hashed candidates `(cx, cz, k)`, pure functions
//! of their address, the seed streams of the area owning the cell centre and
//! the shared context:
//!
//! 1. **Ecology** (pre-spacing): the continuous species densities at the root
//!    (final elevation, slope, moisture and water distance, times authored
//!    density guides such as forests and rockfields) keep a candidate with
//!    probability `min(1, Σ density · cell² / candidates)` and pick its
//!    species.
//! 2. **Spacing**: within each area, the kernel accepts in at most `rounds`
//!    rounds every undecided candidate that beats its undecided neighbours
//!    closer than `r` by hashed priority, and rejects their neighbours. A
//!    candidate's fate depends only on candidates within `2 · rounds · r`,
//!    which every call evaluates. Then a candidate is dropped when another one
//!    of the layer (another area's, or a species with a wider spacing) lies
//!    closer than the larger of their spacings and has the higher priority.
//!    That pass reads candidates within one spacing, so a tile with that much
//!    neighbouring context decides exactly as the whole window does.
//! 3. **Guides** (filters, only ever remove): exact protection under the root
//!    (and under a solid's footprint), blend survival, road and river
//!    corridors, clearances round hand placements, sites and crossings,
//!    accepted placements and the declared clearance from earlier layers.
//!    Editing an exclusion guide therefore removes nearby detail and never
//!    moves or adds detail elsewhere (asset-tooling's exclusion-mask rule).
//!
//! A placement's ID is `<layer>:<cx>:<cz>:<k>` and belongs to the tile holding
//! its root, half-open, so tiles partition placements without gaps or duplicates
//! and any chunk order or LOD yields the same identities and positions.
//! Cosmetic layers carry a nested LOD level; a coarser LOD is a subset.
//! Solids have no LOD: they are gameplay geometry.
//!
//! The arithmetic is integers and `f64` `+ − × /`, `sqrt` and `floor`, as in
//! the erosion bake; no transcendental function enters a decision.

mod checks;
mod fields;
mod grass;
mod ground;
mod guides;
mod placement;
mod settings;
mod throwing;

pub use checks::ScatterChecks;
pub use grass::{GrassCoverage, GrassSpeciesCoverage, ScatterChannels, ScatterSpeciesCoverage};
pub use ground::{GroundSource, ScatterGround};
pub use guides::{
    Corridor, GuideBridge, GuideEdit, GuideHydrology, GuidePoint, GuideProtection, GuideRule,
    GuideRuleLayer, GuideSite, PointKind, ScatterGuideSource, ScatterGuides,
};
pub use placement::{
    LayerDiff, Placement, PlacementOrigin, ScatterRect, placement_diff, sort_placements,
};
pub use settings::{
    Band, CanopySettings, Collision, DEFAULT_SOIL_SCALE, DEFAULT_SUN, DEFAULT_SUN_REACH,
    GrassSettings, GrassSpeciesSettings, GuideLayer, LayerSettings, PlacementKind,
    SCATTER_CHANNELS, SCATTER_SETTINGS_VERSION, ScatterSettings, ScatterSpeciesSettings,
    SpeciesSettings,
};

use std::collections::{BTreeMap, BTreeSet, HashMap};

use point_process_kernels::DartThrowing;
use serde::{Deserialize, Serialize};

use crate::{AmplifiedTerrain, Protection, SampleLattice, derive_seed, seeds::StableHash};
use guides::corridor_distance_sq;
use placement::hash_placements;
use settings::{hash_settings, metres_cm, validate};

/// The candidate's format name.
pub const SCATTER_FORMAT: &str = "worldgen.scatter-candidate";

/// The candidate's format version.
pub const SCATTER_VERSION: u32 = 1;

/// Bumped whenever the same inputs would scatter differently.
pub const SCATTER_REVISION: u32 = 3;

/// Coordinate and transform units used by persisted placements.
pub const SCATTER_UNITS: &str =
    "centimetres; +x east, +z south; yaw 65536 per turn; scale thousandths";

/// Why a scatter could not be built.
#[derive(Debug, Clone, PartialEq)]
pub enum ScatterError {
    Settings(String),
    Guides(String),
    Ground(String),
    /// Accepted placements contradict hard constraints: nothing is generated.
    Conflicts(Vec<ScatterConflict>),
}

impl std::fmt::Display for ScatterError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Settings(message) => write!(formatter, "scatter settings: {message}"),
            Self::Guides(message) => write!(formatter, "scatter guides: {message}"),
            Self::Ground(message) => write!(formatter, "scatter ground: {message}"),
            Self::Conflicts(conflicts) => write!(
                formatter,
                "{} accepted placements conflict with hard constraints, first {:?}",
                conflicts.len(),
                conflicts.first()
            ),
        }
    }
}

impl std::error::Error for ScatterError {}

/// What an accepted placement contradicts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ConflictKind {
    UnknownLayer,
    DuplicateId,
    OutsideWindow,
    ExactProtection,
    Water,
    Settlement,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScatterConflict {
    pub id: String,
    pub kind: ConflictKind,
    pub at: [i64; 2],
}

/// The whole-window candidate.
#[derive(Debug, Clone, PartialEq)]
pub struct ScatterCandidate {
    pub placements: Vec<Placement>,
    pub grass: GrassCoverage,
    pub checks: ScatterChecks,
}

impl ScatterCandidate {
    /// A stable hash of every placement and the grass coverage.
    pub fn digest(&self) -> u64 {
        let mut hash = StableHash::new("worldgen.scatter-output.v1");
        hash_placements(&mut hash, &self.placements);
        hash.bytes(&self.grass.coverage);
        hash.finish()
    }
}

/// Header of a scatter candidate, written beside its placements.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScatterHeader {
    pub format: &'static str,
    pub version: u32,
    pub revision: u32,
    pub source: ScatterSource,
    pub fingerprint: String,
    pub settings: ScatterSettings,
    pub seeds: Vec<LayerSeeds>,
    pub ground_lattice: SampleLattice,
    pub units: &'static str,
    pub counts: BTreeMap<String, BTreeMap<String, usize>>,
    pub checks: ScatterChecks,
    pub digest: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScatterSource {
    pub fixture_fingerprint: String,
    pub guides_digest: String,
    pub amplified_fingerprint: String,
    pub ground: GroundSource,
    pub ground_digest: String,
}

/// The streams of one area and layer.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LayerSeeds {
    pub area: u16,
    pub layer: String,
    /// Occupancy, position, species and priority.
    pub ecology: u64,
    /// Yaw, scale, asset variant, LOD and blend survival.
    pub scatter: u64,
}

/// A layer in centimetres, with its derived per-species values.
#[derive(Debug, Clone)]
struct Layer {
    /// Dart throwing in centimetres: the smallest species spacing plus
    /// [`ROUNDING_MARGIN`].
    dart: DartThrowing,
    /// The kernel's cell side `r / √2`, centimetres.
    cell: f64,
    /// Side of the blocks a large rectangle is thrown in, centimetres.
    block: i64,
    /// Largest spacing of any species, centimetres.
    reach: i64,
    /// Largest footprint radius of any species, centimetres.
    max_footprint: i64,
    clear_of: Vec<usize>,
    clearance: i64,
    exact: Vec<GuideLayer>,
    /// Per species: spacing cm, multiplier field index.
    species: Vec<SpeciesInfo>,
}

#[derive(Debug, Clone)]
struct SpeciesInfo {
    spacing: i64,
    guide_field: Option<usize>,
}

/// Shared context over the whole window plus the per-layer streams.
#[derive(Debug, Clone)]
pub struct ScatterWorkbench {
    settings: ScatterSettings,
    guides: ScatterGuides,
    ground: ScatterGround,
    areas: Vec<u16>,
    /// Per area: the rectangle its source samples' squares cover, centimetres.
    area_bounds: BTreeMap<u16, ScatterRect>,
    area_seeds: BTreeMap<u16, u64>,
    base_seed: u64,
    amplified_fingerprint: u64,
    layers: Vec<Layer>,
    /// `[area][layer] -> (ecology, scatter)`.
    streams: BTreeMap<u16, Vec<(u64, u64)>>,
    slope: Vec<f32>,
    moisture: Vec<f32>,
    water_distance: Vec<f32>,
    /// Direct-sun exposure and soil per ground sample (#137); empty unless a
    /// band or the grass species read them.
    sun: Vec<f32>,
    soil: Vec<f32>,
    /// Blend survival weight per source sample and obeyed protection layer.
    weight: [Vec<f32>; 2],
    /// Density-guide multiplier fields per source sample.
    guide_fields: Vec<Vec<f32>>,
    /// Summed species density per layer and ground sample: the dart-throwing
    /// keep field, bilinear between samples.
    density_fields: Vec<Vec<f32>>,
    grass_guide: Option<usize>,
    accepted: Vec<Placement>,
    /// Corridor segments by bucket: `(corridor, first point)`.
    corridor_index: HashMap<(i64, i64), Vec<(u32, u32)>>,
    fingerprint: u64,
}

/// Added to the dart-throwing radius, centimetres: roots are floored to whole
/// centimetres, which shortens a distance by less than √2 cm, so a floored
/// pair still keeps its spacing.
const ROUNDING_MARGIN: i64 = 2;

/// A large rectangle is thrown in blocks of this many radii; with the halo of
/// `2 · rounds` radii per side a block stays far below the kernel's candidate
/// limit for any valid `candidates` and `rounds`.
const BLOCK_RADII: i64 = 256;

impl ScatterWorkbench {
    /// Builds the shared context: validates settings, guides, ground and
    /// accepted placements (fail closed), derives the seed streams and
    /// computes slope, moisture, water distance and guide fields once over
    /// the whole window.
    pub fn new(
        terrain: &AmplifiedTerrain,
        ground: ScatterGround,
        guides: ScatterGuides,
        settings: ScatterSettings,
        accepted: Vec<Placement>,
    ) -> Result<Self, ScatterError> {
        let geography = terrain.geography();
        if guides.window != geography.window() {
            return Err(ScatterError::Guides(format!(
                "guide window {:?} is not the geography's {:?}",
                guides.window,
                geography.window()
            )));
        }
        if ground.lattice != terrain.lattice() {
            return Err(ScatterError::Ground(format!(
                "ground lattice {:?} is not the amplified terrain's {:?}",
                ground.lattice,
                terrain.lattice()
            )));
        }
        let samples = ground.lattice.len();
        if ground.heights.len() != samples
            || ground.water.len() != samples
            || ground.drainage.as_ref().is_some_and(|d| d.len() != samples)
        {
            return Err(ScatterError::Ground(
                "a ground layer has the wrong length".into(),
            ));
        }
        let layers = validate(&settings)?;
        let base_seed = settings
            .seed
            .or(terrain.settings().seed)
            .or(geography.region_seed())
            .unwrap_or(0);
        let area_seeds: BTreeMap<u16, u64> = terrain
            .seeds()
            .iter()
            .map(|seed| {
                let value = match settings.seed {
                    Some(base) => derive_seed(base, "area", &seed.area.to_string()),
                    None => seed.seed,
                };
                (seed.area, value)
            })
            .collect();
        let streams = area_seeds
            .iter()
            .map(|(&area, &seed)| {
                let ecology = derive_seed(seed, "layer", "ecology");
                let scatter = derive_seed(seed, "layer", "scatter");
                let per_layer = settings
                    .layers
                    .iter()
                    .map(|layer| match layer.seed {
                        Some(pin) => {
                            let root = derive_seed(pin, "area", &area.to_string());
                            (
                                derive_seed(root, "layer", "ecology"),
                                derive_seed(root, "layer", "scatter"),
                            )
                        }
                        None => (
                            derive_seed(ecology, "scatter-layer", &layer.id),
                            derive_seed(scatter, "scatter-layer", &layer.id),
                        ),
                    })
                    .collect();
                (area, per_layer)
            })
            .collect();

        let mut workbench = Self {
            settings,
            guides,
            areas: geography.areas().to_vec(),
            area_bounds: BTreeMap::new(),
            area_seeds,
            base_seed,
            amplified_fingerprint: terrain.fingerprint(),
            layers,
            streams,
            slope: Vec::new(),
            moisture: Vec::new(),
            water_distance: Vec::new(),
            sun: Vec::new(),
            soil: Vec::new(),
            weight: [Vec::new(), Vec::new()],
            guide_fields: Vec::new(),
            density_fields: Vec::new(),
            grass_guide: None,
            accepted: Vec::new(),
            corridor_index: HashMap::new(),
            fingerprint: 0,
            ground,
        };
        workbench.compute_area_bounds();
        workbench.compute_fields();
        workbench.compute_ecology_fields();
        workbench.index_corridors();
        workbench.compute_guide_fields();
        workbench.compute_density_fields();
        workbench.accepted = workbench.validate_accepted(accepted)?;
        workbench.fingerprint = workbench.compute_fingerprint();
        Ok(workbench)
    }

    pub fn settings(&self) -> &ScatterSettings {
        &self.settings
    }

    pub fn guides(&self) -> &ScatterGuides {
        &self.guides
    }

    pub fn ground(&self) -> &ScatterGround {
        &self.ground
    }

    /// Hash of every input: revision, settings, guides, ground, area seeds and
    /// accepted placements.
    pub fn fingerprint(&self) -> u64 {
        self.fingerprint
    }

    /// The ground lattice's extent as a half-open rectangle.
    pub fn window_rect(&self) -> ScatterRect {
        let l = self.ground.lattice;
        ScatterRect {
            min: [l.x(0), l.z(0)],
            max: [l.x(i64::from(l.columns)), l.z(i64::from(l.rows))],
        }
    }

    /// Slope (rise over run) per ground sample.
    pub fn slope_field(&self) -> &[f32] {
        &self.slope
    }

    /// Moisture, 0–1, per ground sample.
    pub fn moisture_field(&self) -> &[f32] {
        &self.moisture
    }

    /// Direct-sun exposure per ground sample relative to open flat ground (#137;
    /// `ScatterSettings::sun`), without the canopy. Empty unless a band or the
    /// grass species read it.
    pub fn sun_field(&self) -> &[f32] {
        &self.sun
    }

    /// Soil depth and fertility, 0–1, per ground sample (#137). Empty unless a
    /// band or the grass species read it.
    pub fn soil_field(&self) -> &[f32] {
        &self.soil
    }

    /// The canopy's shade per ground sample, 0–1 (#137): empty without
    /// `GrassSettings::canopy`.
    pub fn canopy_field(&self) -> Vec<f32> {
        self.canopy_shade()
    }

    /// Metres to the nearest authored water per ground sample.
    pub fn water_distance_field(&self) -> &[f32] {
        &self.water_distance
    }

    /// The protection class of the source sample nearest a point.
    pub fn protection_at(&self, layer: GuideLayer, x: i64, z: i64) -> Protection {
        self.guides.protection(layer)[self.nearest_source(x, z)]
    }

    /// Whether a point lies within `clearance` centimetres of a road centre
    /// line or of a river's banks.
    pub fn in_corridor(&self, x: i64, z: i64, clearance: i64) -> bool {
        self.guides.corridors.iter().any(|c| {
            let limit = c.half_width + clearance;
            limit > 0 && corridor_distance_sq(&c.points, x, z) < (limit * limit) as f64
        })
    }

    /// The fixture rule bits of the source sample nearest a point.
    pub fn rules_at(&self, x: i64, z: i64) -> u64 {
        self.guides
            .rule_bits
            .get(self.nearest_source(x, z))
            .copied()
            .unwrap_or(0)
    }

    /// The named area of the source sample nearest a point.
    pub fn area_at_point(&self, x: i64, z: i64) -> u16 {
        self.area_at(x, z)
    }

    /// Summed density of a layer's species at a point, per square metre, as
    /// the ecology stage sees it (before spacing and guides).
    pub fn density_at(&self, layer: usize, x: i64, z: i64) -> f64 {
        self.species_densities(layer, x, z).sum()
    }

    /// The seed streams, per area and layer.
    pub fn layer_seeds(&self) -> Vec<LayerSeeds> {
        let mut seeds = Vec::new();
        for (area, streams) in &self.streams {
            for (layer, (ecology, scatter)) in self.settings.layers.iter().zip(streams) {
                seeds.push(LayerSeeds {
                    area: *area,
                    layer: layer.id.clone(),
                    ecology: *ecology,
                    scatter: *scatter,
                });
            }
        }
        seeds
    }

    fn compute_fingerprint(&self) -> u64 {
        let mut hash = StableHash::new("worldgen.scatter.v1");
        hash.u32(SCATTER_REVISION);
        hash.bytes(&self.amplified_fingerprint.to_le_bytes());
        hash.bytes(&self.ground.digest.to_le_bytes());
        hash.bytes(&[self.ground.source as u8]);
        hash.bytes(&self.guides.digest.to_le_bytes());
        hash.u64(self.base_seed);
        for (area, seed) in &self.area_seeds {
            hash.u32(u32::from(*area));
            hash.u64(*seed);
        }
        hash_settings(&mut hash, &self.settings);
        hash_placements(&mut hash, &self.accepted);
        hash.finish()
    }

    fn validate_accepted(&self, accepted: Vec<Placement>) -> Result<Vec<Placement>, ScatterError> {
        let mut conflicts = Vec::new();
        let mut ids = BTreeSet::new();
        let window = self.window_rect();
        for placement in &accepted {
            let at = [placement.position[0], placement.position[2]];
            let conflict = |kind| ScatterConflict {
                id: placement.id.clone(),
                kind,
                at,
            };
            if !ids.insert(placement.id.clone()) {
                conflicts.push(conflict(ConflictKind::DuplicateId));
            }
            let Some(layer) = self.layer_index(&placement.layer) else {
                conflicts.push(conflict(ConflictKind::UnknownLayer));
                continue;
            };
            if !window.contains(at[0], at[1]) {
                conflicts.push(conflict(ConflictKind::OutsideWindow));
                continue;
            }
            let footprint = self.footprint_for(placement);
            if self.on_exact(layer, at[0], at[1], footprint) {
                conflicts.push(conflict(ConflictKind::ExactProtection));
            } else if self.on_water(at[0], at[1], footprint) {
                conflicts.push(conflict(ConflictKind::Water));
            } else if self
                .guides
                .on_settlement(at[0], at[1], i64::from(placement.footprint))
            {
                conflicts.push(conflict(ConflictKind::Settlement));
            }
        }
        if conflicts.is_empty() {
            let mut accepted = accepted;
            for placement in &mut accepted {
                placement.origin = PlacementOrigin::Accepted;
            }
            Ok(accepted)
        } else {
            Err(ScatterError::Conflicts(conflicts))
        }
    }

    fn layer_index(&self, id: &str) -> Option<usize> {
        self.settings.layers.iter().position(|layer| layer.id == id)
    }

    /// Footprint radius tested against protection: solids their whole disc,
    /// cosmetic detail only its root.
    fn footprint_for(&self, placement: &Placement) -> i64 {
        match placement.kind {
            PlacementKind::Solid => i64::from(placement.footprint),
            PlacementKind::Cosmetic => 0,
        }
    }

    fn clears(&self, layer: usize, other: &str) -> bool {
        self.settings.layers[layer]
            .clear_of
            .iter()
            .any(|id| id == other)
    }

    fn accepted_spacing(&self, placement: &Placement) -> i64 {
        let Some(layer) = self.layer_index(&placement.layer) else {
            return 0;
        };
        let settings = &self.settings.layers[layer];
        settings
            .species
            .iter()
            .find(|species| species.id == placement.species)
            .and_then(|species| species.spacing)
            .map_or(metres_cm(settings.spacing), metres_cm)
    }

    fn species_index(&self, layer: usize, id: &str) -> usize {
        self.settings.layers[layer]
            .species
            .iter()
            .position(|species| species.id == id)
            .unwrap_or(0)
    }

    /// The whole-window candidate with its checks.
    pub fn candidate(&self) -> ScatterCandidate {
        let placements = self.generate(self.window_rect(), u8::MAX);
        let checks = self.check(&placements);
        ScatterCandidate {
            placements,
            grass: self.grass(),
            checks,
        }
    }

    /// The candidate's header.
    pub fn header(&self, candidate: &ScatterCandidate) -> ScatterHeader {
        let mut counts: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
        for p in &candidate.placements {
            *counts
                .entry(p.layer.clone())
                .or_default()
                .entry(p.species.clone())
                .or_default() += 1;
        }
        ScatterHeader {
            format: SCATTER_FORMAT,
            version: SCATTER_VERSION,
            revision: SCATTER_REVISION,
            source: ScatterSource {
                fixture_fingerprint: self.guides.fingerprint.clone(),
                guides_digest: format!("{:016x}", self.guides.digest),
                amplified_fingerprint: format!("{:016x}", self.amplified_fingerprint),
                ground: self.ground.source,
                ground_digest: format!("{:016x}", self.ground.digest),
            },
            fingerprint: format!("{:016x}", self.fingerprint),
            settings: self.settings.clone(),
            seeds: self.layer_seeds(),
            ground_lattice: self.ground.lattice,
            units: SCATTER_UNITS,
            counts,
            checks: candidate.checks.clone(),
            digest: format!("{:016x}", candidate.digest()),
        }
    }
}
