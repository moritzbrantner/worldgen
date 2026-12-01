//! Constrained amplification of an imported coarse geography (#88).
//!
//! [`AmplifiedTerrain`] refines an [`ImportedGeography`] to a finer lattice
//! without changing its geographical identity. See `docs/amplification.md` for
//! the contract; in short:
//!
//! - **Shared context.** The authored heights, protection classes, overrides,
//!   region membership weights and geological parameter fields are computed
//!   once over the whole source grid. No region reseeds or regenerates them, so
//!   a region, a tile or the whole window all read the same context.
//! - **Height.** `final = ground + w · (cubic − bilinear + amplitude · detail)`,
//!   where `ground` is the authored bilinear ground (to the centimetre, as its
//!   producer samples it), `cubic − bilinear` a Catmull-Rom refinement that is
//!   zero on source samples, and `detail` multi-octave value noise per region,
//!   minus its own bilinear interpolation over the source cell, so it too is
//!   zero on every source sample. Coarse elevations are kept exactly.
//! - **Protection.** `w` is bilinear over per-sample weights: 0 on exact
//!   samples and every sample next to one, the blend weight on blend samples,
//!   1 on free samples, ramped up over [`AmplifySettings::protection_ramp_cells`]
//!   away from exact ones. Every point of a cell that touches an exact sample
//!   is therefore the authored ground, unchanged.
//! - **Regions.** Each named area has its own seed (derived or pinned). Detail
//!   is the membership-weighted sum of the regions' noise, with memberships
//!   box-blurred over [`AmplifySettings::region_blend_cells`], so areas with
//!   unrelated seeds meet without a step.
//! - **Determinism.** Integer ground, then `f64` arithmetic with only `+ − × /`,
//!   `floor`, `abs` and `round`: no transcendental functions, so the quantized
//!   output does not depend on a math library. Heights are stored in whole
//!   millimetres.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{
    SeedOrigin, derive_seed,
    imported::{FixtureLake, FixtureRiver, FixtureWindow, ImportedGeography, Protection, locate},
    seeds::StableHash,
    surface::{FinalSurface, SurfaceSource},
};

/// Format of an amplified-terrain artifact.
pub const AMPLIFIED_FORMAT: &str = "worldgen.amplified-terrain";
/// Version of the artifact's layout.
pub const AMPLIFIED_VERSION: u32 = 1;
/// Revision of the amplification algorithm, part of every fingerprint: bump it
/// when the same inputs would produce different output.
pub const AMPLIFY_REVISION: u32 = 1;

/// Constraint byte, bits 0–1: no protection, full detail.
pub const CONSTRAINT_FREE: u8 = 0;
/// Constraint byte, bits 0–1: weighted detail (a blend sample or a ramp).
pub const CONSTRAINT_WEIGHTED: u8 = 1;
/// Constraint byte, bits 0–1: the authored ground, unchanged.
pub const CONSTRAINT_PRESERVED: u8 = 2;
/// Constraint byte, bits 0–1: an authored override, unchanged.
pub const CONSTRAINT_OVERRIDDEN: u8 = 3;

/// Terrain-shaping parameters of a landscape profile. Biome labels never enter
/// them (mmorpg#1392 Q3): shape follows these values and the ground's slope.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TerrainProfile {
    /// Detail amplitude on level ground, in metres.
    pub roughness: f64,
    /// Extra amplitude per unit of slope (rise over run, capped at 1.5).
    pub slope_gain: f64,
    /// How ridged the detail becomes on steep ground, 0–1.
    pub ridge: f64,
}

impl Default for TerrainProfile {
    fn default() -> Self {
        Self {
            roughness: 0.45,
            slope_gain: 2.0,
            ridge: 0.5,
        }
    }
}

/// Per-area overrides of individual [`TerrainProfile`] properties; unset
/// properties inherit the default profile.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProfileOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roughness: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slope_gain: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ridge: Option<f64>,
}

impl ProfileOverride {
    fn apply(self, profile: TerrainProfile) -> TerrainProfile {
        TerrainProfile {
            roughness: self.roughness.unwrap_or(profile.roughness),
            slope_gain: self.slope_gain.unwrap_or(profile.slope_gain),
            ridge: self.ridge.unwrap_or(profile.ridge),
        }
    }
}

/// How an imported geography is refined.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AmplifySettings {
    /// Target samples per source step; must divide the source step.
    pub subdivision: u32,
    /// Base seed of the area seeds. Defaults to the fixture's region seed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u32>,
    /// Explicit seed pins per area ID.
    #[serde(default)]
    pub area_seeds: BTreeMap<u16, u32>,
    #[serde(default)]
    pub profile: TerrainProfile,
    #[serde(default)]
    pub area_profiles: BTreeMap<u16, ProfileOverride>,
    /// Half-width, in source samples, of the band over which neighbouring
    /// areas' detail and profiles blend.
    pub region_blend_cells: u32,
    /// Source samples over which detail ramps up away from exact protection,
    /// after the one sample next to it that stays unchanged.
    pub protection_ramp_cells: u32,
    /// Detail weight on blend-protected samples, 0–1.
    pub blend_weight: f64,
}

impl Default for AmplifySettings {
    fn default() -> Self {
        Self {
            subdivision: 4,
            seed: None,
            area_seeds: BTreeMap::new(),
            profile: TerrainProfile::default(),
            area_profiles: BTreeMap::new(),
            region_blend_cells: 4,
            protection_ramp_cells: 2,
            blend_weight: 0.35,
        }
    }
}

/// An authored height for one source sample.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HeightOverride {
    /// `[column, row]` on the source window.
    pub cell: [u32; 2],
    /// Centimetres.
    pub height: i32,
    /// The authoring source, for precedence and conflict reports.
    pub source: String,
}

/// Explicit manual overrides and the order between their sources. Locks
/// (exact protection) always win over overrides; overrides win over generated
/// terrain; two overrides that claim one sample with different heights need a
/// precedence between their sources, or the build fails closed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AuthoredConstraints {
    #[serde(default)]
    pub overrides: Vec<HeightOverride>,
    /// Override sources, strongest first.
    #[serde(default)]
    pub precedence: Vec<String>,
}

/// Which hard constraints contradict each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ConflictKind {
    /// An override changes a sample an exact lock preserves.
    OverrideOnLock,
    /// Overrides without an order between them claim one sample differently.
    OverrideClash,
    /// A protected road or river profile disagrees with the preserved ground.
    CorridorMismatch,
}

/// One claim on a contested point.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Claim {
    pub source: String,
    /// Centimetres.
    pub height: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConstraintConflict {
    pub kind: ConflictKind,
    /// World position in centimetres.
    pub at: [i64; 2],
    pub claims: Vec<Claim>,
}

