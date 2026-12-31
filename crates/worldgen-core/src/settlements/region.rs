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

use super::geometry::{Bounds, along, chaikin, direction, simplify};
use super::rules::WayLevel;
use super::rules::{PathRules, SettlementRules, SuitabilityRules};
use super::ways::{Way, WayKind};
use super::{Memo, Site};
use crate::math::StableMath;
use crate::{
    TerrainSurface,
    noise::{cell_units, smoothstep},
    surface::WaterMemo,
};

/// How well the land at `(x, z)` suits building, `0` to `1` (#258): flat, low,
/// dry ground in the open plains, best by a river or lake but not in its
/// flood; little in deep forest, drylands and mountains. One density layer in
/// the manner of Horizon Zero Dawn's placement maps: a product of factors,
/// each a field worldgen already has.
pub fn suitability(surface: &TerrainSurface, rules: &SuitabilityRules, x: f32, z: f32) -> f32 {
    let memo = &mut WaterMemo::default();
    let sample = surface.sample_with(x, z, memo);
    if sample.water.is_wet() {
        return 0.0;
    }
    let biome = rules.biome[sample.biome as usize];
    if biome <= 0.0 {
        return 0.0;
    }
    let probe = rules.probe;
    let mut height = |x, z| surface.height_with(x, z, memo);
    let dx = height(x + probe, z) - height(x - probe, z);
    let dz = height(x, z + probe) - height(x, z - probe);
    let slope = dx.stable_hypot(dz) / (2.0 * probe);
    let flat = 1.0 - smoothstep(rules.flat[0], rules.flat[1], slope);
    let low = 1.0 - smoothstep(rules.low[0], rules.low[1], sample.height);
    let shore = surface.shore_with(x, z, memo).outside;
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
            let point = along(centre, [angle.stable_cos(), angle.stable_sin()], reach);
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
    let distance = |p: [f32; 2], q: [f32; 2]| (p[0] - q[0]).stable_hypot(p[1] - q[1]);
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
    /// The road: its route from the first settlement's gate to the
    /// second's, its kind (#266, by the lesser of the two settlements), its
    /// fords ([`fords`]) and its levelled ground.
    pub way: Way,
}

impl Road {
    /// Its route.
    pub fn points(&self) -> &[[f32; 2]] {
        &self.way.points
    }

    /// Its bounds, the width and shoulder included.
    pub fn bounds(&self) -> Bounds {
        self.way.bounds
    }
}

/// The gate of `site` towards `other`: where the main street towards it
/// leaves the outline. On dry ground: where the outline towards `other`
/// lies in water, the nearest dry point of it either way, within a turn of
/// 40°.
pub(crate) fn gate(memo: &Memo, site: &Site, other: &Site) -> [f32; 2] {
    let d = direction(site.centre, other.centre);
    dry_edge(memo, site.centre, d[1].stable_atan2(d[0]), site.radius)
}

/// The point `radius` from `centre` towards `angle`, or the nearest dry one
/// on that circle within 40° of it, the straight one where none is.
pub(crate) fn dry_edge(memo: &Memo, centre: [f32; 2], angle: f32, radius: f32) -> [f32; 2] {
    let at = |angle: f32| along(centre, [angle.stable_cos(), angle.stable_sin()], radius);
    for k in 0..=10 {
        for sign in [1.0, -1.0] {
            let point = at(angle + sign * (k as f32 * 4.0).to_radians());
            if !memo.coarse.water(point[0], point[1]).is_wet()
                && memo.coarse.shore(point[0], point[1]).outside > 2.0
            {
                return point;
            }
            if k == 0 {
                break;
            }
        }
    }
    at(angle)
}

/// The road between linked region cells `a` and `b` (`a < b`).
pub(crate) fn road(memo: &Memo, a: [i32; 2], b: [i32; 2]) -> Option<Road> {
    let (first, second) = (memo.site(a)?, memo.site(b)?);
    let rules = &memo.rules.roads;
    let (from, to) = (gate(memo, &first, &second), gate(memo, &second, &first));
    let points = route(&memo.coarse, &rules.path, &[from, to]);
    // A road's kind is the lesser settlement's: a gravel road between
    // villages, a dirt road to a hamlet (#266).
    let lesser = first.kind.min(second.kind);
    let [draw, _, _, _] = cell_units(
        a[0] ^ b[0].wrapping_mul(7919),
        a[1] ^ b[1].wrapping_mul(104_729),
        memo.key,
        0x40ad_0001,
    );
    let style = memo.rules.way_style(WayLevel::Road, lesser, draw);
    let fords = fords(&memo.coarse, &points);
    Some(Road {
        ends: [a, b],
        way: Way::new(points, style, WayKind::Road, fords).levelled(&memo.surface),
    })
}

