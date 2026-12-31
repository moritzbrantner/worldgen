//! Levels 2 to 4 (#259, #263): a settlement's outline, green, main streets
//! and back lanes, the blocks along them, the plots cut from the blocks and
//! each plot's use and division. Each level is decided whole from its parent
//! and only refines it:
//!
//! - **level 2**: the green at the centre follows the ground (stretched along
//!   the slope's level line, its outline a few smooth lobes), a lane round
//!   it; the main streets run from it to the gates where the region's roads
//!   arrive, each routed over the terrain by the roads' own least-cost path
//!   (Galin et al. 2010, Emilien et al. 2012), so they bend with the ground
//!   and keep out of ponds; where the land between two main streets is
//!   deeper than their frontage, back lanes run across it from one street to
//!   the other, about the green, routed the same way;
//! - **level 3**: a block is the land along one side of a way: the green's
//!   lane, a main street or a back lane. Its frontage is cut into plots
//!   along the way, each its own size drawn from the rules' mix of cottages,
//!   houses and farmsteads and as deep as fits: the strip of a block's
//!   straight skeleton along one street, split across its frontage, as
//!   Vanegas et al. (2012) cut parcels, each kept as its oriented bounding
//!   box. A plot is made shallower where it would cross a way or a plot cut
//!   before it, and dropped where even the shallowest would, or where it
//!   stands in water or on steep ground (Parish and Müller 2001 drop lots
//!   without street access);
//! - **level 4**: a plot's use is drawn by the rules, and a house plot
//!   divided into the house at its front and the garden round it.
//!
//! Lone farms are the smallest settlement: one plot.

use std::f32::consts::{FRAC_PI_2, TAU};

use super::geometry::{Bounds, Rect, along, direction};
use super::plots::{Content, Part, PlotBoundary};
use super::region::{dry_edge, fords, gate, roads_near, route};
use super::rules::{GreenRules, KindRules, PlotUse, SettlementKind, WayLevel, WayStyle};
use super::ways::{Way, WayKind};
use super::{Memo, Site};
use crate::buildings::fit_building;
use crate::math::StableMath;
use crate::{
    ATTACHED_REACH, BuildingPlacement, BuildingPlan, RoofVariant, lobed,
    noise::{cell_units, smoothstep},
};

/// The village green: a lawn at the centre that follows the ground, its
/// radius at each direction `radius` times [`lobed`] of its lobes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Green {
    pub centre: [f32; 2],
    /// Its mean radius, metres.
    pub radius: f32,
    /// Its outline's lobes: `a cos 2θ + b sin 2θ + c cos 3θ + d sin 3θ`.
    pub lobes: [f32; 4],
}

impl Green {
    /// Its radius towards `angle` (radians from +x towards +z), metres.
    pub fn radius_at(&self, angle: f32) -> f32 {
        self.radius * lobed(self.lobes, angle)
    }

    /// How far outside its outline `point` lies, metres, measured along the
    /// line from its centre; 0 inside.
    pub fn outside(&self, point: [f32; 2]) -> f32 {
        let (dx, dz) = (point[0] - self.centre[0], point[1] - self.centre[1]);
        (dx.stable_hypot(dz) - self.radius_at(dz.stable_atan2(dx))).max(0.0)
    }
}

/// A block (level 3): the land along one side of a way, cut into plots.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Block {
    /// The way it fronts, an index into [`Settlement::streets`].
    pub way: usize,
    /// Its side of the way: `1` on its left, `-1` on its right.
    pub side: f32,
}

/// A plot (levels 3 and 4) and its use.
#[derive(Clone, Debug, PartialEq)]
pub struct Plot {
    /// Its ground: an oriented rectangle whose front (+z) faces its street or
    /// the green; for the green, its bounds.
    pub rect: Rect,
    pub use_: PlotUse,
    /// The block it was cut from (`None` for a farm's or the green's).
    pub block: Option<usize>,
    /// Where its front has no street, the gate's middle along the front
    /// edge (plot x, metres); `None` where the front opens on a street.
    pub gate: Option<f32>,
    /// The house standing on it (level 4), for a house plot.
    pub house: Option<BuildingPlacement>,
    /// The green's outline, for the green.
    pub green: Option<Green>,
    /// How well off its people are, `0` to `1` (#268): its boundaries
    /// follow it.
    pub wealth: f32,
    /// Its parts, front to back (#268, [`super::plots`]).
    pub parts: Vec<Part>,
    /// Its boundaries along its edges, with their gates (#268).
    pub boundaries: Vec<PlotBoundary>,
    /// What stands in it (#268): its trees and the garden kit's pieces.
    pub contents: Vec<Content>,
}

