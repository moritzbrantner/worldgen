//! Level 1, the region (#259): where settlements stand and the roads between
//! them. A coarse plan any chunk evaluates the same way: each region cell
//! holds at most one hamlet or village at the most suitable of a few
//! candidate spots, neighbours are linked by the relative neighbourhood graph
//! of the sites, and each link is routed over the terrain as a least-cost
//! path (Galin et al., *Procedural Generation of Roads*, 2010, the road model
//! Emilien et al. 2012 build their villages' roads with). Every function here
//! is a pure function of the world and the rules.

use std::sync::Arc;

use graph_kernels::astar;

use super::geometry::{Bounds, along, chaikin, direction};
use super::rules::{SettlementRules, SuitabilityRules};
use super::{Memo, Site};
use crate::{TerrainSurface, cell_units, smoothstep};

/// How well the land at `(x, z)` suits building, `0` to `1` (#258): flat, low,
/// dry ground in the open plains, best by a river or lake but not in its
/// flood; little in deep forest, drylands and mountains. One density layer in
/// the manner of Horizon Zero Dawn's placement maps: a product of factors,
/// each a field worldgen already has.
pub fn suitability(surface: &TerrainSurface, rules: &SuitabilityRules, x: f32, z: f32) -> f32 {
    let sample = surface.sample(x, z);
    if sample.water.is_wet() {
        return 0.0;
    }
    let biome = rules.biome[sample.biome as usize];
    if biome <= 0.0 {
        return 0.0;
    }
    let probe = rules.probe;
    let dx = surface.height(x + probe, z) - surface.height(x - probe, z);
    let dz = surface.height(x, z + probe) - surface.height(x, z - probe);
    let slope = dx.hypot(dz) / (2.0 * probe);
    let flat = 1.0 - smoothstep(rules.flat[0], rules.flat[1], slope);
    let low = 1.0 - smoothstep(rules.low[0], rules.low[1], sample.height);
    let shore = surface.shore(x, z).outside;
    let by_water = 1.0 - smoothstep(rules.water_reach[0], rules.water_reach[1], shore);
    let keep = smoothstep(rules.water_keep[0], rules.water_keep[1], shore);
    biome * flat * low * keep * (1.0 + rules.water_bonus * by_water) / (1.0 + rules.water_bonus)
}

/// The region cell holding world `(x, z)`.
pub(crate) fn cell_of(rules: &SettlementRules, [x, z]: [f32; 2]) -> [i32; 2] {
    let cell = rules.region.cell;
    [(x / cell).floor() as i32, (z / cell).floor() as i32]
}

/// The hamlet or village of region cell `cell`, if it holds one: the most
/// suitable candidate spot of the cell's inner part, scored with the ground
/// round it, kept with a chance its score and the world's density set.
pub(crate) fn site(memo: &Memo, cell: [i32; 2]) -> Option<Site> {
    let (surface, rules) = (&memo.coarse, &memo.rules);
    let key = memo.key;
    let region = rules.region;
    let [presence, jitter_x, jitter_z, _] = cell_units(cell[0], cell[1], key, 0x5e77_0001);
    // The most a site can score is 1: skip the sampling where even that would
    // not be kept.
    if presence >= region.density * region.share {
        return None;
    }
    let n = region.candidates.max(1);
    let mut best = (0.0f32, [0.0f32; 2]);
    for j in 0..n {
        for i in 0..n {
            // The inner 60 % of the cell, so neighbouring sites keep apart.
            let at = |index: u32, jitter: f32| {
                0.2 + 0.6 * (index as f32 + 0.25 + 0.5 * jitter) / n as f32
            };
            let point = [
                (cell[0] as f32 + at(i, jitter_x)) * region.cell,
                (cell[1] as f32 + at(j, jitter_z)) * region.cell,
            ];
            let value = suitability(surface, &rules.suitability, point[0], point[1]);
            if value > best.0 {
                best = (value, point);
            }
        }
    }
    let (spot, centre) = best;
    if spot <= 0.0 {
        return None;
    }
    // Room round it: the ground a village's plots would stand on.
    let reach = rules.largest_radius() * 0.6;
    let room = (0..6)
        .map(|k| {
            let angle = k as f32 * std::f32::consts::TAU / 6.0;
            let point = along(centre, [angle.cos(), angle.sin()], reach);
            suitability(surface, &rules.suitability, point[0], point[1])
        })
        .sum::<f32>()
        / 6.0;
    let score = 0.5 * (spot + room);
    if presence >= region.density * region.share * score {
        return None;
    }
    let kind = rules.kinds.iter().find(|kind| score >= kind.min_score)?;
    Some(Site {
        cell,
        kind: kind.kind,
        centre,
        score,
        radius: kind.radius,
        era: rules.era,
    })
}

