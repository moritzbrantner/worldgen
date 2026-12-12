//! Constraint-preserving multiscale erosion and drainage (#91).
//!
//! [`ErosionWorkbench`] refines an amplified terrain (#88) with an offline,
//! deterministic erosion bake over the whole window, which is the bounded
//! catchment. See `docs/erosion.md` for the contract; in short:
//!
//! - **Shared context.** Per-sample erosion permission (the fixture's erosion
//!   layer, the height layer's preserved samples, water and the window's
//!   boundary ring), the water mask, and the hardness, erodibility and talus
//!   fields are computed once over the whole window.
//! - **Catchment stage (nonlocal).** Drainage is routed with priority-flood
//!   over the window, outlets being the boundary ring and the authored water.
//!   A stream-power incision pass (implicit, after Braun & Willett 2013) with
//!   sediment routing and capped deposition (after Yuan et al. 2019) runs
//!   first on the source lattice, whose change is upsampled, then on the
//!   target lattice. The drainage area of its result is persisted.
//! - **Local stage.** Thermal relaxation towards a slope- and
//!   hardness-dependent talus, never depositing on a persisted channel. It is
//!   a radius-one stencil, so a tile grown by a halo of `thermal_iterations`
//!   samples reproduces the whole-window stage exactly.
//! - **Finish (nonlocal).** The change is capped, scaled by the permission and
//!   quantized to millimetres. A fill-only priority-flood correction makes
//!   sure no sample drains worse than in the input: no new or deeper sink.
//!   Protected samples, the boundary ring and water never change, and a bake
//!   that would break any of that fails closed with its checks.
//! - **Determinism.** Integer heights in and out; between them `f64` with only
//!   `+ − × /`, `sqrt`, `floor` and `round`, stable orders and no
//!   transcendental function, so the output does not depend on a math library.

use std::{
    cmp::{Ordering, Reverse},
    collections::{BTreeMap, BinaryHeap},
};

use serde::{Deserialize, Serialize};

use crate::{
    amplify::{
        AmplifiedGrid, AmplifiedTerrain, CONSTRAINT_OVERRIDDEN, CONSTRAINT_PRESERVED,
        SampleLattice, SampleRect, SourceFinding, chebyshev_distance, smoothstep, value_noise,
    },
    derive_seed,
    imported::Protection,
    seeds::StableHash,
};

mod artifact;
pub use artifact::{ErodedArtifact, ErodedArtifactHeader};

/// Format of an eroded-terrain candidate.
pub const ERODED_FORMAT: &str = "worldgen.eroded-terrain";
/// Version of [`ERODED_FORMAT`].
pub const ERODED_VERSION: u32 = 1;
/// Revision of the erosion algorithm; any change to its output bumps it.
pub const EROSION_REVISION: u32 = 2;

/// Class bits 0–1: erosion may change the sample fully.
pub const EROSION_FREE: u8 = 0;
/// Class bits 0–1: erosion may change the sample, scaled by its permission.
pub const EROSION_WEIGHTED: u8 = 1;
/// Class bits 0–1: the sample keeps its input height.
pub const EROSION_PROTECTED: u8 = 2;
/// Class bit: authored water (a river corridor or a lake), an outlet.
pub const EROSION_WATER: u8 = 1 << 2;
/// Class bit: the window's boundary ring, an outlet shared with neighbours.
pub const EROSION_BOUNDARY: u8 = 1 << 3;
/// Class bit: drainage area at least [`ErosionSettings::channel_area`].
pub const EROSION_CHANNEL: u8 = 1 << 4;
/// Class bit: the height differs from the input.
pub const EROSION_CHANGED: u8 = 1 << 5;
/// Class bit: raised by the drainage correction.
pub const EROSION_CORRECTED: u8 = 1 << 6;
/// Flow direction of an outlet.
pub const FLOW_OUTLET: u8 = 0xff;

/// Flow directions: `D8[k]` is the `(column, row)` step of direction `k`.
pub const D8: [(i64, i64); 8] = [
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
    (0, -1),
    (1, -1),
];

const SQRT_2: f64 = std::f64::consts::SQRT_2;
/// Height added per step across flats in the routing surface, metres.
const ROUTING_EPSILON: f64 = 1e-6;
/// How far deposition stays below the lowest donor, metres.
const DEPOSIT_GAP: f64 = 1e-3;

/// Geology of one area: how easily it erodes and how steep it stands.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErosionProfile {
    /// Multiplier of [`ErosionSettings::erodibility`].
    pub erodibility: f64,
    /// Rock hardness; erodibility is divided by it and talus multiplied.
    pub hardness: f64,
    /// Steepest stable slope (rise over run) at hardness 1.
    pub talus: f64,
}

impl Default for ErosionProfile {
    fn default() -> Self {
        Self {
            erodibility: 1.0,
            hardness: 1.0,
            talus: 0.8,
        }
    }
}

/// Explicit per-area overrides of individual [`ErosionProfile`] properties.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErosionProfileOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub erodibility: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hardness: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub talus: Option<f64>,
}

impl ErosionProfileOverride {
    pub fn apply(self, base: ErosionProfile) -> ErosionProfile {
        ErosionProfile {
            erodibility: self.erodibility.unwrap_or(base.erodibility),
            hardness: self.hardness.unwrap_or(base.hardness),
            talus: self.talus.unwrap_or(base.talus),
        }
    }
}

/// Every setting of one bake. The defaults are the ones measured on Delving
/// Heights in `docs/erosion.md`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ErosionSettings {
    /// Base of the erosion layer's seed stream; by default the source's
    /// region seed. The layer seed is `derive_seed(base, "layer", "erosion")`.
    pub seed: Option<u64>,
    /// Target samples per coarse sample; 0 uses the amplification's
    /// subdivision (the source lattice), 1 runs a single scale.
    pub coarse_stride: u32,
    pub coarse_iterations: u32,
    pub fine_iterations: u32,
    /// Stream-power coefficient: incision `k · √A · S` per iteration (A in m²).
    pub erodibility: f64,
    /// Share of the sediment flux deposited per square metre of drainage area.
    pub deposition: f64,
    /// Caps of the total change, metres.
    pub max_incision: f64,
    pub max_deposition: f64,
    /// Pits in erodible ground are filled by up to this much, metres: shallower
    /// ones drain afterwards, deeper (authored) hollows stay, this much shallower.
    pub sink_fill: f64,
    /// Hardness gain per unit slope of the input (capped at slope 1.5).
    pub slope_hardening: f64,
    /// Relative hardness variation of the seeded strata noise, below 1.
    pub strata: f64,
    /// Wavelength of the strata noise, metres.
    pub strata_wavelength: f64,
    pub thermal_iterations: u32,
    /// Share of the excess slope moved per thermal iteration, at most 0.5.
    pub thermal_rate: f64,
    /// Hillslope creep: per thermal iteration, a sample's change since the
    /// input moves this share of the way to the mean change of its
    /// neighbours, at most 0.5. It widens carved channels into valleys and
    /// leaves relief the input already had as sharp as it was. Channels
    /// themselves keep their height, so their long profile and the drainage
    /// stay as carved. 0 (the default) leaves the stage as it was.
    pub hillslope_creep: f64,
    pub profile: ErosionProfile,
    pub area_profiles: BTreeMap<u16, ErosionProfileOverride>,
    /// Permission of erosion-`blend` samples.
    pub blend_weight: f64,
    /// Target samples over which permission ramps in away from protection.
    pub protection_ramp: u32,
    /// Drainage area of a channel, square metres.
    pub channel_area: f64,
}

impl Default for ErosionSettings {
    fn default() -> Self {
        Self {
            seed: None,
            coarse_stride: 0,
            coarse_iterations: 24,
            fine_iterations: 6,
            erodibility: 4e-4,
            deposition: 0.3,
            max_incision: 3.0,
            max_deposition: 1.5,
            sink_fill: 0.25,
            slope_hardening: 1.0,
            strata: 0.3,
            strata_wavelength: 24.0,
            thermal_iterations: 6,
            thermal_rate: 0.25,
            hillslope_creep: 0.0,
            profile: ErosionProfile::default(),
            area_profiles: BTreeMap::new(),
            blend_weight: 0.35,
            protection_ramp: 3,
            channel_area: 20_000.0,
        }
    }
}

/// Which surface a bake erodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InputSurface {
    /// The amplified terrain (#88).
    Amplified,
    /// The authored bilinear ground, unamplified: the baseline.
    Unamplified,
}