/// One settlement, from a lone farm to a village.
#[derive(Clone, Debug, PartialEq)]
pub struct Settlement {
    pub site: Site,
    pub green: Option<Green>,
    /// Its ways: the main streets, from the green out to the outline, the
    /// lane round the green and the back lanes.
    pub streets: Vec<Way>,
    pub blocks: Vec<Block>,
    pub plots: Vec<Plot>,
    /// The ground its plots lay (#268): the paths from the doors and down
    /// the kitchen gardens, the beds and the yards, each drawn as a way's
    /// ribbon is but never levelled.
    pub grounds: Vec<Way>,
    /// The bounds of its streets and plots.
    pub bounds: Bounds,
}

impl Settlement {
    /// Whether `point` lies within its outline, `margin` beyond.
    pub fn within(&self, point: [f32; 2], margin: f32) -> bool {
        let [x, z] = self.site.centre;
        (point[0] - x).stable_hypot(point[1] - z) <= self.site.radius + margin
    }
}

/// Uniform values for item `index` of a settlement at `cell`, in `stream`.
fn units(memo: &Memo, cell: [i32; 2], index: usize, stream: u32) -> [f32; 4] {
    cell_units(
        cell[0].wrapping_mul(1024).wrapping_add(index as i32),
        cell[1],
        memo.key,
        stream,
    )
}

/// The kit plan and roof of house `index` of a settlement at `cell`, with
/// the same shares as the houses had before (#126): house, farmhouse,
/// smithy; shingle or slate.
fn house_kind(
    memo: &Memo,
    cell: [i32; 2],
    index: usize,
    width: f32,
) -> (BuildingPlan, RoofVariant) {
    let [choice, roof, _, _] = units(memo, cell, index, 0xb17d_0003);
    let fits = |plan: BuildingPlan| plan.footprint()[0] + 2.0 <= width;
    let plan = if choice < 0.45 {
        BuildingPlan::House
    } else if choice < 0.75 {
        BuildingPlan::Farmhouse
    } else {
        BuildingPlan::Smithy
    };
    let plan = if fits(plan) {
        plan
    } else {
        BuildingPlan::Smithy
    };
    let roof = if roof < 0.6 {
        RoofVariant::Shingle
    } else {
        RoofVariant::Slate
    };
    (plan, roof)
}

/// The house of a house plot (level 4): its door to the plot's front,
/// `setback` metres and the door steps behind it, at the middle of the
/// frontage or a little to a side, or set farther back (#263), where the
/// ground there is flatter.
fn plot_house(
    memo: &Memo,
    cell: [i32; 2],
    index: usize,
    plot: &Rect,
    setback: f32,
) -> Option<BuildingPlacement> {
    let (plan, roof) = house_kind(memo, cell, index, plot.half[0] * 2.0);
    let depth = plan.footprint()[1];
    let z = plot.half[1] - setback - ATTACHED_REACH - depth * 0.5;
    // As far to a side as its clearing stays on the plot, at most 2 m.
    let slack = (plot.half[0] - plan.footprint()[0] * 0.5 - ATTACHED_REACH).clamp(0.0, 2.0);
    // As far back as its clearing stays on the plot and its door in the
    // plot's front half, at most 6 m.
    let back = (z + plot.half[1] - depth * 0.5 - ATTACHED_REACH)
        .min(z + depth * 0.5 - 1.0)
        .clamp(0.0, 6.0);
    // The flattest footing of the front and two rows set back.
    let spots: Vec<[f32; 2]> = [0.0, 0.5, 1.0]
        .into_iter()
        .flat_map(|k| [0.0, -slack, slack].map(|x| plot.world([x, z - back * k])))
        .collect();
    fit_building(&memo.surface, plan, roof, &spots, &[plot.yaw], true)
}

