//! Offline road and bridge corridor proposals over a persisted eroded candidate.
//! See docs/erosion.md for units, scope and replay.
use graph_kernels::astar;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeSet, env, fs, path::Path};
use worldgen_core::{
    ERODED_FORMAT, ERODED_VERSION, EROSION_REVISION, EROSION_WATER, ErodedTerrain, SampleLattice,
};

type Cell = [u32; 2];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Request {
    terrain_digest: String,
    start: Cell,
    end: Cell,
    excluded: BTreeSet<Cell>,
    max_grade_permille: u32,
    max_water_cells: u32,
    bridge_penalty_mm: u32,
    rise_penalty: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Surface {
    format: String,
    version: u32,
    revision: u32,
    height_unit: String,
    lattice: SampleLattice,
    digest: String,
    body_bytes: usize,
}

struct Ground<'a> {
    lattice: SampleLattice,
    step_mm: u64,
    heights: &'a [u8],
    class: &'a [u8],
}

impl<'a> Ground<'a> {
    fn open(header: &Surface, body: &'a [u8], expected: &str) -> Result<Self, String> {
        let lattice = header.lattice;
        let size = (lattice.columns as usize)
            .checked_mul(lattice.rows as usize)
            .and_then(|n| n.checked_mul(10));
        if header.format != ERODED_FORMAT
            || header.version != ERODED_VERSION
            || header.revision != EROSION_REVISION
            || header.height_unit != "mm"
            || lattice.rows == 0
            || lattice.columns == 0
            || size != Some(body.len())
            || header.body_bytes != body.len()
            || header.digest != expected
            || format!("{:016x}", ErodedTerrain::artifact_digest(lattice, body)) != expected
        {
            return Err("stale or incompatible eroded terrain".into());
        }
        let step_mm = u64::try_from(lattice.step)
            .ok()
            .and_then(|cm| cm.checked_mul(10))
            .filter(|&mm| mm > 0)
            .ok_or("invalid terrain spacing")?;
        let n = lattice.len();
        Ok(Self {
            lattice,
            step_mm,
            heights: &body[..4 * n],
            class: &body[4 * n..5 * n],
        })
    }

    fn contains(&self, [x, z]: Cell) -> bool {
        x < self.lattice.columns && z < self.lattice.rows
    }
    fn index(&self, [x, z]: Cell) -> usize {
        z as usize * self.lattice.columns as usize + x as usize
    }
    fn wet(&self, p: Cell) -> bool {
        self.class[self.index(p)] & EROSION_WATER != 0
    }
    fn height(&self, p: Cell) -> i32 {
        let i = self.index(p) * 4;
        i32::from_le_bytes(self.heights[i..i + 4].try_into().unwrap())
    }