/// Every hard-constraint conflict found; a non-empty report stops the build.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConflictReport {
    pub conflicts: Vec<ConstraintConflict>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AmplifyError {
    Settings(String),
    Conflicts(ConflictReport),
}

impl std::fmt::Display for AmplifyError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Settings(message) => write!(formatter, "invalid settings: {message}"),
            Self::Conflicts(report) => write!(
                formatter,
                "{} conflicting hard constraints, first {:?}",
                report.conflicts.len(),
                report.conflicts.first()
            ),
        }
    }
}

impl std::error::Error for AmplifyError {}

/// One area's seed, with whether it was pinned or derived.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AreaSeed {
    pub area: u16,
    pub seed: u32,
    pub origin: SeedOrigin,
    /// The domain-separated terrain-layer seed the detail reads.
    pub terrain: u32,
}

/// A regular lattice of sample addresses, in centimetres.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SampleLattice {
    pub origin: [i64; 2],
    pub step: i64,
    pub columns: u32,
    pub rows: u32,
}

impl SampleLattice {
    pub fn x(&self, column: i64) -> i64 {
        self.origin[0] + column * self.step
    }

    pub fn z(&self, row: i64) -> i64 {
        self.origin[1] + row * self.step
    }

    pub fn len(&self) -> usize {
        self.columns as usize * self.rows as usize
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// A block of the target lattice: `columns × rows` samples from `[column, row]`
/// (which may lie outside the window, for a halo).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SampleRect {
    pub column: i64,
    pub row: i64,
    pub columns: u32,
    pub rows: u32,
}

/// One refined sample.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AmplifiedSample {
    /// Final height, millimetres.
    pub height: i32,
    /// The authored ground (after overrides), millimetres.
    pub ground: i32,
    /// Detail weight, 0 where the ground is kept.
    pub weight: f64,
    /// Constraint byte: bits 0–1 the `CONSTRAINT_*` class, bits 2–3 the
    /// erosion protection class of the nearest source sample.
    pub constraint: u8,
}

/// Refined heights and constraint metadata over a block of the target lattice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AmplifiedGrid {
    pub lattice: SampleLattice,
    /// Millimetres, row-major.
    pub heights: Vec<i32>,
    /// Constraint byte per sample, row-major (see [`AmplifiedSample::constraint`]).
    pub constraint: Vec<u8>,
}

impl AmplifiedGrid {
    pub fn index(&self, column: u32, row: u32) -> usize {
        row as usize * self.lattice.columns as usize + column as usize
    }

    /// The local `[column, row]` of a world address, if it is a sample here.
    pub fn address(&self, x: i64, z: i64) -> Option<[u32; 2]> {
        let lattice = self.lattice;
        let (dx, dz) = (x - lattice.origin[0], z - lattice.origin[1]);
        if dx < 0 || dz < 0 || dx % lattice.step != 0 || dz % lattice.step != 0 {
            return None;
        }
        let (column, row) = (dx / lattice.step, dz / lattice.step);
        (column < i64::from(lattice.columns) && row < i64::from(lattice.rows))
            .then_some([column as u32, row as u32])
    }

    /// Unit normal from central differences of the neighbouring samples;
    /// `None` on the outer ring.
    pub fn normal(&self, column: u32, row: u32) -> Option<[f64; 3]> {
        if column == 0
            || row == 0
            || column + 1 >= self.lattice.columns
            || row + 1 >= self.lattice.rows
        {
            return None;
        }
        let height = |c: u32, r: u32| f64::from(self.heights[self.index(c, r)]) / 1000.0;
        let run = 2.0 * self.lattice.step as f64 / 100.0;
        let gx = (height(column + 1, row) - height(column - 1, row)) / run;
        let gz = (height(column, row + 1) - height(column, row - 1)) / run;
        let length = (gx * gx + 1.0 + gz * gz).sqrt();
        Some([-gx / length, 1.0 / length, -gz / length])
    }

    /// The artifact body: heights as little-endian `i32` millimetres, then one
    /// constraint byte per sample, both row-major.
    pub fn body_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.heights.len() * 5);
        for height in &self.heights {
            bytes.extend_from_slice(&height.to_le_bytes());
        }
        bytes.extend_from_slice(&self.constraint);
        bytes
    }

    /// A stable hash of the lattice and the body.
    pub fn digest(&self) -> u64 {
        let mut hash = StableHash::new("worldgen.amplified-output.v1");
        for value in [
            self.lattice.origin[0],
            self.lattice.origin[1],
            self.lattice.step,
        ] {
            hash.bytes(&value.to_le_bytes());
        }
        hash.u32(self.lattice.columns);
        hash.u32(self.lattice.rows);
        hash.bytes(&self.body_bytes());
        hash.finish()
    }
}

