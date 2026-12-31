//! Levels 4 and 5 within the plots (#268): each plot divided along its depth
//! into parts, bounded along its edges, and each part filled, all by
//! [`SettlementRules`]' data over the plot's shape, top-down:
//!
//! 1. **Division.** A plot's [`DivisionRule`] splits it front to back into
//!    bands, as CGA's `Subdiv` splits a lot (Müller et al., *Procedural
//!    Modeling of Buildings*, 2006): the front garden round the house, then a
//!    kitchen garden, an orchard, a farmstead's yard or its paddock, as the
//!    toft and croft of the excavated medieval villages lie (Beresford and
//!    Hurst, *Deserted Medieval Villages*, 1971).
//! 2. **Boundaries.** One rule over the plot's edges: what lies beyond each
//!    (a way, a neighbour's side, the plot behind, open land) and the plot's
//!    wealth decide its boundary ([`BoundaryRule`]); a shared edge is built
//!    once, by the plot cut first. A gate opens where a path meets it.
//! 3. **Contents.** The placement rules naming a part ([`Context::InPart`])
//!    fill it: beds and their path, trees in rows, a yard's ground, the
//!    garden kit's pieces, lawn or flowers. Trees and pieces are placed
//!    first; the beds keep clear of them.
//!
//! The paths, beds and yards are ground ([`Settlement::grounds`]): drawn as
//! the ways' ribbons are, never levelled. Every decision reads only the plot,
//! the rules and the plan's random draws, so a plot's contents are the same
//! from every chunk.
//!
//! [`DivisionRule`]: super::rules::DivisionRule
//! [`BoundaryRule`]: super::rules::BoundaryRule
//! [`Settlement::grounds`]: super::Settlement::grounds

use std::borrow::Cow::Borrowed;

use serde::Serialize;

use super::Memo;
use super::geometry::Rect;
use super::layout::Plot;
use super::rules::{
    Boundary, Context, Depth, Edge, EdgeKind, Fruit, PATH_SURFACE, PartUse, Placement, PlotUse,
    Profile, Prop, SettlementRules, Spot, TreeKind, WayStyle, WaySurface,
};
use super::ways::{Way, WayKind};
use crate::math::StableMath;
use crate::{ATTACHED_REACH, TreeSpecies, noise::cell_units};

/// One part of a plot (#268): its use and its ground, an oriented rectangle
/// in the plot's frame and yaw.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Part {
    pub use_: PartUse,
    pub rect: Rect,
    /// Whether the lawn rule mows it.
    pub mown: bool,
    /// Whether the flowers rule leaves it to bloom.
    pub blooms: bool,
}

/// One boundary of a plot (#268): along one of its edges, what it is and
/// what lies beyond, its runs and gates as spans along the edge, plot-local
/// metres along its axis (x along the front and back, z along the sides).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlotBoundary {
    #[serde(skip)]
    pub edge: Edge,
    pub beyond: EdgeKind,
    pub boundary: Boundary,
    /// Where it is built, in order.
    pub runs: Vec<[f32; 2]>,
    /// Where its gates are.
    pub gates: Vec<[f32; 2]>,
}

impl PlotBoundary {
    /// Its point `along` metres on its edge of `rect`, `inset` metres inside
    /// the plot, in the world.
    pub fn point(&self, rect: &Rect, along: f32, inset: f32) -> [f32; 2] {
        rect.world(edge_point(rect, self.edge, along, inset))
    }

    /// Its built length, metres.
    pub fn length(&self) -> f32 {
        self.runs.iter().map(|run| run[1] - run[0]).sum()
    }

    /// Its runs strung with a kit's segments (#268, asset-tooling#1187's contract): each run, a
    /// line `inset` metres inside `rect`'s edge, is fitted by [`fit_run`] with segments
    /// `length` metres long that stretch up to `stretch` along it. A segment starts at its
    /// pivot and runs along +x of its turn ([`crate::BuildingPlacement`]'s convention); a fence
    /// run ends with a post on its last vertex.
    pub fn segments(&self, rect: &Rect, inset: f32, length: f32, stretch: f32) -> Vec<Segment> {
        let mut segments = Vec::new();
        for &[a, b] in &self.runs {
            let (start, end) = (self.point(rect, a, inset), self.point(rect, b, inset));
            let along = [end[0] - start[0], end[1] - start[1]];
            let edge = along[0].stable_hypot(along[1]);
            let Some((count, scale)) = fit_run(edge, length, stretch) else {
                continue;
            };
            // Its +x along the run: the turn whose plan +x faces `along`.
            let yaw = (-along[1]).stable_atan2(along[0]);
            for k in 0..count {
                let t = k as f32 / count as f32;
                segments.push(Segment {
                    pivot: [start[0] + along[0] * t, start[1] + along[1] * t],
                    yaw,
                    scale,
                });
            }
        }
        segments
    }
}

