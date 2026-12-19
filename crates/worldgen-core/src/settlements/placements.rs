//! Level 5, placements by context (#259): the hedge rules. Bushes beyond the
//! scenery lattice's shrubs stand where a [`PlacementRule`] placing hedges
//! finds its context: in lines along the edges of garden and house plots
//! (open to the street, and at a farm's gate), along the borders of the open
//! country's fields and where woodland meets open ground. This was
//! `hedges.rs`'s three fixed cases (#253); the band round a lone farm's house
//! it laid is now the edge of the farm's plot.
//!
//! A plot's hedge is a line: places every `spacing` metres along each of its
//! edges the rule names, `inset` inside the plot, kept by a hash of their
//! world position and owned by the chunk they fall in. The open country's
//! candidates sit on a world-space grid of [`HEDGE_STEP`]-metre cells, each
//! jittered within its cell and owned by the chunk its jittered point falls
//! in; the first rule whose context a candidate lies in decides it, by its
//! share. Either way a bush is the same whatever level of detail or order
//! built its chunk. Then the ground must be dry, not near the water, not
//! steep, clear of the trees, the lattice's shrubs, the houses, the ways, the
//! green and the rocks. The bushes are ordinary shrubs
//! (`ChunkSnapshot::shrubs`): the forests pick their kind by the trees around
//! them, hawthorn, bramble and elder in the open.
//!
//! [`PlacementRule`]: super::PlacementRule

use super::SettlementPlan;
use super::rules::{Context, Edge, Placement, PlotUse, SettlementRules};
use crate::{
    Biome, ChunkCoord, PlantLattice, SHRUB_CLEARANCE, WorldInstance, biome_at, cell_units,
    chunk_origin, climate_at, seeds::Layer, smoothstep, surface::WaterMemo,
};

/// Candidate cell side in the open country, metres: a hedgerow's bushes
/// stand about this far apart.
pub const HEDGE_STEP: f32 = 3.5;

/// The steepest ground (gradient) a hedge bush grows on.
const HEDGE_SLOPE: f32 = 0.7;

/// How near (m) the lattice's trunks and bushes may stand to a hedge bush in
/// the open country, and to one along a plot's edge, which the lattice keeps
/// off by its own margins (`TREE_GROUND`, `SHRUB_GROUND`).
const OPEN_CLEAR: [f32; 2] = [2.4, 2.0];
const EDGE_CLEAR: [f32; 2] = [1.5, 0.9];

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
    let inside = |x: f32, z: f32| {
        (origin_x..origin_x + size).contains(&x) && (origin_z..origin_z + size).contains(&z)
    };
    let terrain = surface.field.shared(Layer::Terrain);
    let ecology = surface.field.shared(Layer::Ecology);
    let biome = |x: f32, z: f32| biome_at(climate_at(x, z, terrain));
    let mut bushes = Vec::new();
    // A bush at `(x, z)` where the ground and its neighbours allow, grown
    // `grown` of the shrubs' scale range and turned `turn` of a full turn.
    let mut grow =
        |x: f32, z: f32, grown: f32, turn: f32, clear: [f32; 2], lattice: &mut PlantLattice| {
            if plan.buildings().any(|b| b.clears(x, z, SHRUB_CLEARANCE))
                || plan.way_share([x, z]) > 0.0
                || plan
                    .plot_at([x, z])
                    .is_some_and(|(_, plot)| plot.use_ == PlotUse::Green)
            {
                return;
            }
            if rocks.iter().any(|rock| {
                let [rx, _, rz] = rock.position;
                (rx - x).powi(2) + (rz - z).powi(2) < (1.0 + rock.scale).powi(2)
            }) {
                return;
            }
            let sample = surface.sample_with(x, z, memo);
            let y = sample.height;
            if sample.water.is_wet() || surface.shore_with(x, z, memo).bank_height(y).abs() < 2.0 {
                return;
            }
            if surface.gradient_with(x, z, memo).slope > HEDGE_SLOPE {
                return;
            }
            // Clear of the lattice's trunks and bushes, whichever chunk owns them.
            if lattice.plant_within(x, z, clear[0], clear[1], memo) {
                return;
            }
            bushes.push(WorldInstance {
                position: [x, y, z],
                rotation: turn * std::f32::consts::TAU,
                // Hedge bushes are grown: the upper part of the shrubs' scale range.
                scale: 0.24 + grown * 0.48,
                species: None,
                rock: None,
            });
        };

    // The plots' hedges: lines along their edges.
    for (_, plot) in plan.plots() {
        for rule in rules.placements {
            let (
                Placement::Hedge { grown },
                Context::AlongPlotEdges {
                    uses,
                    opening,
                    edges,
                    inset,
                    spacing,
                },
            ) = (rule.placement, rule.context)
            else {
                continue;
            };
            if !uses.contains(&plot.use_) || !opening.admits(plot.gate) {
                continue;
            }
            for &[x, z] in &edge_line(plot, edges, inset, spacing, rules.farm.gate) {
                if !inside(x, z) {
                    continue;
                }
                // One draw per place, by its world position to the centimetre.
                let [keep, size, turn, _] = cell_units(
                    (x * 100.0).round() as i32,
                    (z * 100.0).round() as i32,
                    ecology,
                    0x6865_6469,
                );
                if keep < rule.share {
                    grow(
                        x,
                        z,
                        grown[0] + (grown[1] - grown[0]) * size,
                        turn,
                        EDGE_CLEAR,
                        lattice,
                    );
                }
            }
        }
    }

    // The open country's: every cell whose jittered point may fall in the
    // chunk.
    let first = |origin: f32| (origin / HEDGE_STEP).floor() as i32 - 1;
    let last = |origin: f32| ((origin + size) / HEDGE_STEP).ceil() as i32;
    for iz in first(origin_z)..=last(origin_z) {
        for ix in first(origin_x)..=last(origin_x) {
            let [jx, jz, keep, turn] = cell_units(ix, iz, ecology, 0x6865_6467);
            let x = (ix as f32 + 0.15 + 0.7 * jx) * HEDGE_STEP;
            let z = (iz as f32 + 0.15 + 0.7 * jz) * HEDGE_STEP;
            if !inside(x, z) {
                continue;
            }
            let Some(grown) = hedge_at(&rules, plan, [x, z], keep, ecology, &biome) else {
                continue;
            };
            let [size_unit, _, _, _] = cell_units(ix, iz, ecology, 0x6865_6468);
            let grown = grown[0] + (grown[1] - grown[0]) * size_unit;
            grow(x, z, grown, turn, OPEN_CLEAR, lattice);
        }
    }
    bushes
}

