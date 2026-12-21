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

use std::collections::{BTreeMap, BTreeSet, HashMap};

use hash_kernels::{cell_key2, fmix64};
use noise_kernels::{Lattice, value2};
use point_process_kernels::{DartThrowing, Window, priority_dart_throwing};
use serde::{Deserialize, Serialize};

use crate::{
    AmplifiedGrid, AmplifiedTerrain, EROSION_WATER, ErodedArtifact, ErodedTerrain, FixtureRiver,
    FixtureRoad, FixtureWindow, Protection, SampleLattice, derive_seed, seeds::StableHash,
};

/// The candidate's format name.
pub const SCATTER_FORMAT: &str = "worldgen.scatter-candidate";
/// The candidate's format version.
pub const SCATTER_VERSION: u32 = 1;
/// Bumped whenever the same inputs would scatter differently.
pub const SCATTER_REVISION: u32 = 3;
/// Coordinate and transform units used by persisted placements.
pub const SCATTER_UNITS: &str =
    "centimetres; +x east, +z south; yaw 65536 per turn; scale thousandths";
/// The settings' saved version.
pub const SCATTER_SETTINGS_VERSION: u32 = 2;

/// Whether a placement is gameplay geometry or runtime decoration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlacementKind {
    /// Offline gameplay solid (trees, boulders): it blocks movement, so its
    /// collision must come from the consumer's art/collision authority.
    Solid,
    /// Runtime cosmetic detail (shrubs, debris): no collision.
    Cosmetic,
}

/// The collision a solid needs from the consumer's collision authority. The
/// generator assigns no collider IDs and builds no collision itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Collision {
    /// A trunk collider over the footprint.
    Trunk,
    /// The rock asset's collision proxy fitted to the placement.
    Rock,
}

/// Which fixture protection layer a scatter layer obeys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GuideLayer {
    /// Vegetation and solid scatter (`protection.scatter`).
    Scatter,
    /// Cosmetic detail (`protection.cosmetic`).
    Cosmetic,
}

/// A continuous response: 0 below `rise[0]`, smoothly 1 from `rise[1]` to
/// `fall[0]`, 0 beyond `fall[1]`. A missing side is unbounded.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Band {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rise: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fall: Option<[f64; 2]>,
}

impl Band {
    pub const fn new(rise: Option<[f64; 2]>, fall: Option<[f64; 2]>) -> Self {
        Self { rise, fall }
    }

    /// Whether the band responds 1 everywhere (no rise, no fall): such bands are left out of the
    /// settings' JSON and fingerprint, so adding a band field changes no existing digest.
    pub fn is_unbounded(&self) -> bool {
        self.rise.is_none() && self.fall.is_none()
    }

    pub fn response(&self, value: f64) -> f64 {
        let mut weight = 1.0;
        if let Some([a, b]) = self.rise {
            weight *= ramp(value, a, b);
        }
        if let Some([a, b]) = self.fall {
            weight *= 1.0 - ramp(value, a, b);
        }
        weight
    }

    fn validate(&self, name: &str) -> Result<(), String> {
        for [a, b] in [self.rise, self.fall].into_iter().flatten() {
            if !(a.is_finite() && b.is_finite() && a <= b) {
                return Err(format!("{name}: band [{a}, {b}] is not ordered"));
            }
        }
        if let (Some([_, rise]), Some([fall, _])) = (self.rise, self.fall)
            && rise > fall
        {
            return Err(format!("{name}: band rises after it falls"));
        }
        Ok(())
    }
}

/// One species of a layer: its assets, its density at full suitability and
/// its continuous responses to the final surface.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SpeciesSettings {
    pub id: String,
    /// Asset keys of the consumer's art (e.g. Greyhaven's nature bundle); the
    /// scatter stream picks one per placement.
    pub assets: Vec<String>,
    /// Placements per square metre at full suitability.
    pub density: f64,
    /// Final height in metres (relative to the fixture's datum).
    #[serde(default)]
    pub elevation: Band,
    /// Rise over run of the final surface.
    #[serde(default)]
    pub slope: Band,
    /// Moisture, 0–1 (drainage area and water proximity).
    #[serde(default)]
    pub moisture: Band,
    /// Metres to the nearest authored water.
    #[serde(default)]
    pub water_distance: Band,
    /// Direct-sun exposure relative to open flat ground (1; more on slopes facing
    /// the sun, 0 facing away or in the terrain's shadow), `ScatterSettings::sun`
    /// (#137).
    #[serde(default, skip_serializing_if = "Band::is_unbounded")]
    pub sun: Band,
    /// Soil depth and fertility, 0 (bare rock) to 1 (deep): hollows, gentle and
    /// moist ground hold more (#137).
    #[serde(default, skip_serializing_if = "Band::is_unbounded")]
    pub soil: Band,
    /// Density multipliers of authored design guides, by fixture rule name
    /// (`forest`, `rockfield`). A rule named here guides density instead of
    /// thinning by the blend weight.
    #[serde(default)]
    pub guides: BTreeMap<String, f64>,
    /// Horizontal scale range.
    pub scale: [f64; 2],
    /// Vertical over horizontal scale range.
    #[serde(default = "unit_range")]
    pub stretch: [f64; 2],
    /// Footprint radius in metres at scale 1: a solid's collision extent, the
    /// disc tested against exact protection and clearances.
    pub footprint: f64,
    /// Minimum distance to another placement of the layer, metres; the
    /// layer's spacing when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spacing: Option<f64>,
    /// Required for solids; forbidden for cosmetic layers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collision: Option<Collision>,
}

fn unit_range() -> [f64; 2] {
    [1.0, 1.0]
}

/// One scatter layer with its own seed streams.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LayerSettings {
    /// Stable layer ID: the placement ID prefix.
    pub id: String,
    pub kind: PlacementKind,
    /// Minimum distance between placements of the layer, metres.
    pub spacing: f64,
    /// Dart-throwing candidates per cell of side `r / √2`, 1–64.
    #[serde(default = "default_candidates")]
    pub candidates: u32,
    /// Dart-throwing rounds, 1–64. A candidate's fate depends on candidates
    /// within `2 · rounds · r`.
    #[serde(default = "default_rounds")]
    pub rounds: u32,
    /// Nested LOD levels (cosmetic only; solids have 1).
    #[serde(default = "one")]
    pub lod_levels: u8,
    /// Protection layers this layer obeys.
    pub protection: Vec<GuideLayer>,
    /// Earlier layers this one keeps clear of: footprints plus `clearance`.
    #[serde(default)]
    pub clear_of: Vec<String>,
    #[serde(default)]
    pub clearance: f64,
    /// Clearance from road centre lines beyond the footprint, metres.
    #[serde(default)]
    pub road_clearance: f64,
    /// Clearance from river banks (`halfWidth`) beyond the footprint, metres.
    #[serde(default)]
    pub river_clearance: f64,
    /// Clearance round hand placements, sites and crossings beyond the
    /// footprint, metres.
    #[serde(default)]
    pub point_clearance: f64,
    /// Explicit seed pin for this layer: it re-roots only this layer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    pub species: Vec<SpeciesSettings>,
}

fn one() -> u8 {
    1
}

/// The measured configuration of shader-lab#42 (`DartThrowing::new`).
fn default_candidates() -> u32 {
    DartThrowing::new(1.0).candidates_per_cell
}

fn default_rounds() -> u32 {
    DartThrowing::new(1.0).rounds
}

/// Runtime grass coverage: a continuous mask the renderer expands (Grass
/// Lab #78), not instances.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GrassSettings {
    #[serde(default)]
    pub slope: Band,
    #[serde(default)]
    pub moisture: Band,
    #[serde(default)]
    pub water_distance: Band,
    #[serde(default)]
    pub guides: BTreeMap<String, f64>,
    /// Patch noise wavelength, metres.
    pub patch: f64,
    /// Patch contrast, 0 (uniform) to 1.
    pub contrast: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    /// Direct-sun exposure under the canopy's shade (#137); see `SpeciesSettings::sun`.
    #[serde(default, skip_serializing_if = "Band::is_unbounded")]
    pub sun: Band,
    #[serde(default, skip_serializing_if = "Band::is_unbounded")]
    pub soil: Band,
    /// Competition for light with placed crowns (#137): none when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canopy: Option<CanopySettings>,
    /// How the coverage splits between grass species, each by its own
    /// responses (`ScatterWorkbench::grass_species`, #137).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub species: Vec<GrassSpeciesSettings>,
    /// Scatter species growing through the grass (#173): their coverage per
    /// sample, merged into up to [`SCATTER_CHANNELS`] channels
    /// (`ScatterWorkbench::scatter_channels`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scatter: Vec<ScatterSpeciesSettings>,
}

/// Crowns of placed solids that shade the ground under them (#137): the grass
/// thins under them and the grass species see the shaded sun.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CanopySettings {
    /// The solid layers whose placements cast the shade.
    pub layers: Vec<String>,
    /// Crown radius in metres at horizontal scale 1.
    pub radius: f64,
    /// The share of light a crown takes at its centre, 0 to 1.
    pub shade: f64,
    /// The share of the radius over which the shade fades out towards the
    /// crown's edge, 0 (a hard edge) to 1.
    pub edge: f64,
}

/// One grass species' share of the coverage (#137): its weight times its
/// responses, against the other species' at the same sample.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GrassSpeciesSettings {
    pub id: String,
    #[serde(default = "unit_weight")]
    pub weight: f64,
    #[serde(default)]
    pub elevation: Band,
    #[serde(default)]
    pub slope: Band,
    #[serde(default)]
    pub moisture: Band,
    #[serde(default)]
    pub water_distance: Band,
    /// Direct-sun exposure under the canopy's shade.
    #[serde(default)]
    pub sun: Band,
    #[serde(default)]
    pub soil: Band,
}

fn unit_weight() -> f64 {
    1.0
}

impl GrassSpeciesSettings {
    /// A species of weight 1 that responds to nothing until its bands are set.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            weight: 1.0,
            elevation: Band::default(),
            slope: Band::default(),
            moisture: Band::default(),
            water_distance: Band::default(),
            sun: Band::default(),
            soil: Band::default(),
        }
    }
}

/// One grass species' coverage (`ScatterWorkbench::grass_species`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrassSpeciesCoverage {
    pub id: String,
    pub coverage: GrassCoverage,
}

/// How many scatter coverage channels a sample has (#173): render-engine's
/// `GrassTile::scatter` (`SCATTER_CHANNELS`).
pub const SCATTER_CHANNELS: usize = 4;

/// One scatter species (#173): small plants or stones growing through the
/// grass (flowers, ferns, litter, pebbles), by its own responses to the
/// ground. Its coverage at a sample is its `coverage` times its responses,
/// times its grass species' coverage when it names one; a channel's coverage
/// is the largest of its species'. Which kit pieces grow on a channel stays
/// the consumer's configuration (render-engine's `ScatterSpecies::channel`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScatterSpeciesSettings {
    pub id: String,
    /// The coverage channel it grows on, 0 to 3. Species may share one, so a
    /// channel's habitat may be the union of several (stones on thin soil and
    /// along the water's edge).
    pub channel: u8,
    /// Coverage at full suitability, 0 to 1.
    #[serde(default = "unit_weight")]
    pub coverage: f64,
    /// The grass species (`GrassSettings::species`) it grows within: its
    /// coverage multiplies by that species' (meadow flowers among the meadow
    /// grass). Independent of the grass when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grass: Option<String>,
    #[serde(default)]
    pub elevation: Band,
    #[serde(default)]
    pub slope: Band,
    #[serde(default)]
    pub moisture: Band,
    #[serde(default)]
    pub water_distance: Band,
    /// Direct-sun exposure under the canopy's shade.
    #[serde(default)]
    pub sun: Band,
    #[serde(default)]
    pub soil: Band,
    /// The canopy's shade, 0 (open) to 1 (`GrassSettings::canopy`; 0
    /// everywhere without it).
    #[serde(default)]
    pub canopy: Band,
}

impl ScatterSpeciesSettings {
    /// A species on `channel` at full coverage that responds to nothing until
    /// its bands are set.
    pub fn new(id: impl Into<String>, channel: u8) -> Self {
        Self {
            id: id.into(),
            channel,
            coverage: 1.0,
            grass: None,
            elevation: Band::default(),
            slope: Band::default(),
            moisture: Band::default(),
            water_distance: Band::default(),
            sun: Band::default(),
            soil: Band::default(),
            canopy: Band::default(),
        }
    }
}

/// One scatter species' coverage (`ScatterWorkbench::scatter_species`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScatterSpeciesCoverage {
    pub id: String,
    pub channel: u8,
    pub coverage: GrassCoverage,
}

/// The scatter's coverage channels over the ground lattice (#173), in
/// render-engine's `GrassTile::scatter` layout: [`SCATTER_CHANNELS`] UNORM8
/// per sample, columns along +X, rows along +Z.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScatterChannels {
    pub lattice: SampleLattice,
    pub channels: Vec<[u8; SCATTER_CHANNELS]>,
}