/// One segment of a boundary's run (#268): its pivot (world x and z), its turn and how far it
/// is stretched along its +x.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    pub pivot: [f32; 2],
    pub yaw: f32,
    pub scale: f32,
}

/// How a run `edge` metres long is fitted with segments `length` metres long that stretch up
/// to `stretch` (asset-tooling#1187's `fitRunEdge`): `n = max(1, ⌈edge / (length · stretch)⌉)`
/// segments, each stretched by `edge / (n · length)`. `None` for an empty run or segment.
pub fn fit_run(edge: f32, length: f32, stretch: f32) -> Option<(usize, f32)> {
    if edge <= 0.0 || length <= 0.0 || stretch <= 0.0 {
        return None;
    }
    let count = ((edge / (length * stretch)).ceil() as usize).max(1);
    Some((count, edge / (count as f32 * length)))
}

/// The point `along` metres on `edge` of `rect`, `inset` inside, plot-local.
fn edge_point(rect: &Rect, edge: Edge, along: f32, inset: f32) -> [f32; 2] {
    let [hx, hz] = rect.half;
    match edge {
        Edge::Front => [along, hz - inset],
        Edge::Back => [along, -hz + inset],
        Edge::Left => [-hx + inset, along],
        Edge::Right => [hx - inset, along],
    }
}

/// What a content of a plot is (#268).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Piece {
    /// A fruit tree of the garden kit (asset-tooling#1187, [`Fruit::kit_key`]).
    FruitTree { fruit: Fruit, young: bool },
    /// A broadleaf garden tree of the forests' kits.
    GardenTree(TreeSpecies),
    /// A dug bed (its soil is ground, [`super::Settlement::grounds`]); its
    /// crops come from the garden kit (asset-tooling#1187), every `crop`
    /// centimetres along it.
    Bed { crop: u16 },
    /// A yard's or pasture's piece (asset-tooling#1187).
    Prop(Prop),
}

/// One content of a plot (#268): a piece, where it stands, its turn
/// ([`crate::BuildingPlacement`]'s convention) and its size, metres (a bed's
/// length and depth; a tree's or piece's footprint), and its part.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Content {
    pub piece: Piece,
    pub position: [f32; 2],
    pub yaw: f32,
    pub size: [f32; 2],
    pub part: usize,
}

impl Content {
    /// The crops along a bed (#268), world x and z: one row along its
    /// middle every `crop` centimetres, half a step in from each end;
    /// nothing for any other piece.
    pub fn crops(&self) -> Vec<[f32; 2]> {
        let Piece::Bed { crop } = self.piece else {
            return Vec::new();
        };
        let step = f32::from(crop.max(10)) / 100.0;
        let count = (self.size[0] / step).floor() as usize;
        let rect = Rect {
            centre: self.position,
            half: [self.size[0] * 0.5, self.size[1] * 0.5],
            yaw: self.yaw,
        };
        (0..count)
            .map(|k| rect.world([-self.size[0] * 0.5 + step * (k as f32 + 0.5), 0.0]))
            .collect()
    }
}

/// A footprint for a garden kit piece (#268), metres, until the kit
/// declares its own (asset-tooling#1187's contract).
fn prop_size(prop: Prop) -> [f32; 2] {
    match prop {
        Prop::Woodpile => [2.0, 0.8],
        Prop::ChoppingBlock => [0.6, 0.6],
        Prop::Barrel => [0.7, 0.7],
        Prop::Trough => [2.0, 0.7],
        Prop::Handcart => [2.6, 1.3],
        Prop::Haystack => [3.0, 3.0],
    }
}

/// How far (m) a tree's trunk keeps from the beds, paths and pieces in its
/// part.
const TREE_ROOM: f32 = 1.6;

/// How far (m) beyond a plot's edge the boundary rule looks for what lies
/// there: a way within half a metre of that, a neighbour within
/// [`NEIGHBOUR`] (plots along a bending street stand a little apart).
const PROBE: f32 = 1.0;
const NEIGHBOUR: f32 = 3.5;

