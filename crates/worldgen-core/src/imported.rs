//! An imported coarse geography: the versioned source of the imported terrain
//! profile (#88).
//!
//! The first importer reads the MMORPG's geography fixture
//! (`mmorpg.greyhaven.geography-fixture`, version 1; moenarch-games/mmorpg
//! `docs/GENERATION_FIXTURE.md`): a row-major block of an authored height grid
//! with, per sample, the named area, the biome label and a protection class per
//! generation layer, plus the road, river and lake profiles and shared area
//! edges sampled from the same ground. The fixture stays the producer's
//! artifact: it is read, validated and hashed here, never edited.
//!
//! Units are the fixture's: centimetres on both axes and in height, `+x` east,
//! `+z` south. Between grid samples the authored ground is bilinear with
//! truncating integer division, exactly as the producer's terrain samples it
//! ([`ImportedGeography::ground_at`]), so a preserved sample reproduces the
//! authored ground to the centimetre.

use std::{error::Error, fmt};

use serde::{Deserialize, Serialize};

use crate::{SeedValue, seeds::StableHash};

/// The fixture format this importer reads.
pub const GEOGRAPHY_FIXTURE_FORMAT: &str = "mmorpg.greyhaven.geography-fixture";
/// The fixture version this importer reads.
pub const GEOGRAPHY_FIXTURE_VERSION: u32 = 1;

/// How much generation may change one layer at one sample (the fixture's
/// `classes`, owner decision mmorpg#1392 Q2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Protection {
    /// Generate.
    Free,
    /// Generate within the authored influence, weighted towards the current value.
    Blend,
    /// Preserve the current value.
    Exact,
}

impl Protection {
    fn from_class(class: u8) -> Option<Self> {
        match class {
            0 => Some(Self::Free),
            1 => Some(Self::Blend),
            2 => Some(Self::Exact),
            _ => None,
        }
    }

    pub const fn class(self) -> u8 {
        self as u8
    }
}

