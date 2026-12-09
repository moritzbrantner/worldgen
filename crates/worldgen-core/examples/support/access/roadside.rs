//! Allocate discrete roadside building footprints on an existing corridor.
use super::{Cell, Ground, Request};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use worldgen_core::EROSION_PROTECTED;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Route {
    terrain_digest: String,
    status: String,
    pub(crate) cells: Vec<Cell>,
    pub(crate) bridge_banks: Vec<[Cell; 2]>,
    pub(crate) cost_mm: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Demand {
    buildings: Vec<Building>,
    max_grade_permille: u32,
    search_nodes: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Building {
    id: String,
    frontage: u32,
    depth: u32,
}

/// Inclusive bounds in lattice samples. The door occupies a boundary sample.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
pub(crate) struct Plot {
    pub(crate) min: Cell,
    pub(crate) max: Cell,
    door: Cell,
    road: Cell,
}

fn overlaps(a: Plot, b: Plot) -> bool {
    (0..2).all(|axis| a.min[axis] <= b.max[axis] && b.min[axis] <= a.max[axis])
}

// Replay each supplied edge, accepting alternative feasible routes. The parcel
// objective does not depend on the upstream path being shortest.
fn check_route(g: &Ground, r: &Request, path: &Route) -> Result<(), String> {
    g.validate_request(r)?;
    if path.terrain_digest != r.terrain_digest
        || path.status != "optimal"
        || path.cells.first() != Some(&r.start)
        || path.cells.last() != Some(&r.end)
        || path.cells.iter().collect::<BTreeSet<_>>().len() != path.cells.len()
    {
        return Err("stale or invalid route witness".into());
    }
    let mut cost = 0u64;
    let mut bridges = Vec::new();
    for pair in path.cells.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let dx = (i64::from(b[0]) - i64::from(a[0])).signum() as i32;
        let dz = (i64::from(b[1]) - i64::from(a[1])).signum() as i32;
        if (dx == 0) == (dz == 0) {
            return Err("non-cardinal route edge".into());
        }
        let (to, edge) = g.edge(a, dx, dz, r).ok_or("forbidden route edge")?;
        if to != b {
            return Err("route edge skips its dry neighbour or bridge bank".into());
        }
        cost = cost.checked_add(edge).ok_or("route cost overflow")?;
        if a[0].abs_diff(b[0]) > 1 || a[1].abs_diff(b[1]) > 1 {
            bridges.push([a, b]);
        }
    }
    if cost != path.cost_mm || bridges != path.bridge_banks {
        return Err("route cost or bridge witness mismatch".into());
    }
    Ok(())
}

fn grade_ok(g: &Ground, a: Cell, b: Cell, max_grade: u32) -> bool {
    u128::from(g.height(a).abs_diff(g.height(b))) * 1000
        <= u128::from(g.step_mm) * u128::from(max_grade)
}

fn candidates(
    g: &Ground,
    blocked: &BTreeSet<Cell>,
    path: &Route,
    b: &Building,
    grade: u32,
) -> Vec<Plot> {
    let mut plots = BTreeSet::new();
    for segment in path.cells.windows(2) {
        // Only a pair of dry consecutive samples gives an entrance a road heading.
        if segment[0][0]
            .abs_diff(segment[1][0])
            .max(segment[0][1].abs_diff(segment[1][1]))
            != 1
        {
            continue;
        }
        let along = usize::from(segment[0][0] == segment[1][0]);
        let across = 1 - along;
        for &road in segment {
            for sign in [-1, 1] {
                let mut door = road;
                let Some(v) = road[across].checked_add_signed(sign) else {
                    continue;
                };
                door[across] = v;
                let mut min = door;
                let Some(start) = road[along].checked_sub((b.frontage - 1) / 2) else {
                    continue;
                };
                min[along] = start;
                if sign < 0 {
                    let Some(v) = door[across].checked_sub(b.depth - 1) else {
                        continue;
                    };
                    min[across] = v;
                }
                let mut max = min;
                let (Some(last), Some(back)) = (
                    min[along].checked_add(b.frontage - 1),
                    min[across].checked_add(b.depth - 1),
                ) else {
                    continue;
                };
                max[along] = last;
                max[across] = back;
                if !g.contains(max) || !grade_ok(g, road, door, grade) {
                    continue;
                }
                let allowed = (min[1]..=max[1]).all(|z| {
                    (min[0]..=max[0]).all(|x| {
                        let p = [x, z];
                        !blocked.contains(&p)
                            && !g.wet(p)
                            && g.class[g.index(p)] & 3 != EROSION_PROTECTED
                            && (x == min[0] || grade_ok(g, p, [x - 1, z], grade))
                            && (z == min[1] || grade_ok(g, p, [x, z - 1], grade))
                    })
                });
                if allowed {
                    plots.insert(Plot {
                        min,
                        max,
                        door,
                        road,
                    });
                }
            }
        }
    }
    plots.into_iter().collect()
}

struct Search<'a> {
    options: &'a [Vec<Plot>],
    nodes: u64,
    budget: u64,
    interrupted: bool,
    best: Vec<(usize, Plot)>,
}

