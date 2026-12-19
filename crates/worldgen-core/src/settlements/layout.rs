//! Levels 2 to 4 (#259): a settlement's outline, main streets and green, the
//! blocks along them, the plots cut from the blocks and each plot's use and
//! division. Each level is decided whole from its parent and only refines it:
//! the main streets run from the green to the gates where the region's roads
//! arrive; a block is the strip along one side of a street, or round the
//! green between two streets; its plots are cut along its frontage (the split
//! of Müller et al.'s CGA shape grammar, as CityEngine divides blocks into
//! lots after Parish and Müller 2001) and dropped where they would cross a
//! street, another plot, water or steep ground; a plot's use is then drawn
//! by the rules, and a house plot divided into the house at its front and
//! the garden round it. Lone farms are the smallest settlement: one plot.

use std::f32::consts::{FRAC_PI_2, TAU};

use super::geometry::{Bounds, Rect, along, direction, polyline_distance};
use super::region::{gate, roads_near};
use super::rules::{KindRules, PlotUse, SettlementKind};
use super::{Memo, Site};
use crate::buildings::fit_building;
use crate::{ATTACHED_REACH, BuildingPlacement, BuildingPlan, RoofVariant, cell_units};

/// A street or road: a polyline with a width.
#[derive(Clone, Debug, PartialEq)]
pub struct Way {
    pub points: Vec<[f32; 2]>,
    pub width: f32,
}

impl Way {
    /// How far outside the way's edge `point` lies, metres; negative on it.
    pub fn outside(&self, point: [f32; 2]) -> f32 {
        polyline_distance(point, &self.points) - self.width * 0.5
    }

    /// Whether the way, `margin` metres wider each side, crosses `rect`.
    pub fn crosses(&self, rect: &Rect, margin: f32) -> bool {
        let grown = rect.grow(self.width * 0.5 + margin);
        self.points
            .windows(2)
            .any(|pair| grown.crosses(pair[0], pair[1]))
    }
}

/// The village green: a round lawn at the centre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Green {
    pub centre: [f32; 2],
    pub radius: f32,
}

/// What a block runs along.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Frontage {
    /// One side of main street `street` (an index into
    /// [`Settlement::streets`]): `side` `1` on its left, `-1` on its right.
    Street { street: usize, side: f32 },
    /// The green's ring, between the directions `from` and `to` (radians,
    /// counter-clockwise from +x).
    Green { from: f32, to: f32 },
}

/// A block (level 3): the land along one frontage, as deep as its plots.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Block {
    pub frontage: Frontage,
    pub depth: f32,
}

/// A plot (levels 3 and 4) and its use.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plot {
    /// Its ground: an oriented rectangle whose front (+z) faces its street or
    /// the green.
    pub rect: Rect,
    pub use_: PlotUse,
    /// The block it was cut from (`None` for a farm's or the green's).
    pub block: Option<usize>,
    /// Where its front has no street, the gate's middle along the front
    /// edge (plot x, metres); `None` where the front opens on a street.
    pub gate: Option<f32>,
    /// The house standing on it (level 4), for a house plot.
    pub house: Option<BuildingPlacement>,
}

/// One settlement, from a lone farm to a village.
#[derive(Clone, Debug, PartialEq)]
pub struct Settlement {
    pub site: Site,
    pub green: Option<Green>,
    /// The main streets, from the green out to the outline, and the ring
    /// round the green.
    pub streets: Vec<Way>,
    pub blocks: Vec<Block>,
    pub plots: Vec<Plot>,
    /// The bounds of its streets and plots.
    pub bounds: Bounds,
}