/// Bounds that hold every route a road between sites `a` and `b` can take:
/// its search corridor about the line between its gates, which lie on the
/// sites' outlines. Cheap to tell from the sites alone, so a plan skips the
/// roads far from its area without finding their gates.
pub(crate) fn corridor(rules: &SettlementRules, a: &Site, b: &Site) -> Bounds {
    let path = rules.roads.path;
    let reach = a.radius.max(b.radius);
    let length = (b.centre[0] - a.centre[0]).stable_hypot(b.centre[1] - a.centre[1]) + 2.0 * reach;
    let [share, least, most] = path.corridor;
    Bounds::around([a.centre, b.centre])
        .grow(reach + (length * share).clamp(least, most) + path.step * 2.0)
}

/// Where a way along `points` fords water: the spans of its length (m from
/// its start) whose ground lies under water, sampled every metre and a
/// metre beyond each end. Nothing is drawn as a bridge: a crossing deeper
/// than its rules' `ford_depth` waits for a bridge kit
/// (`docs/settlements.md`).
pub(crate) fn fords(surface: &TerrainSurface, points: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let mut fords: Vec<[f32; 2]> = Vec::new();
    let mut start = 0.0;
    let mut memo = WaterMemo::default();
    for pair in points.windows(2) {
        let [a, b] = [pair[0], pair[1]];
        let length = (b[0] - a[0]).stable_hypot(b[1] - a[1]);
        let steps = length.ceil().max(1.0) as usize;
        for k in 0..=steps {
            let t = k as f32 / steps as f32;
            let [x, z] = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
            if !surface.water_with(x, z, &mut memo).is_wet() {
                continue;
            }
            let s = start + length * t;
            match fords.last_mut() {
                Some(span) if s - span[1] <= 2.5 => span[1] = s + 1.0,
                _ => fords.push([(s - 1.0).max(0.0), s + 1.0]),
            }
        }
        start += length;
    }
    fords
}

/// The route along `guide` over the terrain, leg by leg between its points
/// ([`route_leg`]), rounded by Chaikin's corner cutting.
pub(crate) fn route(
    surface: &TerrainSurface,
    rules: &PathRules,
    guide: &[[f32; 2]],
) -> Vec<[f32; 2]> {
    let mut points: Vec<[f32; 2]> = Vec::new();
    for pair in guide.windows(2) {
        let leg = route_leg(surface, rules, pair[0], pair[1]);
        let skip = usize::from(!points.is_empty());
        points.extend_from_slice(&leg[skip..]);
    }
    // The rounded route keeps its shape to 5 cm with far fewer points.
    simplify(
        &chaikin(&simplify(&points, rules.simplify), rules.smoothing),
        0.05,
    )
}

/// The ground's height at `(x, z)` as a route reads it, `relief` metres
/// round: the mean of the point and four round it that far away, so a
/// village's streets follow the land's form, not its ripples finer than
/// their lattice; the point's own height where `relief` is 0.
#[cfg(test)]
pub(crate) fn cell_height(surface: &TerrainSurface, x: f32, z: f32, relief: f32) -> f32 {
    smoothed_height(surface.height(x, z), x, z, relief, |x, z| {
        surface.height(x, z)
    })
}

/// [`cell_height`] where the point's own height, `middle`, is known.
fn smoothed_height(
    middle: f32,
    x: f32,
    z: f32,
    relief: f32,
    mut height: impl FnMut(f32, f32) -> f32,
) -> f32 {
    if relief <= 0.0 {
        return middle;
    }
    (middle
        + height(x + relief, z)
        + height(x - relief, z)
        + height(x, z + relief)
        + height(x, z - relief))
        / 5.0
}