/// The green of a settlement centred at `centre` (level 2): stretched along
/// the level line of the ground's slope, more the steeper it is, its outline
/// rounded by two smaller drawn lobes.
fn green_of(memo: &Memo, cell: [i32; 2], rules: &GreenRules, centre: [f32; 2]) -> Option<Green> {
    if rules.radius <= 0.0 {
        return None;
    }
    let probe = rules.radius;
    let height = |x: f32, z: f32| memo.coarse.height(x, z);
    let [x, z] = centre;
    let gx = (height(x + probe, z) - height(x - probe, z)) / (2.0 * probe);
    let gz = (height(x, z + probe) - height(x, z - probe)) / (2.0 * probe);
    let slope = gx.stable_hypot(gz);
    // Long along the level line: across the gradient.
    let level = gz.stable_atan2(gx) + FRAC_PI_2;
    let stretch = rules.stretch[0]
        + (rules.stretch[1] - rules.stretch[0]) * smoothstep(0.0, rules.slope, slope);
    let [c, d, _, _] = units(memo, cell, 0, 0x5e77_0005);
    Some(Green {
        centre,
        radius: rules.radius,
        lobes: [
            stretch * (2.0 * level).stable_cos(),
            stretch * (2.0 * level).stable_sin(),
            rules.wobble * (2.0 * c - 1.0),
            rules.wobble * (2.0 * d - 1.0),
        ],
    })
}

/// How far beyond a way's edge a plot's front keeps, metres.
const VERGE: f32 = 1.0;