/// The artifact's JSON header, written beside [`AmplifiedGrid::body_bytes`].
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AmplifiedHeader {
    pub format: &'static str,
    pub version: u32,
    pub revision: u32,
    pub source: SourceInfo,
    /// Hash of every input: the source's digest, settings and constraints.
    pub fingerprint: String,
    pub settings: AmplifySettings,
    pub constraints: AuthoredConstraints,
    pub seeds: Vec<AreaSeed>,
    pub lattice: SampleLattice,
    pub height_unit: &'static str,
    pub constraint_bits: &'static str,
    /// Water levels and river profiles, carried unchanged from the source.
    pub water: WaterLevels,
    /// Inconsistencies of the source, carried through unchanged.
    pub findings: Vec<SourceFinding>,
    /// Hash of the lattice and body.
    pub digest: String,
    pub body_bytes: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceInfo {
    pub format: &'static str,
    pub version: u32,
    /// The producer's own fingerprint of the file.
    pub fingerprint: String,
    pub content_revision: String,
    /// This importer's hash of what generation reads.
    pub input_digest: String,
    pub window: FixtureWindow,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WaterLevels {
    pub rivers: Vec<FixtureRiver>,
    pub lakes: Vec<FixtureLake>,
}

/// Refines an [`ImportedGeography`]; see the module documentation.
#[derive(Debug, Clone, PartialEq)]
pub struct AmplifiedTerrain {
    geography: ImportedGeography,
    settings: AmplifySettings,
    constraints: AuthoredConstraints,
    fingerprint: u64,
    findings: Vec<SourceFinding>,
    seeds: Vec<AreaSeed>,
    octaves: Vec<(f64, f64)>,
    /// Ground after overrides, centimetres.
    ground: Vec<i32>,
    overridden: Vec<bool>,
    weight: Vec<f64>,
    amplitude: Vec<f64>,
    ridge: Vec<f64>,
    member_offsets: Vec<u32>,
    /// `(index into seeds, weight)`, per source sample.
    members: Vec<(u16, f64)>,
}

/// The source cell around a point and everything the samples inside it share.
struct Cell {
    column: usize,
    row: usize,
    ground: [i64; 4],
    neighbourhood: [[f64; 4]; 4],
    weight: [f64; 4],
    amplitude: [f64; 4],
    ridge: [f64; 4],
    overridden: bool,
    erosion: [u8; 4],
    /// `(seed index, membership at each corner, detail at each corner)`.
    regions: Vec<(u16, [f64; 4], [f64; 4])>,
}

impl AmplifiedTerrain {
    /// Builds the shared context, failing closed on contradictory hard
    /// constraints.
    pub fn new(
        geography: ImportedGeography,
        settings: AmplifySettings,
        constraints: AuthoredConstraints,
    ) -> Result<Self, AmplifyError> {
        validate_settings(&geography, &settings)?;
        let window = geography.window;
        let (columns, rows) = (window.columns as usize, window.rows as usize);
        let count = columns * rows;

        // Overrides: locks win, then the precedence order; otherwise fail closed.
        let mut conflicts = Vec::new();
        let mut ground = geography.heights.clone();
        let mut overridden = vec![false; count];
        let mut by_cell: BTreeMap<[u32; 2], Vec<&HeightOverride>> = BTreeMap::new();
        for edit in &constraints.overrides {
            if edit.cell[0] >= window.columns || edit.cell[1] >= window.rows {
                return Err(AmplifyError::Settings(format!(
                    "override {:?} from {} lies outside the window",
                    edit.cell, edit.source
                )));
            }
            by_cell.entry(edit.cell).or_default().push(edit);
        }
        let rank = |source: &str| {
            constraints
                .precedence
                .iter()
                .position(|ranked| ranked == source)
        };
        for (cell, claims) in &by_cell {
            let index = cell[1] as usize * columns + cell[0] as usize;
            let at = [
                i64::from(window.origin[0]) + i64::from(cell[0]) * i64::from(window.step),
                i64::from(window.origin[1]) + i64::from(cell[1]) * i64::from(window.step),
            ];
            let claim = |edit: &HeightOverride| Claim {
                source: edit.source.clone(),
                height: i64::from(edit.height),
            };
            let best = claims
                .iter()
                .map(|edit| rank(&edit.source).unwrap_or(usize::MAX))
                .min()
                .unwrap_or(usize::MAX);
            let top: Vec<_> = claims
                .iter()
                .filter(|edit| rank(&edit.source).unwrap_or(usize::MAX) == best)
                .collect();
            if top.iter().any(|edit| edit.height != top[0].height) {
                conflicts.push(ConstraintConflict {
                    kind: ConflictKind::OverrideClash,
                    at,
                    claims: claims.iter().map(|edit| claim(edit)).collect(),
                });
                continue;
            }
            let winner = top[0];
            if geography.height_protection[index] == Protection::Exact
                && winner.height != geography.heights[index]
            {
                conflicts.push(ConstraintConflict {
                    kind: ConflictKind::OverrideOnLock,
                    at,
                    claims: vec![
                        Claim {
                            source: "lock".to_string(),
                            height: i64::from(geography.heights[index]),
                        },
                        claim(winner),
                    ],
                });
                continue;
            }
            ground[index] = winner.height;
            overridden[index] = true;
        }

        // Protection weights: exact (or overridden) samples and their direct
        // neighbours keep the ground; detail ramps in beyond them.
        let exact: Vec<bool> = (0..count)
            .map(|index| {
                overridden[index] || geography.height_protection[index] == Protection::Exact
            })
            .collect();
        let distance =
            chebyshev_distance(&exact, columns, rows, settings.protection_ramp_cells + 1);
        let weight: Vec<f64> = (0..count)
            .map(|index| {
                let class = if exact[index] {
                    0.0
                } else if geography.height_protection[index] == Protection::Blend {
                    settings.blend_weight
                } else {
                    1.0
                };
                class * ramp(distance[index], settings.protection_ramp_cells)
            })
            .collect();

        // Region seeds and box-blurred memberships.
        let base_seed = settings.seed.or(geography.region_seed).unwrap_or(0);
        let seeds: Vec<AreaSeed> = geography
            .area_ids()
            .into_iter()
            .map(|area| {
                let (seed, origin) = match settings.area_seeds.get(&area) {
                    Some(&seed) => (seed, SeedOrigin::Pinned),
                    None => (
                        derive_seed(base_seed, "area", &area.to_string()),
                        SeedOrigin::Derived,
                    ),
                };
                AreaSeed {
                    area,
                    seed,
                    origin,
                    terrain: derive_seed(seed, "layer", "terrain"),
                }
            })
            .collect();
        let slot: BTreeMap<u16, u16> = seeds
            .iter()
            .enumerate()
            .map(|(index, seed)| (seed.area, index as u16))
            .collect();
        let labels: Vec<u16> = geography.areas.iter().map(|area| slot[area]).collect();
        let (member_offsets, members) = blur_membership(
            &labels,
            seeds.len(),
            columns,
            rows,
            settings.region_blend_cells as usize,
        );

        // Geological parameter fields: per-area profiles, blended by
        // membership, scaled by the ground's slope.
        let profiles: Vec<TerrainProfile> = seeds
            .iter()
            .map(|seed| {
                settings
                    .area_profiles
                    .get(&seed.area)
                    .copied()
                    .unwrap_or_default()
                    .apply(settings.profile)
            })
            .collect();
        let mut amplitude = vec![0.0; count];
        let mut ridge = vec![0.0; count];
        let step = f64::from(window.step);
        for row in 0..rows {
            for column in 0..columns {
                let index = row * columns + column;
                let at = |c: usize, r: usize| f64::from(ground[r * columns + c]);
                let (left, right) = (column.saturating_sub(1), (column + 1).min(columns - 1));
                let (up, down) = (row.saturating_sub(1), (row + 1).min(rows - 1));
                let gx = (at(right, row) - at(left, row)) / ((right - left) as f64 * step);
                let gz = (at(column, down) - at(column, up)) / ((down - up) as f64 * step);
                let slope = (gx * gx + gz * gz).sqrt();
                let mut profile = [0.0; 3];
                let range = member_offsets[index] as usize..member_offsets[index + 1] as usize;
                for &(region, share) in &members[range] {
                    let local = profiles[region as usize];
                    profile[0] += share * local.roughness;
                    profile[1] += share * local.slope_gain;
                    profile[2] += share * local.ridge;
                }
                amplitude[index] = profile[0] * (1.0 + profile[1] * slope.min(1.5));
                ridge[index] = profile[2] * smoothstep((slope / 0.8).min(1.0));
            }
        }

        // Wavelengths from twice the source step down to twice the target step.
        let mut octaves = Vec::new();
        let target = step / f64::from(settings.subdivision);
        let mut wavelength = 2.0 * step;
        let mut gain = 1.0;
        while wavelength >= 2.0 * target {
            octaves.push((wavelength, gain));
            wavelength *= 0.5;
            gain *= 0.5;
        }
        let total: f64 = octaves.iter().map(|(_, gain)| gain).sum();
        for octave in &mut octaves {
            octave.1 /= total;
        }

        let mut terrain = Self {
            fingerprint: 0,
            findings: source_findings(&geography),
            geography,
            settings,
            constraints,
            seeds,
            octaves,
            ground,
            overridden,
            weight,
            amplitude,
            ridge,
            member_offsets,
            members,
        };
        terrain.fingerprint = terrain.compute_fingerprint();
        conflicts.extend(terrain.corridor_conflicts());
        if conflicts.is_empty() {
            Ok(terrain)
        } else {
            Err(AmplifyError::Conflicts(ConflictReport { conflicts }))
        }
    }

    pub fn geography(&self) -> &ImportedGeography {
        &self.geography
    }

    pub fn settings(&self) -> &AmplifySettings {
        &self.settings
    }

    pub fn seeds(&self) -> &[AreaSeed] {
        &self.seeds
    }

    /// Hash of every input: source digest, settings, constraints and revision.
    pub fn fingerprint(&self) -> u64 {
        self.fingerprint
    }

    /// The whole window at the target resolution.
    pub fn lattice(&self) -> SampleLattice {
        let window = self.geography.window;
        let subdivision = self.settings.subdivision;
        SampleLattice {
            origin: [i64::from(window.origin[0]), i64::from(window.origin[1])],
            step: i64::from(window.step / subdivision as i32),
            columns: (window.columns - 1) * subdivision + 1,
            rows: (window.rows - 1) * subdivision + 1,
        }
    }

    /// The whole window as a [`SampleRect`].
    pub fn full_rect(&self) -> SampleRect {
        let lattice = self.lattice();
        SampleRect {
            column: 0,
            row: 0,
            columns: lattice.columns,
            rows: lattice.rows,
        }
    }

    /// The target-lattice block covering every source sample of `area`.
    pub fn area_rect(&self, area: u16) -> Option<SampleRect> {
        let window = self.geography.window;
        let columns = window.columns as usize;
        let mut bounds: Option<[usize; 4]> = None;
        for (index, _) in self
            .geography
            .areas
            .iter()
            .enumerate()
            .filter(|(_, sample)| **sample == area)
        {
            let (column, row) = (index % columns, index / columns);
            let b = bounds.get_or_insert([column, row, column, row]);
            b[0] = b[0].min(column);
            b[1] = b[1].min(row);
            b[2] = b[2].max(column);
            b[3] = b[3].max(row);
        }
        let sub = self.settings.subdivision as usize;
        bounds.map(|[c0, r0, c1, r1]| SampleRect {
            column: (c0 * sub) as i64,
            row: (r0 * sub) as i64,
            columns: ((c1 - c0) * sub + 1) as u32,
            rows: ((r1 - r0) * sub + 1) as u32,
        })
    }

    /// The area of the source sample nearest to a target address.
    pub fn nearest_area(&self, x: i64, z: i64) -> u16 {
        self.geography.areas[self.nearest_index(x, z)]
    }

    /// The refined sample at a world address (centimetres): the reference sampler.
    pub fn sample(&self, x: i64, z: i64) -> AmplifiedSample {
        let (cell, fx, fz) = self.cell_at(x, z);
        self.evaluate(&cell, x, z, fx, fz)
    }

    /// Final height in millimetres at a world address (centimetres).
    pub fn height_mm(&self, x: i64, z: i64) -> i32 {
        self.sample(x, z).height
    }

    /// The authored ground after overrides, millimetres.
    pub fn ground_mm(&self, x: i64, z: i64) -> i32 {
        let window = self.geography.window;
        crate::imported::bilinear_ground(window, &self.ground, x, z) * 10
    }

    /// A block of the target lattice, one source cell at a time: the
    /// whole-region path.
    pub fn generate(&self, rect: SampleRect) -> AmplifiedGrid {
        let lattice = self.rect_lattice(rect);
        let mut heights = Vec::with_capacity(lattice.len());
        let mut constraint = Vec::with_capacity(lattice.len());
        let mut cached: Option<Cell> = None;
        for row in 0..i64::from(rect.rows) {
            let z = lattice.z(row);
            for column in 0..i64::from(rect.columns) {
                let x = lattice.x(column);
                let (cell_column, fx) = self.locate_x(x);
                let (cell_row, fz) = self.locate_z(z);
                let reuse = cached
                    .as_ref()
                    .is_some_and(|cell| cell.column == cell_column && cell.row == cell_row);
                if !reuse {
                    cached = Some(self.cell(cell_column, cell_row));
                }
                let cell = cached.as_ref().expect("the cell was just built");
                let sample = self.evaluate(cell, x, z, fx, fz);
                heights.push(sample.height);
                constraint.push(sample.constraint);
            }
        }
        AmplifiedGrid {
            lattice,
            heights,
            constraint,
        }
    }

    /// A block grown by `halo` samples on every side, each sample evaluated on
    /// its own with [`Self::sample`]: the tiled path.
    pub fn generate_tile(&self, rect: SampleRect, halo: u32) -> AmplifiedGrid {
        let grown = SampleRect {
            column: rect.column - i64::from(halo),
            row: rect.row - i64::from(halo),
            columns: rect.columns + 2 * halo,
            rows: rect.rows + 2 * halo,
        };
        let lattice = self.rect_lattice(grown);
        let mut heights = Vec::with_capacity(lattice.len());
        let mut constraint = Vec::with_capacity(lattice.len());
        for row in 0..i64::from(grown.rows) {
            for column in 0..i64::from(grown.columns) {
                let sample = self.sample(lattice.x(column), lattice.z(row));
                heights.push(sample.height);
                constraint.push(sample.constraint);
            }
        }
        AmplifiedGrid {
            lattice,
            heights,
            constraint,
        }
    }

    /// The artifact header for a generated grid.
    pub fn header(&self, grid: &AmplifiedGrid) -> AmplifiedHeader {
        let geography = &self.geography;
        AmplifiedHeader {
            format: AMPLIFIED_FORMAT,
            version: AMPLIFIED_VERSION,
            revision: AMPLIFY_REVISION,
            source: SourceInfo {
                format: crate::imported::GEOGRAPHY_FIXTURE_FORMAT,
                version: crate::imported::GEOGRAPHY_FIXTURE_VERSION,
                fingerprint: geography.source_fingerprint.clone(),
                content_revision: geography.content_revision.clone(),
                input_digest: format!("{:016x}", geography.input_digest),
                window: geography.window,
            },
            fingerprint: format!("{:016x}", self.fingerprint),
            settings: self.settings.clone(),
            constraints: self.constraints.clone(),
            seeds: self.seeds.clone(),
            lattice: grid.lattice,
            height_unit: "mm",
            constraint_bits: "bits 0-1: 0 free, 1 weighted, 2 preserved, 3 overridden; bits 2-3: erosion protection of the nearest source sample (0 free, 1 blend, 2 exact)",
            water: WaterLevels {
                rivers: geography.rivers.clone(),
                lakes: geography.lakes.clone(),
            },
            findings: self.findings.clone(),
            digest: format!("{:016x}", grid.digest()),
            body_bytes: grid.heights.len() * 5,
        }
    }

    fn rect_lattice(&self, rect: SampleRect) -> SampleLattice {
        let full = self.lattice();
        SampleLattice {
            origin: [full.x(rect.column), full.z(rect.row)],
            step: full.step,
            columns: rect.columns,
            rows: rect.rows,
        }
    }

    fn locate_x(&self, x: i64) -> (usize, i64) {
        let window = self.geography.window;
        locate(x, window.origin[0], window.columns, window.step)
    }

    fn locate_z(&self, z: i64) -> (usize, i64) {
        let window = self.geography.window;
        locate(z, window.origin[1], window.rows, window.step)
    }

    fn cell_at(&self, x: i64, z: i64) -> (Cell, i64, i64) {
        let (column, fx) = self.locate_x(x);
        let (row, fz) = self.locate_z(z);
        (self.cell(column, row), fx, fz)
    }

    fn nearest_index(&self, x: i64, z: i64) -> usize {
        let window = self.geography.window;
        let (column, fx) = self.locate_x(x);
        let (row, fz) = self.locate_z(z);
        let half = i64::from(window.step);
        let column = column + usize::from(2 * fx > half);
        let row = row + usize::from(2 * fz > half);
        row * window.columns as usize + column
    }

    fn cell(&self, column: usize, row: usize) -> Cell {
        let window = self.geography.window;
        let (columns, rows) = (window.columns as usize, window.rows as usize);
        let index = |c: usize, r: usize| r * columns + c;
        let corners = [
            index(column, row),
            index(column + 1, row),
            index(column, row + 1),
            index(column + 1, row + 1),
        ];
        let mut neighbourhood = [[0.0; 4]; 4];
        for (j, line) in neighbourhood.iter_mut().enumerate() {
            let r = (row + j).saturating_sub(1).min(rows - 1);
            for (i, value) in line.iter_mut().enumerate() {
                let c = (column + i).saturating_sub(1).min(columns - 1);
                *value = f64::from(self.ground[index(c, r)]);
            }
        }
        let weight = corners.map(|corner| self.weight[corner]);
        let ridge = corners.map(|corner| self.ridge[corner]);
        let mut regions: Vec<(u16, [f64; 4], [f64; 4])> = Vec::new();
        if weight.iter().any(|w| *w > 0.0) {
            for (k, &corner) in corners.iter().enumerate() {
                let range =
                    self.member_offsets[corner] as usize..self.member_offsets[corner + 1] as usize;
                for &(region, share) in &self.members[range] {
                    let entry = match regions.iter().position(|entry| entry.0 == region) {
                        Some(position) => &mut regions[position],
                        None => {
                            regions.push((region, [0.0; 4], [0.0; 4]));
                            regions.last_mut().expect("just pushed")
                        }
                    };
                    entry.1[k] = share;
                }
            }
            regions.sort_unstable_by_key(|entry| entry.0);
            let step = i64::from(window.step);
            let corner_at = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dc, dr)| {
                (
                    i64::from(window.origin[0]) + (column + dc) as i64 * step,
                    i64::from(window.origin[1]) + (row + dr) as i64 * step,
                )
            });
            for entry in &mut regions {
                let seed = self.seeds[entry.0 as usize].terrain;
                for k in 0..4 {
                    entry.2[k] = self.detail(corner_at[k].0, corner_at[k].1, seed, ridge[k]);
                }
            }
        }
        Cell {
            column,
            row,
            ground: corners.map(|corner| i64::from(self.ground[corner])),
            neighbourhood,
            weight,
            amplitude: corners.map(|corner| self.amplitude[corner]),
            ridge,
            overridden: corners.iter().any(|&corner| self.overridden[corner]),
            erosion: corners.map(|corner| self.geography.erosion_protection[corner].class()),
            regions,
        }
    }

    fn evaluate(&self, cell: &Cell, x: i64, z: i64, fx: i64, fz: i64) -> AmplifiedSample {
        let step = i64::from(self.geography.window.step);
        let [a, b, c, d] = cell.ground;
        let top = a * (step - fx) + b * fx;
        let bottom = c * (step - fx) + d * fx;
        let ground_cm = (top * (step - fz) + bottom * fz) / (step * step);
        let ground = (ground_cm * 10) as i32;
        let (u, v) = (fx as f64 / step as f64, fz as f64 / step as f64);
        let nearest = usize::from(2 * fx > step) + 2 * usize::from(2 * fz > step);
        let erosion = cell.erosion[nearest] << 2;
        let weight = bilerp(cell.weight, u, v);
        if weight <= 0.0 {
            let class = if cell.overridden {
                CONSTRAINT_OVERRIDDEN
            } else {
                CONSTRAINT_PRESERVED
            };
            return AmplifiedSample {
                height: ground,
                ground,
                weight: 0.0,
                constraint: class | erosion,
            };
        }
        let n = &cell.neighbourhood;
        let lines = n.map(|line| catmull_rom(line, u));
        // Clamped to the cell's corners, so steep authored edges do not ring.
        let inner = [n[1][1], n[1][2], n[2][1], n[2][2]];
        let low = inner.iter().copied().fold(f64::INFINITY, f64::min);
        let high = inner.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let cubic = catmull_rom(lines, v).clamp(low, high);
        let linear = bilerp(inner, u, v);
        let refine = (cubic - linear) / 100.0;
        let amplitude = bilerp(cell.amplitude, u, v);
        let ridge = bilerp(cell.ridge, u, v);
        let mut detail = 0.0;
        for (region, membership, corners) in &cell.regions {
            let share = bilerp(*membership, u, v);
            if share <= 0.0 {
                continue;
            }
            let seed = self.seeds[*region as usize].terrain;
            detail += share * (self.detail(x, z, seed, ridge) - bilerp(*corners, u, v));
        }
        let offset = weight * (refine + amplitude * detail);
        let height = ground + (offset * 1000.0).round() as i32;
        let class = if weight >= 1.0 {
            CONSTRAINT_FREE
        } else {
            CONSTRAINT_WEIGHTED
        };
        AmplifiedSample {
            height,
            ground,
            weight,
            constraint: class | erosion,
        }
    }

    /// Multi-octave detail in roughly `-1..1`, ridged by `ridge`.
    fn detail(&self, x: i64, z: i64, seed: u32, ridge: f64) -> f64 {
        let mut total = 0.0;
        for (octave, &(wavelength, gain)) in self.octaves.iter().enumerate() {
            let seed = seed.wrapping_add((octave as u32).wrapping_mul(0x9e37_79b9));
            let n = value_noise(x as f64 / wavelength, z as f64 / wavelength, seed);
            let shaped = n + ridge * ((1.0 - 2.0 * n.abs()) - n);
            total += gain * shaped;
        }
        total
    }

    fn compute_fingerprint(&self) -> u64 {
        let mut hash = StableHash::new("worldgen.amplify.v1");
        hash.u32(AMPLIFY_REVISION);
        hash.bytes(&self.geography.input_digest.to_le_bytes());
        let settings = &self.settings;
        hash.u32(settings.subdivision);
        hash.u32(settings.seed.map_or(0, |_| 1));
        hash.u32(settings.seed.unwrap_or(0));
        hash.u32(settings.area_seeds.len() as u32);
        for (area, seed) in &settings.area_seeds {
            hash.bytes(&area.to_le_bytes());
            hash.u32(*seed);
        }
        let profile = |hash: &mut StableHash, profile: TerrainProfile| {
            for value in [profile.roughness, profile.slope_gain, profile.ridge] {
                hash.bytes(&value.to_bits().to_le_bytes());
            }
        };
        profile(&mut hash, settings.profile);
        hash.u32(settings.area_profiles.len() as u32);
        for (area, local) in &settings.area_profiles {
            hash.bytes(&area.to_le_bytes());
            for value in [local.roughness, local.slope_gain, local.ridge] {
                match value {
                    None => hash.bytes(&[0]),
                    Some(value) => {
                        hash.bytes(&[1]);
                        hash.bytes(&value.to_bits().to_le_bytes());
                    }
                }
            }
        }
        hash.u32(settings.region_blend_cells);
        hash.u32(settings.protection_ramp_cells);
        hash.bytes(&settings.blend_weight.to_bits().to_le_bytes());
        let mut overrides: Vec<_> = self.constraints.overrides.iter().collect();
        overrides.sort_by(|a, b| (a.cell, &a.source, a.height).cmp(&(b.cell, &b.source, b.height)));
        hash.u32(overrides.len() as u32);
        for edit in overrides {
            hash.u32(edit.cell[0]);
            hash.u32(edit.cell[1]);
            hash.bytes(&edit.height.to_le_bytes());
            hash.str(&edit.source);
        }
        hash.u32(self.constraints.precedence.len() as u32);
        for source in &self.constraints.precedence {
            hash.str(source);
        }
        hash.finish()
    }

    /// Whether every point of the cell around `(x, z)` keeps the ground.
    pub fn is_preserved(&self, x: i64, z: i64) -> bool {
        let (column, _) = self.locate_x(x);
        let (row, _) = self.locate_z(z);
        let columns = self.geography.window.columns as usize;
        [(0, 0), (1, 0), (0, 1), (1, 1)]
            .iter()
            .all(|(dc, dr)| self.weight[(row + dr) * columns + column + dc] <= 0.0)
    }

    /// Inconsistencies of the source itself, which generation carries through
    /// unchanged (it neither causes nor repairs them).
    pub fn findings(&self) -> &[SourceFinding] {
        &self.findings
    }

    /// Protected road and river profiles must agree with the ground the
    /// build preserves under them (overrides included).
    fn corridor_conflicts(&self) -> Vec<ConstraintConflict> {
        let geography = &self.geography;
        let ground = |x: i64, z: i64| {
            i64::from(crate::imported::bilinear_ground(
                geography.window,
                &self.ground,
                x,
                z,
            ))
        };
        let roads = geography.roads.iter().map(|road| {
            let points = road.profile.iter().map(|p| (p[1], p[2], p[3]));
            (format!("road {}", road.name), points.collect::<Vec<_>>())
        });
        let rivers = geography.rivers.iter().map(|river| {
            let points = river.profile.iter().map(|p| (p[1], p[2], p[3]));
            (format!("river {}", river.name), points.collect::<Vec<_>>())
        });
        let mut conflicts = Vec::new();
        for (source, points) in roads.chain(rivers) {
            for (x, z, recorded) in points {
                let protected = geography.contains(x, z) && self.is_preserved(x, z);
                if protected && ground(x, z) != recorded {
                    conflicts.push(ConstraintConflict {
                        kind: ConflictKind::CorridorMismatch,
                        at: [x, z],
                        claims: vec![
                            Claim {
                                source: source.clone(),
                                height: recorded,
                            },
                            Claim {
                                source: "ground".to_string(),
                                height: ground(x, z),
                            },
                        ],
                    });
                }
            }
        }
        conflicts
    }
}