/// Everything the scatter reads besides the ground and the guides.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct ScatterSettings {
    pub version: u32,
    /// Re-roots every area's scatter seeds (`derive_seed(seed, "area", id)`);
    /// otherwise the amplified terrain's area seeds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    /// Survival share on blend-protected ground (the same 0.35 as height and
    /// erosion).
    pub blend_weight: f64,
    /// Drainage area, square metres, at which drainage moisture saturates.
    pub moisture_area: f64,
    /// Metres over which water proximity moisture halves.
    pub moisture_reach: f64,
    /// Box blur radius of the moisture field, lattice samples.
    pub moisture_blur: u32,
    /// The direction towards the sun the `sun` field is lit by (#137): any
    /// vector with a positive y, normalised. A vector, not angles, so the field
    /// needs no trigonometry.
    #[serde(skip_serializing_if = "is_default_sun")]
    pub sun: [f64; 3],
    /// How far towards the sun the terrain may shade a sample, metres.
    #[serde(skip_serializing_if = "is_default_sun_reach")]
    pub sun_reach: f64,
    /// The landform scale the soil field reads hollows and ridges at, metres:
    /// its curvature stencil reaches this far to each side.
    #[serde(skip_serializing_if = "is_default_soil_scale")]
    pub soil_scale: f64,
    pub layers: Vec<LayerSettings>,
    pub grass: GrassSettings,
}

/// An afternoon sun at about 48° over the ground, from +x and −z.
pub const DEFAULT_SUN: [f64; 3] = [0.45, 0.75, -0.48];
pub const DEFAULT_SUN_REACH: f64 = 96.0;
pub const DEFAULT_SOIL_SCALE: f64 = 12.0;

fn is_default_soil_scale(scale: &f64) -> bool {
    *scale == DEFAULT_SOIL_SCALE
}

fn is_default_sun(sun: &[f64; 3]) -> bool {
    *sun == DEFAULT_SUN
}

fn is_default_sun_reach(reach: &f64) -> bool {
    *reach == DEFAULT_SUN_REACH
}

fn band(rise: Option<[f64; 2]>, fall: Option<[f64; 2]>) -> Band {
    Band::new(rise, fall)
}

fn guides(entries: &[(&str, f64)]) -> BTreeMap<String, f64> {
    entries
        .iter()
        .map(|(name, value)| (name.to_string(), *value))
        .collect()
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| value.to_string()).collect()
}

impl Default for ScatterSettings {
    /// Greyhaven's nature and kit assets with montane responses tuned on
    /// Delving Heights; an engineering default, not an owner decision.
    fn default() -> Self {
        let tree = LayerSettings {
            id: "tree".into(),
            kind: PlacementKind::Solid,
            candidates: default_candidates(),
            rounds: default_rounds(),
            spacing: 3.5,
            lod_levels: 1,
            protection: vec![GuideLayer::Scatter],
            clear_of: Vec::new(),
            clearance: 0.0,
            road_clearance: 2.0,
            river_clearance: 1.5,
            point_clearance: 3.0,
            seed: None,
            species: vec![
                SpeciesSettings {
                    id: "conifer".into(),
                    assets: strings(&["greyhaven.nature.tree.conifer"]),
                    density: 0.0004,
                    elevation: band(Some([-20.0, 60.0]), None),
                    slope: band(None, Some([0.7, 1.1])),
                    moisture: band(None, Some([0.85, 1.0])),
                    water_distance: band(Some([2.0, 6.0]), None),
                    guides: guides(&[("forest", 14.0), ("rockfield", 0.6)]),
                    sun: Band::default(),
                    soil: Band::default(),
                    scale: [0.75, 1.25],
                    stretch: [1.2, 1.6],
                    footprint: 0.5,
                    spacing: None,
                    collision: Some(Collision::Trunk),
                },
                SpeciesSettings {
                    id: "broadleaf".into(),
                    assets: strings(&["greyhaven.nature.tree.broadleaf"]),
                    density: 0.0003,
                    elevation: band(None, Some([120.0, 260.0])),
                    slope: band(None, Some([0.45, 0.8])),
                    moisture: band(Some([0.1, 0.35]), None),
                    water_distance: band(Some([1.5, 4.0]), None),
                    guides: guides(&[("forest", 14.0), ("rockfield", 0.4)]),
                    sun: Band::default(),
                    soil: Band::default(),
                    scale: [0.7, 1.2],
                    stretch: [1.2, 1.6],
                    footprint: 0.6,
                    spacing: Some(4.5),
                    collision: Some(Collision::Trunk),
                },
            ],
        };
        let boulder = LayerSettings {
            id: "boulder".into(),
            kind: PlacementKind::Solid,
            candidates: default_candidates(),
            rounds: default_rounds(),
            spacing: 6.0,
            lod_levels: 1,
            protection: vec![GuideLayer::Scatter],
            clear_of: strings(&["tree"]),
            clearance: 0.5,
            road_clearance: 2.0,
            river_clearance: 1.0,
            point_clearance: 3.0,
            seed: None,
            species: vec![SpeciesSettings {
                id: "limestone".into(),
                assets: strings(&[
                    "limestone-rocks.kit.block-1",
                    "limestone-rocks.kit.block-2",
                    "limestone-rocks.kit.block-3",
                ]),
                density: 0.00002,
                elevation: Band::default(),
                slope: band(Some([0.15, 0.45]), Some([1.6, 2.6])),
                moisture: Band::default(),
                water_distance: band(Some([1.0, 3.0]), None),
                guides: guides(&[("rockfield", 20.0), ("forest", 0.5)]),
                sun: Band::default(),
                soil: Band::default(),
                scale: [2.0, 5.0],
                stretch: [0.7, 1.1],
                footprint: 0.5,
                spacing: None,
                collision: Some(Collision::Rock),
            }],
        };
        let shrub = LayerSettings {
            id: "shrub".into(),
            kind: PlacementKind::Cosmetic,
            candidates: default_candidates(),
            rounds: default_rounds(),
            spacing: 1.5,
            lod_levels: 3,
            protection: vec![GuideLayer::Scatter],
            clear_of: strings(&["tree", "boulder"]),
            clearance: 0.2,
            road_clearance: 1.0,
            river_clearance: 0.5,
            point_clearance: 1.5,
            seed: None,
            species: vec![SpeciesSettings {
                id: "bush".into(),
                assets: strings(&[
                    "greyhaven.nature.bush.1",
                    "greyhaven.nature.bush.2",
                    "greyhaven.nature.bush.3",
                ]),
                density: 0.0012,
                elevation: Band::default(),
                slope: band(None, Some([0.7, 1.1])),
                moisture: band(Some([0.05, 0.3]), None),
                water_distance: band(Some([0.5, 1.5]), None),
                guides: guides(&[("forest", 6.0), ("rockfield", 1.0)]),
                sun: Band::default(),
                soil: Band::default(),
                scale: [0.6, 1.3],
                stretch: [1.0, 1.0],
                footprint: 0.4,
                spacing: None,
                collision: None,
            }],
        };
        let debris = LayerSettings {
            id: "debris".into(),
            kind: PlacementKind::Cosmetic,
            candidates: default_candidates(),
            rounds: default_rounds(),
            spacing: 1.0,
            lod_levels: 3,
            protection: vec![GuideLayer::Scatter, GuideLayer::Cosmetic],
            clear_of: strings(&["tree", "boulder"]),
            clearance: 0.1,
            road_clearance: 0.5,
            river_clearance: 0.0,
            point_clearance: 1.0,
            seed: None,
            species: vec![
                SpeciesSettings {
                    id: "scree".into(),
                    assets: strings(&["limestone-rocks.kit.block-1"]),
                    density: 0.001,
                    elevation: Band::default(),
                    slope: band(Some([0.3, 0.7]), Some([2.0, 3.0])),
                    moisture: Band::default(),
                    water_distance: band(Some([0.5, 1.5]), None),
                    guides: guides(&[("rockfield", 8.0)]),
                    sun: Band::default(),
                    soil: Band::default(),
                    scale: [0.15, 0.45],
                    stretch: [0.6, 1.0],
                    footprint: 0.5,
                    spacing: None,
                    collision: None,
                },
                SpeciesSettings {
                    id: "river-stones".into(),
                    assets: strings(&["river-stones.kit.bank-1", "river-stones.kit.bank-2"]),
                    density: 0.04,
                    elevation: Band::default(),
                    slope: band(None, Some([1.0, 1.6])),
                    moisture: Band::default(),
                    water_distance: band(None, Some([1.5, 5.0])),
                    guides: BTreeMap::new(),
                    sun: Band::default(),
                    soil: Band::default(),
                    scale: [0.5, 1.0],
                    stretch: [0.6, 1.0],
                    footprint: 0.4,
                    spacing: None,
                    collision: None,
                },
            ],
        };
        Self {
            version: SCATTER_SETTINGS_VERSION,
            seed: None,
            blend_weight: 0.35,
            moisture_area: 20_000.0,
            moisture_reach: 12.0,
            moisture_blur: 3,
            sun: DEFAULT_SUN,
            sun_reach: DEFAULT_SUN_REACH,
            soil_scale: DEFAULT_SOIL_SCALE,
            layers: vec![tree, boulder, shrub, debris],
            grass: GrassSettings {
                slope: band(None, Some([0.6, 1.0])),
                moisture: band(Some([0.0, 0.2]), None),
                water_distance: band(Some([0.3, 1.0]), None),
                guides: guides(&[("forest", 0.4), ("rockfield", 0.5)]),
                patch: 12.0,
                contrast: 0.5,
                seed: None,
                sun: Band::default(),
                soil: Band::default(),
                canopy: None,
                species: Vec::new(),
                scatter: Vec::new(),
            },
        }
    }
}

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

// ---------------------------------------------------------------------------
// Guides