/// The hamlet or village of region cell `cell`, laid out (levels 2 to 4).
pub(crate) fn settlement(memo: &Memo, cell: [i32; 2]) -> Option<Settlement> {
    let site = memo.site(cell)?;
    let rules = memo.rules.kind(site.kind)?;
    let centre = site.centre;
    let green = green_of(memo, cell, &rules.green, centre);
    // The main streets' kind (#266), by the settlement's size and era.
    let [street_draw, _, _, _] = units(memo, cell, 0, 0x5e77_0008);
    let street = memo
        .rules
        .way_style(WayLevel::Street, site.kind, street_draw);
    let half_street = street.width * 0.5;
    // Where a main street leaves the green's lane.
    let ring = |angle: f32| green.map_or(0.0, |g| g.radius_at(angle) + half_street);
    let angle_of = |p: [f32; 2]| {
        (p[1] - centre[1])
            .stable_atan2(p[0] - centre[0])
            .rem_euclid(TAU)
    };

    // Level 2: the main streets, towards the gates of the region's roads,
    // then spurs into the widest gaps where there are fewer than the rules
    // ask for, each to a dry point of the outline.
    let mut ends: Vec<[f32; 2]> = memo
        .links(cell)
        .iter()
        .filter_map(|&other| memo.site(other))
        .map(|other| gate(memo, &site, &other))
        .collect();
    let [spur, _, _, _] = units(memo, cell, 0, 0x5e77_0002);
    while (ends.len() as u32) < rules.streets {
        let angle = if ends.is_empty() {
            spur * TAU
        } else {
            let mut sorted: Vec<f32> = ends.iter().map(|&end| angle_of(end)).collect();
            sorted.sort_by(f32::total_cmp);
            let mut widest = (0.0, 0.0);
            for (k, &from) in sorted.iter().enumerate() {
                let to = if k + 1 < sorted.len() {
                    sorted[k + 1]
                } else {
                    sorted[0] + TAU
                };
                if to - from > widest.0 {
                    widest = (to - from, from + (to - from) * 0.5);
                }
            }
            widest.1
        };
        ends.push(dry_edge(memo, centre, angle, site.radius));
    }
    ends.sort_by(|a, b| angle_of(*a).total_cmp(&angle_of(*b)));
    let mut streets: Vec<Way> = ends
        .iter()
        .map(|&end| {
            let angle = angle_of(end);
            let start = along(
                centre,
                [angle.stable_cos(), angle.stable_sin()],
                ring(angle),
            );
            way(
                memo,
                &rules.path,
                &[start, end],
                street.clone(),
                WayKind::Street,
            )
        })
        .collect();
    let main = streets.len();
    if green.is_some() {
        // The lane round the green, counter-clockwise: a main street, the
        // core's.
        let sides = 64;
        let points = (0..=sides)
            .map(|k| {
                let angle = k as f32 * TAU / sides as f32;
                along(
                    centre,
                    [angle.stable_cos(), angle.stable_sin()],
                    ring(angle),
                )
            })
            .collect::<Vec<_>>();
        let fords = fords(&memo.coarse, &points);
        streets.push(Way::new(points, street.clone(), WayKind::Ring, fords));
    }
    streets.extend(lanes(
        memo,
        cell,
        &site,
        rules,
        &street,
        &streets[..main],
        green,
    ));
    // Each way's surface by how far out it runs, and its levelled ground
    // (#266).
    let streets: Vec<Way> = streets
        .into_iter()
        .map(|way| way.surfaced(centre, site.radius).levelled(&memo.surface))
        .collect();

    // Level 3: the blocks, along the green's lane first (its outer side),
    // then each side of each main street, then of each lane.
    let mut blocks = Vec::new();
    for (index, street) in streets.iter().enumerate() {
        match street.kind {
            WayKind::Ring => blocks.push(Block {
                way: index,
                side: -1.0,
            }),
            WayKind::Street | WayKind::Lane => {
                for side in [1.0, -1.0] {
                    blocks.push(Block { way: index, side });
                }
            }
            WayKind::Road | WayKind::Path | WayKind::Patch => {}
        }
    }
    blocks.sort_by_key(|block| match streets[block.way].kind {
        WayKind::Ring => 0,
        WayKind::Street => 1,
        _ => 2,
    });
    // The plots each block's frontage is cut into, kept where they clear the
    // ways, the roads passing by, the plots kept before them, the water and
    // steep ground.
    let roads: Vec<Way> = roads_near(
        memo,
        Bounds::around([centre]).grow(site.radius + rules.deepest() * 2.0),
    )
    .iter()
    .map(|road| road.way.clone())
    .collect();
    let mut plots: Vec<Plot> = Vec::new();
    let mut index = 0;
    for (block_index, block) in blocks.iter().enumerate() {
        let way = &streets[block.way];
        for rect in cut(
            memo, cell, rules, &site, way, block, &streets, &roads, &plots, &mut index,
        ) {
            plots.push(Plot::new(rect, PlotUse::Garden, Some(block_index)));
        }
    }

    // Level 4: each plot's use, and a house plot's house. Houses go where
    // the rules place them on house plots, nearer the street by the green
    // (#266); a plot without one is a kitchen garden, an orchard or a
    // pasture by how far out it lies, and one too steep for a house an
    // orchard or a pasture (#268).
    let setback = memo
        .rules
        .house()
        .filter(|(_, _, uses)| uses.contains(&PlotUse::House))
        .map(|(setback, _, _)| setback);
    let between = |range: [f32; 2], out: f32| range[0] + (range[1] - range[0]) * out;
    for (k, plot) in plots.iter_mut().enumerate() {
        let [draw, garden, wealth, _] = units(memo, cell, k, 0x5e77_0004);
        let out = outward(&site, rules, plot.rect.centre);
        // Better off by the green (#268): their boundaries follow.
        let core = memo.rules.plots.boundaries.core_wealth;
        plot.wealth = core * (1.0 - out.clamp(0.0, 1.0)) + (1.0 - core) * wealth;
        let mut steep = false;
        if let Some(setback) = setback
            && draw < between(rules.house_share, out)
        {
            plot.house = plot_house(memo, cell, k, &plot.rect, between(setback, out));
            steep = plot.house.is_none();
        }
        // Steep for a house, or rising too much for a kitchen garden (#268):
        // an orchard or a pasture, never empty.
        let steep = steep || rise(memo, &plot.rect) > memo.rules.plots.steep_rise;
        plot.use_ = if plot.house.is_some() {
            PlotUse::House
        } else {
            memo.rules.vacant_use(rules, out, steep, garden)
        };
    }
    if let Some(green) = green {
        let reach = green.radius * lobed_most(green.lobes);
        let rect = Rect {
            centre: green.centre,
            half: [reach, reach],
            yaw: 0.0,
        };
        plots.push(Plot {
            green: Some(green),
            ..Plot::new(rect, PlotUse::Green, None)
        });
    }
    // Levels 4 and 5 within the plots (#268): each plot's parts, its
    // boundaries and what fills each part.
    let all_ways: Vec<&Way> = streets.iter().chain(&roads).collect();
    let grounds = super::plots::furnish(memo, cell, &mut plots, &all_ways);
    let bounds = streets
        .iter()
        .flat_map(|street| street.points.iter().copied())
        .chain(plots.iter().flat_map(|plot| plot.rect.corners()))
        .fold(Bounds::around([centre]), Bounds::with)
        .grow(street.width + super::ways::SHOULDER);
    Some(Settlement {
        site,
        green,
        streets,
        blocks,
        plots,
        grounds,
        bounds,
    })
}

/// How far (m) the ground rises across `rect`, from its lowest to its highest
/// of its corners and middle, on the world's own seeds (#268).
pub(crate) fn rise(memo: &Memo, rect: &Rect) -> f32 {
    let heights = rect
        .corners()
        .into_iter()
        .chain([rect.centre])
        .map(|[x, z]| memo.coarse.height(x, z));
    let (low, high) = heights.fold((f32::INFINITY, f32::NEG_INFINITY), |(l, h), y| {
        (l.min(y), h.max(y))
    });
    high - low
}

