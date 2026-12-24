//! The authored exclusion guides of a geography fixture: protection classes, named rules, points
//! with a clearance, road and river corridors and proposed settlements.

use serde::{Deserialize, Serialize};

use super::{GuideLayer, ScatterError, ScatterRect};
use crate::{FixtureRiver, FixtureRoad, FixtureWindow, Protection, seeds::StableHash};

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
    pub(super) window: FixtureWindow,
    scatter: Vec<Protection>,
    cosmetic: Vec<Protection>,
    pub(super) rule_bits: Vec<u64>,
    pub(super) rules: Vec<(u32, String, Protection, Protection)>,
    pub(super) points: Vec<GuidePoint>,
    pub(super) corridors: Vec<Corridor>,
    settlement: Vec<ScatterRect>,
    settlement_bounds: Option<ScatterRect>,
    pub(super) fingerprint: String,
    pub(super) digest: u64,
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

/// Squared distance, in square centimetres, from a point to a polyline.
pub(super) fn corridor_distance_sq(points: &[[i64; 2]], x: i64, z: i64) -> f64 {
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