/// How near (m) a house's front (its steps included) comes to the plot's
/// front for the front boundary to leave its frontage open: the house is
/// the street's front there.
const HOUSE_AT_STREET: f32 = 2.0;

/// The style of a path laid in a plot (#268): trodden earth, `width` wide,
/// its edge soft.
fn path_style(width: f32) -> WayStyle {
    WayStyle {
        width,
        surfaces: Borrowed(&[(1.0, PATH_SURFACE)]),
        profile: Profile::Full,
        edge: 0.3,
    }
}

/// The style of a patch of ground `width` wide (a bed, a yard) of
/// `surface`, its edge `edge`.
fn patch_style(width: f32, surface: WaySurface, edge: f32) -> WayStyle {
    WayStyle {
        width,
        surfaces: Borrowed(match surface {
            WaySurface::Gravel => &[(1.0, WaySurface::Gravel)],
            WaySurface::Earth => &[(1.0, WaySurface::Earth)],
            WaySurface::Mud => &[(1.0, WaySurface::Mud)],
            WaySurface::Cobble => &[(1.0, WaySurface::Cobble)],
        }),
        profile: Profile::Full,
        edge,
    }
}

/// Uniform values for draw `index` of plot `plot` of the settlement at
/// `cell`, in `stream`.
fn draws(memo: &Memo, cell: [i32; 2], plot: usize, index: usize, stream: u32) -> [f32; 4] {
    cell_units(
        cell[0].wrapping_mul(4096).wrapping_add(plot as i32),
        cell[1].wrapping_mul(64).wrapping_add(index as i32),
        memo.key,
        stream,
    )
}

/// Divides, bounds and fills every plot of a settlement at `cell` (#268),
/// given every way near it (its streets and lanes, the roads passing by);
/// returns the ground the plots lay.
pub(crate) fn furnish(memo: &Memo, cell: [i32; 2], plots: &mut [Plot], ways: &[&Way]) -> Vec<Way> {
    let rules = &memo.rules;
    for (k, plot) in plots.iter_mut().enumerate() {
        let [draw, _, _, _] = draws(memo, cell, k, 0, 0x9a7d_0001);
        plot.parts = divide(rules, plot, draw);
    }
    // The boundaries read the neighbours' shapes, so after every division.
    let boundaries: Vec<Vec<PlotBoundary>> = (0..plots.len())
        .map(|k| bound(memo, cell, plots, k, ways))
        .collect();
    let mut grounds = Vec::new();
    for (k, (plot, bounds)) in plots.iter_mut().zip(boundaries).enumerate() {
        plot.boundaries = bounds;
        fill(memo, cell, k, plot, &mut grounds);
    }
    grounds
}

/// The parts of `plot` by its division rule, drawn by `draw` (level 4).
fn divide(rules: &SettlementRules, plot: &Plot, draw: f32) -> Vec<Part> {
    let width = plot.rect.half[0] * 2.0;
    let Some(division) = rules.division(plot.use_, width, draw) else {
        return Vec::new();
    };
    let [hx, hz] = plot.rect.half;
    let least = rules.plots.least_part;
    // The house's back wall, plot-local z.
    let house_back = plot.house.map(|house| {
        let [_, z] = plot.rect.local([house.position[0], house.position[2]]);
        z - house.plan.footprint()[1] * 0.5
    });
    let mut bands: Vec<(PartUse, f32, f32)> = Vec::new();
    let mut front = hz;
    for (index, band) in division.bands.iter().enumerate() {
        let left = front + hz;
        if left <= 0.0 {
            break;
        }
        let mut depth = match band.depth {
            Depth::House(behind) => house_back.map_or(0.0, |back| hz - back + behind),
            Depth::Metres(metres) => metres,
            Depth::Share(share) => left * share,
            Depth::Rest => left,
        }
        .clamp(0.0, left);
        if index + 1 == division.bands.len() || left - depth < least {
            // The last band, or one leaving a sliver: it takes the rest.
            depth = left;
        }
        if depth <= 0.0 {
            continue;
        }
        if depth < least
            && let Some(last) = bands.last_mut()
        {
            // Too shallow: the part before it reaches on.
            last.2 = front - depth;
        } else {
            bands.push((band.part, front, front - depth));
        }
        front -= depth;
    }
    let lawn = rules.lawn().map_or(&[][..], |(_, parts)| parts);
    bands
        .into_iter()
        .map(|(use_, from, to)| Part {
            use_,
            rect: Rect {
                centre: plot.rect.world([0.0, (from + to) * 0.5]),
                half: [hx, (from - to) * 0.5],
                yaw: plot.rect.yaw,
            },
            mown: lawn.contains(&use_),
            blooms: rules.placements.iter().any(|rule| {
                rule.placement == Placement::Flowers
                    && matches!(&rule.context, Context::InPart(parts) if parts.contains(&use_))
            }),
        })
        .collect()
}