/// What is inconsistent in the source itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FindingKind {
    /// A river's authored ground lies above its own water surface.
    RiverBedAboveSurface,
    /// A lake's authored ground at its centre lies above its water surface.
    LakeCentreAboveSurface,
}

/// One inconsistency of the source, reported and carried through unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceFinding {
    pub kind: FindingKind,
    pub name: String,
    /// World position, centimetres.
    pub at: [i64; 2],
    /// Centimetres.
    pub ground: i64,
    /// Centimetres.
    pub surface: i64,
}

fn source_findings(geography: &ImportedGeography) -> Vec<SourceFinding> {
    let mut findings = Vec::new();
    for river in &geography.rivers {
        for &[_, x, z, ground, surface] in &river.profile {
            if geography.contains(x, z) && ground > surface {
                findings.push(SourceFinding {
                    kind: FindingKind::RiverBedAboveSurface,
                    name: river.name.clone(),
                    at: [x, z],
                    ground,
                    surface,
                });
            }
        }
    }
    for lake in &geography.lakes {
        let [x, z] = lake.centre.map(i64::from);
        let ground = i64::from(geography.ground_at(x, z));
        if geography.contains(x, z) && ground > i64::from(lake.surface) {
            findings.push(SourceFinding {
                kind: FindingKind::LakeCentreAboveSurface,
                name: lake.name.clone(),
                at: [x, z],
                ground,
                surface: i64::from(lake.surface),
            });
        }
    }
    findings
}

