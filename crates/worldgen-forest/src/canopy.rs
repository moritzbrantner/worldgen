//! What the crowns do to the ground below them: leaf litter and the shade the grass grows in.

use worldgen_core::{ChunkSnapshot, WorldInstance};

use crate::{ENTRIES, Plant, PlantFit, floor_clearings, plant_tree};

/// How far beyond its grass clearing an understory piece's litter reaches, as a multiple of the
/// clearing's half extents: full in the clearing, gone at this.
const FLOOR_LITTER_REACH: f32 = 1.7;

/// Ground coverage includes crowns from both sides of every shared edge.
/// Only owned trunks supply plants and collision.
pub fn chunk_canopy(chunk: &ChunkSnapshot, cover: &[Plant], fit: &PlantFit) -> Vec<u8> {
    let mut trees = chunk.trees.clone();
    trees.extend_from_slice(&chunk.adjacent_trees);
    trees.sort_unstable_by(|a, b| {
        a.position[0]
            .total_cmp(&b.position[0])
            .then(a.position[2].total_cmp(&b.position[2]))
    });
    floor_canopy(&chunk.positions, &trees, cover, fit)
}

/// Per vertex of `positions`, the litter of the crowns of `trees` ([`canopy`]) and of the
/// forest floor's pieces among `understory`: full under each piece's grass clearing
/// ([`floor_clearings`]), fading out over [`FLOOR_LITTER_REACH`] times its extents, so the
/// ground where the grass gives way is leaf litter, not bare soil. 0..=255, as [`canopy`].
pub fn floor_canopy(
    positions: &[f32],
    trees: &[WorldInstance],
    understory: &[Plant],
    fit: &PlantFit,
) -> Vec<u8> {
    let mut litter = canopy(positions, trees, fit);
    let clearings = floor_clearings(understory, fit);
    if clearings.is_empty() {
        return litter;
    }
    // The lattice's border is shared with the neighbouring chunks, which lay their own
    // understory: it keeps the crowns' litter alone, so both chunks agree on it.
    let side = ((positions.len() / 3) as f64).sqrt().round() as usize;
    for (vertex, (p, value)) in positions.chunks_exact(3).zip(&mut litter).enumerate() {
        let (row, column) = (vertex / side.max(1), vertex % side.max(1));
        if row == 0 || column == 0 || row + 1 >= side || column + 1 >= side {
            continue;
        }
        let floor = clearings
            .iter()
            .map(|&[cx, cz, hx, hz, yaw]| {
                let (sin, cos) = yaw.sin_cos();
                let (dx, dz) = (p[0] - cx, p[2] - cz);
                let (lx, lz) = (dx * cos - dz * sin, dx * sin + dz * cos);
                let q = (lx.abs() / hx.max(1e-3)).max(lz.abs() / hz.max(1e-3));
                let t = ((FLOOR_LITTER_REACH - q) / (FLOOR_LITTER_REACH - 1.0)).clamp(0.0, 1.0);
                t * t * (3.0 - 2.0 * t)
            })
            .fold(0.0f32, f32::max);
        *value = (*value).max((floor * 255.0).round() as u8);
    }
    litter
}

/// Leaf litter under the crowns (#155), as render-engine's vegetation benchmark tints its ground:
/// the trees sit in their own shade and fall. Each tree covers the ground under its crown towards
/// [`litter::COLOR`], fully at its trunk and not at all at its crown's reach.
pub mod litter {
    /// Linear RGB, near the hue of the litter's own ground texture (`forest_leaves_02`), a
    /// little less orange: the textured ground is tinted by this colour over the texture's mean,
    /// so another hue colours the leaves. The benchmark's bluer brown turned them teal.
    pub const COLOR: [f32; 3] = [0.075, 0.049, 0.017];
    /// How much of the ground's own colour the litter covers under a trunk.
    pub const STRENGTH: f32 = 0.9;
    /// Also used by the core to find neighbouring crowns at shared edges.
    pub const MAX_REACH: f32 = worldgen_core::CROWN_REACH;
    /// Where under its reach the litter is full, as a share of the reach.
    pub const FULL: f32 = 0.3;
}

/// Per vertex of `positions` (x, y, z each), how much litter the crowns of `trees` lay there,
/// 0..=255 ([`litter`]), each out to its [`PlantFit::crown_reach`].
pub fn canopy(positions: &[f32], trees: &[WorldInstance], fit: &PlantFit) -> Vec<u8> {
    let crowns: Vec<(f32, f32, f32)> = trees
        .iter()
        .filter_map(plant_tree)
        // A dead tree drops no leaves.
        .filter(|plant| crown_density(plant.model.entry) > 0.0)
        .map(|plant| {
            let reach = (fit.crown_reach(plant.model) * plant.scale).min(litter::MAX_REACH);
            (plant.origin.x, plant.origin.z, reach)
        })
        .collect();
    positions
        .chunks_exact(3)
        .map(|p| {
            let bare = crowns.iter().fold(1.0f32, |bare, &(x, z, reach)| {
                let d = ((p[0] - x).powi(2) + (p[2] - z).powi(2)).sqrt();
                if d >= reach {
                    return bare;
                }
                let t = ((reach - d) / (reach * (1.0 - litter::FULL))).clamp(0.0, 1.0);
                bare * (1.0 - t * t * (3.0 - 2.0 * t))
            });
            ((1.0 - bare) * 255.0).round() as u8
        })
        .collect()
}