/// The fixture as written by its producer. Only the parts generation reads are
/// declared; everything else in the file is ignored (it stays covered by the
/// producer's `fingerprint`).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeographyFixture {
    pub format: String,
    pub version: u32,
    #[serde(default)]
    pub fingerprint: String,
    #[serde(default)]
    pub content_revision: String,
    pub window: FixtureWindow,
    pub layers: FixtureLayers,
    pub protection: FixtureProtection,
    #[serde(default)]
    pub hydrology: FixtureHydrology,
    #[serde(default)]
    pub roads: Vec<FixtureRoad>,
    #[serde(default)]
    pub edges: Vec<FixtureEdge>,
    pub subject: FixtureSubject,
    #[serde(default)]
    pub seeds: FixtureSeeds,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FixtureWindow {
    /// World position of sample `(0, 0)`, in centimetres.
    pub origin: [i32; 2],
    /// Sample spacing, in centimetres.
    pub step: i32,
    pub columns: u32,
    pub rows: u32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FixtureLayers {
    /// Ground height per sample, centimetres.
    pub height: Vec<i32>,
    /// Named area per sample.
    pub area: Vec<u16>,
    /// Biome label per sample. Carried as context only: it never shapes the ground.
    pub biome: Vec<u8>,
}

/// Protection class per sample and layer: 0 free, 1 blend, 2 exact.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FixtureProtection {
    pub height: Vec<u8>,
    pub erosion: Vec<u8>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FixtureHydrology {
    #[serde(default)]
    pub rivers: Vec<FixtureRiver>,
    #[serde(default)]
    pub lakes: Vec<FixtureLake>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FixtureRiver {
    pub name: String,
    pub half_width: i32,
    /// `[along, x, z, ground, surface]`, downstream.
    pub profile: Vec<[i64; 5]>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FixtureLake {
    pub name: String,
    pub centre: [i32; 2],
    pub radii: [i32; 2],
    pub surface: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FixtureRoad {
    pub name: String,
    /// `[along, x, z, ground]`.
    pub profile: Vec<[i64; 4]>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FixtureEdge {
    pub neighbour: u16,
    #[serde(default)]
    pub outer: bool,
    /// `[x, z, ground]`.
    pub points: Vec<[i32; 3]>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FixtureSubject {
    pub area: u16,
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FixtureSeeds {
    #[serde(default)]
    pub region: Option<FixtureSeed>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FixtureSeed {
    pub value: SeedValue,
}

/// Why a fixture cannot be imported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportError {
    Format(String),
    Version(u32),
    Window(FixtureWindow),
    LayerLength {
        layer: &'static str,
        expected: usize,
        found: usize,
    },
    ProtectionClass {
        layer: &'static str,
        index: usize,
        class: u8,
    },
}

impl fmt::Display for ImportError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Format(format) => write!(
                formatter,
                "fixture format {format:?} is not {GEOGRAPHY_FIXTURE_FORMAT:?}"
            ),
            Self::Version(version) => write!(
                formatter,
                "fixture version {version} is not {GEOGRAPHY_FIXTURE_VERSION}"
            ),
            Self::Window(window) => write!(formatter, "fixture window {window:?} is not a grid"),
            Self::LayerLength {
                layer,
                expected,
                found,
            } => write!(
                formatter,
                "layer {layer} holds {found} samples, the window {expected}"
            ),
            Self::ProtectionClass {
                layer,
                index,
                class,
            } => write!(
                formatter,
                "protection.{layer}[{index}] is class {class}, not 0 (free), 1 (blend) or 2 (exact)"
            ),
        }
    }
}

impl Error for ImportError {}

/// A validated, hashed coarse geography: the shared context every region's
/// refinement reads and none of them may change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedGeography {
    pub(crate) window: FixtureWindow,
    pub(crate) heights: Vec<i32>,
    pub(crate) areas: Vec<u16>,
    pub(crate) biomes: Vec<u8>,
    pub(crate) height_protection: Vec<Protection>,
    pub(crate) erosion_protection: Vec<Protection>,
    pub(crate) rivers: Vec<FixtureRiver>,
    pub(crate) lakes: Vec<FixtureLake>,
    pub(crate) roads: Vec<FixtureRoad>,
    pub(crate) edges: Vec<FixtureEdge>,
    pub(crate) subject_area: u16,
    pub(crate) region_seed: Option<u32>,
    pub(crate) source_fingerprint: String,
    pub(crate) content_revision: String,
    pub(crate) input_digest: u64,
}

impl ImportedGeography {
    /// Validates a parsed fixture: its format and version, a grid of at least
    /// 2×2 samples, every layer's length and every protection class.
    pub fn from_fixture(fixture: GeographyFixture) -> Result<Self, ImportError> {
        if fixture.format != GEOGRAPHY_FIXTURE_FORMAT {
            return Err(ImportError::Format(fixture.format));
        }
        if fixture.version != GEOGRAPHY_FIXTURE_VERSION {
            return Err(ImportError::Version(fixture.version));
        }
        let window = fixture.window;
        if window.step <= 0 || window.columns < 2 || window.rows < 2 {
            return Err(ImportError::Window(window));
        }
        let samples = window.columns as usize * window.rows as usize;
        let check = |layer: &'static str, found: usize| {
            if found == samples {
                Ok(())
            } else {
                Err(ImportError::LayerLength {
                    layer,
                    expected: samples,
                    found,
                })
            }
        };
        check("height", fixture.layers.height.len())?;
        check("area", fixture.layers.area.len())?;
        check("biome", fixture.layers.biome.len())?;
        check("protection.height", fixture.protection.height.len())?;
        check("protection.erosion", fixture.protection.erosion.len())?;
        let classes = |layer: &'static str, classes: &[u8]| {
            classes
                .iter()
                .enumerate()
                .map(|(index, &class)| {
                    Protection::from_class(class).ok_or(ImportError::ProtectionClass {
                        layer,
                        index,
                        class,
                    })
                })
                .collect::<Result<Vec<_>, _>>()
        };
        let height_protection = classes("height", &fixture.protection.height)?;
        let erosion_protection = classes("erosion", &fixture.protection.erosion)?;
        let mut geography = Self {
            window,
            heights: fixture.layers.height,
            areas: fixture.layers.area,
            biomes: fixture.layers.biome,
            height_protection,
            erosion_protection,
            rivers: fixture.hydrology.rivers,
            lakes: fixture.hydrology.lakes,
            roads: fixture.roads,
            edges: fixture.edges,
            subject_area: fixture.subject.area,
            region_seed: fixture.seeds.region.map(|seed| seed.value.0),
            source_fingerprint: fixture.fingerprint,
            content_revision: fixture.content_revision,
            input_digest: 0,
        };
        geography.input_digest = geography.digest();
        Ok(geography)
    }

    pub fn window(&self) -> FixtureWindow {
        self.window
    }

    /// Authored ground heights, centimetres, row-major.
    pub fn heights(&self) -> &[i32] {
        &self.heights
    }

    pub fn areas(&self) -> &[u16] {
        &self.areas
    }

    pub fn biomes(&self) -> &[u8] {
        &self.biomes
    }

    pub fn height_protection(&self) -> &[Protection] {
        &self.height_protection
    }

    pub fn erosion_protection(&self) -> &[Protection] {
        &self.erosion_protection
    }

    pub fn rivers(&self) -> &[FixtureRiver] {
        &self.rivers
    }

    pub fn lakes(&self) -> &[FixtureLake] {
        &self.lakes
    }

    pub fn roads(&self) -> &[FixtureRoad] {
        &self.roads
    }

    pub fn edges(&self) -> &[FixtureEdge] {
        &self.edges
    }

    pub fn subject_area(&self) -> u16 {
        self.subject_area
    }

    /// The fixture's region seed, when it declares one.
    pub fn region_seed(&self) -> Option<u32> {
        self.region_seed
    }

    /// The producer's own fingerprint of the file (SHA-256, hex), passed through.
    pub fn source_fingerprint(&self) -> &str {
        &self.source_fingerprint
    }

    pub fn content_revision(&self) -> &str {
        &self.content_revision
    }

    /// A stable hash of everything generation reads from the fixture.
    pub fn input_digest(&self) -> u64 {
        self.input_digest
    }

    /// The distinct area IDs on the grid, ascending.
    pub fn area_ids(&self) -> Vec<u16> {
        let mut ids = self.areas.clone();
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    /// Whether `(x, z)` lies on the window, edges included.
    pub fn contains(&self, x: i64, z: i64) -> bool {
        let window = self.window;
        let far = |origin: i32, count: u32| {
            i64::from(origin) + i64::from(count - 1) * i64::from(window.step)
        };
        (i64::from(window.origin[0])..=far(window.origin[0], window.columns)).contains(&x)
            && (i64::from(window.origin[1])..=far(window.origin[1], window.rows)).contains(&z)
    }

    /// The authored ground at `(x, z)`: bilinear between samples with
    /// truncating integer division, clamped to the window's edge outside it.
    pub fn ground_at(&self, x: i64, z: i64) -> i32 {
        bilinear_ground(self.window, &self.heights, x, z)
    }

    fn digest(&self) -> u64 {
        let mut hash = StableHash::new("worldgen.imported-geography.v1");
        hash.str(GEOGRAPHY_FIXTURE_FORMAT);
        hash.u32(GEOGRAPHY_FIXTURE_VERSION);
        for value in [
            self.window.origin[0],
            self.window.origin[1],
            self.window.step,
        ] {
            hash.bytes(&value.to_le_bytes());
        }
        hash.u32(self.window.columns);
        hash.u32(self.window.rows);
        for height in &self.heights {
            hash.bytes(&height.to_le_bytes());
        }
        for area in &self.areas {
            hash.bytes(&area.to_le_bytes());
        }
        hash.bytes(&self.biomes);
        for (height, erosion) in self.height_protection.iter().zip(&self.erosion_protection) {
            hash.bytes(&[height.class() | erosion.class() << 2]);
        }
        hash.u32(self.rivers.len() as u32);
        for river in &self.rivers {
            hash.str(&river.name);
            hash.bytes(&river.half_width.to_le_bytes());
            hash.u32(river.profile.len() as u32);
            for sample in river.profile.iter().flatten() {
                hash.bytes(&sample.to_le_bytes());
            }
        }
        hash.u32(self.lakes.len() as u32);
        for lake in &self.lakes {
            hash.str(&lake.name);
            for value in [
                lake.centre[0],
                lake.centre[1],
                lake.radii[0],
                lake.radii[1],
                lake.surface,
            ] {
                hash.bytes(&value.to_le_bytes());
            }
        }
        hash.u32(self.roads.len() as u32);
        for road in &self.roads {
            hash.str(&road.name);
            hash.u32(road.profile.len() as u32);
            for sample in road.profile.iter().flatten() {
                hash.bytes(&sample.to_le_bytes());
            }
        }
        hash.u32(self.edges.len() as u32);
        for edge in &self.edges {
            hash.bytes(&edge.neighbour.to_le_bytes());
            hash.bytes(&[u8::from(edge.outer)]);
            hash.u32(edge.points.len() as u32);
            for value in edge.points.iter().flatten() {
                hash.bytes(&value.to_le_bytes());
            }
        }
        hash.bytes(&self.subject_area.to_le_bytes());
        match self.region_seed {
            None => hash.bytes(&[0]),
            Some(seed) => {
                hash.bytes(&[1]);
                hash.u32(seed);
            }
        }
        hash.finish()
    }
}

/// The cell holding `value` along one axis and the offset into it, clamped to
/// the grid: the producer's addressing, so a point on an inner sample belongs
/// to the cell after it and the last sample to the last cell.
pub(crate) fn locate(value: i64, origin: i32, count: u32, step: i32) -> (usize, i64) {
    let step = i64::from(step);
    let count = i64::from(count);
    let offset = (value - i64::from(origin)).clamp(0, (count - 1) * step);
    let cell = (offset / step).min(count - 2);
    (cell as usize, offset - cell * step)
}

/// Bilinear ground with truncating division, as the producer's terrain samples it.
pub(crate) fn bilinear_ground(window: FixtureWindow, heights: &[i32], x: i64, z: i64) -> i32 {
    let (column, fx) = locate(x, window.origin[0], window.columns, window.step);
    let (row, fz) = locate(z, window.origin[1], window.rows, window.step);
    let columns = window.columns as usize;
    let step = i64::from(window.step);
    let at = |c: usize, r: usize| i64::from(heights[r * columns + c]);
    let top = at(column, row) * (step - fx) + at(column + 1, row) * fx;
    let bottom = at(column, row + 1) * (step - fx) + at(column + 1, row + 1) * fx;
    ((top * (step - fz) + bottom * fz) / (step * step)) as i32
}