impl InputSurface {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Amplified => "amplified",
            Self::Unamplified => "unamplified",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ErosionError {
    Settings(String),
    /// The bake would break a hard constraint; nothing is produced.
    Invariants(Box<ErosionChecks>),
}

impl std::fmt::Display for ErosionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Settings(message) => write!(f, "invalid erosion settings: {message}"),
            Self::Invariants(checks) => write!(
                f,
                "erosion would break hard constraints: {} protected samples changed, \
                 {} new or deeper sinks, {} new uphill channel links",
                checks.protected_changed, checks.introduced_sinks, checks.introduced_uphill_links
            ),
        }
    }
}

impl std::error::Error for ErosionError {}

/// A depression the bake keeps (deeper than [`ErosionSettings::sink_fill`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeptDepression {
    /// World address of its deepest sample, centimetres.
    pub at: [i64; 2],
    pub samples: u64,
    pub max_depth_mm: i64,
    pub protected_samples: u64,
}

/// The invariants and measurements of one bake.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ErosionChecks {
    pub samples: u64,
    pub protected_samples: u64,
    /// Must be 0.
    pub protected_changed: u64,
    pub boundary_samples: u64,
    pub boundary_changed: u64,
    pub water_samples: u64,
    pub water_changed: u64,
    /// Road and river profile points inside the window, and how many of them
    /// see a different interpolated height.
    pub profile_points: u64,
    pub profile_points_changed: u64,
    /// Samples that cannot drain to an outlet without climbing, before and after.
    pub sinks_input: u64,
    pub sinks_output: u64,
    /// Depressions (8-connected sink samples) in the input, and how many were
    /// shallow enough (`sink_fill`) to be filled so they drain.
    pub depressions_input: u64,
    pub depressions_filled: u64,
    /// The largest kept (deeper) depressions, at most 16: authored hollows or
    /// protected pits the bake may not drain. Reported, never repaired.
    pub kept_depressions: Vec<KeptDepression>,
    pub max_sink_depth_input_mm: i64,
    pub max_sink_depth_output_mm: i64,
    /// Samples whose sink is new or deeper than in the input. Must be 0.
    pub introduced_sinks: u64,
    pub channel_samples_input: u64,
    pub channel_samples_output: u64,
    /// Output channel links that climb (only inside pre-existing sinks).
    pub uphill_channel_links: u64,
    /// Climbing output channel links from a sample that drained in the input.
    /// Must be 0.
    pub introduced_uphill_links: u64,
    /// Share of input channel samples with an output channel within one sample.
    pub channel_overlap: f64,
    /// Share of output channel samples with an input channel within one sample.
    pub channel_overlap_reverse: f64,
    /// Share of non-outlet samples whose flow direction changed.
    pub direction_changed: f64,
    pub changed_samples: u64,
    pub changed_over_10mm: u64,
    pub max_incision_mm: i64,
    pub max_deposition_mm: i64,
    pub mean_abs_change_mm: f64,
    pub rms_change_mm: f64,
    pub eroded_volume_m3: f64,
    pub deposited_volume_m3: f64,
    /// Samples the drainage correction raised, and by how much at most.
    pub corrected_samples: u64,
    pub max_correction_mm: i64,
}

impl ErosionChecks {
    /// Whether every hard constraint holds.
    pub fn holds(&self) -> bool {
        self.protected_changed == 0
            && self.boundary_changed == 0
            && self.water_changed == 0
            && self.introduced_sinks == 0
            && self.introduced_uphill_links == 0
    }
}

/// The persisted result of the nonlocal catchment stage: everything the local
/// stage and the tile export read.
#[derive(Debug, Clone, PartialEq)]
pub struct CatchmentStage {
    pub surface: InputSurface,
    /// Input heights, millimetres.
    pub input: Vec<i32>,
    /// Heights after the stream-power passes, metres.
    pub heights: Vec<f64>,
    /// Drainage area of `heights`, square metres.
    pub area: Vec<f64>,
    /// Sediment flux of the last fine iteration, cubic metres.
    pub sediment: Vec<f64>,
    /// Talus per sample (rise over run), from hardness and the input's slope.
    pub talus: Vec<f64>,
}

impl CatchmentStage {
    /// A stable hash of the persisted context.
    pub fn digest(&self) -> u64 {
        let mut hash = StableHash::new("worldgen.erosion-catchment.v1");
        hash.str(self.surface.name());
        for values in [&self.heights, &self.area, &self.talus] {
            for value in values.iter() {
                hash.bytes(&value.to_bits().to_le_bytes());
            }
        }
        hash.finish()
    }
}

/// One eroded candidate: a whole-window bake.
#[derive(Debug, Clone, PartialEq)]
pub struct ErodedTerrain {
    pub surface: InputSurface,
    pub lattice: SampleLattice,
    /// Input heights, millimetres, row-major.
    pub input: Vec<i32>,
    /// Output heights, millimetres, row-major.
    pub heights: Vec<i32>,
    /// Class byte per sample (`EROSION_*`).
    pub class: Vec<u8>,
    /// D8 flow direction per sample (index into [`D8`], or [`FLOW_OUTLET`]).
    pub direction: Vec<u8>,
    /// Drainage area of the output, square metres.
    pub area: Vec<f64>,
    /// Drainage area of the input, square metres.
    pub input_area: Vec<f64>,
    /// Sediment flux of the last fine iteration, cubic metres.
    pub sediment: Vec<f64>,
    /// Slope (rise over run) of the output.
    pub slope: Vec<f64>,
    pub checks: ErosionChecks,
    pub catchment_digest: u64,
}

/// A block cut from an [`ErodedTerrain`] for independent export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErodedTile {
    pub lattice: SampleLattice,
    pub heights: Vec<i32>,
    pub class: Vec<u8>,
    pub direction: Vec<u8>,
    /// Square metres, rounded and saturated to `u32`.
    pub area: Vec<u32>,
}

impl ErodedTerrain {
    pub fn index(&self, column: u32, row: u32) -> usize {
        row as usize * self.lattice.columns as usize + column as usize
    }

    /// The candidate body: heights as little-endian `i32` millimetres, then
    /// one class byte, one flow-direction byte and the drainage area as
    /// little-endian `u32` square metres per sample, each block row-major.
    pub fn body_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.heights.len() * 10);
        for height in &self.heights {
            bytes.extend_from_slice(&height.to_le_bytes());
        }
        bytes.extend_from_slice(&self.class);
        bytes.extend_from_slice(&self.direction);
        for area in &self.area {
            bytes.extend_from_slice(&area_u32(*area).to_le_bytes());
        }
        bytes
    }

    /// A stable hash of the lattice and the body.
    pub fn digest(&self) -> u64 {
        Self::artifact_digest(self.lattice, &self.body_bytes())
    }

    /// Digest for readers of the persisted whole-window body, without a second bake.
    pub fn artifact_digest(lattice: SampleLattice, body: &[u8]) -> u64 {
        let mut hash = StableHash::new("worldgen.eroded-output.v1");
        for value in [lattice.origin[0], lattice.origin[1], lattice.step] {
            hash.bytes(&value.to_le_bytes());
        }
        hash.u32(lattice.columns);
        hash.u32(lattice.rows);
        hash.bytes(body);
        hash.finish()
    }

    /// A block of the bake. Neighbouring tiles that overlap by one sample
    /// share it exactly: the bake is never re-eroded per tile.
    pub fn tile(&self, rect: SampleRect) -> ErodedTile {
        let mut tile = ErodedTile {
            lattice: SampleLattice {
                origin: [self.lattice.x(rect.column), self.lattice.z(rect.row)],
                step: self.lattice.step,
                columns: rect.columns,
                rows: rect.rows,
            },
            heights: Vec::new(),
            class: Vec::new(),
            direction: Vec::new(),
            area: Vec::new(),
        };
        for row in rect.row..rect.row + i64::from(rect.rows) {
            for column in rect.column..rect.column + i64::from(rect.columns) {
                let index = self.index(column as u32, row as u32);
                tile.heights.push(self.heights[index]);
                tile.class.push(self.class[index]);
                tile.direction.push(self.direction[index]);
                tile.area.push(area_u32(self.area[index]));
            }
        }
        tile
    }
}

fn area_u32(area: f64) -> u32 {
    area.round().min(f64::from(u32::MAX)) as u32
}