/// How many region cells away a site's neighbours can be.
fn link_cells(rules: &SettlementRules) -> i32 {
    (rules.roads.max_link / rules.region.cell).ceil() as i32
}

/// The sites region cell `cell`'s site is linked to by road: its neighbours
/// in the relative neighbourhood graph of the sites (no third site is nearer
/// both than they are to each other), within the longest link. The graph
/// keeps the links of a natural road network and leaves every two roads at a
/// site at least 60° apart, so each becomes its own main street. Symmetric:
/// `b` is among `a`'s links exactly when `a` is among `b`'s.
pub(crate) fn links(memo: &Memo, cell: [i32; 2]) -> Vec<[i32; 2]> {
    if memo.site(cell).is_none() {
        return Vec::new();
    }
    let reach = link_cells(&memo.rules);
    let mut links = Vec::new();
    for z in cell[1] - reach..=cell[1] + reach {
        for x in cell[0] - reach..=cell[0] + reach {
            if [x, z] != cell && linked(memo, cell, [x, z]) {
                links.push([x, z]);
            }
        }
    }
    links
}

/// Whether the sites of region cells `a` and `b` are linked by road
/// ([`links`]): both hold a site, they lie within the longest link, and no
/// third site lies in their lune, nearer both than they are to each other.
/// The lune is symmetric, so either end decides alike.
pub(crate) fn linked(memo: &Memo, a: [i32; 2], b: [i32; 2]) -> bool {
    let (Some(first), Some(second)) = (memo.site(a), memo.site(b)) else {
        return false;
    };
    let distance = |p: [f32; 2], q: [f32; 2]| (p[0] - q[0]).hypot(p[1] - q[1]);
    let ab = distance(first.centre, second.centre);
    if ab > memo.rules.roads.max_link {
        return false;
    }
    // The lune lies within 0.87 of their distance of their midpoint.
    let middle = [
        (first.centre[0] + second.centre[0]) * 0.5,
        (first.centre[1] + second.centre[1]) * 0.5,
    ];
    let reach = ab * 0.87;
    let [min_x, min_z] = cell_of(&memo.rules, [middle[0] - reach, middle[1] - reach]);
    let [max_x, max_z] = cell_of(&memo.rules, [middle[0] + reach, middle[1] + reach]);
    for z in min_z..=max_z {
        for x in min_x..=max_x {
            let c = [x, z];
            if c == a || c == b {
                continue;
            }
            if let Some(third) = memo.site(c)
                && distance(first.centre, third.centre).max(distance(second.centre, third.centre))
                    < ab
            {
                return false;
            }
        }
    }
    true
}

/// A road between two linked settlements: from the edge of one's outline,
/// where its main street ends (its gate), over the terrain to the other's.
#[derive(Clone, Debug, PartialEq)]
pub struct Road {
    /// The region cells of the two settlements, the lesser first.
    pub ends: [[i32; 2]; 2],
    /// The route, from the first settlement's gate to the second's.
    pub points: Vec<[f32; 2]>,
    /// Its width, metres.
    pub width: f32,
    /// Its bounds, the width included.
    pub bounds: Bounds,
}

/// The gate of `site` towards `other`: where the main street towards it
/// leaves the outline.
pub(crate) fn gate(site: &Site, other: &Site) -> [f32; 2] {
    along(
        site.centre,
        direction(site.centre, other.centre),
        site.radius,
    )
}

/// The road between linked region cells `a` and `b` (`a < b`).
pub(crate) fn road(memo: &Memo, a: [i32; 2], b: [i32; 2]) -> Option<Road> {
    let (first, second) = (memo.site(a)?, memo.site(b)?);
    let rules = &memo.rules.roads;
    let (from, to) = (gate(&first, &second), gate(&second, &first));
    let points = chaikin(&route(&memo.coarse, rules, from, to), rules.smoothing);
    let bounds = Bounds::around(points.iter().copied()).grow(rules.width * 0.5);
    Some(Road {
        ends: [a, b],
        points,
        width: rules.width,
        bounds,
    })
}

/// The bounds a road between `a` and `b` can take: its search corridor.
pub(crate) fn corridor(rules: &SettlementRules, from: [f32; 2], to: [f32; 2]) -> Bounds {
    let length = (to[0] - from[0]).hypot(to[1] - from[1]);
    let [share, least, most] = rules.roads.corridor;
    Bounds::around([from, to]).grow((length * share).clamp(least, most) + rules.roads.step * 2.0)
}