/// The least-cost route from `from` to `to` over the terrain (Galin et al.
/// 2010): A* on a lattice in a corridor about the straight line, the lattice's
/// 16-neighbourhood for smooth turns, each step costing its length weighted by
/// the square of its grade and a ford's toll under water, more where the
/// water is deeper than a ford. Integer costs keep it deterministic; the
/// straight line where no route is found.
fn route_leg(
    surface: &TerrainSurface,
    rules: &PathRules,
    from: [f32; 2],
    to: [f32; 2],
) -> Vec<[f32; 2]> {
    let length = (to[0] - from[0]).stable_hypot(to[1] - from[1]);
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
    let mut ground: Vec<Option<(f32, f32)>> = vec![None; (steps as usize + 1) * width];
    let mut memo = WaterMemo::default();
    let mut ground_at = |node: [i32; 2]| -> (f32, f32) {
        let index = node[0] as usize * width + (node[1] + across) as usize;
        *ground[index].get_or_insert_with(|| {
            let [x, z] = point(node);
            let sample = surface.sample_with(x, z, &mut memo);
            let depth = if sample.water.is_wet() {
                sample.water_depth().max(0.01)
            } else {
                0.0
            };
            let height = smoothed_height(sample.height, x, z, rules.relief, |x, z| {
                surface.height_with(x, z, &mut memo)
            });
            (height, depth)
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
        (p[0] - q[0]).stable_hypot(p[1] - q[1])
    };
    // Each move's heading on the ground, for the cost of turning between
    // two: Galin et al.'s curvature term, which keeps the route from
    // following every ripple of the ground.
    let heading = MOVES.map(|[i, j]| (j as f32 * rules.step).stable_atan2(i as f32 * along_step));
    let turning = |from: usize, to: usize| {
        let turn = (heading[to] - heading[from]).rem_euclid(std::f32::consts::TAU);
        let turn = turn.min(std::f32::consts::TAU - turn);
        rules.curvature * turn * turn
    };
    // A state is a lattice node and the move that reached it (16 at the
    // start).
    let path = astar(
        ([0, 0], MOVES.len()),
        |&(node, _)| node == goal,
        |&(node, last)| {
            let (height, _) = ground_at(node);
            MOVES
                .iter()
                .enumerate()
                .map(|(k, m)| (k, [node[0] + m[0], node[1] + m[1]]))
                .filter(|(_, next)| (0..=steps).contains(&next[0]) && next[1].abs() <= across)
                .map(|(k, next)| {
                    let (next_height, depth) = ground_at(next);
                    let run = metres(node, next);
                    let grade = (next_height - height).abs() / run;
                    let weight = 1.0 + rules.grade_cost * (grade / rules.max_grade).powi(2);
                    let toll = if depth > rules.ford_depth {
                        rules.water_cost + rules.deep_cost
                    } else if depth > 0.0 {
                        rules.water_cost
                    } else {
                        0.0
                    };
                    let turn = if last < MOVES.len() {
                        turning(last, k)
                    } else {
                        0.0
                    };
                    // Without a cost to turn, how a node was reached does not matter.
                    let heading = if rules.curvature > 0.0 {
                        k
                    } else {
                        MOVES.len()
                    };
                    (
                        (next, heading),
                        ((run * weight + toll + turn) * 1000.0) as u64,
                    )
                })
                .collect::<Vec<_>>()
        },
        |&(node, _)| (metres(node, goal) * 1000.0) as u64,
    );
    match path {
        Some(path) => {
            let mut points: Vec<[f32; 2]> = path
                .nodes
                .into_iter()
                .map(|(node, _)| point(node))
                .collect();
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
    let reach = rules.roads.max_link + rules.roads.path.corridor[2] + rules.largest_radius();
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
            // The lesser end is the lesser by x first, so the other may lie
            // at a lower z than `az`.
            for bz in min_z..=max_z {
                for bx in min_x..=max_x {
                    let b = [bx, bz];
                    // Each pair once, from its lesser end.
                    if b <= a {
                        continue;
                    }
                    let Some(second) = memo.site(b) else {
                        continue;
                    };

                    if !corridor(rules, &first, &second).intersects(&area) || !linked(memo, a, b) {
                        continue;
                    }
                    if let Some(road) = memo.road(a, b)
                        && road.way.bounds.intersects(&area)
                    {
                        roads.push(road);
                    }
                }
            }
        }
    }
    roads
}