impl Plot {
    /// A plot of `use_` on `rect`, cut from block `block`, not yet divided
    /// or furnished.
    pub(crate) fn new(rect: Rect, use_: PlotUse, block: Option<usize>) -> Self {
        Self {
            rect,
            use_,
            block,
            gate: None,
            house: None,
            green: None,
            wealth: 0.0,
            parts: Vec::new(),
            boundaries: Vec::new(),
            contents: Vec::new(),
        }
    }
}

/// The most [`lobed`] can be for `lobes`.
fn lobed_most(lobes: [f32; 4]) -> f32 {
    1.0 + lobes[0].stable_hypot(lobes[1]) + lobes[2].stable_hypot(lobes[3])
}

/// How far out `point` lies, `0` at the green's edge to `1` at the outline.
fn outward(site: &Site, rules: &KindRules, point: [f32; 2]) -> f32 {
    let [x, z] = point;
    let green = rules.green.radius;
    (((x - site.centre[0]).stable_hypot(z - site.centre[1]) - green)
        / (site.radius - green).max(1.0))
    .clamp(0.0, 1.0)
}

/// A way of `style` along `guide`, routed over the terrain by `path`.
fn way(
    memo: &Memo,
    path: &super::rules::PathRules,
    guide: &[[f32; 2]],
    style: WayStyle,
    kind: WayKind,
) -> Way {
    let points = route(&memo.coarse, path, guide);
    let fords = fords(&memo.coarse, &points);
    Way::new(points, style, kind, fords)
}

/// The deepest water (m) along `way`'s fords, every half metre.
fn deepest_ford(memo: &Memo, way: &Way) -> f32 {
    way.fords
        .iter()
        .flat_map(|ford| {
            let steps = ((ford[1] - ford[0]) * 2.0).ceil() as usize;
            (0..=steps).map(move |k| way.at(ford[0] + k as f32 * 0.5))
        })
        .map(|[x, z]| memo.coarse.sample(x, z).water_depth().max(0.0))
        .fold(0.0, f32::max)
}

/// The share of plots of `size` at `out` (`0` by the green to `1` at the
/// outline).
fn size_share(size: &super::rules::PlotSize, out: f32) -> f32 {
    size.share[0] + (size.share[1] - size.share[0]) * out
}