/// What lies beyond `edge` of plot `k`, and the neighbour there if it is a
/// plot: a way within [`PROBE`] of most of its probes, else another plot,
/// else open land.
fn beyond(plots: &[Plot], k: usize, edge: Edge, ways: &[&Way]) -> (EdgeKind, Option<usize>) {
    let plot = &plots[k];
    if edge == Edge::Front && plot.gate.is_none() {
        return (EdgeKind::Street, None);
    }
    let [hx, hz] = plot.rect.half;
    let span = match edge {
        Edge::Front | Edge::Back => hx,
        Edge::Left | Edge::Right => hz,
    };
    let mut street = 0;
    let mut neighbours: Vec<usize> = Vec::new();
    for t in [-0.6f32, 0.0, 0.6] {
        let p = plot
            .rect
            .world(edge_point(&plot.rect, edge, t * span, -PROBE));
        if ways.iter().any(|way| way.outside(p) < 0.5) {
            street += 1;
        } else if let Some(j) = (0..plots.len())
            .filter(|&j| j != k && plots[j].use_ != PlotUse::Green)
            .map(|j| (j, plots[j].outside(p)))
            .filter(|&(_, d)| d < NEIGHBOUR)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(j, _)| j)
        {
            neighbours.push(j);
        }
    }
    if street >= 2 {
        return (EdgeKind::Street, None);
    }
    neighbours.sort_unstable();
    let most = neighbours.iter().copied().max_by_key(|j| {
        (
            neighbours.iter().filter(|n| *n == j).count(),
            usize::MAX - j,
        )
    });
    match most {
        Some(j) if neighbours.iter().filter(|&&n| n == j).count() >= 2 => {
            let kind = if edge == Edge::Back {
                EdgeKind::Back
            } else {
                EdgeKind::Neighbour
            };
            (kind, Some(j))
        }
        _ if street >= 1 => (EdgeKind::Street, None),
        _ => (EdgeKind::Field, None),
    }
}

/// The boundaries of plot `k` (#268): along each edge, the boundary the
/// rules draw for what lies beyond it; an edge shared with a plot cut
/// before it is that plot's to build. A gate where a path meets one: the
/// door's path through the front, the kitchen garden's through the back, a
/// field gate into an orchard or pasture, a farm's at its gate; the front
/// stays open along a house that stands at the street.
fn bound(
    memo: &Memo,
    cell: [i32; 2],
    plots: &[Plot],
    k: usize,
    ways: &[&Way],
) -> Vec<PlotBoundary> {
    let rules = &memo.rules;
    let plot = &plots[k];
    if plot.use_ == PlotUse::Green {
        return Vec::new();
    }
    let b = &rules.plots.boundaries;
    let [hx, hz] = plot.rect.half;
    let corner = b.hedge_inset.max(b.inset);
    let mut out = Vec::new();
    for (index, edge) in [Edge::Front, Edge::Back, Edge::Left, Edge::Right]
        .into_iter()
        .enumerate()
    {
        let (kind, neighbour) = beyond(plots, k, edge, ways);
        if neighbour.is_some_and(|j| j < k) {
            continue;
        }
        let [draw, _, _, _] = draws(memo, cell, k, index + 1, 0x9a7d_0002);
        let Some(boundary) = rules.boundary(kind, plot.use_, plot.wealth, draw) else {
            continue;
        };
        // The front and back run corner to corner; the sides between them.
        let span = match edge {
            Edge::Front | Edge::Back => [-hx, hx],
            Edge::Left | Edge::Right => [-hz + corner, hz - corner],
        };
        let mut gaps: Vec<[f32; 2]> = Vec::new();
        let mut gates: Vec<[f32; 2]> = Vec::new();
        let gate = |middle: f32, width: f32, gates: &mut Vec<[f32; 2]>| {
            gates.push([middle - width * 0.5, middle + width * 0.5]);
        };
        match edge {
            Edge::Front => {
                if let Some(at) = plot.gate {
                    gate(at, rules.farm.gate * 2.0, &mut gates);
                } else if let Some(house) = plot.house {
                    let [lx, lz] = plot.rect.local([house.position[0], house.position[2]]);
                    let [width, depth] = house.plan.footprint();
                    let front = lz + depth * 0.5 + ATTACHED_REACH;
                    if hz - front < HOUSE_AT_STREET {
                        gaps.push([lx - width * 0.5 - 0.3, lx + width * 0.5 + 0.3]);
                    } else {
                        gate(lx + house.plan.door()[0], b.gate, &mut gates);
                    }
                } else {
                    let width = match plot.use_ {
                        PlotUse::Orchard | PlotUse::Pasture => b.field_gate,
                        _ => b.gate,
                    };
                    gate(0.0, width, &mut gates);
                }
            }
            Edge::Back => {
                if plot
                    .parts
                    .last()
                    .is_some_and(|part| part.use_ == PartUse::KitchenGarden)
                {
                    gate(0.0, b.gate, &mut gates);
                }
            }
            Edge::Left | Edge::Right => {}
        }
        let runs = cut_runs(span, gaps.iter().chain(&gates).copied());
        if runs.is_empty() {
            continue;
        }
        out.push(PlotBoundary {
            edge,
            beyond: kind,
            boundary,
            runs,
            gates,
        });
    }
    out
}