/// Step and normal changes between neighbouring refined samples.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContinuityStats {
    /// Neighbouring pairs (along x and z) where both samples carry detail.
    pub pairs: u64,
    /// Largest change of the detail (final minus ground) between neighbours, mm.
    pub max_detail_step_mm: i64,
    pub mean_detail_step_mm: f64,
    /// Largest angle between neighbouring normals, degrees.
    pub max_normal_turn_degrees: f64,
    /// The same over the authored ground alone, for comparison.
    pub max_ground_normal_turn_degrees: f64,
}

fn angle_degrees(n0: [f64; 3], n1: [f64; 3]) -> f64 {
    let dot = n0[0] * n1[0] + n0[1] * n1[1] + n0[2] * n1[2];
    dot.clamp(-1.0, 1.0).acos().to_degrees()
}

/// [`ContinuityStats`] for neighbours whose nearest source samples lie in
/// different areas, carry different biome labels, or neither.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContinuityReport {
    pub area_borders: ContinuityStats,
    pub biome_borders: ContinuityStats,
    pub elsewhere: ContinuityStats,
}

impl AmplifiedTerrain {
    /// Normal of the authored ground from central differences over `step` cm.
    fn ground_normal(&self, x: i64, z: i64, step: i64) -> [f64; 3] {
        let height = |x: i64, z: i64| f64::from(self.ground_mm(x, z)) / 1000.0;
        let run = 2.0 * step as f64 / 100.0;
        let gx = (height(x + step, z) - height(x - step, z)) / run;
        let gz = (height(x, z + step) - height(x, z - step)) / run;
        let length = (gx * gx + 1.0 + gz * gz).sqrt();
        [-gx / length, 1.0 / length, -gz / length]
    }