/// The back lanes of a settlement (level 2, #266). In each gap between two
/// neighbouring main streets, the fewest lanes (up to the rules' most) that
/// leave no land between the streets' frontage plots deeper than the rules'
/// room unreached, each out along a line splitting the gap evenly: from the
/// green's lane where the gap opens by the green, else forking off the
/// nearer street where it opens, out to the outline through waypoints that
/// wander a little, routed over the terrain. A gap that needs none has none,
/// so lanes never ring the green; many are grass tracks.
fn lanes(
    memo: &Memo,
    cell: [i32; 2],
    site: &Site,
    rules: &KindRules,
    style: &WayStyle,
    main: &[Way],
    green: Option<Green>,
) -> Vec<Way> {
    let lane = rules.lanes;
    if main.len() < 2 || lane.most == 0 {
        return Vec::new();
    }
    let centre = site.centre;
    // The frontage plots' mean depth, both sides of a street.
    let frontage = rules
        .plots
        .iter()
        .map(|size| size_share(size, 0.5) * (size.depth[0] + size.depth[1]) * 0.5)
        .sum::<f32>()
        / rules
            .plots
            .iter()
            .map(|size| size_share(size, 0.5))
            .sum::<f32>()
            .max(1e-6);
    let reach = style.width * 0.5 + VERGE + frontage;
    let ring = |angle: f32| green.map_or(0.0, |g| g.radius_at(angle) + style.width * 0.5);
    let end = rules.radius - rules.min_depth * 0.5;
    let angle_of = |p: [f32; 2]| (p[1] - centre[1]).stable_atan2(p[0] - centre[0]);
    let point =
        |angle: f32, radius: f32| along(centre, [angle.stable_cos(), angle.stable_sin()], radius);
    let dry = |p: [f32; 2]| {
        !memo.coarse.sample(p[0], p[1]).water.is_wet()
            && memo.coarse.shore(p[0], p[1]).outside >= 4.0
    };
    // How much the ground rises across a plot-sized square round `p`.
    let half = frontage * 0.5;
    let buildable = |p: [f32; 2]| {
        let heights = [
            [0.0, 0.0],
            [half, 0.0],
            [-half, 0.0],
            [0.0, half],
            [0.0, -half],
        ]
        .map(|[dx, dz]| memo.coarse.height(p[0] + dx, p[1] + dz));
        let (low, high) = heights
            .iter()
            .fold((f32::MAX, f32::MIN), |(l, h), &y| (l.min(y), h.max(y)));
        high - low <= rules.plot_rise
    };
    let mut lanes = Vec::new();
    for (k, street) in main.iter().enumerate() {
        let next = &main[(k + 1) % main.len()];
        let [keep, _, _, _] = units(memo, cell, k * 8, 0x5e77_0006);
        if keep >= lane.share {
            continue;
        }
        let (Some(a), Some(b)) = (street.reaching(centre, end), next.reaching(centre, end)) else {
            continue;
        };
        let start = angle_of(a);
        let turn = (angle_of(b) - start).rem_euclid(TAU);
        // The fewest lanes leaving each wedge, at the outline, no deeper than
        // its two frontages and the room.
        let wanted = ((end * turn) / (2.0 * reach + lane.room)).ceil() as i64 - 1;
        let count = wanted.clamp(0, i64::from(lane.most)) as usize;
        let wedge = turn / (count + 1) as f32;
        for j in 1..=count {
            let [pick, wander_a, wander_b, _] = units(memo, cell, k * 8 + j, 0x5e77_0006);
            let kind = memo.rules.way_style(WayLevel::Lane, site.kind, pick);
            let theta = start + wedge * j as f32;
            // Where the land beside the lane's line is first out of the
            // frontages' reach.
            let opens = (reach + lane.room * 0.5) / wedge.stable_sin().max(0.2);
            let mut guide = if opens <= ring(theta) + 12.0 {
                vec![point(theta, ring(theta))]
            } else {
                // Forking off the nearer street, a little short of there.
                let from = if j * 2 <= count + 1 { street } else { next };
                let Some(fork) = from.reaching(centre, opens - 6.0) else {
                    continue;
                };
                vec![fork, point(theta, opens + 20.0)]
            };
            let begin = (opens + 20.0).max(ring(theta));
            // The land opens too near the outline for a lane to reach anything.
            if begin > end - rules.min_depth {
                continue;
            }
            // Waypoints out along the line every 40 m or so, wandering.
            let legs = ((end - begin) / 40.0).ceil().max(1.0) as usize;
            let mut wet = false;
            for m in 1..=legs {
                let r = begin + (end - begin) * m as f32 / legs as f32;
                let wander = if m % 2 == 1 { wander_a } else { wander_b };
                let shift = lane.wander * (2.0 * wander - 1.0) / r.max(1.0);
                let target = point(theta + shift, r);
                // A pond on the line ends the lane short of it.
                match [0.0, -6.0, -12.0, -18.0]
                    .into_iter()
                    .map(|back| point(theta + shift, r + back))
                    .find(|&p| dry(p))
                {
                    Some(p) if p == target => guide.push(p),
                    Some(p) => {
                        guide.push(p);
                        wet = true;
                    }
                    None => wet = true,
                }
                if wet {
                    break;
                }
            }
            if guide.len() < 2 {
                continue;
            }
            // Only into land plots can stand on: dry, and rising no more
            // across a plot's depth than a plot may, along most of the lane's
            // line; else the land stays meadow and needs no lane.
            let samples = ((end - begin) / 8.0).ceil().max(1.0) as usize;
            let gentle = (0..=samples)
                .map(|m| point(theta, begin + (end - begin) * m as f32 / samples as f32))
                .filter(|&p| dry(p) && buildable(p))
                .count();
            if (gentle as f32) < (samples + 1) as f32 * 0.6 {
                continue;
            }
            let lane = way(memo, &rules.path, &guide, kind, WayKind::Lane);
            // A lane is not needed to reach anywhere: where it could only
            // cross water deeper than a ford, there is none.
            if deepest_ford(memo, &lane) <= rules.path.ford_depth && lane.length() > rules.min_depth
            {
                lanes.push(lane);
            }
        }
    }
    lanes
}

