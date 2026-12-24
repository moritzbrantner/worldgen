//! What a scatter run is asked for: layers, species, their ecological responses and the grass,
//! with the defaults, their validation into centimetres and the hash that names them.

use std::collections::{BTreeMap, BTreeSet};

use point_process_kernels::DartThrowing;
use serde::{Deserialize, Serialize};

use super::{BLOCK_RADII, Layer, ROUNDING_MARGIN, ScatterError, SpeciesInfo};
use crate::seeds::StableHash;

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

pub(super) fn metres_cm(metres: f64) -> i64 {
    (metres * 100.0).round() as i64
}

pub(super) fn validate(settings: &ScatterSettings) -> Result<Vec<Layer>, ScatterError> {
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

pub(super) fn hash_settings(hash: &mut StableHash, settings: &ScatterSettings) {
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
