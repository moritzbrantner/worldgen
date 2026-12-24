//! One placed thing, the rectangles that select them, and the order, hash and difference of whole
//! sets.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::{Deserialize, Serialize};

use super::{Collision, PlacementKind, ScatterSettings};
use crate::seeds::StableHash;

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

    pub(super) fn touches_disc(&self, x: i64, z: i64, radius: i64) -> bool {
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

pub(super) fn hash_placements(hash: &mut StableHash, placements: &[Placement]) {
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