/// The plots one block is cut into (level 3): along its way's frontage, each
/// of a size drawn from the rules' mix where it lies (cottages by the green,
/// farmsteads at the edge), its front edge the chord of the way it spans, as
/// deep as its size draws or as fits, down to the rules' least.
#[allow(clippy::too_many_arguments)]
fn cut(
    memo: &Memo,
    cell: [i32; 2],
    rules: &KindRules,
    site: &Site,
    way: &Way,
    block: &Block,
    ways: &[Way],
    roads: &[Way],
    kept: &[Plot],
    index: &mut usize,
) -> Vec<Rect> {
    let length = way.length();
    let [offset, _, _, _] = units(memo, cell, *index, 0x5e77_0007);
    let mut s = VERGE + offset * 4.0;
    let mut rects: Vec<Rect> = Vec::new();
    loop {
        let [pick, w, d, _] = units(memo, cell, *index, 0x5e77_0003);
        *index += 1;
        let out = outward(site, rules, way.at(s));
        let total: f32 = rules.plots.iter().map(|size| size_share(size, out)).sum();
        let mut left = pick * total;
        let size = rules
            .plots
            .iter()
            .find(|size| {
                left -= size_share(size, out);
                left < 0.0
            })
            .or(rules.plots.last());
        let Some(size) = size else {
            break;
        };
        let width = size.width[0] + (size.width[1] - size.width[0]) * w;
        let depth = size.depth[0] + (size.depth[1] - size.depth[0]) * d;
        if s + width > length - VERGE {
            break;
        }
        let (a, b) = (way.at(s), way.at(s + width));
        s += width;
        let chord = (b[0] - a[0]).stable_hypot(b[1] - a[1]);
        if chord < size.width[0] * 0.7 {
            continue;
        }
        let t = direction(a, b);
        // The block's side: away from the way.
        let normal = [-t[1] * block.side, t[0] * block.side];
        // Where the way bends towards the block alongside the plot, the plot
        // keeps back by as much: every metre of the way that passes the
        // plot's front, beside it or a way's width beyond its sides.
        let mid = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
        let reach = chord * 0.5 + way.width;
        let span = s - width - reach..s + reach;
        let bulge = (0..=(span.end - span.start).ceil() as usize)
            .map(|k| way.at(span.start + k as f32))
            .filter(|q| ((q[0] - mid[0]) * t[0] + (q[1] - mid[1]) * t[1]).abs() <= reach)
            .map(|q| (q[0] - mid[0]) * normal[0] + (q[1] - mid[1]) * normal[1])
            .fold(0.0f32, f32::max);
        let front = [-normal[0], -normal[1]];
        let middle = along(mid, normal, way.width * 0.5 + VERGE + bulge);
        // As deep as drawn, else shallower by 2 m at a time: what stops it
        // (a way, a plot behind, water, a rise, the outline) lies at its back.
        let mut depth = depth;
        let mut placed = false;
        // Where the way bends so sharply that the plot would stand well
        // back from it (a junction, a hairpin), it does not open on it.
        if bulge > MAX_BULGE {
            depth = 0.0;
        }
        while depth >= rules.min_depth && !placed {
            let rect = Rect::behind(middle, front, [chord * 0.5, depth * 0.5]);
            placed = keeps(memo, rules, site, &rect, ways, roads, kept, &rects);
            if placed {
                rects.push(rect);
            }
            depth -= 2.0;
        }
        // Where none fits (at a junction, a pond's edge), the next is tried
        // a little farther along, not a whole plot on.
        if !placed {
            s += SLIDE - width;
        }
    }
    rects
}

/// How far along its frontage (m) a block tries its next plot where one
/// did not fit.
const SLIDE: f32 = 3.0;

/// The farthest (m) a plot's front keeps back from its way where the way
/// bends towards it.
const MAX_BULGE: f32 = 2.5;

/// Whether a cut plot is kept: inside the outline, clear of the ways, the
/// roads passing by and the plots kept before it, on dry ground that rises
/// little across it.
#[allow(clippy::too_many_arguments)]
fn keeps(
    memo: &Memo,
    rules: &KindRules,
    site: &Site,
    rect: &Rect,
    ways: &[Way],
    roads: &[Way],
    kept: &[Plot],
    block: &[Rect],
) -> bool {
    let centre = site.centre;
    if (rect.centre[0] - centre[0]).stable_hypot(rect.centre[1] - centre[1])
        > site.radius + rect.half[1] * 0.5
    {
        return false;
    }
    // Plots may touch, not overlap.
    let inner = Rect {
        half: [rect.half[0] - 0.3, rect.half[1] - 0.3],
        ..*rect
    };
    if ways.iter().any(|way| way.crosses(&inner, 0.0))
        || roads.iter().any(|road| road.crosses(&inner, 0.5))
        || kept.iter().any(|plot| plot.rect.overlaps(&inner))
        || block.iter().any(|other| other.overlaps(&inner))
    {
        return false;
    }
    let mut low = f32::MAX;
    let mut high = f32::MIN;
    for local in [
        [0.0, 0.0],
        [-1.0, -1.0],
        [1.0, -1.0],
        [1.0, 1.0],
        [-1.0, 1.0],
    ] {
        let [x, z] = rect.world([local[0] * rect.half[0], local[1] * rect.half[1]]);
        let sample = memo.coarse.sample(x, z);
        if sample.water.is_wet() {
            return false;
        }
        low = low.min(sample.height);
        high = high.max(sample.height);
    }
    high - low <= rules.plot_rise
}