/// The candidate's JSON header, written beside [`ErodedTerrain::body_bytes`].
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ErodedHeader {
    pub format: &'static str,
    pub version: u32,
    pub revision: u32,
    pub surface: InputSurface,
    pub source: ErosionSource,
    /// Hash of every input: the amplified terrain, its grid, the surface and
    /// the settings.
    pub fingerprint: String,
    pub settings: ErosionSettings,
    pub erosion_seed: u64,
    pub coarse_stride: u32,
    pub lattice: SampleLattice,
    pub height_unit: &'static str,
    pub body_layout: &'static str,
    pub class_bits: &'static str,
    pub input_digest: String,
    pub catchment_digest: String,
    pub checks: ErosionChecks,
    /// Source inconsistencies carried through unchanged.
    pub findings: Vec<SourceFinding>,
    pub digest: String,
    pub body_bytes: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErosionSource {
    /// The producer's fingerprint of the geography fixture.
    pub fixture_fingerprint: String,
    pub content_revision: String,
    /// The amplified terrain's input fingerprint and its grid's digest.
    pub amplified_fingerprint: String,
    pub amplified_digest: String,
}

/// The local grid shape every pass works on.
#[derive(Debug, Clone, Copy)]
struct Shape {
    columns: usize,
    rows: usize,
    /// Metres.
    step: f64,
}

impl From<SampleLattice> for Shape {
    fn from(lattice: SampleLattice) -> Self {
        Shape {
            columns: lattice.columns as usize,
            rows: lattice.rows as usize,
            step: lattice.step as f64 / 100.0,
        }
    }
}

fn outlet_mask(class: &[u8]) -> Vec<bool> {
    class
        .iter()
        .map(|c| c & (EROSION_WATER | EROSION_BOUNDARY) != 0)
        .collect()
}

impl Shape {
    fn len(self) -> usize {
        self.columns * self.rows
    }

    /// `(neighbour, distance in metres, direction)` of every D8 neighbour.
    fn neighbours(self, index: usize) -> impl Iterator<Item = (usize, f64, u8)> {
        let (column, row) = ((index % self.columns) as i64, (index / self.columns) as i64);
        D8.iter()
            .enumerate()
            .filter_map(move |(direction, &(dc, dr))| {
                let (c, r) = (column + dc, row + dr);
                (c >= 0 && r >= 0 && c < self.columns as i64 && r < self.rows as i64).then(|| {
                    let distance = if dc != 0 && dr != 0 {
                        self.step * SQRT_2
                    } else {
                        self.step
                    };
                    (
                        r as usize * self.columns + c as usize,
                        distance,
                        direction as u8,
                    )
                })
            })
    }
}

/// Erodes an amplified terrain's whole window; see the module documentation.
#[derive(Debug, Clone)]
pub struct ErosionWorkbench<'a> {
    terrain: &'a AmplifiedTerrain,
    settings: ErosionSettings,
    lattice: SampleLattice,
    shape: Shape,
    stride: usize,
    seed: u64,
    amplified: Vec<i32>,
    unamplified: Vec<i32>,
    amplified_digest: u64,
    /// Permission class, water and boundary bits.
    class: Vec<u8>,
    permission: Vec<f64>,
    erodibility: Vec<f64>,
    hardness: Vec<f64>,
    talus: Vec<f64>,
    fingerprint: u64,
}

impl<'a> ErosionWorkbench<'a> {
    /// Computes the shared context for `grid`, which must be the terrain's
    /// whole window: erosion and drainage run over the whole catchment.
    pub fn new(
        terrain: &'a AmplifiedTerrain,
        grid: &AmplifiedGrid,
        settings: ErosionSettings,
    ) -> Result<Self, ErosionError> {
        validate(&settings)?;
        let lattice = terrain.lattice();
        if grid.lattice != lattice {
            return Err(ErosionError::Settings(
                "the bake needs the terrain's whole window: erosion and drainage are nonlocal"
                    .to_string(),
            ));
        }
        let subdivision = terrain.settings().subdivision as usize;
        let stride = match settings.coarse_stride {
            0 => subdivision,
            stride => stride as usize,
        };
        let shape = Shape::from(lattice);
        if shape.columns < 3 || shape.rows < 3 {
            return Err(ErosionError::Settings(
                "the window needs at least 3 × 3 samples".to_string(),
            ));
        }
        if !(shape.columns - 1).is_multiple_of(stride) || !(shape.rows - 1).is_multiple_of(stride) {
            return Err(ErosionError::Settings(format!(
                "coarse stride {stride} must divide the window's {} × {} cells",
                shape.columns - 1,
                shape.rows - 1
            )));
        }
        let geography = terrain.geography();
        let count = shape.len();
        let position = |index: usize| {
            (
                lattice.x((index % shape.columns) as i64),
                lattice.z((index / shape.columns) as i64),
            )
        };
        let unamplified: Vec<i32> = (0..count)
            .map(|index| {
                let (x, z) = position(index);
                terrain.ground_mm(x, z)
            })
            .collect();

        // Water: river corridors and lakes, from the source's profiles.
        let mut water = vec![false; count];
        for river in geography.rivers() {
            let half = i64::from(river.half_width);
            for pair in river.profile.windows(2) {
                let (a, b) = ((pair[0][1], pair[0][2]), (pair[1][1], pair[1][2]));
                mark_corridor(&mut water, lattice, shape, a, b, half);
            }
        }
        for lake in geography.lakes() {
            let [cx, cz] = lake.centre.map(i64::from);
            let [rx, rz] = lake.radii.map(i64::from);
            for (index, flag) in water.iter_mut().enumerate() {
                let (x, z) = position(index);
                let (u, v) = ((x - cx) as f64 / rx as f64, (z - cz) as f64 / rz as f64);
                if u * u + v * v <= 1.0 {
                    *flag = true;
                }
            }
        }

        // Permission: height locks win, then the erosion layer's class.
        let mut base = vec![0.0; count];
        let mut class = vec![0u8; count];
        for index in 0..count {
            let (column, row) = (index % shape.columns, index / shape.columns);
            let boundary =
                column == 0 || row == 0 || column + 1 == shape.columns || row + 1 == shape.rows;
            let height_class = grid.constraint[index] & 3;
            let erosion = match (grid.constraint[index] >> 2) & 3 {
                0 => Protection::Free,
                1 => Protection::Blend,
                _ => Protection::Exact,
            };
            let locked = height_class == CONSTRAINT_PRESERVED
                || height_class == CONSTRAINT_OVERRIDDEN
                || erosion == Protection::Exact
                || water[index]
                || boundary;
            base[index] = if locked {
                0.0
            } else if erosion == Protection::Blend {
                settings.blend_weight
            } else {
                1.0
            };
            class[index] =
                (u8::from(water[index]) * EROSION_WATER) | (u8::from(boundary) * EROSION_BOUNDARY);
        }
        let zero: Vec<bool> = base.iter().map(|value| *value <= 0.0).collect();
        let distance = chebyshev_distance(
            &zero,
            shape.columns,
            shape.rows,
            settings.protection_ramp + 2,
        );
        // Blend and free ground meet over the ramp too, not in source-sized
        // steps; no sample gets more than its own class allows.
        let smooth = box_blur(
            &base,
            shape.columns,
            shape.rows,
            settings.protection_ramp as usize,
        );
        let ramp_cells = f64::from(settings.protection_ramp + 1);
        let permission: Vec<f64> = (0..count)
            .map(|index| {
                if zero[index] {
                    0.0
                } else {
                    smooth[index].min(base[index])
                        * smoothstep((f64::from(distance[index]) / ramp_cells).min(1.0))
                }
            })
            .collect();
        for (index, value) in permission.iter().enumerate() {
            class[index] |= if *value <= 0.0 {
                EROSION_PROTECTED
            } else if *value < 1.0 {
                EROSION_WEIGHTED
            } else {
                EROSION_FREE
            };
        }

        // Geology: per-area profiles on the source grid, box-blurred so areas
        // meet without a step, interpolated to the target lattice.
        let window = geography.window();
        let (source_columns, source_rows) = (window.columns as usize, window.rows as usize);
        let profiles: Vec<ErosionProfile> = geography
            .areas()
            .iter()
            .map(|area| {
                settings
                    .area_profiles
                    .get(area)
                    .copied()
                    .unwrap_or_default()
                    .apply(settings.profile)
            })
            .collect();
        let field = |value: fn(&ErosionProfile) -> f64| {
            let values: Vec<f64> = profiles.iter().map(value).collect();
            let blurred = box_blur(&values, source_columns, source_rows, 2);
            upsample(&blurred, source_columns, source_rows, subdivision, shape)
        };
        let erodibility = field(|profile| profile.erodibility);
        let mut hardness = field(|profile| profile.hardness);
        let talus = field(|profile| profile.talus);
        let base_seed = settings.seed.or(geography.region_seed()).unwrap_or(0);
        let seed = derive_seed(base_seed, "layer", "erosion");
        let wavelength = settings.strata_wavelength * 100.0;
        for (index, value) in hardness.iter_mut().enumerate() {
            let (x, z) = position(index);
            let strata = value_noise(x as f64 / wavelength, z as f64 / wavelength, seed);
            *value *= 1.0 + settings.strata * strata;
        }

        let mut workbench = Self {
            terrain,
            settings,
            lattice,
            shape,
            stride,
            seed,
            amplified: grid.heights.clone(),
            unamplified,
            amplified_digest: grid.digest(),
            class,
            permission,
            erodibility,
            hardness,
            talus,
            fingerprint: 0,
        };
        workbench.fingerprint = workbench.compute_fingerprint();
        Ok(workbench)
    }