impl Search<'_> {
    fn visit(&mut self, i: usize, placed: &mut Vec<(usize, Plot)>) {
        if placed.len() > self.best.len() {
            self.best.clone_from(placed);
        }
        if placed.len() + self.options.len() - i <= self.best.len() {
            return;
        }
        if self.nodes == self.budget {
            self.interrupted = true;
            return;
        }
        self.nodes += 1;
        for &plot in &self.options[i] {
            if placed.iter().all(|&(_, p)| !overlaps(p, plot)) {
                placed.push((i, plot));
                self.visit(i + 1, placed);
                placed.pop();
                if self.interrupted || self.best.len() == self.options.len() {
                    return;
                }
            }
        }
        self.visit(i + 1, placed);
    }
}

pub(crate) fn allocate(
    g: &Ground,
    r: &Request,
    path: &Route,
    demand: &Demand,
) -> Result<Value, String> {
    check_route(g, r, path)?;
    // Bound the depth of the recursive search independently of the caller's node budget.
    if demand.buildings.len() > 64 {
        return Err("at most 64 building requests are supported".into());
    }
    let mut ids = BTreeSet::new();
    if demand
        .buildings
        .iter()
        .any(|b| b.id.is_empty() || !ids.insert(&b.id) || b.frontage == 0 || b.depth == 0)
    {
        return Err(
            "building ids must be nonempty and unique, with positive frontage and depth".into(),
        );
    }
    let blocked = r.excluded.iter().chain(&path.cells).copied().collect();
    let options = demand
        .buildings
        .iter()
        .map(|b| candidates(g, &blocked, path, b, demand.max_grade_permille))
        .collect::<Vec<_>>();
    let mut search = Search {
        options: &options,
        nodes: 0,
        budget: demand.search_nodes,
        interrupted: false,
        best: vec![],
    };
    search.visit(0, &mut Vec::new());
    let upper = options.iter().filter(|o| !o.is_empty()).count();
    let candidate_counts: Vec<_> = options.iter().map(Vec::len).collect();
    let complete = !search.interrupted || search.best.len() == upper;
    let plots: Vec<_> = search
        .best
        .iter()
        .map(|&(i, p)| json!({"building":demand.buildings[i].id,"plot":p}))
        .collect();
    Ok(
        json!({"terrainDigest":r.terrain_digest,"routeCells":path.cells,"routeCostMm":path.cost_mm,"status":if complete {"optimal"} else {"feasible"},"placed":plots.len(),"upperBound":if complete {plots.len()} else {upper},"searchNodes":search.nodes,"candidateCounts":candidate_counts,"plots":plots}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use worldgen_core::{EROSION_WATER, SampleLattice};

    const LATTICE: SampleLattice = SampleLattice {
        origin: [0; 2],
        step: 100,
        columns: 4,
        rows: 3,
    };

    fn request() -> Request {
        Request {
            terrain_digest: "tiny".into(),
            start: [0, 1],
            end: [3, 1],
            excluded: BTreeSet::new(),
            max_grade_permille: 50,
            max_water_cells: 1,
            bridge_penalty_mm: 100,
            rise_penalty: 1,
        }
    }

    fn demand(search_nodes: u64) -> Demand {
        Demand {
            buildings: [("a", 3), ("b", 2), ("c", 2)]
                .into_iter()
                .map(|(id, frontage)| Building {
                    id: id.into(),
                    frontage,
                    depth: 1,
                })
                .collect(),
            max_grade_permille: 100,
            search_nodes,
        }
    }

    #[test]
    fn small_roadside_allocation_matches_exhaustive_cell_masks() {
        let heights: [i32; 12] = [250, 50, 0, 0, 0, 0, 0, 0, 0, 120, 25, 0];
        let bytes: Vec<_> = heights.iter().flat_map(|h| h.to_le_bytes()).collect();
        let indices = [0, 1, 2, 3, 8, 9, 10, 11];
        for mask in 0u16..256 {
            let mut r = request();
            let mut class = [0; 12];
            for (bit, &i) in indices.iter().enumerate() {
                if mask & (1 << bit) != 0 {
                    match bit % 3 {
                        0 => class[i] = EROSION_PROTECTED,
                        1 => class[i] = EROSION_WATER,
                        _ => {
                            r.excluded.insert([(i % 4) as u32, (i / 4) as u32]);
                        }
                    }
                }
            }
            let g = Ground {
                lattice: LATTICE,
                step_mm: 1000,
                heights: &bytes,
                class: &class,
            };
            let route = serde_json::from_value(g.route(&r).unwrap()).unwrap();
            let options = |width: usize| {
                let mut masks = vec![0u16]; // Leave this building unplaced.
                for row in [0, 2] {
                    for start in 0..=4 - width {
                        let i = row * 4 + start;
                        let door = i + (width - 1) / 2;
                        let forbidden = (start..start + width).any(|x| {
                            class[row * 4 + x] != 0 || r.excluded.contains(&[x as u32, row as u32])
                        });
                        if !forbidden
                            && heights[door].abs() <= 100
                            && heights[i..i + width]
                                .windows(2)
                                .all(|p| p[0].abs_diff(p[1]) <= 100)
                        {
                            masks.push(((1 << width) - 1) << i);
                        }
                    }
                }
                masks
            };
            let twos = options(2);
            let mut optimum = 0;
            for a in options(3) {
                for &b in &twos {
                    for &c in &twos {
                        if a & b == 0 && a & c == 0 && b & c == 0 {
                            optimum = optimum.max([a, b, c].iter().filter(|&&m| m != 0).count());
                        }
                    }
                }
            }

            let result = allocate(&g, &r, &route, &demand(10_000)).unwrap();
            assert_eq!(result["status"], "optimal", "mask {mask}");
            assert_eq!(result["placed"], optimum, "mask {mask}");
            assert_eq!(result["upperBound"], optimum, "mask {mask}");

            let mut used = 0;
            for placement in result["plots"].as_array().unwrap() {
                let p = &placement["plot"];
                let cell = |key| serde_json::from_value::<Cell>(p[key].clone()).unwrap();
                let (min, max, door, road) = (cell("min"), cell("max"), cell("door"), cell("road"));
                let width = if placement["building"] == "a" { 3 } else { 2 };
                assert_eq!(max[0] - min[0] + 1, width);
                assert_eq!(min[1], max[1]);
                assert_eq!(door, [min[0] + (width - 1) / 2, min[1]]);
                assert_eq!(road, [door[0], 1]);
                let footprint = (((1 << width) - 1) << (min[1] * 4 + min[0])) as u16;
                assert!(options(width as usize).contains(&footprint));
                assert_eq!(footprint & used, 0);
                used |= footprint;
            }

            let bounded = allocate(&g, &r, &route, &demand(1)).unwrap();
            assert!(bounded["searchNodes"].as_u64().unwrap() <= 1);
            assert!(bounded["placed"].as_u64().unwrap() <= optimum as u64);
            assert!(bounded["upperBound"].as_u64().unwrap() >= optimum as u64);
            if bounded["status"] == "optimal" {
                assert_eq!(bounded["placed"], optimum);
            }
        }
    }

    #[test]
    fn malformed_route_and_demand_are_rejected() {
        let mut class = [0; 12];
        class[5] = EROSION_WATER;
        let g = Ground {
            lattice: LATTICE,
            step_mm: 1000,
            heights: &[0; 48],
            class: &class,
        };
        let r = request();
        let route = g.route(&r).unwrap();
        assert_eq!(route["bridgeBanks"], json!([[[0, 1], [2, 1]]]));
        for (field, invalid) in [
            ("terrainDigest", json!("stale")),
            ("status", json!("feasible")),
            ("costMm", json!(1)),
            ("bridgeBanks", json!([])),
            ("cells", json!([[0, 1], [3, 1]])),
            ("cells", json!([[0, 1], [4, 1], [3, 1]])),
            ("cells", json!([[0, 1], [2, 1], [0, 1], [3, 1]])),
        ] {
            let mut forged = route.clone();
            forged[field] = invalid;
            let forged = serde_json::from_value(forged).unwrap();
            assert!(allocate(&g, &r, &forged, &demand(100)).is_err(), "{field}");
        }
        let route = serde_json::from_value(route).unwrap();
        let mut invalid = demand(100);
        invalid.buildings[0].depth = 0;
        assert!(allocate(&g, &r, &route, &invalid).is_err());
        invalid.buildings[0].depth = 1;
        invalid.buildings[0].id = "b".into();
        assert!(allocate(&g, &r, &route, &invalid).is_err());
    }
}