impl Settlement {
    /// Whether `point` lies within its outline, `margin` beyond.
    pub fn within(&self, point: [f32; 2], margin: f32) -> bool {
        let [x, z] = self.site.centre;
        (point[0] - x).hypot(point[1] - z) <= self.site.radius + margin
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
/// frontage or a little to a side where the ground there is flatter.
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
    let spots = [0.0, -slack, slack].map(|x| plot.world([x, z]));
    fit_building(&memo.surface, plan, roof, &spots, &[plot.yaw], true)
}

/// The hamlet or village of region cell `cell`, laid out (levels 2 to 4).
pub(crate) fn settlement(memo: &Memo, cell: [i32; 2]) -> Option<Settlement> {
    let site = memo.site(cell)?;
    let rules = *memo.rules.kind(site.kind)?;
    let centre = site.centre;
    let green_radius = rules.green;
    // Level 2: the main streets, towards the gates of the region's roads,
    // then spurs into the widest gaps where there are fewer than the rules
    // ask for.
    let mut angles: Vec<f32> = memo
        .links(cell)
        .iter()
        .filter_map(|&other| memo.site(other))
        .map(|other| {
            let d = direction(centre, gate(&site, &other));
            d[1].atan2(d[0])
        })
        .collect();
    let [spur, _, _, _] = units(memo, cell, 0, 0x5e77_0002);
    while (angles.len() as u32) < rules.streets {
        let angle = if angles.is_empty() {
            spur * TAU
        } else {
            let mut sorted = angles.clone();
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
        angles.push(angle.rem_euclid(TAU));
    }
    angles.sort_by(f32::total_cmp);
    let ring = green_radius + rules.street_width * 0.5;
    let start = if green_radius > 0.0 { ring } else { 0.0 };
    let mut streets: Vec<Way> = angles
        .iter()
        .map(|&angle| {
            let d = [angle.cos(), angle.sin()];
            Way {
                points: vec![along(centre, d, start), along(centre, d, site.radius)],
                width: rules.street_width,
            }
        })
        .collect();
    let green = (green_radius > 0.0).then_some(Green {
        centre,
        radius: green_radius,
    });
    if green.is_some() {
        // The lane round the green.
        let sides = 24;
        streets.push(Way {
            points: (0..=sides)
                .map(|k| {
                    let angle = k as f32 * TAU / sides as f32;
                    along(centre, [angle.cos(), angle.sin()], ring)
                })
                .collect(),
            width: rules.street_width,
        });
    }

    // Level 3: the blocks, round the green between the streets first, then
    // along each side of each street.
    let mut blocks = Vec::new();
    if green.is_some() {
        for (k, &from) in angles.iter().enumerate() {
            let to = angles.get(k + 1).copied().unwrap_or(angles[0] + TAU);
            blocks.push(Block {
                frontage: Frontage::Green { from, to },
                depth: rules.plot_depth,
            });
        }
    }
    for street in 0..angles.len() {
        for side in [1.0, -1.0] {
            blocks.push(Block {
                frontage: Frontage::Street { street, side },
                depth: rules.plot_depth,
            });
        }
    }
    // The plots each block's frontage is cut into, kept where they clear the
    // streets, the roads passing by, the plots kept before them, the water
    // and steep ground.
    let roads = roads_near(
        memo,
        Bounds::around([centre]).grow(site.radius + rules.plot_depth * 2.0),
    );
    let mut plots: Vec<Plot> = Vec::new();
    let mut index = 0;
    for (block_index, block) in blocks.iter().enumerate() {
        for rect in cut(memo, cell, &rules, centre, &angles, block, &mut index) {
            if keeps(memo, &rules, &site, &rect, &streets, &roads, &plots) {
                plots.push(Plot {
                    rect,
                    use_: PlotUse::Garden,
                    block: Some(block_index),
                    gate: None,
                    house: None,
                });
            }
        }
    }

    // Level 4: each plot's use, and a house plot's house.
    // Houses go where the rules place them on house plots.
    let setback = memo
        .rules
        .house()
        .filter(|(_, uses)| uses.contains(&PlotUse::House))
        .map(|(setback, _)| setback);
    for (k, plot) in plots.iter_mut().enumerate() {
        let Some(setback) = setback else {
            break;
        };
        let [draw, _, _, _] = units(memo, cell, k, 0x5e77_0004);
        let [x, z] = plot.rect.centre;
        let out = (((x - centre[0]).hypot(z - centre[1]) - green_radius)
            / (site.radius - green_radius).max(1.0))
        .clamp(0.0, 1.0);
        let share = rules.house_share[0] + (rules.house_share[1] - rules.house_share[0]) * out;
        if draw < share {
            plot.house = plot_house(memo, cell, k, &plot.rect, setback);
            if plot.house.is_some() {
                plot.use_ = PlotUse::House;
            }
        }
    }
    if let Some(green) = green {
        plots.push(Plot {
            // Round: `Plot::outside` reads its half extent as the radius.
            rect: Rect {
                centre: green.centre,
                half: [green.radius, green.radius],
                yaw: 0.0,
            },
            use_: PlotUse::Green,
            block: None,
            gate: None,
            house: None,
        });
    }
    let bounds = streets
        .iter()
        .flat_map(|street| street.points.iter().copied())
        .chain(plots.iter().flat_map(|plot| plot.rect.corners()))
        .fold(Bounds::around([centre]), Bounds::with)
        .grow(rules.street_width);
    Some(Settlement {
        site,
        green,
        streets,
        blocks,
        plots,
        bounds,
    })
}

/// The plots one block's frontage is cut into (level 3): along it, each
/// between the rules' widths, as deep as the block.
fn cut(
    memo: &Memo,
    cell: [i32; 2],
    rules: &KindRules,
    centre: [f32; 2],
    angles: &[f32],
    block: &Block,
    index: &mut usize,
) -> Vec<Rect> {
    let mut width = || {
        let [u, _, _, _] = units(memo, cell, *index, 0x5e77_0003);
        *index += 1;
        rules.plot_width[0] + (rules.plot_width[1] - rules.plot_width[0]) * u
    };
    let mut rects = Vec::new();
    let verge = 1.0;
    let half_depth = block.depth * 0.5;
    match block.frontage {
        Frontage::Street { street, side } => {
            let angle = angles[street];
            let d = [angle.cos(), angle.sin()];
            // The side's normal, pointing away from the street.
            let normal = [-d[1] * side, d[0] * side];
            let front = [-normal[0], -normal[1]];
            let offset = rules.street_width * 0.5 + verge;
            let mut s = rules.green + rules.street_width + verge;
            loop {
                let w = width();
                if s + w > rules.radius {
                    break;
                }
                let middle = along(along(centre, d, s + w * 0.5), normal, offset);
                rects.push(Rect::behind(middle, front, [w * 0.5, half_depth]));
                s += w;
            }
        }
        Frontage::Green { from, to } => {
            let radius = rules.green + rules.street_width + verge;
            let mut angle = from;
            loop {
                let w = width();
                let step = w / radius;
                if angle + step > to {
                    break;
                }
                let middle_angle = angle + step * 0.5;
                let out = [middle_angle.cos(), middle_angle.sin()];
                let middle = along(centre, out, radius);
                rects.push(Rect::behind(
                    middle,
                    [-out[0], -out[1]],
                    [w * 0.5, half_depth],
                ));
                angle += step;
            }
        }
    }
    rects
}

/// Whether a cut plot is kept: inside the outline, clear of the streets, the
/// roads passing by and the plots kept before it, on dry ground that rises
/// little across it.
fn keeps(
    memo: &Memo,
    rules: &KindRules,
    site: &Site,
    rect: &Rect,
    streets: &[Way],
    roads: &[std::sync::Arc<super::Road>],
    kept: &[Plot],
) -> bool {
    let centre = site.centre;
    if (rect.centre[0] - centre[0]).hypot(rect.centre[1] - centre[1])
        > site.radius + rect.half[1] * 0.5
    {
        return false;
    }
    // Plots may touch, not overlap.
    let inner = Rect {
        half: [rect.half[0] - 0.3, rect.half[1] - 0.3],
        ..*rect
    };
    if streets.iter().any(|street| street.crosses(&inner, 0.0))
        || roads.iter().any(|road| {
            Way {
                points: road.points.clone(),
                width: road.width,
            }
            .crosses(&inner, 0.5)
        })
        || kept.iter().any(|plot| plot.rect.overlaps(&inner))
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
                && (spot[0] - site.centre[0]).hypot(spot[1] - site.centre[1])
                    < site.radius + farm.keep + 30.0
            {
                return None;
            }
        }
    }
    let near = Bounds::around([spot]).grow(farm.keep + 30.0);
    if roads_near(memo, near)
        .iter()
        .any(|road| polyline_distance(spot, &road.points) < road.width * 0.5 + farm.keep + 12.0)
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
        radius: hx.hypot(hz),
        era: rules.era,
    };
    // The house's door is the middle of the plan's front, the plot's too.
    let [door_x, _] = plan.door();
    Some(Settlement {
        site,
        green: None,
        streets: Vec::new(),
        blocks: Vec::new(),
        plots: vec![Plot {
            rect,
            use_: PlotUse::House,
            block: None,
            gate: Some(door_x),
            house: Some(house),
        }],
        bounds: rect.bounds(),
    })
}