    pub fn settings(&self) -> &ErosionSettings {
        &self.settings
    }

    pub fn lattice(&self) -> SampleLattice {
        self.lattice
    }

    /// The erosion layer's seed.
    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// Target samples per coarse sample.
    pub fn coarse_stride(&self) -> u32 {
        self.stride as u32
    }

    /// Per-sample permission in `0..=1` (0: protected).
    pub fn permission(&self) -> &[f64] {
        &self.permission
    }

    /// Per-sample class bits of the shared context (permission, water, boundary).
    pub fn class(&self) -> &[u8] {
        &self.class
    }

    /// Input heights of a surface, millimetres.
    pub fn input(&self, surface: InputSurface) -> &[i32] {
        match surface {
            InputSurface::Amplified => &self.amplified,
            InputSurface::Unamplified => &self.unamplified,
        }
    }

    /// Hash of every input of a bake of `surface`.
    pub fn fingerprint(&self, surface: InputSurface) -> u64 {
        let mut hash = StableHash::new("worldgen.erosion-input.v1");
        hash.bytes(&self.fingerprint.to_le_bytes());
        hash.str(surface.name());
        hash.finish()
    }

    /// The whole bake: catchment stage, local stage over the whole window,
    /// finish.
    pub fn bake(&self, surface: InputSurface) -> Result<ErodedTerrain, ErosionError> {
        let stage = self.catchment(surface);
        let full = SampleRect {
            column: 0,
            row: 0,
            columns: self.lattice.columns,
            rows: self.lattice.rows,
        };
        let relaxed = self.relax(&stage, full, 0);
        self.finish(&stage, &relaxed)
    }

    /// The nonlocal stage: stream-power incision and deposition, coarse then
    /// fine, over the whole catchment.
    pub fn catchment(&self, surface: InputSurface) -> CatchmentStage {
        let shape = self.shape;
        let input = self.input(surface).to_vec();
        let heights: Vec<f64> = input.iter().map(|h| f64::from(*h) / 1000.0).collect();
        let slope = slopes(&heights, shape);
        let count = shape.len();
        let mut hardness = vec![0.0; count];
        let mut erodibility = vec![0.0; count];
        let mut talus = vec![0.0; count];
        for index in 0..count {
            hardness[index] = self.hardness[index]
                * (1.0 + self.settings.slope_hardening * slope[index].min(1.5));
            erodibility[index] =
                self.settings.erodibility * self.erodibility[index] / hardness[index];
            talus[index] = self.talus[index] * hardness[index];
        }
        let erodible: Vec<bool> = self.permission.iter().map(|p| *p > 0.0).collect();
        let outlet: Vec<bool> = outlet_mask(&self.class);

        let mut fine = heights.clone();
        if self.stride > 1 && self.settings.coarse_iterations > 0 {
            let stride = self.stride;
            let coarse = Shape {
                columns: (shape.columns - 1) / stride + 1,
                rows: (shape.rows - 1) / stride + 1,
                step: shape.step * stride as f64,
            };
            let fine_index = |c: usize, r: usize| r * stride * shape.columns + c * stride;
            let pick = |values: &dyn Fn(usize) -> f64| -> Vec<f64> {
                (0..coarse.len())
                    .map(|k| values(fine_index(k % coarse.columns, k / coarse.columns)))
                    .collect()
            };
            let start = pick(&|i| heights[i]);
            let coarse_erodible: Vec<bool> = (0..coarse.len())
                .map(|k| erodible[fine_index(k % coarse.columns, k / coarse.columns)])
                .collect();
            let coarse_outlet: Vec<bool> = (0..coarse.len())
                .map(|k| outlet[fine_index(k % coarse.columns, k / coarse.columns)])
                .collect();
            let coarse_k = pick(&|i| erodibility[i]);
            let result = stream_power(
                coarse,
                start.clone(),
                &coarse_erodible,
                &coarse_outlet,
                &coarse_k,
                self.settings.deposition,
                self.settings.coarse_iterations,
            );
            let delta: Vec<f64> = result
                .heights
                .iter()
                .zip(&start)
                .map(|(a, b)| a - b)
                .collect();
            for index in 0..count {
                if !erodible[index] {
                    continue;
                }
                let (column, row) = (index % shape.columns, index / shape.columns);
                let (c0, r0) = (
                    (column / stride).min(coarse.columns - 2),
                    (row / stride).min(coarse.rows - 2),
                );
                let u = (column - c0 * stride) as f64 / stride as f64;
                let v = (row - r0 * stride) as f64 / stride as f64;
                let at = |c: usize, r: usize| delta[r * coarse.columns + c];
                let top = at(c0, r0) * (1.0 - u) + at(c0 + 1, r0) * u;
                let bottom = at(c0, r0 + 1) * (1.0 - u) + at(c0 + 1, r0 + 1) * u;
                fine[index] += top * (1.0 - v) + bottom * v;
            }
        }
        let result = stream_power(
            shape,
            fine,
            &erodible,
            &outlet,
            &erodibility,
            self.settings.deposition,
            self.settings.fine_iterations,
        );
        CatchmentStage {
            surface,
            input,
            heights: result.heights,
            area: result.area,
            sediment: result.sediment,
            talus,
        }
    }

    /// The local stage on `rect` grown by `halo` samples (clipped to the
    /// window): thermal relaxation, returning `rect`'s heights in metres.
    /// With `halo >= thermal_iterations` it equals the whole-window stage.
    pub fn relax(&self, stage: &CatchmentStage, rect: SampleRect, halo: u32) -> Vec<f64> {
        let shape = self.shape;
        let halo = i64::from(halo);
        let c0 = (rect.column - halo).max(0) as usize;
        let r0 = (rect.row - halo).max(0) as usize;
        let c1 = ((rect.column + i64::from(rect.columns) + halo) as usize).min(shape.columns);
        let r1 = ((rect.row + i64::from(rect.rows) + halo) as usize).min(shape.rows);
        let local = Shape {
            columns: c1 - c0,
            rows: r1 - r0,
            step: shape.step,
        };
        let global = |k: usize| (r0 + k / local.columns) * shape.columns + c0 + k % local.columns;
        let mut heights: Vec<f64> = (0..local.len()).map(|k| stage.heights[global(k)]).collect();
        let erodible: Vec<bool> = (0..local.len())
            .map(|k| self.permission[global(k)] > 0.0)
            .collect();
        let channel: Vec<bool> = (0..local.len())
            .map(|k| stage.area[global(k)] >= self.settings.channel_area)
            .collect();
        let talus: Vec<f64> = (0..local.len()).map(|k| stage.talus[global(k)]).collect();
        let rate = self.settings.thermal_rate / 8.0;
        // Orthogonal neighbours weigh 1 and diagonal ones ½: 6 in all.
        let creep = self.settings.hillslope_creep / 6.0;
        // Creep spreads the stage's change, not the heights: relief the input
        // already had stays as sharp as it was.
        let before: Vec<f64> = (0..local.len())
            .map(|k| f64::from(stage.input[global(k)]) / 1000.0)
            .collect();
        for _ in 0..self.settings.thermal_iterations {
            let next: Vec<f64> = (0..local.len())
                .map(|i| {
                    if !erodible[i] {
                        return heights[i];
                    }
                    let mut change = 0.0;
                    for (j, distance, _) in local.neighbours(i) {
                        if creep > 0.0 && !channel[i] {
                            let weight = if distance > local.step { 0.5 } else { 1.0 };
                            change += creep
                                * weight
                                * ((heights[j] - before[j]) - (heights[i] - before[i]));
                        }
                        if !erodible[j] {
                            continue;
                        }
                        if !channel[j] {
                            let excess = heights[i] - heights[j] - talus[i] * distance;
                            if excess > 0.0 {
                                change -= rate * excess;
                            }
                        }
                        if !channel[i] {
                            let excess = heights[j] - heights[i] - talus[j] * distance;
                            if excess > 0.0 {
                                change += rate * excess;
                            }
                        }
                    }
                    heights[i] + change
                })
                .collect();
            heights = next;
        }
        let mut out = Vec::with_capacity(rect.columns as usize * rect.rows as usize);
        for row in rect.row as usize..rect.row as usize + rect.rows as usize {
            for column in rect.column as usize..rect.column as usize + rect.columns as usize {
                out.push(heights[(row - r0) * local.columns + column - c0]);
            }
        }
        out
    }