    fn route(&self, r: &Request) -> Result<Value, String> {
        if [r.start, r.end]
            .iter()
            .chain(&r.excluded)
            .any(|&p| !self.contains(p))
        {
            return Err("route endpoint or exclusion outside the terrain".into());
        }
        if [r.start, r.end]
            .iter()
            .any(|&p| self.wet(p) || r.excluded.contains(&p))
        {
            return Err("route endpoint must be on available dry ground".into());
        }
        // The largest simple path has at most N-1 edges. Bound its cost up front
        // so an unrepresentable objective never looks like a disconnected graph.
        let max_run =
            u64::from(self.lattice.columns.max(self.lattice.rows)).checked_mul(self.step_mm);
        let edge_max = max_run
            .and_then(|m| m.checked_add(u64::from(u32::MAX) * u64::from(r.rise_penalty)))
            .and_then(|m| {
                m.checked_add(u64::from(r.max_water_cells) * u64::from(r.bridge_penalty_mm))
            });
        if edge_max
            .and_then(|m| m.checked_mul(self.lattice.len() as u64))
            .is_none()
        {
            return Err("route cost exceeds supported integer range".into());
        }
        let mut expanded = 0u64;
        let path = astar(
            r.start,
            |p| *p == r.end,
            |&origin| {
                expanded += 1;
                let mut edges = Vec::with_capacity(4);
                for (dx, dz) in [(1, 0), (0, 1), (-1, 0), (0, -1)] {
                    let mut p = origin;
                    let mut water = 0u32;
                    while let (Some(x), Some(z)) =
                        (p[0].checked_add_signed(dx), p[1].checked_add_signed(dz))
                    {
                        p = [x, z];
                        if !self.contains(p) || r.excluded.contains(&p) {
                            break;
                        }
                        if self.wet(p) {
                            if water == r.max_water_cells {
                                break;
                            }
                            water += 1;
                            continue;
                        }
                        let run = self.step_mm * (1 + u64::from(water));
                        let rise = u64::from(self.height(origin).abs_diff(self.height(p)));
                        if u128::from(rise) * 1000
                            <= u128::from(run) * u128::from(r.max_grade_permille)
                        {
                            edges.push((
                                p,
                                run + rise * u64::from(r.rise_penalty)
                                    + u64::from(water) * u64::from(r.bridge_penalty_mm),
                            ));
                        }
                        break;
                    }
                }
                edges
            },
            |p| {
                (u64::from(p[0].abs_diff(r.end[0])) + u64::from(p[1].abs_diff(r.end[1])))
                    * self.step_mm
            },
        );
        let Some(path) = path else {
            return Ok(
                json!({"terrainDigest": r.terrain_digest, "status":"infeasible", "expanded":expanded}),
            );
        };
        let bridges: Vec<_> = path
            .nodes
            .windows(2)
            .filter(|pair| {
                pair[0][0].abs_diff(pair[1][0]) > 1 || pair[0][1].abs_diff(pair[1][1]) > 1
            })
            .collect();
        Ok(
            json!({"terrainDigest":r.terrain_digest,"status":"optimal","costMm":path.cost,
            "expanded":expanded,"cells":path.nodes,"bridgeBanks":bridges}),
        )
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args().skip(1).collect();
    let [directory, request] = args.as_slice() else {
        return Err("access_route ERODED_DIR REQUEST.json".into());
    };
    let directory = Path::new(directory);
    let r: Request = serde_json::from_slice(&fs::read(request)?)?;
    let header = serde_json::from_slice(&fs::read(directory.join("eroded.json"))?)?;
    let body = fs::read(directory.join("eroded.bin"))?;
    let ground = Ground::open(&header, &body, &r.terrain_digest)?;
    println!("{}", serde_json::to_string_pretty(&ground.route(&r)?)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_crossings_match_an_independent_dense_shortest_path_model() {
        let lattice = SampleLattice {
            origin: [0; 2],
            step: 100,
            columns: 3,
            rows: 3,
        };
        let heights: [i32; 9] = [100, 0, 100, 600, 0, 80, 120, 80, 400];
        let height_bytes: Vec<_> = heights.iter().flat_map(|h| h.to_le_bytes()).collect();
        // Exhaust all seven non-endpoint wet/dry classifications, with and
        // without the central exclusion and with two permitted deck gradients.
        for mask in 0..128 {
            let wet = |i: usize| (1..8).contains(&i) && mask & (1 << (i - 1)) != 0;
            let class: Vec<_> = (0..9)
                .map(|i| if wet(i) { EROSION_WATER } else { 0 })
                .collect();
            let ground = Ground {
                lattice,
                step_mm: 1000,
                heights: &height_bytes,
                class: &class,
            };
            for blocked in [false, true] {
                for grade in [100, 500] {
                    let r = Request {
                        terrain_digest: "tiny".into(),
                        start: [0, 0],
                        end: [2, 2],
                        excluded: if blocked {
                            BTreeSet::from([[1, 1]])
                        } else {
                            BTreeSet::new()
                        },
                        max_grade_permille: grade,
                        max_water_cells: 1,
                        bridge_penalty_mm: 900,
                        rise_penalty: 2,
                    };
                    // Form edges by considering ALL endpoint pairs, independently
                    // from the candidate's ray scan; then run Bellman-Ford.
                    let mut edges = [[None; 9]; 9];
                    for i in 0usize..9 {
                        for j in 0usize..9 {
                            if i == j || wet(i) || wet(j) || blocked && (i == 4 || j == 4) {
                                continue;
                            }
                            let (x, z) = (i % 3, i / 3);
                            let (u, v) = (j % 3, j / 3);
                            if x != u && z != v {
                                continue;
                            }
                            let d = x.abs_diff(u) + z.abs_diff(v);
                            if d == 2 && (!wet((i + j) / 2) || blocked && (i + j) / 2 == 4) {
                                continue;
                            }
                            let rise = heights[i].abs_diff(heights[j]) as usize;
                            if rise <= d * grade as usize {
                                edges[i][j] = Some((d * 1000 + (d - 1) * 900 + 2 * rise) as u64);
                            }
                        }
                    }
                    let mut distances = [u64::MAX; 9];
                    distances[0] = 0;
                    for _ in 1..9 {
                        let previous = distances;
                        for (i, row) in edges.iter().enumerate() {
                            for (j, weight) in row.iter().enumerate() {
                                if let Some(w) = weight {
                                    distances[j] = distances[j].min(previous[i].saturating_add(*w));
                                }
                            }
                        }
                    }
                    let answer = ground.route(&r).unwrap();
                    if distances[8] == u64::MAX {
                        assert_eq!(answer["status"], "infeasible");
                    } else {
                        assert_eq!(answer["costMm"], distances[8]);
                        let cells: Vec<Cell> =
                            serde_json::from_value(answer["cells"].clone()).unwrap();
                        let ids: Vec<_> =
                            cells.iter().map(|p| (p[1] * 3 + p[0]) as usize).collect();
                        assert_eq!(ids.first(), Some(&0));
                        assert_eq!(ids.last(), Some(&8));
                        let actual: u64 = ids
                            .windows(2)
                            .map(|pair| edges[pair[0]][pair[1]].unwrap())
                            .sum();
                        assert_eq!(actual, distances[8]);
                        let jumps = ids
                            .windows(2)
                            .filter(|p| p[0].abs_diff(p[1]) == 2 || p[0].abs_diff(p[1]) == 6)
                            .count();
                        assert_eq!(answer["bridgeBanks"].as_array().unwrap().len(), jumps);
                    }
                }
            }
        }
    }
}