    /// How smoothly detail continues across area and biome borders compared with
    /// everywhere else, over a generated grid.
    pub fn continuity(&self, grid: &AmplifiedGrid) -> ContinuityReport {
        let lattice = grid.lattice;
        let mut report = ContinuityReport::default();
        let mut sums = [0.0f64; 3];
        let biomes = &self.geography.biomes;
        for row in 0..lattice.rows {
            for column in 0..lattice.columns {
                let here = grid.index(column, row);
                let (x, z) = (lattice.x(i64::from(column)), lattice.z(i64::from(row)));
                for (dc, dr) in [(1, 0), (0, 1)] {
                    let (c, r) = (column + dc, row + dr);
                    if c >= lattice.columns || r >= lattice.rows {
                        continue;
                    }
                    let there = grid.index(c, r);
                    let carries = |index: usize| grid.constraint[index] & 3 <= CONSTRAINT_WEIGHTED;
                    if !carries(here) || !carries(there) {
                        continue;
                    }
                    let (x1, z1) = (lattice.x(i64::from(c)), lattice.z(i64::from(r)));
                    let (a, b) = (self.nearest_index(x, z), self.nearest_index(x1, z1));
                    let slot = if self.geography.areas[a] != self.geography.areas[b] {
                        0
                    } else if biomes[a] != biomes[b] {
                        1
                    } else {
                        2
                    };
                    let step = i64::from(grid.heights[there] - grid.heights[here])
                        - i64::from(self.ground_mm(x1, z1) - self.ground_mm(x, z));
                    let turn = match (grid.normal(column, row), grid.normal(c, r)) {
                        (Some(n0), Some(n1)) => angle_degrees(n0, n1),
                        _ => 0.0,
                    };
                    let ground_turn = angle_degrees(
                        self.ground_normal(x, z, lattice.step),
                        self.ground_normal(x1, z1, lattice.step),
                    );
                    let stats = match slot {
                        0 => &mut report.area_borders,
                        1 => &mut report.biome_borders,
                        _ => &mut report.elsewhere,
                    };
                    stats.pairs += 1;
                    stats.max_detail_step_mm = stats.max_detail_step_mm.max(step.abs());
                    stats.max_normal_turn_degrees = stats.max_normal_turn_degrees.max(turn);
                    stats.max_ground_normal_turn_degrees =
                        stats.max_ground_normal_turn_degrees.max(ground_turn);
                    sums[slot] += step.abs() as f64;
                }
            }
        }
        for (stats, sum) in [
            &mut report.area_borders,
            &mut report.biome_borders,
            &mut report.elsewhere,
        ]
        .into_iter()
        .zip(sums)
        {
            if stats.pairs > 0 {
                stats.mean_detail_step_mm = sum / stats.pairs as f64;
            }
        }
        report
    }
}