    /// The nonlocal finish over the whole window: caps, permission,
    /// quantization, the drainage correction and the checks. Fails closed.
    pub fn finish(
        &self,
        stage: &CatchmentStage,
        relaxed: &[f64],
    ) -> Result<ErodedTerrain, ErosionError> {
        let shape = self.shape;
        let count = shape.len();
        let settings = &self.settings;
        let input: Vec<i64> = stage.input.iter().map(|h| i64::from(*h)).collect();
        let erodible: Vec<bool> = self.permission.iter().map(|p| *p > 0.0).collect();
        let outlet: Vec<bool> = outlet_mask(&self.class);
        let mut output: Vec<i64> = (0..count)
            .map(|index| {
                if !erodible[index] {
                    return input[index];
                }
                let change = (relaxed[index] - input[index] as f64 / 1000.0)
                    .clamp(-settings.max_incision, settings.max_deposition);
                input[index] + (self.permission[index] * change * 1000.0).round() as i64
            })
            .collect();

        // Drainage correction: nothing may drain worse than in the input, and
        // pits in erodible ground fill by up to `sink_fill`.
        let spill_input = spill_levels(&input, &outlet, shape);
        let depth_input: Vec<i64> = (0..count).map(|i| spill_input[i] - input[i]).collect();
        let fill = (settings.sink_fill * 1000.0).round() as i64;
        let depressions = shallow_depressions(&depth_input, &erodible, fill, shape);
        let corrected =
            correct_drainage(&mut output, &depressions.allowed, &erodible, &outlet, shape);
        let spill_output = spill_levels(&output, &outlet, shape);
        let depth_output: Vec<i64> = (0..count).map(|i| spill_output[i] - output[i]).collect();

        let to_metres = |values: &[i64]| values.iter().map(|h| *h as f64 / 1000.0).collect();
        let input_metres: Vec<f64> = to_metres(&input);
        let output_metres: Vec<f64> = to_metres(&output);
        let routing_input = route(&input_metres, &outlet, shape);
        let routing_output = route(&output_metres, &outlet, shape);
        let cell_area = shape.step * shape.step;
        let input_area = accumulate(&routing_input, cell_area);
        let area = accumulate(&routing_output, cell_area);
        let slope = slopes(&output_metres, shape);

        let mut class = self.class.clone();
        let mut checks = ErosionChecks {
            samples: count as u64,
            depressions_input: depressions.count,
            depressions_filled: depressions.filled,
            ..ErosionChecks::default()
        };
        let channel_input: Vec<bool> = input_area
            .iter()
            .map(|a| *a >= settings.channel_area)
            .collect();
        let channel_output: Vec<bool> = area.iter().map(|a| *a >= settings.channel_area).collect();
        let near = |mask: &[bool], index: usize| {
            mask[index] || shape.neighbours(index).any(|(j, _, _)| mask[j])
        };
        let (mut overlap, mut overlap_reverse, mut direction_changed, mut routed) =
            (0u64, 0u64, 0u64, 0u64);
        let (mut sum_abs, mut sum_square) = (0.0, 0.0);
        for index in 0..count {
            let change = output[index] - input[index];
            let protected = !erodible[index];
            checks.protected_samples += u64::from(protected);
            checks.protected_changed += u64::from(protected && change != 0);
            let boundary = class[index] & EROSION_BOUNDARY != 0;
            checks.boundary_samples += u64::from(boundary);
            checks.boundary_changed += u64::from(boundary && change != 0);
            let water = class[index] & EROSION_WATER != 0;
            checks.water_samples += u64::from(water);
            checks.water_changed += u64::from(water && change != 0);
            checks.sinks_input += u64::from(depth_input[index] > 0);
            checks.sinks_output += u64::from(depth_output[index] > 0);
            checks.max_sink_depth_input_mm = checks.max_sink_depth_input_mm.max(depth_input[index]);
            checks.max_sink_depth_output_mm =
                checks.max_sink_depth_output_mm.max(depth_output[index]);
            checks.introduced_sinks += u64::from(depth_output[index] > depth_input[index]);
            if channel_input[index] {
                checks.channel_samples_input += 1;
                overlap += u64::from(near(&channel_output, index));
            }
            if channel_output[index] {
                checks.channel_samples_output += 1;
                overlap_reverse += u64::from(near(&channel_input, index));
                let receiver = routing_output.receiver[index] as usize;
                if receiver != index && output[receiver] > output[index] {
                    checks.uphill_channel_links += 1;
                    checks.introduced_uphill_links += u64::from(depth_input[index] == 0);
                }
            }
            if !outlet[index] {
                routed += 1;
                direction_changed +=
                    u64::from(routing_input.direction[index] != routing_output.direction[index]);
            }
            if change != 0 {
                checks.changed_samples += 1;
                class[index] |= EROSION_CHANGED;
            }
            checks.changed_over_10mm += u64::from(change.abs() >= 10);
            checks.max_incision_mm = checks.max_incision_mm.max(-change);
            checks.max_deposition_mm = checks.max_deposition_mm.max(change);
            let metres = change as f64 / 1000.0;
            if metres < 0.0 {
                checks.eroded_volume_m3 -= metres * cell_area;
            } else {
                checks.deposited_volume_m3 += metres * cell_area;
            }
            sum_abs += change.abs() as f64;
            sum_square += (change * change) as f64;
            if corrected[index] > 0 {
                class[index] |= EROSION_CORRECTED;
                checks.corrected_samples += 1;
                checks.max_correction_mm = checks.max_correction_mm.max(corrected[index]);
            }
            if channel_output[index] {
                class[index] |= EROSION_CHANNEL;
            }
        }
        let ratio = |part: u64, whole: u64| {
            if whole == 0 {
                1.0
            } else {
                part as f64 / whole as f64
            }
        };
        checks.channel_overlap = ratio(overlap, checks.channel_samples_input);
        checks.channel_overlap_reverse = ratio(overlap_reverse, checks.channel_samples_output);
        checks.direction_changed = ratio(direction_changed, routed);
        checks.mean_abs_change_mm = sum_abs / count as f64;
        checks.rms_change_mm = (sum_square / count as f64).sqrt();
        let (points, changed) = self.profile_points(&input, &output);
        checks.profile_points = points;
        checks.profile_points_changed = changed;
        let mut kept = depressions.kept;
        kept.sort_by_key(|&(at, samples, _, _)| (std::cmp::Reverse(samples), at));
        checks.kept_depressions = kept
            .into_iter()
            .take(16)
            .map(|(at, samples, deepest, protected)| KeptDepression {
                at: [
                    self.lattice.x((at % shape.columns) as i64),
                    self.lattice.z((at / shape.columns) as i64),
                ],
                samples,
                max_depth_mm: deepest,
                protected_samples: protected,
            })
            .collect();

        if !checks.holds() {
            return Err(ErosionError::Invariants(Box::new(checks)));
        }
        Ok(ErodedTerrain {
            surface: stage.surface,
            lattice: self.lattice,
            input: stage.input.clone(),
            heights: output.iter().map(|h| *h as i32).collect(),
            class,
            direction: routing_output.direction,
            area,
            input_area,
            sediment: stage.sediment.clone(),
            slope,
            checks,
            catchment_digest: stage.digest(),
        })
    }

    /// The candidate's header.
    pub fn header(&self, eroded: &ErodedTerrain) -> ErodedHeader {
        let geography = self.terrain.geography();
        let mut input = StableHash::new("worldgen.erosion-input-heights.v1");
        for height in &eroded.input {
            input.bytes(&height.to_le_bytes());
        }
        ErodedHeader {
            format: ERODED_FORMAT,
            version: ERODED_VERSION,
            revision: EROSION_REVISION,
            surface: eroded.surface,
            source: ErosionSource {
                fixture_fingerprint: geography.source_fingerprint().to_string(),
                content_revision: geography.content_revision().to_string(),
                amplified_fingerprint: format!("{:016x}", self.terrain.fingerprint()),
                amplified_digest: format!("{:016x}", self.amplified_digest),
            },
            fingerprint: format!("{:016x}", self.fingerprint(eroded.surface)),
            settings: self.settings.clone(),
            erosion_seed: self.seed,
            coarse_stride: self.stride as u32,
            lattice: eroded.lattice,
            height_unit: "mm",
            body_layout: "heights i32 LE mm, then class u8, then flow direction u8 (D8 index, 255 outlet), then drainage area u32 LE m², each row-major",
            class_bits: "bits 0-1: 0 free, 1 weighted, 2 protected; bit 2 water; bit 3 boundary; bit 4 channel; bit 5 changed; bit 6 raised by the drainage correction",
            input_digest: format!("{:016x}", input.finish()),
            catchment_digest: format!("{:016x}", eroded.catchment_digest),
            checks: eroded.checks.clone(),
            findings: self.terrain.findings().to_vec(),
            digest: format!("{:016x}", eroded.digest()),
            body_bytes: eroded.heights.len() * 10,
        }
    }