/// How much of the light the crown of an entry's model takes at its middle, 0 to 1 (#168):
/// beeches and spruces cast a deep shade, under which the grass keeps only tufts; birches and
/// Scots pines a light one, under which it stays lush; oaks and alders between. Young trees'
/// crowns are thinner than grown ones'. Dead trees and bushes cast none: the grass grows up through
/// them.
fn crown_density(entry: u8) -> f32 {
    match ENTRIES.get(usize::from(entry)).map(|e| e.key) {
        Some("greyhaven-old-growth.kit.ancient-yew") => 0.95,
        Some("greyhaven-old-growth.kit.ancient-beech") => 0.92,
        Some("greyhaven-old-growth.kit.ancient-oak") => 0.75,
        Some("greyhaven-pines.kit.spruce-giant") => 0.9,
        Some("greyhaven-trees.kit.beech") => 0.9,
        Some("greyhaven-pines.kit.spruce") => 0.88,
        Some("greyhaven-trees.kit.beech-young") => 0.7,
        Some("greyhaven-trees.kit.oak") => 0.65,
        Some("greyhaven-pines.kit.spruce-young") => 0.6,
        Some("greyhaven-trees.kit.alder") => 0.6,
        Some("greyhaven-trees.kit.oak-young") => 0.45,
        Some("greyhaven-pines.kit.scots-pine-giant") => 0.45,
        Some("greyhaven-pines.kit.scots-pine") => 0.4,
        Some("greyhaven-trees.kit.birch") => 0.35,
        Some("greyhaven-pines.kit.scots-pine-windswept") => 0.35,
        Some("greyhaven-trees.kit.sapling" | "greyhaven-pines.kit.pine-sapling") => 0.2,
        _ => 0.0,
    }
}

/// The share of a crown's reach about its trunk under which its shade is whole; it fades out
/// smoothly over the rest.
const SHADE_FULL: f32 = 0.5;

/// The lattice step (m) above which [`shade`] averages each vertex's cell instead of reading the
/// vertex alone.
const SHADE_SAMPLE: f32 = 2.0;

/// How much light the crowns of `plants` (their trees; bushes cast none) take at every vertex of
/// a chunk's lattice, 0 (open sky) to 1 (#168): `1 − Π (1 − density · w)` over the crowns, the
/// density by species ([`crown_density`]) and `w` 1 within half a crown's reach of its trunk,
/// falling smoothly to 0 at the reach (the litter's crowns, [`canopy`]). The lattice is the
/// chunk's, `size` metres across with `resolution + 1` vertices a side at `positions` (x, y, z
/// each, row-major along +Z). Where its step is coarser than 2 m, each vertex averages the shade
/// over its cell, so a coarse level's ground sees the crowns' mean shade, not whether a vertex
/// happens to fall by a trunk. Boundary grass samples stay open on both lattices.
pub fn shade(
    positions: &[f32],
    size: f32,
    resolution: u32,
    plants: &[Plant],
    fit: &PlantFit,
) -> Vec<f32> {
    let crowns = shading_crowns(plants, fit);
    let lit = |x: f32, z: f32| light_under(&crowns, x, z);
    let side = resolution as usize + 1;
    let last = side.saturating_sub(1);
    let step = if resolution > 0 {
        size / resolution as f32
    } else {
        size
    };
    let samples = (step / SHADE_SAMPLE).ceil().max(1.0) as usize;
    positions
        .chunks_exact(3)
        .enumerate()
        .map(|(vertex, p)| {
            let (row, column) = (vertex / side, vertex % side);
            if crowns.is_empty() || row == 0 || column == 0 || row == last || column == last {
                return 0.0;
            }
            let offset = |k: usize| ((k as f32 + 0.5) / samples as f32 - 0.5) * step;
            let mut sum = 0.0;
            for i in 0..samples {
                for j in 0..samples {
                    sum += lit(p[0] + offset(j), p[2] + offset(i));
                }
            }
            1.0 - sum / (samples * samples) as f32
        })
        .collect()
}

/// A crown that shades the grass: its trunk's x and z, its reach (m) and its density.
type ShadingCrown = (f32, f32, f32, f32);

/// The crowns of `plants` that shade the grass: the trees', at the litter's reach.
fn shading_crowns(plants: &[Plant], fit: &PlantFit) -> Vec<ShadingCrown> {
    plants
        .iter()
        .filter(|plant| plant.model.is_tree())
        .map(|plant| {
            let reach = (fit.crown_reach(plant.model) * plant.scale).min(litter::MAX_REACH);
            let density = crown_density(plant.model.entry);
            (plant.origin.x, plant.origin.z, reach, density)
        })
        .filter(|&(.., density)| density > 0.0)
        .collect()
}

/// The share of the light that reaches the ground at `(x, z)` through `crowns`.
fn light_under(crowns: &[ShadingCrown], x: f32, z: f32) -> f32 {
    crowns
        .iter()
        .fold(1.0f32, |lit, &(cx, cz, reach, density)| {
            let d = ((x - cx).powi(2) + (z - cz).powi(2)).sqrt();
            if d >= reach {
                return lit;
            }
            let t = ((reach - d) / (reach * (1.0 - SHADE_FULL))).clamp(0.0, 1.0);
            lit * (1.0 - density * t * t * (3.0 - 2.0 * t))
        })
}

/// `color` (linear RGB) under `canopy` (0..=255) of litter.
pub fn litter(color: [f32; 3], canopy: u8) -> [f32; 3] {
    let t = f32::from(canopy) / 255.0 * litter::STRENGTH;
    [0, 1, 2].map(|i| color[i] + (litter::COLOR[i] - color[i]) * t)
}
