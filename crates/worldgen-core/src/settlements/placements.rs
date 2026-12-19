//! Level 5, placements by context (#259): the hedge rules. Bushes beyond the
//! scenery lattice's shrubs stand where a [`PlacementRule`] placing hedges
//! finds its context: along the edges of garden and house plots (open to the
//! street, and at a farm's gate), along the borders of the open country's
//! fields and where woodland meets open ground. This was `hedges.rs`'s three
//! fixed cases (#253); the round a lone farm's house it laid is now the edge
//! of the farm's plot.
//!
//! Candidates sit on a world-space grid of [`HEDGE_STEP`]-metre cells, each
//! jittered within its cell and owned by the chunk its jittered point falls
//! in, so a bush is the same whatever level of detail or order built its
//! chunk. The first rule whose context a candidate lies in decides it, by
//! its share; then the ground must be dry, not near the water, not steep,
//! clear of the trees, the lattice's shrubs, the houses, the ways, the green
//! and the rocks. The bushes are ordinary shrubs (`ChunkSnapshot::shrubs`):
//! the forests pick their kind by the trees around them, hawthorn, bramble
//! and elder in the open.

use super::SettlementPlan;
use super::rules::{Context, Edge, Placement, PlotUse, SettlementRules};
use crate::{
    Biome, ChunkCoord, PlantLattice, SHRUB_CLEARANCE, WorldInstance, biome_at, cell_units,
    chunk_origin, climate_at, seeds::Layer, smoothstep, surface::WaterMemo,
};

/// Candidate cell side, metres: a hedgerow's bushes stand about this far
/// apart.
pub const HEDGE_STEP: f32 = 3.5;

/// The steepest ground (gradient) a hedge bush grows on.
const HEDGE_SLOPE: f32 = 0.7;

/// The hedge bushes of chunk `coord`, in candidate order: a pure function of
/// the world, the plan and the chunk. `rocks` are the chunk's, which the
/// bushes keep clear of.
pub(crate) fn hedge_shrubs(
    coord: ChunkCoord,
    plan: &SettlementPlan,
    rocks: &[WorldInstance],
    lattice: &mut PlantLattice,
    memo: &mut WaterMemo,
) -> Vec<WorldInstance> {
    let surface = lattice.surface;
    // The geological valley (`docs/geological-valley.md`) has no fields or
    // houses, and its own detail.
    let Some(rules) = plan.rules().copied() else {
        return Vec::new();
    };
    if surface.is_geological_valley() {
        return Vec::new();
    }
    let size = lattice.config.size;
    let [origin_x, origin_z] = chunk_origin(coord, size);
    let terrain = surface.field.shared(Layer::Terrain);
    let ecology = surface.field.shared(Layer::Ecology);
    let biome = |x: f32, z: f32| biome_at(climate_at(x, z, terrain));
    // Every cell whose jittered point may fall in the chunk.
    let first = |origin: f32| (origin / HEDGE_STEP).floor() as i32 - 1;
    let last = |origin: f32| ((origin + size) / HEDGE_STEP).ceil() as i32;
    let mut bushes = Vec::new();
    for iz in first(origin_z)..=last(origin_z) {
        for ix in first(origin_x)..=last(origin_x) {
            let [jx, jz, keep, turn] = cell_units(ix, iz, ecology, 0x6865_6467);
            let x = (ix as f32 + 0.15 + 0.7 * jx) * HEDGE_STEP;
            let z = (iz as f32 + 0.15 + 0.7 * jz) * HEDGE_STEP;
            if !(origin_x..origin_x + size).contains(&x)
                || !(origin_z..origin_z + size).contains(&z)
            {
                continue;
            }
            let Some(grown) = hedge_at(&rules, plan, [x, z], keep, ecology, &biome) else {
                continue;
            };
            if plan.buildings().any(|b| b.clears(x, z, SHRUB_CLEARANCE))
                || plan.way_share([x, z]) > 0.0
                || plan
                    .plot_at([x, z])
                    .is_some_and(|(_, plot)| plot.use_ == PlotUse::Green)
            {
                continue;
            }
            if rocks.iter().any(|rock| {
                let [rx, _, rz] = rock.position;
                (rx - x).powi(2) + (rz - z).powi(2) < (1.0 + rock.scale).powi(2)
            }) {
                continue;
            }
            let sample = surface.sample_with(x, z, memo);
            let water = sample.water;
            let y = sample.height;
            if water.is_wet() || surface.shore_with(x, z, memo).bank_height(y).abs() < 2.0 {
                continue;
            }
            if surface.gradient_with(x, z, memo).slope > HEDGE_SLOPE {
                continue;
            }
            // Clear of the lattice's trunks and bushes, whichever chunk owns them.
            if lattice.plant_within(x, z, 2.4, 2.0, memo) {
                continue;
            }
            let [size_unit, _, _, _] = cell_units(ix, iz, ecology, 0x6865_6468);
            // Hedge bushes are grown: the upper part of the shrubs' scale range.
            let grown = grown[0] + (grown[1] - grown[0]) * size_unit;
            bushes.push(WorldInstance {
                position: [x, y, z],
                rotation: turn * std::f32::consts::TAU,
                scale: 0.24 + grown * 0.48,
                species: None,
                rock: None,
            });
        }
    }
    bushes
}