/// The parts of the geography fixture the scatter reads: protection, rules,
/// hand placements, sites, crossings, roads and rivers. Parsed from the same
/// file as [`crate::GeographyFixture`]; the fixture is never edited.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScatterGuideSource {
    #[serde(default)]
    pub fingerprint: String,
    pub window: FixtureWindow,
    #[serde(default)]
    pub layers: GuideRuleLayer,
    pub protection: GuideProtection,
    #[serde(default)]
    pub rules: Vec<GuideRule>,
    #[serde(default)]
    pub edits: Vec<GuideEdit>,
    #[serde(default)]
    pub sites: Vec<GuideSite>,
    #[serde(default)]
    pub hydrology: GuideHydrology,
    #[serde(default)]
    pub roads: Vec<FixtureRoad>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GuideRuleLayer {
    /// Rule bit set per sample.
    #[serde(default)]
    pub rules: Vec<u64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GuideProtection {
    /// Required: without it the scatter cannot know its exclusions.
    pub scatter: Option<Vec<u8>>,
    pub cosmetic: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GuideRule {
    pub bit: u32,
    pub name: String,
    pub scatter: String,
    pub cosmetic: String,
}

/// A hand placement: kept by its owner, excluded from generation round it.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GuideEdit {
    pub id: String,
    pub at: [i64; 2],
    #[serde(default)]
    pub source: String,
}

/// A gameplay site: `at` is `[x, z, height]`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GuideSite {
    pub id: String,
    #[serde(default)]
    pub kind: String,
    pub at: Vec<i64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GuideHydrology {
    #[serde(default)]
    pub rivers: Vec<FixtureRiver>,
    #[serde(default)]
    pub bridges: Vec<GuideBridge>,
    #[serde(default)]
    pub fords: Vec<GuideBridge>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GuideBridge {
    pub centre: [i64; 2],
}

/// What kind of authored point a clearance protects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PointKind {
    Placement,
    Site,
    Crossing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuidePoint {
    pub id: String,
    pub kind: PointKind,
    pub at: [i64; 2],
}

/// A protected corridor: a centre line with a half width, centimetres.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Corridor {
    pub name: String,
    pub river: bool,
    pub half_width: i64,
    pub points: Vec<[i64; 2]>,
}

/// Validated exclusion and density guides on the fixture's source grid.
#[derive(Debug, Clone, PartialEq)]
pub struct ScatterGuides {
    window: FixtureWindow,
    scatter: Vec<Protection>,
    cosmetic: Vec<Protection>,
    rule_bits: Vec<u64>,
    rules: Vec<(u32, String, Protection, Protection)>,
    points: Vec<GuidePoint>,
    corridors: Vec<Corridor>,
    settlement: Vec<ScatterRect>,
    settlement_bounds: Option<ScatterRect>,
    fingerprint: String,
    digest: u64,
}

fn class_named(name: &str) -> Option<Protection> {
    match name {
        "free" => Some(Protection::Free),
        "blend" => Some(Protection::Blend),
        "exact" => Some(Protection::Exact),
        _ => None,
    }
}

fn class_value(class: u8) -> Option<Protection> {
    match class {
        0 => Some(Protection::Free),
        1 => Some(Protection::Blend),
        2 => Some(Protection::Exact),
        _ => None,
    }
}

impl ScatterGuides {
    /// Validates the source: both protection layers present with valid
    /// classes, and, where rule bits are given, every sample's class equal to
    /// the strictest of its rules' (fail closed otherwise).
    pub fn from_fixture(source: ScatterGuideSource) -> Result<Self, ScatterError> {
        let window = source.window;
        let samples = window.columns as usize * window.rows as usize;
        let layer = |name: &str,
                     values: Option<Vec<u8>>|
         -> Result<Vec<Protection>, ScatterError> {
            let values = values.ok_or_else(|| {
                ScatterError::Guides(format!(
                    "protection.{name} is missing: the scatter's exclusions are undecided"
                ))
            })?;
            if values.len() != samples {
                return Err(ScatterError::Guides(format!(
                    "protection.{name} holds {} samples, the window {samples}",
                    values.len()
                )));
            }
            values
                .iter()
                .enumerate()
                .map(|(index, &class)| {
                    class_value(class).ok_or_else(|| {
                        ScatterError::Guides(format!("protection.{name}[{index}] is class {class}"))
                    })
                })
                .collect()
        };
        let scatter = layer("scatter", source.protection.scatter)?;
        let cosmetic = layer("cosmetic", source.protection.cosmetic)?;
        let mut rules = Vec::new();
        for rule in &source.rules {
            let class = |name: &str| {
                class_named(name).ok_or_else(|| {
                    ScatterError::Guides(format!("rule {} has class {name:?}", rule.name))
                })
            };
            if rule.bit >= 64 {
                return Err(ScatterError::Guides(format!(
                    "rule {} uses bit {}",
                    rule.name, rule.bit
                )));
            }
            rules.push((
                rule.bit,
                rule.name.clone(),
                class(&rule.scatter)?,
                class(&rule.cosmetic)?,
            ));
        }
        let rule_bits = source.layers.rules;
        if !rule_bits.is_empty() {
            if rule_bits.len() != samples {
                return Err(ScatterError::Guides(format!(
                    "layers.rules holds {} samples, the window {samples}",
                    rule_bits.len()
                )));
            }
            for (index, &bits) in rule_bits.iter().enumerate() {
                let known = rules.iter().fold(0u64, |mask, rule| mask | 1 << rule.0);
                if bits & !known != 0 {
                    return Err(ScatterError::Guides(format!(
                        "layers.rules[{index}] sets an undeclared rule bit"
                    )));
                }
                let strictest = |pick: fn(&(u32, String, Protection, Protection)) -> Protection| {
                    rules
                        .iter()
                        .filter(|rule| bits >> rule.0 & 1 == 1)
                        .map(pick)
                        .max()
                        .unwrap_or(Protection::Free)
                };
                if strictest(|rule| rule.2) != scatter[index]
                    || strictest(|rule| rule.3) != cosmetic[index]
                {
                    return Err(ScatterError::Guides(format!(
                        "sample {index}: its protection is not the strictest of its rules"
                    )));
                }
            }
        }
        let mut points = Vec::new();
        for edit in source.edits {
            points.push(GuidePoint {
                id: edit.id,
                kind: PointKind::Placement,
                at: edit.at,
            });
        }
        for site in source.sites {
            if site.at.len() < 2 {
                return Err(ScatterError::Guides(format!(
                    "site {} has no position",
                    site.id
                )));
            }
            points.push(GuidePoint {
                id: site.id,
                kind: PointKind::Site,
                at: [site.at[0], site.at[1]],
            });
        }
        for (index, crossing) in source
            .hydrology
            .bridges
            .iter()
            .chain(&source.hydrology.fords)
            .enumerate()
        {
            points.push(GuidePoint {
                id: format!("crossing-{index}"),
                kind: PointKind::Crossing,
                at: crossing.centre,
            });
        }
        let mut corridors = Vec::new();
        for road in source.roads {
            corridors.push(Corridor {
                name: road.name,
                river: false,
                half_width: 0,
                points: road.profile.iter().map(|p| [p[1], p[2]]).collect(),
            });
        }
        for river in source.hydrology.rivers {
            corridors.push(Corridor {
                name: river.name,
                river: true,
                half_width: i64::from(river.half_width),
                points: river.profile.iter().map(|p| [p[1], p[2]]).collect(),
            });
        }
        let mut guides = Self {
            window,
            scatter,
            cosmetic,
            rule_bits,
            rules,
            points,
            corridors,
            settlement: Vec::new(),
            settlement_bounds: None,
            fingerprint: source.fingerprint,
            digest: 0,
        };
        guides.digest = guides.compute_digest();
        Ok(guides)
    }

    /// Exclude occupied settlement rectangles in world centimetres, preserving
    /// the authored guide fields and their density and blend semantics.
    pub fn with_settlement(mut self, occupied: Vec<ScatterRect>) -> Result<Self, ScatterError> {
        if occupied
            .iter()
            .any(|r| (0..2).any(|axis| r.min[axis] >= r.max[axis]))
        {
            return Err(ScatterError::Guides("empty settlement rectangle".into()));
        }
        self.settlement_bounds = occupied.iter().copied().reduce(|a, b| ScatterRect {
            min: std::array::from_fn(|axis| a.min[axis].min(b.min[axis])),
            max: std::array::from_fn(|axis| a.max[axis].max(b.max[axis])),
        });
        self.settlement = occupied;
        if let Some(point) = self
            .points
            .iter()
            .find(|p| p.kind == PointKind::Placement && self.on_settlement(p.at[0], p.at[1], 0))
        {
            return Err(ScatterError::Guides(format!(
                "settlement overlaps authored placement {} at {:?}",
                point.id, point.at
            )));
        }
        self.digest = self.compute_digest();
        Ok(self)
    }

    /// Whether a root or footprint intrudes into the occupied settlement.
    pub fn on_settlement(&self, x: i64, z: i64, radius: i64) -> bool {
        self.settlement_bounds.is_some_and(|bounds| {
            bounds.touches_disc(x, z, radius)
                && self.settlement.iter().any(|r| r.touches_disc(x, z, radius))
        })
    }

    fn compute_digest(&self) -> u64 {
        let mut hash = StableHash::new("worldgen.scatter-guides.v1");
        let w = self.window;
        for value in [w.origin[0], w.origin[1], w.step] {
            hash.bytes(&value.to_le_bytes());
        }
        hash.u32(w.columns);
        hash.u32(w.rows);
        hash.bytes(&self.scatter.iter().map(|c| c.class()).collect::<Vec<_>>());
        hash.bytes(&self.cosmetic.iter().map(|c| c.class()).collect::<Vec<_>>());
        for bits in &self.rule_bits {
            hash.bytes(&bits.to_le_bytes());
        }
        for (bit, name, scatter, cosmetic) in &self.rules {
            hash.u32(*bit);
            hash.str(name);
            hash.bytes(&[scatter.class(), cosmetic.class()]);
        }
        for point in &self.points {
            hash.str(&point.id);
            hash.bytes(&[point.kind as u8]);
            hash.bytes(&point.at[0].to_le_bytes());
            hash.bytes(&point.at[1].to_le_bytes());
        }
        for corridor in &self.corridors {
            hash.str(&corridor.name);
            hash.bytes(&[u8::from(corridor.river)]);
            hash.bytes(&corridor.half_width.to_le_bytes());
            hash.u32(corridor.points.len() as u32);
            for point in &corridor.points {
                hash.bytes(&point[0].to_le_bytes());
                hash.bytes(&point[1].to_le_bytes());
            }
        }
        if !self.settlement.is_empty() {
            hash.str("worldgen.scatter-settlement.v1");
            hash.u64(self.settlement.len() as u64);
            for rect in &self.settlement {
                for coordinate in rect.min.into_iter().chain(rect.max) {
                    hash.bytes(&coordinate.to_le_bytes());
                }
            }
        }
        hash.finish()
    }

    pub fn window(&self) -> FixtureWindow {
        self.window
    }

    pub fn points(&self) -> &[GuidePoint] {
        &self.points
    }

    pub fn corridors(&self) -> &[Corridor] {
        &self.corridors
    }

    pub fn protection(&self, layer: GuideLayer) -> &[Protection] {
        match layer {
            GuideLayer::Scatter => &self.scatter,
            GuideLayer::Cosmetic => &self.cosmetic,
        }
    }

    pub fn rule_bits(&self) -> &[u64] {
        &self.rule_bits
    }

    /// The bit of a named rule.
    pub fn rule_bit(&self, name: &str) -> Option<u32> {
        self.rules
            .iter()
            .find(|rule| rule.1 == name)
            .map(|rule| rule.0)
    }

    pub fn digest(&self) -> u64 {
        self.digest
    }

    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }
}

// ---------------------------------------------------------------------------
// Ground

/// Which final surface the scatter stands on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GroundSource {
    /// The eroded candidate (`worldgen.eroded-terrain`) of the amplified terrain.
    ErodedAmplified,
    /// The eroded unamplified baseline.
    ErodedUnamplified,
    /// The amplified grid without erosion: no drainage moisture.
    Amplified,
}

/// The final surface: heights, authored water and (when eroded) drainage.
#[derive(Debug, Clone, PartialEq)]
pub struct ScatterGround {
    pub source: GroundSource,
    pub lattice: SampleLattice,
    /// Millimetres, row-major.
    pub heights: Vec<i32>,
    pub water: Vec<bool>,
    /// Drainage area, square metres.
    pub drainage: Option<Vec<f64>>,
    /// Digest of the surface it was cut from.
    pub digest: u64,
}

impl ScatterGround {
    /// The eroded candidate's final surface, water and drainage.
    pub fn from_eroded(eroded: &ErodedTerrain) -> Self {
        Self::from_final_surface(
            eroded.surface,
            eroded.lattice,
            eroded.heights.clone(),
            &eroded.class,
            eroded.area.clone(),
            eroded.digest(),
        )
    }

    /// Recover the same ground from a persisted erosion bake, including fractional drainage.
    pub fn from_eroded_artifact(artifact: &ErodedArtifact<'_>) -> Result<Self, String> {
        let heights = artifact
            .height_bytes()
            .chunks_exact(4)
            .map(|b| i32::from_le_bytes(b.try_into().unwrap()))
            .collect();
        Ok(Self::from_final_surface(
            artifact.surface(),
            artifact.lattice(),
            heights,
            artifact.classes(),
            artifact.drainage_area()?,
            artifact.digest(),
        ))
    }

    fn from_final_surface(
        surface: crate::InputSurface,
        lattice: SampleLattice,
        heights: Vec<i32>,
        class: &[u8],
        area: Vec<f64>,
        digest: u64,
    ) -> Self {
        Self {
            source: match surface {
                crate::InputSurface::Amplified => GroundSource::ErodedAmplified,
                crate::InputSurface::Unamplified => GroundSource::ErodedUnamplified,
            },
            lattice,
            heights,
            water: class.iter().map(|c| c & EROSION_WATER != 0).collect(),
            drainage: Some(area),
            digest,
        }
    }

    /// The amplified grid, with the water mask of the erosion workbench's
    /// shared context (`ErosionWorkbench::class`) or none.
    pub fn from_amplified(grid: &AmplifiedGrid, water_class: Option<&[u8]>) -> Self {
        let water = match water_class {
            Some(class) => class.iter().map(|c| c & EROSION_WATER != 0).collect(),
            None => vec![false; grid.heights.len()],
        };
        Self {
            source: GroundSource::Amplified,
            lattice: grid.lattice,
            heights: grid.heights.clone(),
            water,
            drainage: None,
            digest: grid.digest(),
        }
    }
}

// ---------------------------------------------------------------------------
// Placements

/// Whether a placement was generated or kept from an accepted set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlacementOrigin {
    Generated,
    Accepted,
}

/// One placed instance, in the MMORPG's dressing conventions: centimetres,
/// 65 536 yaw units per turn, scale in thousandths per axis.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Placement {
    /// `<layer>:<cx>:<cz>` for generated placements.
    pub id: String,
    pub layer: String,
    pub species: String,
    pub asset: String,
    pub kind: PlacementKind,
    pub origin: PlacementOrigin,
    /// `[x, y, z]`, centimetres; `y` is the final surface at the root.
    pub position: [i64; 3],
    pub yaw: u16,
    pub scale: [u32; 3],
    /// Footprint radius, centimetres.
    pub footprint: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collision: Option<Collision>,
    /// Nested LOD level: shown at this level and finer.
    pub lod: u8,
}

/// A half-open world rectangle, centimetres.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScatterRect {
    pub min: [i64; 2],
    pub max: [i64; 2],
}

impl ScatterRect {
    pub fn contains(&self, x: i64, z: i64) -> bool {
        x >= self.min[0] && x < self.max[0] && z >= self.min[1] && z < self.max[1]
    }

    fn touches_disc(&self, x: i64, z: i64, radius: i64) -> bool {
        if self.contains(x, z) {
            return true;
        }
        let axis_distance = |point: i64, axis: usize| {
            let point = i128::from(point);
            (i128::from(self.min[axis]) - point)
                .max(point - i128::from(self.max[axis]))
                .max(0)
        };
        let (dx, dz, radius) = (axis_distance(x, 0), axis_distance(z, 1), i128::from(radius));
        dx < radius && dz < radius && dx * dx + dz * dz < radius * radius
    }

    pub fn grow(&self, by: i64) -> Self {
        Self {
            min: [self.min[0] - by, self.min[1] - by],
            max: [self.max[0] + by, self.max[1] + by],
        }
    }

    /// The common part of two rectangles, `None` when it is empty.
    pub fn intersect(&self, other: &Self) -> Option<Self> {
        let min = [self.min[0].max(other.min[0]), self.min[1].max(other.min[1])];
        let max = [self.max[0].min(other.max[0]), self.max[1].min(other.max[1])];
        (min[0] < max[0] && min[1] < max[1]).then_some(Self { min, max })
    }
}

/// Runtime grass coverage over the ground lattice: linear UNORM8 weight per
/// sample, columns along +X, rows along +Z (asset-tooling's mask layout).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrassCoverage {
    pub lattice: SampleLattice,
    pub coverage: Vec<u8>,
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

fn hash_placements(hash: &mut StableHash, placements: &[Placement]) {
    hash.u32(placements.len() as u32);
    for placement in placements {
        hash.str(&placement.id);
        hash.str(&placement.layer);
        hash.str(&placement.species);
        hash.str(&placement.asset);
        hash.bytes(&[
            placement.kind as u8,
            placement.origin as u8,
            placement.collision.map_or(0, |c| c as u8 + 1),
            placement.lod,
        ]);
        for value in placement.position {
            hash.bytes(&value.to_le_bytes());
        }
        hash.bytes(&placement.yaw.to_le_bytes());
        for value in placement.scale {
            hash.u32(value);
        }
        hash.u32(placement.footprint);
    }
}