    /// Road and river profile points in the window, and how many see a
    /// different bilinear height on the target lattice.
    fn profile_points(&self, input: &[i64], output: &[i64]) -> (u64, u64) {
        let geography = self.terrain.geography();
        let lattice = self.lattice;
        let shape = self.shape;
        let points = geography
            .roads()
            .iter()
            .flat_map(|road| road.profile.iter().map(|p| (p[1], p[2])))
            .chain(
                geography
                    .rivers()
                    .iter()
                    .flat_map(|river| river.profile.iter().map(|p| (p[1], p[2]))),
            );
        let (mut total, mut changed) = (0, 0);
        for (x, z) in points {
            if !geography.contains(x, z) {
                continue;
            }
            total += 1;
            let (dx, dz) = (x - lattice.origin[0], z - lattice.origin[1]);
            let column = ((dx / lattice.step) as usize).min(shape.columns - 2);
            let row = ((dz / lattice.step) as usize).min(shape.rows - 2);
            let corners = [
                row * shape.columns + column,
                row * shape.columns + column + 1,
                (row + 1) * shape.columns + column,
                (row + 1) * shape.columns + column + 1,
            ];
            if corners.iter().any(|&k| input[k] != output[k]) {
                changed += 1;
            }
        }
        (total, changed)
    }

    fn compute_fingerprint(&self) -> u64 {
        let mut hash = StableHash::new("worldgen.erosion.v1");
        hash.u32(EROSION_REVISION);
        hash.bytes(&self.terrain.fingerprint().to_le_bytes());
        hash.bytes(&self.amplified_digest.to_le_bytes());
        let s = &self.settings;
        hash.u32(s.seed.map_or(0, |_| 1));
        hash.u64(s.seed.unwrap_or(0));
        for value in [
            s.coarse_stride,
            s.coarse_iterations,
            s.fine_iterations,
            s.thermal_iterations,
            s.protection_ramp,
        ] {
            hash.u32(value);
        }
        let float = |hash: &mut StableHash, value: f64| hash.bytes(&value.to_bits().to_le_bytes());
        for value in [
            s.erodibility,
            s.deposition,
            s.max_incision,
            s.max_deposition,
            s.sink_fill,
            s.slope_hardening,
            s.strata,
            s.strata_wavelength,
            s.thermal_rate,
            s.blend_weight,
            s.channel_area,
            s.profile.erodibility,
            s.profile.hardness,
            s.profile.talus,
        ] {
            float(&mut hash, value);
        }
        // Hashed only when set, so bakes without creep keep their fingerprint.
        if s.hillslope_creep != 0.0 {
            hash.bytes(b"hillslopeCreep");
            float(&mut hash, s.hillslope_creep);
        }
        hash.u32(s.area_profiles.len() as u32);
        for (area, local) in &s.area_profiles {
            hash.bytes(&area.to_le_bytes());
            for value in [local.erodibility, local.hardness, local.talus] {
                match value {
                    None => hash.bytes(&[0]),
                    Some(value) => {
                        hash.bytes(&[1]);
                        float(&mut hash, value);
                    }
                }
            }
        }
        hash.finish()
    }
}

fn validate(settings: &ErosionSettings) -> Result<(), ErosionError> {
    let fail = |message: String| Err(ErosionError::Settings(message));
    let non_negative = [
        ("erodibility", settings.erodibility),
        ("deposition", settings.deposition),
        ("maxIncision", settings.max_incision),
        ("maxDeposition", settings.max_deposition),
        ("sinkFill", settings.sink_fill),
        ("slopeHardening", settings.slope_hardening),
        ("strata", settings.strata),
        ("thermalRate", settings.thermal_rate),
        ("hillslopeCreep", settings.hillslope_creep),
        ("blendWeight", settings.blend_weight),
    ];
    for (name, value) in non_negative {
        if !value.is_finite() || value < 0.0 {
            return fail(format!("{name} {value} must be finite and non-negative"));
        }
    }
    if settings.strata >= 1.0 {
        return fail(format!("strata {} must stay below 1", settings.strata));
    }
    if settings.thermal_rate > 0.5 {
        return fail(format!(
            "thermal rate {} exceeds 0.5",
            settings.thermal_rate
        ));
    }
    if settings.hillslope_creep > 0.5 {
        return fail(format!(
            "hillslope creep {} exceeds 0.5",
            settings.hillslope_creep
        ));
    }
    if settings.blend_weight > 1.0 {
        return fail(format!("blend weight {} exceeds 1", settings.blend_weight));
    }
    for (name, value) in [
        ("strataWavelength", settings.strata_wavelength),
        ("channelArea", settings.channel_area),
    ] {
        if !value.is_finite() || value <= 0.0 {
            return fail(format!("{name} {value} must be positive"));
        }
    }
    let profiles = std::iter::once(settings.profile).chain(
        settings
            .area_profiles
            .values()
            .map(|local| local.apply(settings.profile)),
    );
    for profile in profiles {
        let ok = [profile.erodibility, profile.talus]
            .iter()
            .all(|value| value.is_finite() && *value >= 0.0)
            && profile.hardness.is_finite()
            && profile.hardness > 0.0;
        if !ok {
            return fail(format!(
                "profile {profile:?} needs finite, non-negative values and a positive hardness"
            ));
        }
    }
    if settings.coarse_iterations > 10_000 || settings.fine_iterations > 10_000 {
        return fail("iterations are capped at 10000".to_string());
    }
    Ok(())
}