/// `span` without `gaps`, in order; runs shorter than half a metre go.
fn cut_runs(span: [f32; 2], gaps: impl Iterator<Item = [f32; 2]>) -> Vec<[f32; 2]> {
    let mut runs = vec![span];
    for gap in gaps {
        runs = runs
            .into_iter()
            .flat_map(|[a, b]| {
                let mut pieces = Vec::new();
                if gap[0] > a {
                    pieces.push([a, gap[0].min(b)]);
                }
                if gap[1] < b {
                    pieces.push([gap[1].max(a), b]);
                }
                if gap[1] <= a || gap[0] >= b {
                    pieces = vec![[a, b]];
                }
                pieces
            })
            .collect();
    }
    runs.retain(|run| run[1] - run[0] >= 0.5);
    runs
}

/// Fills plot `k`'s parts by the placement rules naming them (level 5):
/// trees and pieces first, then the beds clear of them, the yards' ground
/// and the paths. The door's path is laid here too.
fn fill(memo: &Memo, cell: [i32; 2], k: usize, plot: &mut Plot, grounds: &mut Vec<Way>) {
    let rules = &memo.rules;
    let yaw = plot.rect.yaw;
    let house_path = rules.house().map(|(_, path, _)| path).unwrap_or(0.0);
    // The door's path (#263, a ribbon of its own since #268): from the door
    // out through the front, a little onto the street or past the gate.
    if let Some(house) = plot.house
        && house_path > 0.0
    {
        let [door_x, door_z] = house.plan.door();
        let [dx, _, dz] = house.to_world([door_x, 0.0, door_z]);
        let [lx, _] = plot.rect.local([dx, dz]);
        let out = plot.rect.world([lx, plot.rect.half[1] + 1.5]);
        grounds.push(Way::new(
            vec![[dx, dz], out],
            path_style(house_path),
            WayKind::Path,
            Vec::new(),
        ));
    }
    let gate_at = plot
        .boundaries
        .iter()
        .find(|b| b.edge == Edge::Front)
        .and_then(|b| b.gates.first())
        .map(|g| (g[0] + g[1]) * 0.5)
        .or(plot.gate);
    let mut contents: Vec<Content> = Vec::new();
    let mut paths: Vec<(usize, [[f32; 2]; 2], f32)> = Vec::new();
    let last = plot.parts.len().saturating_sub(1);
    for (p, part) in plot.parts.iter().enumerate() {
        let [phx, phz] = part.rect.half;
        let at = |x: f32, z: f32| part.rect.world([x, z]);
        // The points first: trees, then the pieces.
        for (r, rule) in rules.placements.iter().enumerate() {
            let Context::InPart(parts) = &rule.context else {
                continue;
            };
            if !parts.contains(&part.use_) {
                continue;
            }
            let [keep, side, species, size] = draws(memo, cell, k, 16 + p * 64 + r, 0x9a7d_0003);
            if keep >= rule.share {
                continue;
            }
            let left = if side < 0.5 { -1.0 } else { 1.0 };
            match rule.placement {
                Placement::Trees {
                    kind,
                    spacing,
                    margin,
                    most,
                } => {
                    let piece = |s: f32, young: bool| match kind {
                        TreeKind::Fruit => Piece::FruitTree {
                            fruit: if s < 0.55 {
                                Fruit::Apple
                            } else if s < 0.8 {
                                Fruit::Pear
                            } else {
                                Fruit::Plum
                            },
                            young,
                        },
                        TreeKind::Broadleaf => Piece::GardenTree(if s < 0.4 {
                            TreeSpecies::Oak
                        } else if s < 0.7 {
                            TreeSpecies::Beech
                        } else {
                            TreeSpecies::Birch
                        }),
                    };
                    let (x0, x1) = (-phx + margin, phx - margin);
                    let (z0, z1) = (-phz + margin, phz - margin);
                    let mut spots = Vec::new();
                    if x0 <= x1 && z0 <= z1 {
                        let mut row = 0;
                        let mut z = z0;
                        while z <= z1 + 1e-3 && spots.len() < most as usize {
                            // A quincunx: every other row half a step over.
                            let shift = if row % 2 == 1 { spacing[0] * 0.5 } else { 0.0 };
                            let mut x = x0 + shift;
                            if spacing[0].is_infinite() {
                                x = if left < 0.0 { x0 } else { x1 };
                            }
                            while x <= x1 + 1e-3 && spots.len() < most as usize {
                                spots.push([x, z]);
                                if !spacing[0].is_finite() {
                                    break;
                                }
                                x += spacing[0];
                            }
                            if !spacing[1].is_finite() {
                                break;
                            }
                            z += spacing[1];
                            row += 1;
                        }
                    }
                    if spots.is_empty() && kind == TreeKind::Fruit {
                        // A small orchard keeps one tree in its middle.
                        spots.push([0.0, 0.0]);
                    }
                    for (n, [x, z]) in spots.into_iter().enumerate() {
                        let [s, age, _, _] = draws(memo, cell, k, 1024 + p * 64 + n, 0x9a7d_0004);
                        contents.push(Content {
                            piece: piece(if n == 0 { species } else { s }, age < 0.2),
                            position: at(x, z),
                            yaw: yaw + s * std::f32::consts::TAU,
                            size: [0.7 + 0.3 * size; 2],
                            part: p,
                        });
                    }
                }
                Placement::Props { prop, spot } => {
                    let [w, d] = prop_size(prop);
                    let local = match spot {
                        Spot::ByHouse => plot.house.map_or([left * phx * 0.4, phz - d], |house| {
                            let [lx, lz] = part.rect.local([house.position[0], house.position[2]]);
                            let [hw, hd] = house.plan.footprint();
                            let behind = lz - hd * 0.5 - d * 0.5 - 0.3;
                            [lx + left * (hw * 0.5 - w * 0.5 - 0.3).max(0.0), behind]
                        }),
                        Spot::ByGate => match gate_at {
                            Some(g) if p == 0 => [g + left * (w * 0.5 + 1.0), phz - d - 0.6],
                            _ => [left * (phx - w * 0.5 - 1.0), phz - d - 0.6],
                        },
                        Spot::Corner => [-left * (phx - w * 0.5 - 1.0), -phz + d * 0.5 + 1.0],
                    };
                    // How far from the part's middle it fits; a part too small
                    // for it stays without.
                    let [reach_x, reach_z] = [phx - w * 0.5 - 0.4, phz - d * 0.5 - 0.4];
                    if reach_x < 0.0 || reach_z < 0.0 {
                        continue;
                    }
                    let local = [
                        local[0].clamp(-reach_x, reach_x),
                        local[1].clamp(-reach_z, reach_z),
                    ];
                    let spot_world = part.rect.world(local);
                    if plot
                        .house
                        .is_some_and(|house| house.clears(spot_world[0], spot_world[1], 0.3))
                    {
                        continue;
                    }
                    contents.push(Content {
                        piece: Piece::Prop(prop),
                        position: spot_world,
                        yaw,
                        size: [w, d],
                        part: p,
                    });
                }
                _ => {}
            }
        }
        // Then the ground: the beds clear of the trees and pieces, the
        // yards'.
        for (r, rule) in rules.placements.iter().enumerate() {
            let Context::InPart(parts) = &rule.context else {
                continue;
            };
            if !parts.contains(&part.use_) {
                continue;
            }
            let [keep, _, _, _] = draws(memo, cell, k, 16 + p * 64 + r, 0x9a7d_0003);
            if keep >= rule.share {
                continue;
            }
            match rule.placement {
                Placement::Beds {
                    bed,
                    walk,
                    path,
                    margin,
                    surface,
                    crop,
                } => {
                    // The path down its middle, through the back gate when
                    // it is the plot's last part.
                    let back = if p == last { -phz - 1.0 } else { -phz + margin };
                    paths.push((p, [[0.0, phz], [0.0, back]], path));
                    let inner = path * 0.5 + 0.25;
                    let outer = phx - margin;
                    if outer - inner < 1.2 {
                        continue;
                    }
                    let mut z = phz - margin;
                    while z - bed >= -phz + margin {
                        for sign in [-1.0f32, 1.0] {
                            let x = sign * (inner + outer) * 0.5;
                            let length = outer - inner;
                            let centre = at(x, z - bed * 0.5);
                            let clear = contents.iter().all(|c| {
                                let room = match c.piece {
                                    Piece::FruitTree { .. } | Piece::GardenTree(_) => TREE_ROOM,
                                    // The beds lie in rows, a walk apart.
                                    Piece::Bed { .. } => return true,
                                    Piece::Prop(_) => 0.5 + c.size[0].max(c.size[1]) * 0.5,
                                };
                                let [cx, cz] = part.rect.local(c.position);
                                (cx - x).abs() > length * 0.5 + room
                                    || (cz - (z - bed * 0.5)).abs() > bed * 0.5 + room
                            });
                            if !clear {
                                continue;
                            }
                            contents.push(Content {
                                piece: Piece::Bed {
                                    crop: (crop * 100.0).round() as u16,
                                },
                                position: centre,
                                yaw,
                                size: [length, bed],
                                part: p,
                            });
                            grounds.push(Way::new(
                                vec![
                                    at(sign * inner, z - bed * 0.5),
                                    at(sign * outer, z - bed * 0.5),
                                ],
                                patch_style(bed, surface, 0.15),
                                WayKind::Patch,
                                Vec::new(),
                            ));
                        }
                        z -= bed + walk;
                    }
                }
                Placement::Ground { surface, margin } => {
                    let (w, d) = (phx - margin, phz - margin);
                    if w <= 0.5 || d <= 0.5 {
                        continue;
                    }
                    // Along its longer side.
                    let (a, b, width) = if w >= d {
                        (at(-w, 0.0), at(w, 0.0), d * 2.0)
                    } else {
                        (at(0.0, d), at(0.0, -d), w * 2.0)
                    };
                    grounds.push(Way::new(
                        vec![a, b],
                        patch_style(width, surface, 0.6),
                        WayKind::Patch,
                        Vec::new(),
                    ));
                }
                _ => {}
            }
        }
    }
    for (p, [a, b], width) in paths {
        let part = &plot.parts[p];
        grounds.push(Way::new(
            vec![part.rect.world(a), part.rect.world(b)],
            path_style(width),
            WayKind::Path,
            Vec::new(),
        ));
    }
    plot.contents = contents;
}

/// The plan's garden trees (#268) whose trunks lie within `x` and `z`
/// (world, half-open ranges), as the scenery's trees: on `surface`'s ground,
/// the broadleaf species the rule drew, its scale among the plains' trees.
/// Fruit trees wait for the garden kit (asset-tooling#1187).
pub(crate) fn garden_trees(
    plan: &super::SettlementPlan,
    surface: &crate::TerrainSurface,
    x: std::ops::Range<f32>,
    z: std::ops::Range<f32>,
) -> Vec<crate::WorldInstance> {
    plan.plots()
        .flat_map(|(_, plot)| plot.contents.iter())
        .filter_map(|content| match content.piece {
            Piece::GardenTree(species) => Some((content, species)),
            _ => None,
        })
        .filter(|(content, _)| x.contains(&content.position[0]) && z.contains(&content.position[1]))
        .map(|(content, species)| {
            let [px, pz] = content.position;
            let height = surface.height(px, pz);
            let kind = surface.area_kind(crate::AreaId::at(px, pz));
            crate::WorldInstance {
                position: [px, height, pz],
                rotation: content.yaw,
                scale: content.size[0],
                species: Some(kind.tree(species, height, 0.0)),
                rock: None,
            }
        })
        .collect()
}