/// The places of a plot's hedge (world x, z): every `spacing` metres along
/// each of `edges`, `inset` inside the plot, the corners once. A front on a
/// street stays open; a front without one is open within `gate` of its gate.
pub(crate) fn edge_line(
    plot: &super::Plot,
    edges: &[Edge],
    inset: f32,
    spacing: f32,
    gate: f32,
) -> Vec<[f32; 2]> {
    let [hx, hz] = plot.rect.half;
    let (x0, x1, z0, z1) = (-hx + inset, hx - inset, -hz + inset, hz - inset);
    if x0 >= x1 || z0 >= z1 {
        return Vec::new();
    }
    let mut places: Vec<[f32; 2]> = Vec::new();
    // Back first, then the sides from back to front, then the front.
    for edge in [Edge::Back, Edge::Left, Edge::Right, Edge::Front] {
        if !edges.contains(&edge) || (edge == Edge::Front && plot.gate.is_none()) {
            continue;
        }
        let (a, b) = match edge {
            Edge::Back => ([x0, z0], [x1, z0]),
            Edge::Left => ([x0, z0], [x0, z1]),
            Edge::Right => ([x1, z0], [x1, z1]),
            Edge::Front => ([x0, z1], [x1, z1]),
        };
        let length = (b[0] - a[0]).hypot(b[1] - a[1]);
        let steps = (length / spacing).round().max(1.0) as usize;
        for k in 0..=steps {
            let t = k as f32 / steps as f32;
            let local = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
            if edge == Edge::Front && plot.gate.is_some_and(|g| (local[0] - g).abs() <= gate) {
                continue;
            }
            // The corners once: a place too near one already laid is skipped.
            if places
                .iter()
                .any(|p| (p[0] - local[0]).hypot(p[1] - local[1]) < spacing * 0.5)
            {
                continue;
            }
            places.push(local);
        }
    }
    places
        .into_iter()
        .map(|local| plot.rect.world(local))
        .collect()
}

/// The open country's hedge at a grid candidate at `point`, if any: what the
/// first hedge rule whose context it lies in decides, by `keep`, the
/// candidate's own uniform value. Returns the rule's grown range. No grid
/// candidate stands on a plot, the settlements' or the roads' ground: the
/// plots' hedges are their edges' lines ([`edge_line`]).
pub(crate) fn hedge_at(
    rules: &SettlementRules,
    plan: &SettlementPlan,
    point: [f32; 2],
    keep: f32,
    key: u64,
    biome: &impl Fn(f32, f32) -> Biome,
) -> Option<[f32; 2]> {
    let [x, z] = point;
    if plan.plot_at(point).is_some()
        || plan.within_settlement(point, 20.0)
        || plan.way_share(point) > 0.0
    {
        return None;
    }
    for rule in rules.placements {
        let Placement::Hedge { grown } = rule.placement else {
            continue;
        };
        let within = match rule.context {
            Context::AlongForestEdge { reach } => {
                let other = match biome(x, z) {
                    Biome::Plains => Biome::Forest,
                    Biome::Forest => Biome::Plains,
                    _ => continue,
                };
                [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)]
                    .iter()
                    .any(|(dx, dz)| biome(x + dx * reach, z + dz * reach) == other)
            }
            Context::AlongFieldBorders {
                field,
                hedged,
                band,
            } => biome(x, z) == Biome::Plains && field_edge(x, z, key, field, hedged, band),
            Context::OnPlot(_) | Context::AlongPlotEdges { .. } => continue,
        };
        if within {
            return (keep < rule.share).then_some(grown);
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