/// Marks samples within `half` (centimetres) of the segment `a`–`b`.
fn mark_corridor(
    water: &mut [bool],
    lattice: SampleLattice,
    shape: Shape,
    a: (i64, i64),
    b: (i64, i64),
    half: i64,
) {
    let span = |low: i64, high: i64, origin: i64, count: usize| {
        let first = (low - half - origin).div_euclid(lattice.step).max(0);
        let last = ((high + half - origin).div_euclid(lattice.step) + 1).min(count as i64 - 1);
        first..=last
    };
    let (dx, dz) = ((b.0 - a.0) as f64, (b.1 - a.1) as f64);
    let length = dx * dx + dz * dz;
    let half = half as f64;
    for row in span(a.1.min(b.1), a.1.max(b.1), lattice.origin[1], shape.rows) {
        for column in span(a.0.min(b.0), a.0.max(b.0), lattice.origin[0], shape.columns) {
            let (x, z) = (lattice.x(column) as f64, lattice.z(row) as f64);
            let t = if length > 0.0 {
                (((x - a.0 as f64) * dx + (z - a.1 as f64) * dz) / length).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let (px, pz) = (a.0 as f64 + t * dx - x, a.1 as f64 + t * dz - z);
            if px * px + pz * pz <= half * half {
                water[row as usize * shape.columns + column as usize] = true;
            }
        }
    }
}

fn box_blur(values: &[f64], columns: usize, rows: usize, radius: usize) -> Vec<f64> {
    let mut out = vec![0.0; values.len()];
    for row in 0..rows {
        let (r0, r1) = (row.saturating_sub(radius), (row + radius).min(rows - 1));
        for column in 0..columns {
            let (c0, c1) = (
                column.saturating_sub(radius),
                (column + radius).min(columns - 1),
            );
            let mut sum = 0.0;
            for r in r0..=r1 {
                for c in c0..=c1 {
                    sum += values[r * columns + c];
                }
            }
            out[row * columns + column] = sum / ((r1 - r0 + 1) * (c1 - c0 + 1)) as f64;
        }
    }
    out
}

/// Bilinear from the source grid to the target lattice.
fn upsample(
    values: &[f64],
    columns: usize,
    rows: usize,
    subdivision: usize,
    shape: Shape,
) -> Vec<f64> {
    (0..shape.len())
        .map(|index| {
            let (column, row) = (index % shape.columns, index / shape.columns);
            let (c0, r0) = (
                (column / subdivision).min(columns.saturating_sub(2)),
                (row / subdivision).min(rows.saturating_sub(2)),
            );
            let (c1, r1) = ((c0 + 1).min(columns - 1), (r0 + 1).min(rows - 1));
            let u = (column as f64 - (c0 * subdivision) as f64) / subdivision as f64;
            let v = (row as f64 - (r0 * subdivision) as f64) / subdivision as f64;
            let at = |c: usize, r: usize| values[r * columns + c];
            let top = at(c0, r0) * (1.0 - u) + at(c1, r0) * u;
            let bottom = at(c0, r1) * (1.0 - u) + at(c1, r1) * u;
            top * (1.0 - v) + bottom * v
        })
        .collect()
}

/// Gradient magnitude from central (one-sided at the edges) differences.
fn slopes(heights: &[f64], shape: Shape) -> Vec<f64> {
    (0..shape.len())
        .map(|index| {
            let (column, row) = (index % shape.columns, index / shape.columns);
            let (left, right) = (
                column.saturating_sub(1),
                (column + 1).min(shape.columns - 1),
            );
            let (up, down) = (row.saturating_sub(1), (row + 1).min(shape.rows - 1));
            let at = |c: usize, r: usize| heights[r * shape.columns + c];
            let gx = (at(right, row) - at(left, row)) / ((right - left) as f64 * shape.step);
            let gz = (at(column, down) - at(column, up)) / ((down - up) as f64 * shape.step);
            (gx * gx + gz * gz).sqrt()
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Entry {
    level: f64,
    index: u32,
}

impl Eq for Entry {}

impl Ord for Entry {
    /// Reversed, so the heap pops the lowest level, then the lowest index.
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .level
            .total_cmp(&self.level)
            .then_with(|| other.index.cmp(&self.index))
    }
}

impl PartialOrd for Entry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Drainage over a depression-filled routing surface.
struct Routing {
    /// Samples from outlets upstream: every receiver precedes its donors.
    order: Vec<u32>,
    receiver: Vec<u32>,
    /// Metres to the receiver (0 for an outlet).
    distance: Vec<f64>,
    direction: Vec<u8>,
    /// The depression-filled routing surface, metres.
    level: Vec<f64>,
    shape: Shape,
}

/// Priority-flood from the outlets with an epsilon across flats (Barnes et al.
/// 2014), then steepest descent on the filled surface.
fn route(heights: &[f64], outlet: &[bool], shape: Shape) -> Routing {
    let count = shape.len();
    let mut level = vec![0.0; count];
    let mut seen = vec![false; count];
    let mut heap = BinaryHeap::new();
    for index in 0..count {
        if outlet[index] {
            seen[index] = true;
            level[index] = heights[index];
            heap.push(Entry {
                level: heights[index],
                index: index as u32,
            });
        }
    }
    let mut order = Vec::with_capacity(count);
    while let Some(Entry { level: here, index }) = heap.pop() {
        order.push(index);
        for (neighbour, _, _) in shape.neighbours(index as usize) {
            if seen[neighbour] {
                continue;
            }
            seen[neighbour] = true;
            let value = if heights[neighbour] > here {
                heights[neighbour]
            } else {
                here + ROUTING_EPSILON
            };
            level[neighbour] = value;
            heap.push(Entry {
                level: value,
                index: neighbour as u32,
            });
        }
    }
    let mut receiver = vec![0u32; count];
    let mut distance = vec![0.0; count];
    let mut direction = vec![FLOW_OUTLET; count];
    for index in 0..count {
        receiver[index] = index as u32;
        if outlet[index] || !seen[index] {
            continue;
        }
        let mut best = 0.0;
        for (neighbour, run, way) in shape.neighbours(index) {
            if level[neighbour] < level[index] {
                let gradient = (level[index] - level[neighbour]) / run;
                if gradient > best {
                    best = gradient;
                    receiver[index] = neighbour as u32;
                    distance[index] = run;
                    direction[index] = way;
                }
            }
        }
    }
    Routing {
        order,
        receiver,
        distance,
        direction,
        level,
        shape,
    }
}

impl Routing {
    /// Lower neighbours on the routing surface with their share of the flow:
    /// multiple flow directions weighted by the squared gradient (after
    /// Freeman 1991), so planar slopes spread flow instead of drawing
    /// grid-aligned lines. Empty for an outlet.
    fn downslope(&self, index: usize) -> ([(u32, f64); 8], usize) {
        let mut out = [(0u32, 0.0); 8];
        let mut count = 0;
        if self.receiver[index] as usize == index {
            return (out, 0);
        }
        let mut total = 0.0;
        for (neighbour, run, _) in self.shape.neighbours(index) {
            if self.level[neighbour] < self.level[index] {
                let gradient = (self.level[index] - self.level[neighbour]) / run;
                let weight = gradient * gradient;
                out[count] = (neighbour as u32, weight);
                total += weight;
                count += 1;
            }
        }
        if total > 0.0 {
            for entry in &mut out[..count] {
                entry.1 /= total;
            }
        }
        (out, count)
    }
}

/// Drainage area per sample with multiple flow directions, square metres.
fn accumulate(routing: &Routing, cell_area: f64) -> Vec<f64> {
    let mut area = vec![cell_area; routing.receiver.len()];
    for &index in routing.order.iter().rev() {
        let i = index as usize;
        let (shares, count) = routing.downslope(i);
        for &(neighbour, share) in &shares[..count] {
            area[neighbour as usize] += area[i] * share;
        }
    }
    area
}

struct StreamResult {
    heights: Vec<f64>,
    area: Vec<f64>,
    sediment: Vec<f64>,
}

/// Iterated implicit stream-power incision (`n = 1`, `m = ½`) with sediment
/// routing and deposition, rerouting the drainage every iteration.
fn stream_power(
    shape: Shape,
    mut heights: Vec<f64>,
    erodible: &[bool],
    outlet: &[bool],
    erodibility: &[f64],
    deposition: f64,
    iterations: u32,
) -> StreamResult {
    let count = shape.len();
    let cell_area = shape.step * shape.step;
    let mut sediment = vec![0.0; count];
    for _ in 0..iterations {
        let routing = route(&heights, outlet, shape);
        let area = accumulate(&routing, cell_area);
        // Incision, downstream first.
        let mut next = heights.clone();
        for &index in &routing.order {
            let i = index as usize;
            let r = routing.receiver[i] as usize;
            if !erodible[i] || r == i || heights[i] <= next[r] {
                continue;
            }
            let factor = erodibility[i] * area[i].sqrt() / routing.distance[i];
            next[i] = (heights[i] + factor * next[r]) / (1.0 + factor);
        }
        // Sediment and deposition, upstream first; never above a donor.
        let mut flux = vec![0.0; count];
        let mut lowest_donor = vec![f64::INFINITY; count];
        for &index in routing.order.iter().rev() {
            let i = index as usize;
            if erodible[i] {
                flux[i] += (heights[i] - next[i]).max(0.0) * cell_area;
                if lowest_donor[i].is_finite() {
                    let room = (lowest_donor[i] - DEPOSIT_GAP - next[i]).max(0.0);
                    let thickness = (deposition * flux[i] / area[i])
                        .min(flux[i] / cell_area)
                        .min(room);
                    next[i] += thickness;
                    flux[i] -= thickness * cell_area;
                }
            }
            let (shares, receivers) = routing.downslope(i);
            for &(neighbour, share) in &shares[..receivers] {
                let r = neighbour as usize;
                flux[r] += flux[i] * share;
                lowest_donor[r] = lowest_donor[r].min(next[i]);
            }
        }
        heights = next;
        sediment = flux;
    }
    let routing = route(&heights, outlet, shape);
    let area = accumulate(&routing, cell_area);
    StreamResult {
        heights,
        area,
        sediment,
    }
}

/// What [`shallow_depressions`] found.
struct Depressions {
    /// The sink depth each sample may keep, millimetres.
    allowed: Vec<i64>,
    count: u64,
    filled: u64,
    /// `(deepest sample, samples, deepest, protected samples)` of each kept one.
    kept: Vec<(usize, u64, i64, u64)>,
}

/// The sink depth each sample may keep: 0 for erodible samples of a
/// depression (8-connected samples below their spill level) no deeper than
/// `fill`, so it drains; otherwise the input's.
fn shallow_depressions(depth: &[i64], erodible: &[bool], fill: i64, shape: Shape) -> Depressions {
    let mut found = Depressions {
        allowed: depth.to_vec(),
        count: 0,
        filled: 0,
        kept: Vec::new(),
    };
    let mut seen = vec![false; depth.len()];
    let mut members = Vec::new();
    for start in 0..depth.len() {
        if seen[start] || depth[start] <= 0 {
            continue;
        }
        found.count += 1;
        members.clear();
        members.push(start);
        seen[start] = true;
        let (mut deepest, mut at) = (0, start);
        let mut next = 0;
        while next < members.len() {
            let index = members[next];
            next += 1;
            if depth[index] > deepest {
                (deepest, at) = (depth[index], index);
            }
            for (neighbour, _, _) in shape.neighbours(index) {
                if !seen[neighbour] && depth[neighbour] > 0 {
                    seen[neighbour] = true;
                    members.push(neighbour);
                }
            }
        }
        if deepest <= fill {
            found.filled += 1;
            for &index in &members {
                if erodible[index] {
                    found.allowed[index] = 0;
                }
            }
        } else {
            let protected = members.iter().filter(|&&index| !erodible[index]).count();
            found
                .kept
                .push((at, members.len() as u64, deepest, protected as u64));
        }
    }
    found
}

/// Lowest level from which each sample drains to an outlet without climbing.
fn spill_levels(heights: &[i64], outlet: &[bool], shape: Shape) -> Vec<i64> {
    flood(&mut heights.to_vec(), outlet, shape, |_, height, _| height)
}

/// Raises erodible samples so that none sits deeper below its spill level
/// than in the input. Returns how far each sample was raised (millimetres).
fn correct_drainage(
    heights: &mut [i64],
    depth: &[i64],
    erodible: &[bool],
    outlet: &[bool],
    shape: Shape,
) -> Vec<i64> {
    let before = heights.to_vec();
    flood(heights, outlet, shape, |sample, height, spill| {
        let need = spill - depth[sample];
        if erodible[sample] && height < need {
            need
        } else {
            height
        }
    });
    heights.iter().zip(&before).map(|(a, b)| a - b).collect()
}

/// Priority-flood over integer heights from the outlets. `adjust(sample,
/// height, spill)` runs once per non-outlet sample, in flood order, with the
/// level it is reached at, and returns its (possibly raised) height. Returns
/// every sample's spill level, `max(height, spill)`.
fn flood(
    heights: &mut [i64],
    outlet: &[bool],
    shape: Shape,
    mut adjust: impl FnMut(usize, i64, i64) -> i64,
) -> Vec<i64> {
    let count = shape.len();
    let mut levels = heights.to_vec();
    let mut seen = vec![false; count];
    let mut heap = BinaryHeap::new();
    for index in 0..count {
        if outlet[index] {
            seen[index] = true;
            heap.push(Reverse((heights[index], index as u32)));
        }
    }
    while let Some(Reverse((level, index))) = heap.pop() {
        for (neighbour, _, _) in shape.neighbours(index as usize) {
            if seen[neighbour] {
                continue;
            }
            seen[neighbour] = true;
            heights[neighbour] = adjust(neighbour, heights[neighbour], level);
            levels[neighbour] = heights[neighbour].max(level);
            heap.push(Reverse((levels[neighbour], neighbour as u32)));
        }
    }
    levels
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(columns: usize, rows: usize) -> Shape {
        Shape {
            columns,
            rows,
            step: 1.0,
        }
    }

    fn border(shape: Shape) -> Vec<bool> {
        (0..shape.len())
            .map(|i| {
                let (c, r) = (i % shape.columns, i / shape.columns);
                c == 0 || r == 0 || c + 1 == shape.columns || r + 1 == shape.rows
            })
            .collect()
    }

    #[test]
    fn spill_elevations_match_richdem_d8_fill() {
        #[derive(Deserialize)]
        struct Basin {
            seed: u32,
            columns: usize,
            rows: usize,
            heights: Vec<f64>,
            spill: Vec<f64>,
        }
        let cases: Vec<Basin> =
            serde_json::from_str(include_str!("../fixtures/d8-spill.json")).unwrap();
        for b in cases {
            let shape = shape(b.columns, b.rows);
            let routing = route(&b.heights, &border(shape), shape);
            assert_eq!(b.spill.len(), shape.len());
            for (ours, reference) in routing.level.iter().zip(b.spill) {
                let extra = ours - reference;
                assert!(
                    (0.0..=ROUTING_EPSILON * shape.len() as f64).contains(&extra),
                    "seed {}",
                    b.seed
                );
            }
        }
    }

    #[test]
    fn planar_rainfall_splits_by_squared_gradient_and_conserves_area() {
        // Only the central sample contributes upstream rain. Its east, NE and SE
        // drops are equal, at runs of 1, sqrt(2) and sqrt(2), so their shares
        // are 1/2, 1/4 and 1/4. Each sample has four square metres of its own.
        let s = Shape {
            columns: 3,
            rows: 3,
            step: 2.0,
        };
        let heights = [2., 1., 0., 2., 1., 0., 2., 1., 0.];
        let routed = route(&heights, &border(s), s);
        let area = accumulate(&routed, 4.);
        for (actual, expected) in area.iter().zip([4., 4., 5., 4., 4., 6., 4., 4., 5.]) {
            assert!((actual - expected).abs() < 1e-12);
        }
        assert_eq!(routed.receiver[4], 5);
    }

    #[test]
    fn filled_levels_match_exhaustive_threshold_connectivity_on_small_basins() {
        let s = shape(4, 4);
        let outlets = border(s);
        // Every assignment of low, middle and high terrain to the four interior samples.
        // The least threshold admitting an eight-connected path to an outlet is
        // the minimax spill elevation. The production flood adds epsilon over flats.
        for code in 0..81 {
            let mut heights = vec![2.; 16];
            heights[0] = 0.;
            for (shift, idx) in [5, 6, 9, 10].into_iter().enumerate() {
                heights[idx] = f64::from(code / 3_i32.pow(shift as u32) % 3);
            }
            let routing = route(&heights, &outlets, s);
            for start in [5, 6, 9, 10] {
                let spill = (0..=2)
                    .find(|&threshold| {
                        let mut reached = [false; 16];
                        reached[start] = heights[start] <= f64::from(threshold);
                        for _ in 0..16 {
                            for i in 0usize..16 {
                                if !reached[i] {
                                    continue;
                                }
                                for j in 0..16 {
                                    if (i % 4).abs_diff(j % 4) <= 1
                                        && (i / 4).abs_diff(j / 4) <= 1
                                        && heights[j] <= f64::from(threshold)
                                    {
                                        reached[j] = true;
                                    }
                                }
                            }
                        }
                        reached.iter().zip(&outlets).any(|(a, b)| *a && *b)
                    })
                    .unwrap();
                let difference = routing.level[start] - f64::from(spill);
                assert!(
                    (0.0..=16.0 * ROUTING_EPSILON).contains(&difference),
                    "{code}, {start}"
                );
            }
        }
    }

    #[test]
    fn routing_drains_every_sample_through_lower_receivers() {
        let s = shape(7, 6);
        let heights: Vec<f64> = (0..s.len())
            .map(|i| ((i * 37) % 11) as f64 * 0.3 + (i % s.columns) as f64)
            .collect();
        let outlet = border(s);
        let routing = route(&heights, &outlet, s);
        assert_eq!(routing.order.len(), s.len());
        let mut position = vec![0; s.len()];
        for (k, &i) in routing.order.iter().enumerate() {
            position[i as usize] = k;
        }
        for i in 0..s.len() {
            let r = routing.receiver[i] as usize;
            assert_eq!(r == i, outlet[i]);
            assert!(r == i || position[r] < position[i]);
        }
        let area = accumulate(&routing, 1.0);
        let total: f64 = (0..s.len()).filter(|i| outlet[*i]).map(|i| area[i]).sum();
        assert!((total - s.len() as f64).abs() < 1e-9, "{total}");
    }

    #[test]
    fn spill_levels_find_pits_and_the_correction_fills_only_erodible_ones() {
        let s = shape(5, 5);
        let mut heights = vec![10i64; 25];
        heights[12] = 4; // a pit in the middle
        heights[6] = 3; // and one next to it, protected
        let outlet = border(s);
        let levels = spill_levels(&heights, &outlet, s);
        assert_eq!(levels[12], 10);
        assert_eq!(levels[6], 10);
        let erodible: Vec<bool> = (0..25).map(|i| i != 6).collect();
        let depth = vec![0i64; 25];
        let raised = correct_drainage(&mut heights, &depth, &erodible, &outlet, s);
        assert_eq!(heights[12], 10);
        assert_eq!(raised[12], 6);
        assert_eq!(heights[6], 3);
        assert_eq!(raised[6], 0);
    }
}
