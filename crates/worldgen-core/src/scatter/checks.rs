//! The candidate's invariants, counted by brute force and independently of the generator's own
//! neighbour logic.

use std::collections::{BTreeSet, HashMap};

use serde::{Deserialize, Serialize};

use super::{
    Placement, PlacementKind, PlacementOrigin, ScatterWorkbench, guides::corridor_distance_sq,
    settings::metres_cm,
};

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

impl ScatterWorkbench {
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
}