/// The context a hedge candidate at `point` lies in, if any: what the first
/// hedge rule whose context it is in decides, by `keep`, the candidate's own
/// uniform value. Returns the rule's grown range.
pub(crate) fn hedge_at(
    rules: &SettlementRules,
    plan: &SettlementPlan,
    point: [f32; 2],
    keep: f32,
    key: u64,
    biome: &impl Fn(f32, f32) -> Biome,
) -> Option<[f32; 2]> {
    let [x, z] = point;
    let plot = plan.plot_at(point);
    // Ground the settlements claim takes no field or forest hedge.
    let claimed =
        plot.is_some() || plan.within_settlement(point, 20.0) || plan.way_share(point) > 0.0;
    for rule in rules.placements {
        let Placement::Hedge { grown } = rule.placement else {
            continue;
        };
        let decided = |within: bool| within.then(|| (keep < rule.share).then_some(grown));
        let found = match rule.context {
            Context::AlongPlotEdges { uses, edges, band } => {
                let Some((_, plot)) = plot.filter(|(_, plot)| uses.contains(&plot.use_)) else {
                    continue;
                };
                let [lx, lz] = plot.rect.local(point);
                let [hx, hz] = plot.rect.half;
                let near = |edge: Edge| {
                    let inside = match edge {
                        Edge::Front => hz - lz,
                        Edge::Back => hz + lz,
                        Edge::Left => hx + lx,
                        Edge::Right => hx - lx,
                    };
                    let open = edge == Edge::Front
                        && plot
                            .gate
                            .is_none_or(|gate| (lx - gate).abs() <= rules.farm.gate);
                    edges.contains(&edge) && !open && inside <= band
                };
                // Inside a plot of these uses, the rule decides: a bush on its
                // edges or none.
                let on_edge = [Edge::Front, Edge::Back, Edge::Left, Edge::Right]
                    .into_iter()
                    .any(near);
                Some(
                    on_edge
                        .then(|| (keep < rule.share).then_some(grown))
                        .flatten(),
                )
            }
            Context::AlongForestEdge { reach } => {
                if claimed {
                    continue;
                }
                let here = biome(x, z);
                let other = match here {
                    Biome::Plains => Biome::Forest,
                    Biome::Forest => Biome::Plains,
                    _ => continue,
                };
                let edge = [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)]
                    .iter()
                    .any(|(dx, dz)| biome(x + dx * reach, z + dz * reach) == other);
                decided(edge)
            }
            Context::AlongFieldBorders {
                field,
                hedged,
                band,
            } => {
                if claimed || biome(x, z) != Biome::Plains {
                    continue;
                }
                decided(field_edge(x, z, key, field, hedged, band))
            }
            Context::OnPlot(_) => continue,
        };
        if let Some(decision) = found {
            return decision;
        }
    }
    None
}

/// Whether `(x, z)` lies on a hedged border between two fields, the cells of
/// a jittered `field`-metre grid: within `band` of the border between its
/// nearest two field sites, if that border is one of the `hedged` share and
/// not in one of the hedgerow's gaps.
pub(crate) fn field_edge(x: f32, z: f32, key: u64, field: f32, hedged: f32, band: f32) -> bool {
    let (fx, fz) = ((x / field).floor() as i32, (z / field).floor() as i32);
    let mut nearest = [(f32::INFINITY, [0i32; 2], [0.0f32; 2]); 2];
    for cz in fz - 1..=fz + 1 {
        for cx in fx - 1..=fx + 1 {
            let [sx, sz, _, _] = cell_units(cx, cz, key, 0x6669_656c);
            let site = [
                (cx as f32 + 0.15 + 0.7 * sx) * field,
                (cz as f32 + 0.15 + 0.7 * sz) * field,
            ];
            let d = (site[0] - x).powi(2) + (site[1] - z).powi(2);
            if d < nearest[0].0 {
                nearest[1] = nearest[0];
                nearest[0] = (d, [cx, cz], site);
            } else if d < nearest[1].0 {
                nearest[1] = (d, [cx, cz], site);
            }
        }
    }
    let [(d1, a, s1), (d2, b, s2)] = nearest;
    // Distance to the bisector of the two sites.
    let apart = ((s1[0] - s2[0]).powi(2) + (s1[1] - s2[1]).powi(2)).sqrt();
    if (d2 - d1) / (2.0 * apart.max(1e-3)) > band {
        return false;
    }
    // One value per border, whichever side asks.
    let (low, high) = if a < b { (a, b) } else { (b, a) };
    let [share, _, _, _] = cell_units(
        low[0].wrapping_mul(7919) ^ high[0],
        low[1].wrapping_mul(7919) ^ high[1],
        key,
        0x6865_6467,
    );
    if share >= hedged {
        return false;
    }
    // Gaps: where a slow noise along the hedgerow is low.
    gap_noise(x, z, key) > 0.3
}

/// Smooth value noise in `0..1` over a 9 m lattice.
fn gap_noise(x: f32, z: f32, key: u64) -> f32 {
    const SPACING: f32 = 9.0;
    let (fx, fz) = (x / SPACING, z / SPACING);
    let (ix, iz) = (fx.floor(), fz.floor());
    let (u, v) = (smoothstep(0.0, 1.0, fx - ix), smoothstep(0.0, 1.0, fz - iz));
    let (ix, iz) = (ix as i32, iz as i32);
    let corner = |dx: i32, dz: i32| cell_units(ix + dx, iz + dz, key, 0x6761_7073)[0];
    let top = corner(0, 0) + (corner(1, 0) - corner(0, 0)) * u;
    let bottom = corner(0, 1) + (corner(1, 1) - corner(0, 1)) * u;
    top + (bottom - top) * v
}