/// The invariants of a candidate, counted by brute force independently of the
/// generator. [`ScatterChecks::holds`] must be true.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScatterChecks {
    pub placements: usize,
    pub solids: usize,
    pub cosmetic: usize,
    pub accepted: usize,
    pub duplicate_ids: usize,
    /// Generated pairs of one layer closer than their spacing.
    pub spacing_violations: usize,
    /// Generated placements closer to an earlier layer than its clearance.
    pub clearance_violations: usize,
    /// Exact protection intrusions and footprints inside a proposed settlement.
    pub protected_intrusions: usize,
    /// Roots or footprints on authored water or inside a road or river corridor.
    pub corridor_intrusions: usize,
    /// Footprints inside a hand placement's, site's or crossing's clearance.
    pub point_intrusions: usize,
    /// Accepted placements missing or changed in the output.
    pub accepted_changed: usize,
    /// Solids that name no collision: always 0 by validation.
    pub solids_without_collision: usize,
    /// Roots outside the ground lattice.
    pub outside_window: usize,
}

impl ScatterChecks {
    pub fn holds(&self) -> bool {
        self.duplicate_ids == 0
            && self.spacing_violations == 0
            && self.clearance_violations == 0
            && self.protected_intrusions == 0
            && self.corridor_intrusions == 0
            && self.point_intrusions == 0
            && self.accepted_changed == 0
            && self.solids_without_collision == 0
            && self.outside_window == 0
    }
}

/// How a placement set differs from another, per layer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LayerDiff {
    pub same: usize,
    pub changed: usize,
    pub added: usize,
    pub removed: usize,
}

impl LayerDiff {
    pub fn is_unchanged(&self) -> bool {
        self.changed == 0 && self.added == 0 && self.removed == 0
    }
}

/// Per-layer identity diff of two placement sets, keyed by ID.
pub fn placement_diff(before: &[Placement], after: &[Placement]) -> BTreeMap<String, LayerDiff> {
    let index: HashMap<&str, &Placement> = before.iter().map(|p| (p.id.as_str(), p)).collect();
    let mut seen = BTreeSet::new();
    let mut diff: BTreeMap<String, LayerDiff> = BTreeMap::new();
    for placement in after {
        let entry = diff.entry(placement.layer.clone()).or_default();
        match index.get(placement.id.as_str()) {
            Some(old) if *old == placement => entry.same += 1,
            Some(_) => entry.changed += 1,
            None => entry.added += 1,
        }
        seen.insert(placement.id.as_str());
    }
    for placement in before {
        if !seen.contains(placement.id.as_str()) {
            diff.entry(placement.layer.clone()).or_default().removed += 1;
        }
    }
    diff
}

// ---------------------------------------------------------------------------
// The workbench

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

/// A dart-throwing survivor of one area, before the cross-area and
/// cross-species spacing pass: a pure function of its candidate address
/// `(cx, cz, k)` and the shared context.
#[derive(Debug, Clone, Copy)]
struct Raw {
    area: u16,
    cx: i64,
    cz: i64,
    k: u32,
    x: i64,
    z: i64,
    species: usize,
    priority: u64,
}

impl Raw {
    /// Priority order of the spacing pass; ties break by the unique address.
    fn beats(&self, other: &Self) -> bool {
        (self.priority, self.cz, self.cx, self.k) > (other.priority, other.cz, other.cx, other.k)
    }