impl FinalSurface for AmplifiedTerrain {
    fn source(&self) -> SurfaceSource {
        SurfaceSource::Imported {
            format: AMPLIFIED_FORMAT,
            version: AMPLIFIED_VERSION,
        }
    }

    /// The height at the nearest centimetre address, in metres: the imported
    /// profile resolves positions to its source's unit.
    fn height(&self, x: f32, z: f32) -> f32 {
        let address = |value: f32| (f64::from(value) * 100.0).round() as i64;
        (f64::from(self.height_mm(address(x), address(z))) / 1000.0) as f32
    }
}

fn validate_settings(
    geography: &ImportedGeography,
    settings: &AmplifySettings,
) -> Result<(), AmplifyError> {
    let step = geography.window.step;
    if settings.subdivision == 0 || step % settings.subdivision as i32 != 0 {
        return Err(AmplifyError::Settings(format!(
            "subdivision {} must divide the source step {step}",
            settings.subdivision
        )));
    }
    let profiles = std::iter::once(settings.profile).chain(
        settings
            .area_profiles
            .values()
            .map(|local| local.apply(settings.profile)),
    );
    for profile in profiles {
        let values = [profile.roughness, profile.slope_gain, profile.ridge];
        if values
            .iter()
            .any(|value| !value.is_finite() || *value < 0.0)
            || profile.ridge > 1.0
        {
            return Err(AmplifyError::Settings(format!(
                "profile {profile:?} needs finite, non-negative values and a ridge of at most 1"
            )));
        }
    }
    if !(0.0..=1.0).contains(&settings.blend_weight) {
        return Err(AmplifyError::Settings(format!(
            "blend weight {} is outside 0..=1",
            settings.blend_weight
        )));
    }
    Ok(())
}

/// Chebyshev (8-neighbour) distance to the nearest `true` sample, capped at `cap`.
pub(crate) fn chebyshev_distance(
    sources: &[bool],
    columns: usize,
    rows: usize,
    cap: u32,
) -> Vec<u32> {
    let mut distance: Vec<u32> = sources
        .iter()
        .map(|&source| if source { 0 } else { cap })
        .collect();
    let mut frontier: Vec<usize> = (0..sources.len()).filter(|&i| sources[i]).collect();
    let mut level = 0;
    while !frontier.is_empty() && level + 1 < cap {
        level += 1;
        let mut next = Vec::new();
        for index in frontier {
            let (column, row) = (index % columns, index / columns);
            for r in row.saturating_sub(1)..=(row + 1).min(rows - 1) {
                for c in column.saturating_sub(1)..=(column + 1).min(columns - 1) {
                    let neighbour = r * columns + c;
                    if distance[neighbour] > level {
                        distance[neighbour] = level;
                        next.push(neighbour);
                    }
                }
            }
        }
        frontier = next;
    }
    distance
}