/// The least-cost route from `from` to `to` over the terrain (Galin et al.
/// 2010): A* on a lattice in a corridor about the straight line, the lattice's
/// 16-neighbourhood for smooth turns, each step costing its length weighted by
/// the square of its grade and a ford's toll under water. Integer costs keep
/// it deterministic; the straight line where no route is found.
fn route(
    surface: &TerrainSurface,
    rules: &super::rules::RoadRules,
    from: [f32; 2],
    to: [f32; 2],
) -> Vec<[f32; 2]> {
    let length = (to[0] - from[0]).hypot(to[1] - from[1]);
    if length < rules.step * 3.0 {
        return vec![from, to];
    }
    let u = direction(from, to);
    let v = [-u[1], u[0]];
    let steps = (length / rules.step).ceil() as i32;
    let along_step = length / steps as f32;
    let [share, least, most] = rules.corridor;
    let across = ((length * share).clamp(least, most) / rules.step).ceil() as i32;
    let point = |[i, j]: [i32; 2]| {
        [
            from[0] + u[0] * along_step * i as f32 + v[0] * rules.step * j as f32,
            from[1] + u[1] * along_step * i as f32 + v[1] * rules.step * j as f32,
        ]
    };
    let width = (2 * across + 1) as usize;
    let mut ground: Vec<Option<(f32, bool)>> = vec![None; (steps as usize + 1) * width];
    let mut ground_at = |node: [i32; 2]| -> (f32, bool) {
        let index = node[0] as usize * width + (node[1] + across) as usize;
        *ground[index].get_or_insert_with(|| {
            let [x, z] = point(node);
            let sample = surface.sample(x, z);
            (sample.height, sample.water.is_wet())
        })
    };
    const MOVES: [[i32; 2]; 16] = [
        [1, 0],
        [0, 1],
        [0, -1],
        [-1, 0],
        [1, 1],
        [1, -1],
        [-1, 1],
        [-1, -1],
        [2, 1],
        [2, -1],
        [1, 2],
        [1, -2],
        [-1, 2],
        [-1, -2],
        [-2, 1],
        [-2, -1],
    ];
    let goal = [steps, 0];
    let metres = |a: [i32; 2], b: [i32; 2]| {
        let (p, q) = (point(a), point(b));
        (p[0] - q[0]).hypot(p[1] - q[1])
    };
    let path = astar(
        [0, 0],
        |node| *node == goal,
        |&node| {
            let (height, _) = ground_at(node);
            MOVES
                .iter()
                .map(|m| [node[0] + m[0], node[1] + m[1]])
                .filter(|next| (0..=steps).contains(&next[0]) && next[1].abs() <= across)
                .map(|next| {
                    let (next_height, wet) = ground_at(next);
                    let run = metres(node, next);
                    let grade = (next_height - height).abs() / run;
                    let weight = 1.0 + rules.grade_cost * (grade / rules.max_grade).powi(2);
                    let toll = if wet { rules.water_cost } else { 0.0 };
                    (next, ((run * weight + toll) * 1000.0) as u64)
                })
                .collect::<Vec<_>>()
        },
        |&node| (metres(node, goal) * 1000.0) as u64,
    );
    match path {
        Some(path) => {
            let mut points: Vec<[f32; 2]> = path.nodes.into_iter().map(point).collect();
            // The ends exactly at the gates.
            points[0] = from;
            *points.last_mut().unwrap() = to;
            points
        }
        None => vec![from, to],
    }
}

/// Every road whose bounds meet `area`, each once, in the order of its ends.
pub(crate) fn roads_near(memo: &Memo, area: Bounds) -> Vec<Arc<Road>> {
    let rules = &memo.rules;
    let reach = rules.roads.max_link + rules.roads.corridor[2] + rules.largest_radius();
    let [min_x, min_z] = cell_of(rules, [area.min[0] - reach, area.min[1] - reach]);
    let [max_x, max_z] = cell_of(rules, [area.max[0] + reach, area.max[1] + reach]);
    let mut roads = Vec::new();
    // Both ends of a road reaching the area lie within `reach` of it.
    for az in min_z..=max_z {
        for ax in min_x..=max_x {
            let a = [ax, az];
            let Some(first) = memo.site(a) else {
                continue;
            };
            for bz in az..=max_z {
                for bx in min_x..=max_x {
                    let b = [bx, bz];
                    // Each pair once, from its lesser end.
                    if b <= a {
                        continue;
                    }
                    let Some(second) = memo.site(b) else {
                        continue;
                    };
                    let (from, to) = (gate(&first, &second), gate(&second, &first));
                    if !corridor(rules, from, to).intersects(&area) || !linked(memo, a, b) {
                        continue;
                    }
                    if let Some(road) = memo.road(a, b)
                        && road.bounds.intersects(&area)
                    {
                        roads.push(road);
                    }
                }
            }
        }
    }
    roads
}