    /// A per-candidate value of `stream`: the cell hash with the candidate
    /// index folded into the salt.
    fn hash(&self, stream: u64, salt: u32) -> u64 {
        cell_hash(stream, self.cx, self.cz, salt | (self.k << 8))
    }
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

const CORRIDOR_BUCKET: i64 = 1_600;
/// Added to the dart-throwing radius, centimetres: roots are floored to whole
/// centimetres, which shortens a distance by less than √2 cm, so a floored
/// pair still keeps its spacing.
const ROUNDING_MARGIN: i64 = 2;
/// A large rectangle is thrown in blocks of this many radii; with the halo of
/// `2 · rounds` radii per side a block stays far below the kernel's candidate
/// limit for any valid `candidates` and `rounds`.
const BLOCK_RADII: i64 = 256;
const SALT_SPECIES: u32 = 4;
const SALT_PRIORITY: u32 = 5;
const SALT_YAW: u32 = 11;
const SALT_SCALE: u32 = 12;
const SALT_STRETCH: u32 = 13;
const SALT_ASSET: u32 = 14;
const SALT_LOD: u32 = 15;
const SALT_BLEND: u32 = 16;

/// A hash of a key, a cell and a salt stream: no state is advanced, so a value
/// depends only on its own inputs. rust-kernels' `cell_key2` (unique per cell
/// for one stream key), finished with `fmix64` so every bit avalanches and
/// `% n` stays fair. Cells are far fewer than 2^31 per axis in any window.
fn cell_hash(key: u64, cx: i64, cz: i64, salt: u32) -> u64 {
    fmix64(cell_key2(key, cx as i32, cz as i32, salt))
}

fn unit(hash: u64) -> f64 {
    (hash >> 11) as f64 / (1u64 << 53) as f64
}

fn ramp(value: f64, a: f64, b: f64) -> f64 {
    if value <= a {
        0.0
    } else if value >= b {
        1.0
    } else {
        let t = (value - a) / (b - a);
        t * t * (3.0 - 2.0 * t)
    }
}

fn metres_to_cm(name: &str, metres: f64) -> Result<i64, ScatterError> {
    if !(metres.is_finite() && metres >= 0.0) {
        return Err(ScatterError::Settings(format!("{name} is {metres}")));
    }
    Ok((metres * 100.0).round() as i64)
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 32
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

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

    /// Sun and soil at a point, bilinear; 1 and 1 where they are not computed.
    fn ecology_at(&self, x: i64, z: i64) -> (f64, f64) {
        if self.sun.is_empty() {
            return (1.0, 1.0);
        }
        (
            self.bilinear(&self.sun, x, z),
            self.bilinear(&self.soil, x, z),
        )
    }

    /// Metres to the nearest authored water per ground sample.
    pub fn water_distance_field(&self) -> &[f32] {
        &self.water_distance
    }

    /// The protection class of the source sample nearest a point.
    pub fn protection_at(&self, layer: GuideLayer, x: i64, z: i64) -> Protection {
        self.guides.protection(layer)[self.nearest_source(x, z)]
    }

    /// Whether the ground sample nearest a point is authored water.
    pub fn water_at(&self, x: i64, z: i64) -> bool {
        let l = self.ground.lattice;
        let (fx, fz) = self.lattice_coords(x, z);
        let c = (fx.round() as i64).clamp(0, i64::from(l.columns) - 1) as usize;
        let r = (fz.round() as i64).clamp(0, i64::from(l.rows) - 1) as usize;
        self.ground.water[r * l.columns as usize + c]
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

    /// Each area's rectangle: the squares half a step round its source
    /// samples, with edge samples reaching to the window's edge, clipped to
    /// the window. Only roots inside it can belong to the area.
    fn compute_area_bounds(&mut self) {
        let w = self.guides.window;
        let (step, columns, rows) = (i64::from(w.step), w.columns as usize, w.rows as usize);
        let window = self.window_rect();
        let span = |index: usize, count: usize, origin: i32, axis: usize| {
            let at = i64::from(origin) + index as i64 * step;
            let low = if index == 0 {
                window.min[axis]
            } else {
                at - step / 2 - 1
            };
            let high = if index + 1 == count {
                window.max[axis]
            } else {
                at + step / 2 + 2
            };
            (low, high)
        };
        let mut bounds: BTreeMap<u16, ScatterRect> = BTreeMap::new();
        for (index, &area) in self.areas.iter().enumerate() {
            let (x0, x1) = span(index % columns, columns, w.origin[0], 0);
            let (z0, z1) = span(index / columns, rows, w.origin[1], 1);
            bounds
                .entry(area)
                .and_modify(|r| {
                    r.min = [r.min[0].min(x0), r.min[1].min(z0)];
                    r.max = [r.max[0].max(x1), r.max[1].max(z1)];
                })
                .or_insert(ScatterRect {
                    min: [x0, z0],
                    max: [x1, z1],
                });
        }
        self.area_bounds = bounds
            .into_iter()
            .filter_map(|(area, rect)| Some((area, rect.intersect(&window)?)))
            .collect();
    }

    fn compute_fields(&mut self) {
        let lattice = self.ground.lattice;
        let (columns, rows) = (lattice.columns as usize, lattice.rows as usize);
        let step = lattice.step as f64 / 100.0;
        let height = |c: usize, r: usize| f64::from(self.ground.heights[r * columns + c]) / 1000.0;
        let mut slope = vec![0.0f32; columns * rows];
        for r in 0..rows {
            for c in 0..columns {
                let (c0, c1) = (c.saturating_sub(1), (c + 1).min(columns - 1));
                let (r0, r1) = (r.saturating_sub(1), (r + 1).min(rows - 1));
                let gx = (height(c1, r) - height(c0, r)) / ((c1 - c0).max(1) as f64 * step);
                let gz = (height(c, r1) - height(c, r0)) / ((r1 - r0).max(1) as f64 * step);
                slope[r * columns + c] = (gx * gx + gz * gz).sqrt() as f32;
            }
        }

        // Chamfer distance (1, √2) to authored water, in metres.
        let far = 1.0e6f32;
        let mut distance: Vec<f32> = self
            .ground
            .water
            .iter()
            .map(|&wet| if wet { 0.0 } else { far })
            .collect();
        let (straight, diagonal) = (step as f32, (step * std::f64::consts::SQRT_2) as f32);
        for r in 0..rows {
            for c in 0..columns {
                let i = r * columns + c;
                let mut best = distance[i];
                if c > 0 {
                    best = best.min(distance[i - 1] + straight);
                }
                if r > 0 {
                    best = best.min(distance[i - columns] + straight);
                    if c > 0 {
                        best = best.min(distance[i - columns - 1] + diagonal);
                    }
                    if c + 1 < columns {
                        best = best.min(distance[i - columns + 1] + diagonal);
                    }
                }
                distance[i] = best;
            }
        }
        for r in (0..rows).rev() {
            for c in (0..columns).rev() {
                let i = r * columns + c;
                let mut best = distance[i];
                if c + 1 < columns {
                    best = best.min(distance[i + 1] + straight);
                }
                if r + 1 < rows {
                    best = best.min(distance[i + columns] + straight);
                    if c + 1 < columns {
                        best = best.min(distance[i + columns + 1] + diagonal);
                    }
                    if c > 0 {
                        best = best.min(distance[i + columns - 1] + diagonal);
                    }
                }
                distance[i] = best;
            }
        }

        // Moisture: drainage area (fourth root, saturating) and water
        // proximity, combined as independent sources, then box-blurred.
        let saturation = self.settings.moisture_area.sqrt().sqrt() - 1.0;
        let reach = self.settings.moisture_reach;
        let raw: Vec<f64> = (0..columns * rows)
            .map(|i| {
                let drain = self.ground.drainage.as_ref().map_or(0.0, |area| {
                    ((area[i].max(0.0).sqrt().sqrt() - 1.0) / saturation).clamp(0.0, 1.0)
                });
                let d = f64::from(distance[i]) / reach;
                let near = 1.0 / (1.0 + d * d);
                1.0 - (1.0 - drain) * (1.0 - near)
            })
            .collect();
        let moisture = box_blur(&raw, columns, rows, self.settings.moisture_blur as usize);
        self.slope = slope;
        self.water_distance = distance;
        self.moisture = moisture.into_iter().map(|m| m as f32).collect();
    }

    /// Whether any band or the grass species read the sun and soil fields.
    fn uses_ecology_fields(&self) -> bool {
        let grass = &self.settings.grass;
        !grass.species.is_empty()
            || !grass.scatter.is_empty()
            || !grass.sun.is_unbounded()
            || !grass.soil.is_unbounded()
            || self.settings.layers.iter().any(|layer| {
                layer
                    .species
                    .iter()
                    .any(|s| !s.sun.is_unbounded() || !s.soil.is_unbounded())
            })
    }

    /// The sun and soil fields (#137), once over the window like slope and
    /// moisture, when something reads them.
    fn compute_ecology_fields(&mut self) {
        if !self.uses_ecology_fields() {
            return;
        }
        let l = self.ground.lattice;
        let heights = crate::ecology::Heights {
            millimetres: &self.ground.heights,
            columns: l.columns as usize,
            rows: l.rows as usize,
            step: l.step as f64 / 100.0,
        };
        self.sun = crate::ecology::sun_field(
            &heights,
            self.settings.sun,
            self.settings.sun_reach,
            self.settings.soil_scale / 3.0,
        );
        self.soil = crate::ecology::soil_field(&heights, &self.moisture, self.settings.soil_scale);
    }

    /// Each layer's summed species density at every ground sample. Dart
    /// throwing evaluates its keep probability for every candidate of its
    /// halo, so it reads this field instead of every response and guide.
    fn compute_density_fields(&mut self) {
        let l = self.ground.lattice;
        self.density_fields = (0..self.layers.len())
            .map(|layer| {
                // Exact capacity: a flattened iterator would grow by doubling.
                let mut field = Vec::with_capacity(l.len());
                for row in 0..i64::from(l.rows) {
                    for column in 0..i64::from(l.columns) {
                        let density: f64 =
                            self.species_densities(layer, l.x(column), l.z(row)).sum();
                        field.push(density as f32);
                    }
                }
                field
            })
            .collect();
    }

    fn compute_guide_fields(&mut self) {
        let window = self.guides.window;
        let samples = window.columns as usize * window.rows as usize;
        // Rules any species or the grass names act as density guides, not
        // blend thinning.
        let mut density_rules: BTreeSet<&str> = BTreeSet::new();
        for layer in &self.settings.layers {
            for species in &layer.species {
                density_rules.extend(species.guides.keys().map(String::as_str));
            }
        }
        density_rules.extend(self.settings.grass.guides.keys().map(String::as_str));
        let blend = self.settings.blend_weight as f32;
        for (slot, guide_layer) in [GuideLayer::Scatter, GuideLayer::Cosmetic]
            .into_iter()
            .enumerate()
        {
            let classes = self.guides.protection(guide_layer);
            let weight = (0..samples)
                .map(|i| match classes[i] {
                    Protection::Exact => 0.0,
                    Protection::Free => 1.0,
                    Protection::Blend if self.guides.rule_bits.is_empty() => blend,
                    Protection::Blend => {
                        let bits = self.guides.rule_bits[i];
                        let thins = self.guides.rules.iter().any(|rule| {
                            let class = match guide_layer {
                                GuideLayer::Scatter => rule.2,
                                GuideLayer::Cosmetic => rule.3,
                            };
                            bits >> rule.0 & 1 == 1
                                && class == Protection::Blend
                                && !density_rules.contains(rule.1.as_str())
                        });
                        if thins { blend } else { 1.0 }
                    }
                })
                .collect();
            self.weight[slot] = weight;
        }

        let mut fields = Vec::new();
        let mut field_for = |guides: &BTreeMap<String, f64>| -> Option<usize> {
            let named: Vec<(u32, f64)> = guides
                .iter()
                .filter_map(|(name, factor)| self.guides.rule_bit(name).map(|bit| (bit, *factor)))
                .collect();
            if named.is_empty() || self.guides.rule_bits.is_empty() {
                return None;
            }
            let field = self
                .guides
                .rule_bits
                .iter()
                .map(|bits| {
                    named
                        .iter()
                        .filter(|(bit, _)| bits >> bit & 1 == 1)
                        .fold(1.0, |product, (_, factor)| product * factor)
                        as f32
                })
                .collect();
            fields.push(field);
            Some(fields.len() - 1)
        };
        for (layer, settings) in self.layers.iter_mut().zip(&self.settings.layers) {
            for (info, species) in layer.species.iter_mut().zip(&settings.species) {
                info.guide_field = field_for(&species.guides);
            }
        }
        self.grass_guide = field_for(&self.settings.grass.guides);
        self.guide_fields = fields;
    }

    /// Buckets every corridor segment, grown by the widest clearance any layer
    /// asks for, so a point's bucket holds every segment that can reach it.
    fn index_corridors(&mut self) {
        let margin = self
            .settings
            .layers
            .iter()
            .zip(&self.layers)
            .map(|(layer, info)| {
                metres_cm(layer.road_clearance.max(layer.river_clearance)) + info.max_footprint
            })
            .max()
            .unwrap_or(0);
        let mut index: HashMap<(i64, i64), Vec<(u32, u32)>> = HashMap::new();
        for (c, corridor) in self.guides.corridors.iter().enumerate() {
            let grow = corridor.half_width + margin;
            let segments = corridor.points.len().saturating_sub(1).max(1);
            for s in 0..segments.min(corridor.points.len()) {
                let a = corridor.points[s];
                let b = corridor.points[(s + 1).min(corridor.points.len() - 1)];
                let bucket = |v: i64| v.div_euclid(CORRIDOR_BUCKET);
                for bz in bucket(a[1].min(b[1]) - grow)..=bucket(a[1].max(b[1]) + grow) {
                    for bx in bucket(a[0].min(b[0]) - grow)..=bucket(a[0].max(b[0]) + grow) {
                        index
                            .entry((bx, bz))
                            .or_default()
                            .push((c as u32, s as u32));
                    }
                }
            }
        }
        self.corridor_index = index;
    }

    /// Whether a root lies within a road's `road` or a river's
    /// `halfWidth + river` centimetres of its centre line.
    fn corridor_hit(&self, x: i64, z: i64, road: i64, river: i64) -> bool {
        let key = (x.div_euclid(CORRIDOR_BUCKET), z.div_euclid(CORRIDOR_BUCKET));
        self.corridor_index.get(&key).is_some_and(|segments| {
            segments.iter().any(|&(c, s)| {
                let corridor = &self.guides.corridors[c as usize];
                let limit = corridor.half_width + if corridor.river { river } else { road };
                let end = (s as usize + 2).min(corridor.points.len());
                limit > 0
                    && corridor_distance_sq(&corridor.points[s as usize..end], x, z)
                        < (limit * limit) as f64
            })
        })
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

    // --- sampling the shared context ---------------------------------------

    fn lattice_coords(&self, x: i64, z: i64) -> (f64, f64) {
        let l = self.ground.lattice;
        (
            (x - l.origin[0]) as f64 / l.step as f64,
            (z - l.origin[1]) as f64 / l.step as f64,
        )
    }

    fn bilinear(&self, values: &[f32], x: i64, z: i64) -> f64 {
        let l = self.ground.lattice;
        let (fx, fz) = self.lattice_coords(x, z);
        bilinear_grid(
            values,
            l.columns as usize,
            l.rows as usize,
            fx,
            fz,
            |v: &f32| f64::from(*v),
        )
    }

    /// Final height at a root, millimetres.
    fn height_mm(&self, x: i64, z: i64) -> f64 {
        let l = self.ground.lattice;
        let (fx, fz) = self.lattice_coords(x, z);
        bilinear_grid(
            &self.ground.heights,
            l.columns as usize,
            l.rows as usize,
            fx,
            fz,
            |v: &i32| f64::from(*v),
        )
    }

    fn source_coords(&self, x: i64, z: i64) -> (f64, f64) {
        let w = self.guides.window;
        (
            (x - i64::from(w.origin[0])) as f64 / f64::from(w.step),
            (z - i64::from(w.origin[1])) as f64 / f64::from(w.step),
        )
    }

    fn source_bilinear(&self, values: &[f32], x: i64, z: i64) -> f64 {
        let w = self.guides.window;
        let (fx, fz) = self.source_coords(x, z);
        bilinear_grid(
            values,
            w.columns as usize,
            w.rows as usize,
            fx,
            fz,
            |v: &f32| f64::from(*v),
        )
    }

    /// The nearest source sample (ties toward the lower index, as the
    /// amplified terrain resolves areas).
    fn nearest_source(&self, x: i64, z: i64) -> usize {
        let w = self.guides.window;
        let step = i64::from(w.step);
        let nearest = |value: i64, origin: i32, count: u32| {
            let offset = value - i64::from(origin);
            let index = offset.div_euclid(step);
            let fraction = offset.rem_euclid(step);
            (index + i64::from(2 * fraction > step)).clamp(0, i64::from(count) - 1) as usize
        };
        nearest(z, w.origin[1], w.rows) * w.columns as usize + nearest(x, w.origin[0], w.columns)
    }

    /// Whether a disc of `radius` round a root touches an exact sample of any
    /// protection layer `layer` obeys. Each source sample owns the square of
    /// half a step round it.
    fn on_exact(&self, layer: usize, x: i64, z: i64, radius: i64) -> bool {
        let obeyed = &self.layers[layer].exact;
        let exact = |index: usize| {
            obeyed
                .iter()
                .any(|g| self.guides.protection(*g)[index] == Protection::Exact)
        };
        if radius == 0 {
            return exact(self.nearest_source(x, z));
        }
        let w = self.guides.window;
        let (step, half) = (i64::from(w.step), i64::from(w.step) / 2);
        let (ox, oz) = (i64::from(w.origin[0]), i64::from(w.origin[1]));
        let c0 = ((x - radius - half - ox).div_euclid(step)).max(0);
        let c1 = ((x + radius + half - ox).div_euclid(step) + 1).min(i64::from(w.columns) - 1);
        let r0 = ((z - radius - half - oz).div_euclid(step)).max(0);
        let r1 = ((z + radius + half - oz).div_euclid(step) + 1).min(i64::from(w.rows) - 1);
        for r in r0..=r1 {
            for c in c0..=c1 {
                let (sx, sz) = (ox + c * step, oz + r * step);
                let dx = ((x - sx).abs() - half).max(0);
                let dz = ((z - sz).abs() - half).max(0);
                if dx * dx + dz * dz < radius * radius
                    && exact(r as usize * w.columns as usize + c as usize)
                {
                    return true;
                }
            }
        }
        // The root's own nearest sample always counts.
        exact(self.nearest_source(x, z))
    }

    /// Whether a disc round a root touches authored water on the ground lattice.
    fn on_water(&self, x: i64, z: i64, radius: i64) -> bool {
        let l = self.ground.lattice;
        let (fx, fz) = self.lattice_coords(x, z);
        let reach = radius as f64 / l.step as f64;
        let c0 = (fx - reach).floor().max(0.0) as i64;
        let c1 = ((fx + reach).ceil() as i64).min(i64::from(l.columns) - 1);
        let r0 = (fz - reach).floor().max(0.0) as i64;
        let r1 = ((fz + reach).ceil() as i64).min(i64::from(l.rows) - 1);
        for r in r0..=r1 {
            for c in c0..=c1 {
                let (sx, sz) = (l.x(c), l.z(r));
                let (dx, dz) = (sx - x, sz - z);
                if (dx * dx + dz * dz <= radius * radius
                    || (c == fx.round() as i64 && r == fz.round() as i64))
                    && self.ground.water[r as usize * l.columns as usize + c as usize]
                {
                    return true;
                }
            }
        }
        false
    }

    fn in_window(&self, x: i64, z: i64) -> bool {
        let l = self.ground.lattice;
        x >= l.x(0)
            && z >= l.z(0)
            && x <= l.x(i64::from(l.columns) - 1)
            && z <= l.z(i64::from(l.rows) - 1)
    }

    fn densities(&self, layer: usize, x: i64, z: i64) -> Vec<f64> {
        self.species_densities(layer, x, z).collect()
    }

    /// Each species' density at a root, without allocating: the callback of
    /// every dart-throwing candidate, halo included.
    fn species_densities(&self, layer: usize, x: i64, z: i64) -> impl Iterator<Item = f64> + '_ {
        let settings = &self.settings.layers[layer];
        let elevation = self.height_mm(x, z) / 1000.0;
        let slope = self.bilinear(&self.slope, x, z);
        let moisture = self.bilinear(&self.moisture, x, z);
        let water = self.bilinear(&self.water_distance, x, z);
        let (sun, soil) = self.ecology_at(x, z);
        settings
            .species
            .iter()
            .zip(&self.layers[layer].species)
            .map(move |(species, info)| {
                let guide = info.guide_field.map_or(1.0, |field| {
                    self.source_bilinear(&self.guide_fields[field], x, z)
                });
                let mut density = species.density
                    * species.elevation.response(elevation)
                    * species.slope.response(slope)
                    * species.moisture.response(moisture)
                    * species.water_distance.response(water)
                    * guide;
                // Only bounded bands multiply, so settings without them keep their bits.
                if !species.sun.is_unbounded() {
                    density *= species.sun.response(sun);
                }
                if !species.soil.is_unbounded() {
                    density *= species.soil.response(soil);
                }
                density
            })
    }

    fn area_at(&self, x: i64, z: i64) -> u16 {
        self.areas[self.nearest_source(x, z)]
    }

    fn streams_of(&self, layer: usize, area: u16) -> (u64, u64) {
        self.streams
            .get(&area)
            .map_or((0, 0), |streams| streams[layer])
    }

    // --- generation ---------------------------------------------------------

    /// The area owning the centre of the kernel cell `(cx, cz)`.
    fn cell_area(&self, layer: usize, cx: i64, cz: i64) -> u16 {
        let cell = self.layers[layer].cell;
        let centre = |c: i64| ((c as f64 + 0.5) * cell).floor() as i64;
        self.area_at(centre(cx), centre(cz))
    }

    /// The dart-throwing survivors of every area with roots in `rect`. Each
    /// area throws with its own ecology stream over the candidates whose cell
    /// centre it owns; the kernel evaluates its own halo, so the result is
    /// the global set cut to `rect` for any `rect`.
    fn darts(&self, layer: usize, rect: ScatterRect) -> Vec<Raw> {
        let info = &self.layers[layer];
        let candidates = f64::from(info.dart.candidates_per_cell);
        // Keep probability per unit density: a cell's area in m² over its
        // candidates, so the kept candidates have the ecological density.
        let per_density = (info.cell / 100.0) * (info.cell / 100.0) / candidates;
        let mut raws = Vec::new();
        for (&area, bounds) in &self.area_bounds {
            let Some(clip) = bounds.intersect(&rect) else {
                continue;
            };
            let (ecology, _) = self.streams_of(layer, area);
            let keep = |p: [f64; 2]| {
                let (x, z) = (p[0].floor() as i64, p[1].floor() as i64);
                let (cx, cz) = (
                    (p[0] / info.cell).floor() as i64,
                    (p[1] / info.cell).floor() as i64,
                );
                if !self.in_window(x, z) || self.cell_area(layer, cx, cz) != area {
                    return 0.0;
                }
                self.bilinear(&self.density_fields[layer], x, z) * per_density
            };
            let block = info.block;
            for bz in clip.min[1].div_euclid(block)..=(clip.max[1] - 1).div_euclid(block) {
                for bx in clip.min[0].div_euclid(block)..=(clip.max[0] - 1).div_euclid(block) {
                    let Some(part) = clip.intersect(&ScatterRect {
                        min: [bx * block, bz * block],
                        max: [(bx + 1) * block, (bz + 1) * block],
                    }) else {
                        continue;
                    };
                    let window = Window::new(
                        [part.min[0] as f64, part.min[1] as f64],
                        [part.max[0] as f64, part.max[1] as f64],
                    );
                    let thrown = priority_dart_throwing(ecology, window, &info.dart, keep)
                        .expect("validated dart-throwing parameters and block size");
                    for point in thrown.points {
                        let (cx, cz) = (i64::from(point.id.cell[0]), i64::from(point.id.cell[1]));
                        let (x, z) = (
                            point.position[0].floor() as i64,
                            point.position[1].floor() as i64,
                        );
                        // Exact ownership even where the callback's floor
                        // and the kernel's cell disagree by rounding.
                        if self.cell_area(layer, cx, cz) != area {
                            continue;
                        }
                        let mut raw = Raw {
                            area,
                            cx,
                            cz,
                            k: point.id.k,
                            x,
                            z,
                            species: 0,
                            priority: 0,
                        };
                        let densities = self.densities(layer, x, z);
                        let total: f64 = densities.iter().sum();
                        if total <= 0.0 {
                            continue;
                        }
                        let mut pick = unit(raw.hash(ecology, SALT_SPECIES)) * total;
                        raw.species = densities.len() - 1;
                        for (index, density) in densities.iter().enumerate() {
                            if pick < *density {
                                raw.species = index;
                                break;
                            }
                            pick -= density;
                        }
                        if densities[raw.species] <= 0.0 {
                            let Some(last) = densities.iter().rposition(|d| *d > 0.0) else {
                                continue;
                            };
                            raw.species = last;
                        }
                        raw.priority = raw.hash(ecology, SALT_PRIORITY);
                        raws.push(raw);
                    }
                }
            }
        }
        raws
    }

    /// The final placements of one layer with roots in `rect`, at full detail.
    /// `earlier` holds the final placements of the layers this one keeps
    /// clear of, at least within their clearance of `rect`.
    fn layer_placements(
        &self,
        layer: usize,
        rect: ScatterRect,
        earlier: &[Placement],
    ) -> Vec<Placement> {
        let info = &self.layers[layer];
        // Spacing context: every dart within one reach of `rect`.
        let raws = self.darts(layer, rect.grow(info.reach));
        let bucket = info.reach.max(1);
        let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::with_capacity(raws.len());
        for (index, raw) in raws.iter().enumerate() {
            grid.entry((raw.x.div_euclid(bucket), raw.z.div_euclid(bucket)))
                .or_default()
                .push(index);
        }
        let accepted: Vec<&Placement> = self
            .accepted
            .iter()
            .filter(|p| {
                let grown = rect.grow(info.reach + info.clearance + 2 * info.max_footprint);
                grown.contains(p.position[0], p.position[2])
            })
            .collect();

        let mut placements = Vec::new();
        for raw in raws.iter().filter(|raw| rect.contains(raw.x, raw.z)) {
            // Matérn II across areas and spacings: within one area the kernel
            // already keeps the smallest spacing.
            let spacing = info.species[raw.species].spacing;
            let (bx, bz) = (raw.x.div_euclid(bucket), raw.z.div_euclid(bucket));
            let suppressed = (bz - 1..=bz + 1).any(|gz| {
                (bx - 1..=bx + 1).any(|gx| {
                    grid.get(&(gx, gz)).into_iter().flatten().any(|&other| {
                        let other = &raws[other];
                        let limit = spacing.max(info.species[other.species].spacing);
                        let (dx, dz) = (other.x - raw.x, other.z - raw.z);
                        dx * dx + dz * dz < limit * limit && other.beats(raw)
                    })
                })
            });
            if suppressed {
                continue;
            }
            let placement = self.place(layer, raw);
            if self.excluded(layer, raw, &placement, earlier, &accepted) {
                continue;
            }
            placements.push(placement);
        }
        placements.extend(
            self.accepted
                .iter()
                .filter(|p| self.settings.layers[layer].id == p.layer)
                .filter(|p| rect.contains(p.position[0], p.position[2]))
                .cloned(),
        );
        placements
    }

    /// The guide filters: they only ever remove a placement.
    fn excluded(
        &self,
        layer: usize,
        raw: &Raw,
        placement: &Placement,
        earlier: &[Placement],
        accepted: &[&Placement],
    ) -> bool {
        let settings = &self.settings.layers[layer];
        let info = &self.layers[layer];
        let (x, z) = (placement.position[0], placement.position[2]);
        let footprint = i64::from(placement.footprint);
        let tested = self.footprint_for(placement);
        if self.on_exact(layer, x, z, tested)
            || self.on_water(x, z, tested)
            || self.guides.on_settlement(x, z, footprint)
        {
            return true;
        }
        // Blend: survive with the local weight, from the scatter stream.
        let weight = info
            .exact
            .iter()
            .map(|g| self.source_bilinear(&self.weight[*g as usize], x, z))
            .fold(1.0f64, f64::min);
        let (_, scatter) = self.streams_of(layer, raw.area);
        if weight < 1.0 && unit(raw.hash(scatter, SALT_BLEND)) >= weight {
            return true;
        }
        let road = metres_cm(settings.road_clearance) + footprint;
        let river = metres_cm(settings.river_clearance) + footprint;
        if self.corridor_hit(x, z, road, river) {
            return true;
        }
        let point = metres_cm(settings.point_clearance) + footprint;
        if self.guides.points.iter().any(|p| {
            let (dx, dz) = (p.at[0] - x, p.at[1] - z);
            dx * dx + dz * dz < point * point
        }) {
            return true;
        }
        let spacing = metres_cm(
            settings.species[self.species_index(layer, &placement.species)]
                .spacing
                .unwrap_or(settings.spacing),
        );
        for other in accepted {
            if other.id == placement.id {
                return true;
            }
            let (dx, dz) = (other.position[0] - x, other.position[2] - z);
            let limit = if other.layer == placement.layer {
                spacing.max(self.accepted_spacing(other))
            } else if self.clears(layer, &other.layer) {
                info.clearance + footprint + i64::from(other.footprint)
            } else {
                0
            };
            if dx * dx + dz * dz < limit * limit {
                return true;
            }
        }
        earlier.iter().any(|other| {
            let limit = info.clearance + footprint + i64::from(other.footprint);
            let (dx, dz) = (other.position[0] - x, other.position[2] - z);
            dx * dx + dz * dz < limit * limit
        })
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

    /// The placement of a raw candidate: root height, yaw, scale, asset and
    /// LOD from the scatter stream.
    fn place(&self, layer: usize, raw: &Raw) -> Placement {
        let settings = &self.settings.layers[layer];
        let species = &settings.species[raw.species];
        let (cx, cz, k) = (raw.cx, raw.cz, raw.k);
        let (_, scatter) = self.streams_of(layer, raw.area);
        let pick = |salt| unit(raw.hash(scatter, salt));
        let lerp = |[a, b]: [f64; 2], t: f64| a + (b - a) * t;
        let horizontal = lerp(species.scale, pick(SALT_SCALE));
        let vertical = horizontal * lerp(species.stretch, pick(SALT_STRETCH));
        let thousandths = |s: f64| (s * 1000.0).round().max(1.0) as u32;
        let asset =
            &species.assets[(raw.hash(scatter, SALT_ASSET) % species.assets.len() as u64) as usize];
        let lod = if settings.lod_levels > 1 {
            (pick(SALT_LOD) * f64::from(settings.lod_levels)).floor() as u8
        } else {
            0
        };
        Placement {
            id: format!("{}:{cx}:{cz}:{k}", settings.id),
            layer: settings.id.clone(),
            species: species.id.clone(),
            asset: asset.clone(),
            kind: settings.kind,
            origin: PlacementOrigin::Generated,
            position: [
                raw.x,
                (self.height_mm(raw.x, raw.z) / 10.0).round() as i64,
                raw.z,
            ],
            yaw: (raw.hash(scatter, SALT_YAW) >> 48) as u16,
            scale: [
                thousandths(horizontal),
                thousandths(vertical),
                thousandths(horizontal),
            ],
            footprint: (species.footprint * horizontal * 100.0).round() as u32,
            collision: species.collision,
            lod: lod.min(settings.lod_levels - 1),
        }
    }

    /// Every placement with its root in `rect`, at LOD `lod` and coarser
    /// (`u8::MAX` for full detail), in canonical order. Any tiling of a
    /// window, in any order, at any LOD, yields subsets of the same records.
    pub fn generate(&self, rect: ScatterRect, lod: u8) -> Vec<Placement> {
        // Each layer once, over `rect` grown by the context later layers
        // need of it for their clearances.
        let count = self.layers.len();
        let mut grow = vec![0i64; count];
        for layer in (0..count).rev() {
            let info = &self.layers[layer];
            for &other in &info.clear_of {
                let reach = grow[layer]
                    + info.clearance
                    + info.max_footprint
                    + self.layers[other].max_footprint;
                grow[other] = grow[other].max(reach);
            }
        }
        let mut layers: Vec<Vec<Placement>> = Vec::with_capacity(count);
        for layer in 0..count {
            let earlier: Vec<Placement> = self.layers[layer]
                .clear_of
                .iter()
                .flat_map(|&other| layers[other].iter().cloned())
                .collect();
            layers.push(self.layer_placements(layer, rect.grow(grow[layer]), &earlier));
        }
        let mut placements: Vec<Placement> = layers
            .into_iter()
            .flatten()
            .filter(|p| p.lod <= lod && rect.contains(p.position[0], p.position[2]))
            .collect();
        sort_placements(&mut placements, &self.settings);
        placements
    }

    /// The runtime grass coverage over the whole ground lattice. Pointwise
    /// over the shared context, so any tile of it is the same bytes.
    pub fn grass(&self) -> GrassCoverage {
        let (values, _) = self.grass_values();
        GrassCoverage {
            lattice: self.ground.lattice,
            coverage: values.iter().map(|v| quantize(*v)).collect(),
        }
    }

    /// The grass coverage split between `GrassSettings::species` (#137): at
    /// every sample each species takes its weight times its responses (its
    /// `sun` the exposure under the canopy) over the sum of all of them. Empty
    /// without grass species. Pointwise like `grass`, so tile-invariant.
    pub fn grass_species(&self) -> Vec<GrassSpeciesCoverage> {
        let species = &self.settings.grass.species;
        if species.is_empty() {
            return Vec::new();
        }
        let l = self.ground.lattice;
        let (values, canopy) = self.grass_values();
        let shares = self.grass_shares(&values, &canopy);
        species
            .iter()
            .zip(shares)
            .map(|(s, values)| GrassSpeciesCoverage {
                id: s.id.clone(),
                coverage: GrassCoverage {
                    lattice: l,
                    coverage: values.iter().map(|v| quantize(*v)).collect(),
                },
            })
            .collect()
    }

    /// Each grass species' coverage before quantization (`grass_species`),
    /// from the total coverage and the canopy shade per sample.
    fn grass_shares(&self, values: &[f64], canopy: &[f32]) -> Vec<Vec<f64>> {
        let species = &self.settings.grass.species;
        let mut out: Vec<Vec<f64>> = vec![Vec::with_capacity(values.len()); species.len()];
        let mut responses = vec![0.0f64; species.len()];
        for (i, &total) in values.iter().enumerate() {
            let elevation = f64::from(self.ground.heights[i]) / 1000.0;
            let shade = canopy.get(i).map_or(0.0, |s| f64::from(*s));
            let sun = f64::from(self.sun[i]) * (1.0 - shade);
            let mut sum = 0.0;
            for (k, s) in species.iter().enumerate() {
                responses[k] = s.weight
                    * s.elevation.response(elevation)
                    * s.slope.response(f64::from(self.slope[i]))
                    * s.moisture.response(f64::from(self.moisture[i]))
                    * s.water_distance.response(f64::from(self.water_distance[i]))
                    * s.sun.response(sun)
                    * s.soil.response(f64::from(self.soil[i]));
                sum += responses[k];
            }
            for (k, column) in out.iter_mut().enumerate() {
                column.push(if sum > 0.0 {
                    total * responses[k] / sum
                } else {
                    0.0
                });
            }
        }
        out
    }

    /// Each scatter species' coverage (`GrassSettings::scatter`, #173): its
    /// `coverage` times its responses (elevation, slope, moisture, water
    /// distance, the shaded sun, soil and the canopy's shade), times its grass
    /// species' coverage when it names one. None where the grass is excluded
    /// (water, settlements, exactly protected ground). Empty without scatter
    /// species. Pointwise like `grass`, so tile-invariant.
    pub fn scatter_species(&self) -> Vec<ScatterSpeciesCoverage> {
        let scatter = &self.settings.grass.scatter;
        if scatter.is_empty() {
            return Vec::new();
        }
        let l = self.ground.lattice;
        let (values, canopy) = self.grass_values();
        let shares = if scatter.iter().any(|s| s.grass.is_some()) {
            self.grass_shares(&values, &canopy)
        } else {
            Vec::new()
        };
        let columns = l.columns as usize;
        scatter
            .iter()
            .map(|s| {
                let grass = s
                    .grass
                    .as_deref()
                    .and_then(|id| self.settings.grass.species.iter().position(|g| g.id == id));
                let coverage = (0..l.len())
                    .map(|i| {
                        let (c, r) = ((i % columns) as i64, (i / columns) as i64);
                        if self.bare(l.x(c), l.z(r), i) {
                            return 0;
                        }
                        let elevation = f64::from(self.ground.heights[i]) / 1000.0;
                        let shade = canopy.get(i).map_or(0.0, |v| f64::from(*v));
                        let sun = f64::from(self.sun[i]) * (1.0 - shade);
                        let among = grass.map_or(1.0, |g| shares[g][i]);
                        quantize(
                            s.coverage
                                * among
                                * s.elevation.response(elevation)
                                * s.slope.response(f64::from(self.slope[i]))
                                * s.moisture.response(f64::from(self.moisture[i]))
                                * s.water_distance.response(f64::from(self.water_distance[i]))
                                * s.sun.response(sun)
                                * s.soil.response(f64::from(self.soil[i]))
                                * s.canopy.response(shade),
                        )
                    })
                    .collect();
                ScatterSpeciesCoverage {
                    id: s.id.clone(),
                    channel: s.channel,
                    coverage: GrassCoverage {
                        lattice: l,
                        coverage,
                    },
                }
            })
            .collect()
    }

    /// The scatter species' coverage merged into render-engine's
    /// [`SCATTER_CHANNELS`] channels per sample (#173), its
    /// `GrassTile::scatter`: each channel the largest coverage of its species,
    /// 0 where none grows on it. Empty without scatter species.
    pub fn scatter_channels(&self) -> ScatterChannels {
        let lattice = self.ground.lattice;
        let species = self.scatter_species();
        if species.is_empty() {
            return ScatterChannels {
                lattice,
                channels: Vec::new(),
            };
        }
        let mut channels = vec![[0u8; SCATTER_CHANNELS]; lattice.len()];
        for s in &species {
            let k = usize::from(s.channel);
            for (sample, &v) in channels.iter_mut().zip(&s.coverage.coverage) {
                sample[k] = sample[k].max(v);
            }
        }
        ScatterChannels { lattice, channels }
    }

    /// Whether the ground at sample `i` (at `x`, `z`) grows neither grass nor
    /// scatter: water, a settlement or exactly protected ground.
    fn bare(&self, x: i64, z: i64, i: usize) -> bool {
        self.ground.water[i]
            || self.guides.on_settlement(x, z, 0)
            || [GuideLayer::Scatter, GuideLayer::Cosmetic]
                .iter()
                .any(|g| self.guides.protection(*g)[self.nearest_source(x, z)] == Protection::Exact)
    }

    /// The grass coverage before quantization, and the canopy shade per sample
    /// (empty without `GrassSettings::canopy`).
    fn grass_values(&self) -> (Vec<f64>, Vec<f32>) {
        let l = self.ground.lattice;
        let grass = &self.settings.grass;
        let canopy = self.canopy_shade();
        let seed = grass.seed.unwrap_or_else(|| {
            derive_seed(
                derive_seed(self.base_seed, "layer", "scatter"),
                "scatter-layer",
                "grass",
            )
        });
        let wavelength = (grass.patch * 100.0).max(1.0);
        let mut coverage = Vec::with_capacity(l.len());
        let obeyed = [GuideLayer::Scatter, GuideLayer::Cosmetic];
        for r in 0..i64::from(l.rows) {
            for c in 0..i64::from(l.columns) {
                let (x, z) = (l.x(c), l.z(r));
                let i = r as usize * l.columns as usize + c as usize;
                if self.bare(x, z, i) {
                    coverage.push(0.0);
                    continue;
                }
                let weight = obeyed
                    .iter()
                    .map(|g| self.source_bilinear(&self.weight[*g as usize], x, z))
                    .fold(1.0f64, f64::min);
                let guide = self
                    .grass_guide
                    .map_or(1.0, |f| self.source_bilinear(&self.guide_fields[f], x, z));
                let noise = value_noise(seed, x as f64 / wavelength, z as f64 / wavelength);
                let patch = 1.0 - grass.contrast * (1.0 - noise);
                let mut value = grass.slope.response(f64::from(self.slope[i]))
                    * grass.moisture.response(f64::from(self.moisture[i]))
                    * grass
                        .water_distance
                        .response(f64::from(self.water_distance[i]))
                    * guide
                    * weight
                    * patch;
                // #137: each term only when set, so the default keeps its bits.
                let shade = canopy.get(i).map_or(0.0, |s| f64::from(*s));
                if !canopy.is_empty() {
                    value *= 1.0 - shade;
                }
                if !grass.sun.is_unbounded() {
                    value *= grass.sun.response(f64::from(self.sun[i]) * (1.0 - shade));
                }
                if !grass.soil.is_unbounded() {
                    value *= grass.soil.response(f64::from(self.soil[i]));
                }
                coverage.push(value.clamp(0.0, 1.0));
            }
        }
        (coverage, canopy)
    }

    /// The canopy's shade per ground sample (#137): the crowns of the
    /// `GrassSettings::canopy` layers' final placements over the window.
    fn canopy_shade(&self) -> Vec<f32> {
        let Some(canopy) = &self.settings.grass.canopy else {
            return Vec::new();
        };
        let crowns: Vec<crate::ecology::Crown> = self
            .generate(self.window_rect(), u8::MAX)
            .into_iter()
            .filter(|p| canopy.layers.contains(&p.layer))
            .map(|p| crate::ecology::Crown {
                x: p.position[0],
                z: p.position[2],
                radius: canopy.radius * f64::from(p.scale[0]) / 1000.0,
            })
            .collect();
        let l = self.ground.lattice;
        crate::ecology::canopy_field(
            [l.x(0), l.z(0)],
            l.step,
            l.columns as usize,
            l.rows as usize,
            &crowns,
            canopy.shade,
            canopy.edge,
        )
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

    /// Counts every invariant by brute force over a spatial hash, independent
    /// of the generator's own neighbour logic.
    pub fn check(&self, placements: &[Placement]) -> ScatterChecks {
        let mut checks = ScatterChecks {
            placements: placements.len(),
            ..ScatterChecks::default()
        };
        let mut ids = BTreeSet::new();
        let bucket = 1_000i64;
        let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        for (index, p) in placements.iter().enumerate() {
            grid.entry((
                p.position[0].div_euclid(bucket),
                p.position[2].div_euclid(bucket),
            ))
            .or_default()
            .push(index);
        }
        for (index, p) in placements.iter().enumerate() {
            match p.kind {
                PlacementKind::Solid => checks.solids += 1,
                PlacementKind::Cosmetic => checks.cosmetic += 1,
            }
            if p.origin == PlacementOrigin::Accepted {
                checks.accepted += 1;
            }
            if !ids.insert(p.id.as_str()) {
                checks.duplicate_ids += 1;
            }
            if p.kind == PlacementKind::Solid && p.collision.is_none() {
                checks.solids_without_collision += 1;
            }
            let (x, z) = (p.position[0], p.position[2]);
            if !self.in_window(x, z) {
                checks.outside_window += 1;
                continue;
            }
            let Some(layer) = self.layer_index(&p.layer) else {
                continue;
            };
            if p.origin == PlacementOrigin::Accepted {
                continue;
            }
            let settings = &self.settings.layers[layer];
            let tested = self.footprint_for(p);
            let footprint = i64::from(p.footprint);
            if self.on_exact(layer, x, z, tested) || self.guides.on_settlement(x, z, footprint) {
                checks.protected_intrusions += 1;
            }
            let road = metres_cm(settings.road_clearance) + footprint;
            let river = metres_cm(settings.river_clearance) + footprint;
            if self.on_water(x, z, tested)
                || self.guides.corridors.iter().any(|c| {
                    let limit = c.half_width + if c.river { river } else { road };
                    limit > 0 && corridor_distance_sq(&c.points, x, z) < (limit * limit) as f64
                })
            {
                checks.corridor_intrusions += 1;
            }
            let point = metres_cm(settings.point_clearance) + footprint;
            if self.guides.points.iter().any(|q| {
                let (dx, dz) = (q.at[0] - x, q.at[1] - z);
                dx * dx + dz * dz < point * point
            }) {
                checks.point_intrusions += 1;
            }
            let spacing = self.accepted_spacing(p);
            let reach = (self.layers.iter().map(|l| l.reach).max().unwrap_or(0)
                + 2 * self
                    .layers
                    .iter()
                    .map(|l| l.max_footprint)
                    .max()
                    .unwrap_or(0)
                + self.layers.iter().map(|l| l.clearance).max().unwrap_or(0))
            .div_euclid(bucket)
                + 1;
            let (bx, bz) = (x.div_euclid(bucket), z.div_euclid(bucket));
            let mut spacing_hit = false;
            let mut clearance_hit = false;
            for gz in bz - reach..=bz + reach {
                for gx in bx - reach..=bx + reach {
                    for &other_index in grid.get(&(gx, gz)).into_iter().flatten() {
                        if other_index == index {
                            continue;
                        }
                        let q = &placements[other_index];
                        let (dx, dz) = (q.position[0] - x, q.position[2] - z);
                        let distance = dx * dx + dz * dz;
                        if q.layer == p.layer {
                            let limit = spacing.max(self.accepted_spacing(q));
                            if distance < limit * limit {
                                spacing_hit = true;
                            }
                        } else if self.clears(layer, &q.layer) {
                            let limit =
                                self.layers[layer].clearance + footprint + i64::from(q.footprint);
                            if distance < limit * limit {
                                clearance_hit = true;
                            }
                        }
                    }
                }
            }
            checks.spacing_violations += usize::from(spacing_hit);
            checks.clearance_violations += usize::from(clearance_hit);
        }
        let output: HashMap<&str, &Placement> =
            placements.iter().map(|p| (p.id.as_str(), p)).collect();
        checks.accepted_changed = self
            .accepted
            .iter()
            .filter(|a| self.in_window(a.position[0], a.position[2]))
            .filter(|a| output.get(a.id.as_str()) != Some(a))
            .count();
        checks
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

fn metres_cm(metres: f64) -> i64 {
    (metres * 100.0).round() as i64
}

/// Canonical order: by layer, then by ID.
pub fn sort_placements(placements: &mut [Placement], settings: &ScatterSettings) {
    let order: HashMap<&str, usize> = settings
        .layers
        .iter()
        .enumerate()
        .map(|(index, layer)| (layer.id.as_str(), index))
        .collect();
    placements.sort_by(|a, b| {
        (order.get(a.layer.as_str()), &a.id).cmp(&(order.get(b.layer.as_str()), &b.id))
    });
}

fn validate(settings: &ScatterSettings) -> Result<Vec<Layer>, ScatterError> {
    let error = |message: String| Err(ScatterError::Settings(message));
    if settings.version != SCATTER_SETTINGS_VERSION {
        return error(format!(
            "version {} is not {SCATTER_SETTINGS_VERSION}",
            settings.version
        ));
    }
    if !(0.0..=1.0).contains(&settings.blend_weight) {
        return error(format!(
            "blendWeight {} is not in [0, 1]",
            settings.blend_weight
        ));
    }
    if !(settings.moisture_area > 1.0 && settings.moisture_reach > 0.0) {
        return error("moistureArea must exceed 1 and moistureReach 0".into());
    }
    let grass = &settings.grass;
    for (name, band) in [
        ("grass.slope", grass.slope),
        ("grass.moisture", grass.moisture),
        ("grass.waterDistance", grass.water_distance),
        ("grass.sun", grass.sun),
        ("grass.soil", grass.soil),
    ] {
        band.validate(name).map_err(ScatterError::Settings)?;
    }
    if !(grass.patch > 0.0 && (0.0..=1.0).contains(&grass.contrast)) {
        return error("grass.patch must be positive and grass.contrast in [0, 1]".into());
    }
    let mut layers = Vec::new();
    let mut ids: Vec<&str> = Vec::new();
    for layer in &settings.layers {
        let name = &layer.id;
        if !valid_id(name) || ids.contains(&name.as_str()) {
            return error(format!("layer id {name:?} is invalid or repeated"));
        }
        if !((1..=64).contains(&layer.candidates) && (1..=64).contains(&layer.rounds)) {
            return error(format!("{name}: candidates and rounds must be in 1–64"));
        }
        if layer.species.is_empty() || layer.protection.is_empty() {
            return error(format!(
                "{name} needs species and at least one protection layer"
            ));
        }
        if layer.lod_levels == 0 || (layer.kind == PlacementKind::Solid && layer.lod_levels != 1) {
            return error(format!(
                "{name}: solids have one LOD level, cosmetics at least one"
            ));
        }
        let mut clear_of = Vec::new();
        for other in &layer.clear_of {
            match ids.iter().position(|id| id == other) {
                Some(index) => clear_of.push(index),
                None => return error(format!("{name} clears {other:?}, not an earlier layer")),
            }
        }
        let mut species_ids = BTreeSet::new();
        let mut info = Vec::new();
        let (mut reach, mut least, mut max_footprint) = (0, i64::MAX, 0);
        for species in &layer.species {
            let label = format!("{name}.{}", species.id);
            if !valid_id(&species.id) || !species_ids.insert(species.id.as_str()) {
                return error(format!("species {label:?} is invalid or repeated"));
            }
            if species.assets.is_empty() || species.assets.iter().any(String::is_empty) {
                return error(format!("{label} names no asset"));
            }
            if !(species.density.is_finite() && species.density >= 0.0) {
                return error(format!("{label}.density is {}", species.density));
            }
            for [a, b] in [species.scale, species.stretch] {
                if !(a.is_finite() && b.is_finite() && a > 0.0 && a <= b) {
                    return error(format!(
                        "{label}: scale ranges must be positive and ordered"
                    ));
                }
            }
            for (band_name, band) in [
                ("elevation", species.elevation),
                ("slope", species.slope),
                ("moisture", species.moisture),
                ("waterDistance", species.water_distance),
                ("sun", species.sun),
                ("soil", species.soil),
            ] {
                band.validate(&format!("{label}.{band_name}"))
                    .map_err(ScatterError::Settings)?;
            }
            for (rule, factor) in &species.guides {
                if !(factor.is_finite() && *factor >= 0.0) {
                    return error(format!("{label}: guide {rule} factor {factor}"));
                }
            }
            match (layer.kind, species.collision) {
                (PlacementKind::Solid, None) => {
                    return error(format!(
                        "{label} is a solid without collision: solids need the consumer's collision"
                    ));
                }
                (PlacementKind::Cosmetic, Some(_)) => {
                    return error(format!("{label} is cosmetic but names collision"));
                }
                _ => {}
            }
            let spacing = metres_to_cm(&label, species.spacing.unwrap_or(layer.spacing))?;
            let footprint = metres_to_cm(
                &format!("{label}.footprint"),
                species.footprint * species.scale[1],
            )?;
            if layer.kind == PlacementKind::Solid && spacing < 2 * footprint {
                return error(format!(
                    "{label}: spacing {spacing} cm is less than two footprints ({footprint} cm): solids would overlap"
                ));
            }
            if spacing < 10 {
                return error(format!("{label}: spacing must be at least 0.1 m"));
            }
            reach = reach.max(spacing);
            least = least.min(spacing);
            max_footprint = max_footprint.max(footprint);
            info.push(SpeciesInfo {
                spacing,
                guide_field: None,
            });
        }
        for value in [
            layer.clearance,
            layer.road_clearance,
            layer.river_clearance,
            layer.point_clearance,
        ] {
            metres_to_cm(&format!("{name} clearance"), value)?;
        }
        ids.push(name);
        let radius = least + ROUNDING_MARGIN;
        layers.push(Layer {
            dart: DartThrowing {
                radius: radius as f64,
                candidates_per_cell: layer.candidates,
                rounds: layer.rounds,
            },
            cell: radius as f64 * std::f64::consts::FRAC_1_SQRT_2,
            block: BLOCK_RADII * radius,
            reach,
            max_footprint,
            clear_of,
            clearance: metres_cm(layer.clearance),
            exact: layer.protection.clone(),
            species: info,
        });
    }
    // #137: the sun, the canopy and the grass species.
    let [sx, sy, sz] = settings.sun;
    if !(sx.is_finite() && sy.is_finite() && sz.is_finite() && sy > 0.0) {
        return error(format!(
            "sun {:?} must be finite with a positive y",
            settings.sun
        ));
    }
    if !(settings.sun_reach.is_finite() && settings.sun_reach >= 0.0) {
        return error(format!(
            "sunReach {} must be finite and not negative",
            settings.sun_reach
        ));
    }
    if !(settings.soil_scale.is_finite() && settings.soil_scale > 0.0) {
        return error(format!(
            "soilScale {} must be positive",
            settings.soil_scale
        ));
    }
    if let Some(canopy) = &grass.canopy {
        if canopy.layers.is_empty() {
            return error("grass.canopy names no layer".into());
        }
        for name in &canopy.layers {
            let known = settings
                .layers
                .iter()
                .any(|l| &l.id == name && l.kind == PlacementKind::Solid);
            if !known {
                return error(format!("grass.canopy layer {name:?} is not a solid layer"));
            }
        }
        if !(canopy.radius.is_finite() && canopy.radius > 0.0)
            || !(0.0..=1.0).contains(&canopy.shade)
            || !(0.0..=1.0).contains(&canopy.edge)
        {
            return error("grass.canopy: radius must be positive, shade and edge in [0, 1]".into());
        }
    }
    let mut grass_ids = BTreeSet::new();
    for s in &grass.species {
        let label = format!("grass.species.{}", s.id);
        if !valid_id(&s.id) || !grass_ids.insert(s.id.as_str()) {
            return error(format!("{label:?} is invalid or repeated"));
        }
        if !(s.weight.is_finite() && s.weight >= 0.0) {
            return error(format!("{label}.weight is {}", s.weight));
        }
        for (name, band) in [
            ("elevation", s.elevation),
            ("slope", s.slope),
            ("moisture", s.moisture),
            ("waterDistance", s.water_distance),
            ("sun", s.sun),
            ("soil", s.soil),
        ] {
            band.validate(&format!("{label}.{name}"))
                .map_err(ScatterError::Settings)?;
        }
    }
    // #173: the scatter species.
    let mut scatter_ids = BTreeSet::new();
    for s in &grass.scatter {
        let label = format!("grass.scatter.{}", s.id);
        if !valid_id(&s.id) || !scatter_ids.insert(s.id.as_str()) {
            return error(format!("{label:?} is invalid or repeated"));
        }
        if usize::from(s.channel) >= SCATTER_CHANNELS {
            return error(format!(
                "{label}.channel {} is not below {SCATTER_CHANNELS}",
                s.channel
            ));
        }
        if !(0.0..=1.0).contains(&s.coverage) {
            return error(format!("{label}.coverage {} is not in [0, 1]", s.coverage));
        }
        if let Some(id) = &s.grass
            && !grass_ids.contains(id.as_str())
        {
            return error(format!("{label}.grass {id:?} is not a grass species"));
        }
        for (name, band) in [
            ("elevation", s.elevation),
            ("slope", s.slope),
            ("moisture", s.moisture),
            ("waterDistance", s.water_distance),
            ("sun", s.sun),
            ("soil", s.soil),
            ("canopy", s.canopy),
        ] {
            band.validate(&format!("{label}.{name}"))
                .map_err(ScatterError::Settings)?;
        }
    }
    Ok(layers)
}

fn hash_settings(hash: &mut StableHash, settings: &ScatterSettings) {
    let f = |hash: &mut StableHash, value: f64| hash.bytes(&value.to_bits().to_le_bytes());
    let band = |hash: &mut StableHash, band: &Band| {
        for side in [band.rise, band.fall] {
            match side {
                None => hash.bytes(&[0]),
                Some([a, b]) => {
                    hash.bytes(&[1]);
                    hash.bytes(&a.to_bits().to_le_bytes());
                    hash.bytes(&b.to_bits().to_le_bytes());
                }
            }
        }
    };
    let guides = |hash: &mut StableHash, guides: &BTreeMap<String, f64>| {
        hash.u32(guides.len() as u32);
        for (name, factor) in guides {
            hash.str(name);
            hash.bytes(&factor.to_bits().to_le_bytes());
        }
    };
    hash.u32(settings.version);
    hash.u32(settings.seed.map_or(0, |_| 1));
    hash.u64(settings.seed.unwrap_or(0));
    for value in [
        settings.blend_weight,
        settings.moisture_area,
        settings.moisture_reach,
    ] {
        f(hash, value);
    }
    hash.u32(settings.moisture_blur);
    hash.u32(settings.layers.len() as u32);
    for layer in &settings.layers {
        hash.str(&layer.id);
        hash.bytes(&[layer.kind as u8, layer.lod_levels]);
        hash.u32(layer.candidates);
        hash.u32(layer.rounds);
        for value in [
            layer.spacing,
            layer.clearance,
            layer.road_clearance,
            layer.river_clearance,
            layer.point_clearance,
        ] {
            f(hash, value);
        }
        hash.bytes(
            &layer
                .protection
                .iter()
                .map(|g| *g as u8)
                .collect::<Vec<_>>(),
        );
        hash.u32(layer.clear_of.len() as u32);
        for other in &layer.clear_of {
            hash.str(other);
        }
        hash.u32(layer.seed.map_or(0, |_| 1));
        hash.u64(layer.seed.unwrap_or(0));
        hash.u32(layer.species.len() as u32);
        for species in &layer.species {
            hash.str(&species.id);
            hash.u32(species.assets.len() as u32);
            for asset in &species.assets {
                hash.str(asset);
            }
            for value in [
                species.density,
                species.scale[0],
                species.scale[1],
                species.stretch[0],
                species.stretch[1],
                species.footprint,
                species.spacing.unwrap_or(-1.0),
            ] {
                f(hash, value);
            }
            for b in [
                &species.elevation,
                &species.slope,
                &species.moisture,
                &species.water_distance,
            ] {
                band(hash, b);
            }
            // #137: only when set, so existing fingerprints keep their bits.
            for (name, b) in [("sun", &species.sun), ("soil", &species.soil)] {
                if !b.is_unbounded() {
                    hash.str(name);
                    band(hash, b);
                }
            }
            guides(hash, &species.guides);
            hash.bytes(&[species.collision.map_or(0, |c| c as u8 + 1)]);
        }
    }
    if !is_default_soil_scale(&settings.soil_scale) {
        hash.str("soilScale");
        f(hash, settings.soil_scale);
    }
    if !is_default_sun(&settings.sun) || !is_default_sun_reach(&settings.sun_reach) {
        hash.str("sun");
        for value in settings.sun {
            f(hash, value);
        }
        f(hash, settings.sun_reach);
    }
    let grass = &settings.grass;
    for b in [&grass.slope, &grass.moisture, &grass.water_distance] {
        band(hash, b);
    }
    guides(hash, &grass.guides);
    f(hash, grass.patch);
    f(hash, grass.contrast);
    hash.u32(grass.seed.map_or(0, |_| 1));
    hash.u64(grass.seed.unwrap_or(0));
    for (name, b) in [("sun", &grass.sun), ("soil", &grass.soil)] {
        if !b.is_unbounded() {
            hash.str(name);
            band(hash, b);
        }
    }
    if let Some(canopy) = &grass.canopy {
        hash.str("canopy");
        hash.u32(canopy.layers.len() as u32);
        for layer in &canopy.layers {
            hash.str(layer);
        }
        for value in [canopy.radius, canopy.shade, canopy.edge] {
            f(hash, value);
        }
    }
    if !grass.species.is_empty() {
        hash.str("species");
        hash.u32(grass.species.len() as u32);
        for s in &grass.species {
            hash.str(&s.id);
            f(hash, s.weight);
            for b in [
                &s.elevation,
                &s.slope,
                &s.moisture,
                &s.water_distance,
                &s.sun,
                &s.soil,
            ] {
                band(hash, b);
            }
        }
    }
    if !grass.scatter.is_empty() {
        hash.str("scatter");
        hash.u32(grass.scatter.len() as u32);
        for s in &grass.scatter {
            hash.str(&s.id);
            hash.u32(u32::from(s.channel));
            f(hash, s.coverage);
            hash.str(s.grass.as_deref().unwrap_or(""));
            for b in [
                &s.elevation,
                &s.slope,
                &s.moisture,
                &s.water_distance,
                &s.sun,
                &s.soil,
                &s.canopy,
            ] {
                band(hash, b);
            }
        }
    }
}

/// Bilinear interpolation of a row-major grid at fractional `(fx, fz)`,
/// clamped to the grid.
fn bilinear_grid<T>(
    values: &[T],
    columns: usize,
    rows: usize,
    fx: f64,
    fz: f64,
    read: impl Fn(&T) -> f64,
) -> f64 {
    let fx = fx.clamp(0.0, (columns - 1) as f64);
    let fz = fz.clamp(0.0, (rows - 1) as f64);
    let (c0, r0) = (fx.floor() as usize, fz.floor() as usize);
    let (c1, r1) = ((c0 + 1).min(columns - 1), (r0 + 1).min(rows - 1));
    let (tx, tz) = (fx - c0 as f64, fz - r0 as f64);
    let at = |c: usize, r: usize| read(&values[r * columns + c]);
    let top = at(c0, r0) + (at(c1, r0) - at(c0, r0)) * tx;
    let bottom = at(c0, r1) + (at(c1, r1) - at(c0, r1)) * tx;
    top + (bottom - top) * tz
}

/// Separable box blur of radius `radius`, clamped at the edges.
fn box_blur(values: &[f64], columns: usize, rows: usize, radius: usize) -> Vec<f64> {
    if radius == 0 {
        return values.to_vec();
    }
    let pass = |input: &[f64], horizontal: bool| -> Vec<f64> {
        let mut output = vec![0.0; input.len()];
        let (outer, inner) = if horizontal {
            (rows, columns)
        } else {
            (columns, rows)
        };
        for o in 0..outer {
            let index = |i: usize| {
                if horizontal {
                    o * columns + i
                } else {
                    i * columns + o
                }
            };
            for i in 0..inner {
                let (a, b) = (i.saturating_sub(radius), (i + radius).min(inner - 1));
                let sum: f64 = (a..=b).map(|k| input[index(k)]).sum();
                output[index(i)] = sum / (b - a + 1) as f64;
            }
        }
        output
    };
    pass(&pass(values, true), false)
}

/// Squared distance, in square centimetres, from a point to a polyline.
fn corridor_distance_sq(points: &[[i64; 2]], x: i64, z: i64) -> f64 {
    let (x, z) = (x as f64, z as f64);
    let mut best = f64::INFINITY;
    if points.len() == 1 {
        let (dx, dz) = (points[0][0] as f64 - x, points[0][1] as f64 - z);
        return dx * dx + dz * dz;
    }
    for pair in points.windows(2) {
        let (ax, az) = (pair[0][0] as f64, pair[0][1] as f64);
        let (bx, bz) = (pair[1][0] as f64, pair[1][1] as f64);
        let (vx, vz) = (bx - ax, bz - az);
        let length = vx * vx + vz * vz;
        let t = if length > 0.0 {
            (((x - ax) * vx + (z - az) * vz) / length).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (dx, dz) = (ax + vx * t - x, az + vz * t - z);
        best = best.min(dx * dx + dz * dz);
    }
    best
}

/// Smooth value noise in [0, 1) on the integer lattice of `key`.
fn value_noise(key: u64, x: f64, z: f64) -> f64 {
    value2(&Lattice::new(key), x, z) * 0.5 + 0.5
}

/// A coverage value 0–1 as UNORM8.
fn quantize(value: f64) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}