/// Zero up to one sample from exact protection, then a smoothstep over `cells`.
fn ramp(distance: u32, cells: u32) -> f64 {
    if distance <= 1 {
        0.0
    } else if cells == 0 {
        1.0
    } else {
        smoothstep((f64::from(distance - 1) / f64::from(cells)).min(1.0))
    }
}

/// Per-sample shares of each label inside a `(2r + 1)²` box (clipped to the
/// grid), as `(offsets, (label, share))`.
fn blur_membership(
    labels: &[u16],
    label_count: usize,
    columns: usize,
    rows: usize,
    radius: usize,
) -> (Vec<u32>, Vec<(u16, f64)>) {
    // Integral image per label: sums[label][(r + 1) * (columns + 1) + c + 1].
    let stride = columns + 1;
    let mut sums = vec![0u32; label_count * stride * (rows + 1)];
    for row in 0..rows {
        for column in 0..columns {
            let here = labels[row * columns + column] as usize;
            for label in 0..label_count {
                let base = label * stride * (rows + 1);
                let value = u32::from(label == here)
                    + sums[base + row * stride + column + 1]
                    + sums[base + (row + 1) * stride + column]
                    - sums[base + row * stride + column];
                sums[base + (row + 1) * stride + column + 1] = value;
            }
        }
    }
    let mut offsets = Vec::with_capacity(labels.len() + 1);
    let mut members = Vec::new();
    for row in 0..rows {
        let (r0, r1) = (row.saturating_sub(radius), (row + radius + 1).min(rows));
        for column in 0..columns {
            let (c0, c1) = (
                column.saturating_sub(radius),
                (column + radius + 1).min(columns),
            );
            offsets.push(members.len() as u32);
            let total = ((r1 - r0) * (c1 - c0)) as f64;
            for label in 0..label_count {
                let base = label * stride * (rows + 1);
                let count = sums[base + r1 * stride + c1] + sums[base + r0 * stride + c0]
                    - sums[base + r0 * stride + c1]
                    - sums[base + r1 * stride + c0];
                if count > 0 {
                    members.push((label as u16, f64::from(count) / total));
                }
            }
        }
    }
    offsets.push(members.len() as u32);
    (offsets, members)
}

fn bilerp([a, b, c, d]: [f64; 4], u: f64, v: f64) -> f64 {
    (a * (1.0 - u) + b * u) * (1.0 - v) + (c * (1.0 - u) + d * u) * v
}

/// Catmull-Rom through `p[1]` (t = 0) and `p[2]` (t = 1).
fn catmull_rom([p0, p1, p2, p3]: [f64; 4], t: f64) -> f64 {
    0.5 * (2.0 * p1
        + t * ((p2 - p0)
            + t * ((2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) + t * (3.0 * (p1 - p2) + p3 - p0))))
}

pub(crate) fn smoothstep(t: f64) -> f64 {
    t * t * (3.0 - 2.0 * t)
}

pub(crate) fn value_noise(x: f64, z: f64, seed: u32) -> f64 {
    let (xf, zf) = (x.floor(), z.floor());
    let (xi, zi) = (xf as i64, zf as i64);
    let (tx, tz) = (smoothstep(x - xf), smoothstep(z - zf));
    let top = lattice_value(xi, zi, seed) * (1.0 - tx) + lattice_value(xi + 1, zi, seed) * tx;
    let bottom =
        lattice_value(xi, zi + 1, seed) * (1.0 - tx) + lattice_value(xi + 1, zi + 1, seed) * tx;
    top * (1.0 - tz) + bottom * tz
}

/// A value in `-1..1` for one integer lattice point.
fn lattice_value(x: i64, z: i64, seed: u32) -> f64 {
    let mut value = (x as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ (z as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f)
        ^ u64::from(seed).wrapping_mul(0x1656_67b1_9e37_79f9);
    value ^= value >> 33;
    value = value.wrapping_mul(0xff51_afd7_ed55_8ccd);
    value ^= value >> 33;
    value = value.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    value ^= value >> 33;
    (value >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catmull_rom_passes_through_its_inner_points() {
        assert_eq!(catmull_rom([3.0, 5.0, -2.0, 7.0], 0.0), 5.0);
        assert!((catmull_rom([3.0, 5.0, -2.0, 7.0], 1.0) + 2.0).abs() < 1e-12);
        assert_eq!(bilerp([1.0, 2.0, 3.0, 4.0], 0.0, 0.0), 1.0);
        assert_eq!(bilerp([1.0, 2.0, 3.0, 4.0], 1.0, 0.0), 2.0);
        assert_eq!(bilerp([1.0, 2.0, 3.0, 4.0], 1.0, 1.0), 4.0);
    }

    #[test]
    fn membership_shares_sum_to_one_and_blur_across_borders() {
        let (columns, rows) = (9, 3);
        let labels: Vec<u16> = (0..columns * rows)
            .map(|i| u16::from(i % columns >= 4))
            .collect();
        let (offsets, members) = blur_membership(&labels, 2, columns, rows, 2);
        for index in 0..labels.len() {
            let shares = &members[offsets[index] as usize..offsets[index + 1] as usize];
            let total: f64 = shares.iter().map(|(_, share)| share).sum();
            assert!((total - 1.0).abs() < 1e-12);
        }
        let mixed = |column: usize| offsets[column + 1] - offsets[column];
        assert_eq!(mixed(0), 1);
        assert_eq!(mixed(3), 2);
        assert_eq!(mixed(8), 1);
    }

    #[test]
    fn chebyshev_distance_counts_diagonal_steps_as_one() {
        let mut sources = vec![false; 25];
        sources[12] = true;
        let distance = chebyshev_distance(&sources, 5, 5, 9);
        assert_eq!(distance[0], 2);
        assert_eq!(distance[6], 1);
        assert_eq!(distance[12], 0);
        assert_eq!(ramp(1, 2), 0.0);
        assert_eq!(ramp(3, 2), 1.0);
    }

    #[test]
    fn lattice_values_are_spread_over_minus_one_to_one() {
        let values: Vec<f64> = (0..1000).map(|i| lattice_value(i, -i * 3, 7)).collect();
        assert!(values.iter().all(|v| (-1.0..1.0).contains(v)));
        let mean = values.iter().sum::<f64>() / values.len() as f64;
        assert!(mean.abs() < 0.1, "{mean}");
    }
}