/// The lone farm of farm cell `cell`, if it holds one: a settlement of one
/// house plot, its garden round the house and a gate at its door, where the
/// land suits it, away from the hamlets, villages and roads.
pub(crate) fn farm(memo: &Memo, cell: [i32; 2]) -> Option<Settlement> {
    let rules = &memo.rules;
    let farm = rules.farm;
    let [presence, u, v, turn] = cell_units(cell[0], cell[1], memo.key, 0xfa53_0001);
    if presence >= rules.region.density * farm.share {
        return None;
    }
    let spot = [
        (cell[0] as f32 + 0.2 + 0.6 * u) * farm.cell,
        (cell[1] as f32 + 0.2 + 0.6 * v) * farm.cell,
    ];
    let suitability =
        super::region::suitability(&memo.coarse, &rules.suitability, spot[0], spot[1]);
    if suitability < farm.min_suitability
        || presence >= rules.region.density * farm.share * suitability.sqrt()
    {
        return None;
    }
    // Away from the larger settlements and the roads.
    let reach = rules.largest_radius() + farm.keep + 40.0;
    let area = Bounds::around([spot]).grow(reach);
    let [min_x, min_z] = super::region::cell_of(rules, area.min);
    let [max_x, max_z] = super::region::cell_of(rules, area.max);
    for z in min_z..=max_z {
        for x in min_x..=max_x {
            if let Some(site) = memo.site([x, z])
                && (spot[0] - site.centre[0]).stable_hypot(spot[1] - site.centre[1])
                    < site.radius + farm.keep + 30.0
            {
                return None;
            }
        }
    }
    let near = Bounds::around([spot]).grow(farm.keep + 30.0);
    if roads_near(memo, near)
        .iter()
        .any(|road| road.way.outside(spot) < farm.keep + 12.0)
    {
        return None;
    }
    let (plan, roof) = house_kind(memo, cell, 0, f32::INFINITY);
    // Around the spot, every `search` metres two steps each way, every
    // quarter turn from a drawn one: the flattest footing (#126).
    let mut spots = vec![spot];
    for dz in -2..=2 {
        for dx in -2..=2 {
            if dx != 0 || dz != 0 {
                spots.push([
                    spot[0] + dx as f32 * farm.search,
                    spot[1] + dz as f32 * farm.search,
                ]);
            }
        }
    }
    let yaws = [0.0, 1.0, 2.0, 3.0].map(|k| (turn * TAU + k * FRAC_PI_2).rem_euclid(TAU));
    let house = fit_building(&memo.surface, plan, roof, &spots, &yaws, false)?;
    let [cx, cz, hx, hz, yaw] = house.clearing(farm.garden);
    let rect = Rect {
        centre: [cx, cz],
        half: [hx, hz],
        yaw,
    };
    let site = Site {
        cell,
        kind: SettlementKind::Farm,
        centre: rect.centre,
        score: suitability,
        radius: hx.stable_hypot(hz),
        era: rules.era,
    };
    // The house's door is the middle of the plan's front, the plot's too.
    let [door_x, _] = plan.door();
    let [wealth, _, _, _] = cell_units(cell[0], cell[1], memo.key, 0xfa53_0002);
    let mut plots = vec![Plot {
        gate: Some(door_x),
        house: Some(house),
        wealth: (1.0 - rules.plots.boundaries.core_wealth) * wealth,
        ..Plot::new(rect, PlotUse::House, None)
    }];
    let roads: Vec<Way> = roads_near(memo, rect.bounds().grow(20.0))
        .iter()
        .map(|road| road.way.clone())
        .collect();
    let ways: Vec<&Way> = roads.iter().collect();
    let grounds = super::plots::furnish(memo, cell, &mut plots, &ways);
    Some(Settlement {
        site,
        green: None,
        streets: Vec::new(),
        blocks: Vec::new(),
        plots,
        grounds,
        bounds: rect.bounds(),
    })
}
