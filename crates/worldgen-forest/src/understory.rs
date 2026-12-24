//! The forest floor under the trees, and the grass its larger pieces clear.

use glam::{Mat4, Quat, Vec3};
use worldgen_core::{TreeSpecies, WorldInstance};

use crate::{
    Ground, Model, Plant, PlantFit,
    entries::entry_of,
    plant_tree,
    planting::{hash, tint, tree_size},
};

/// The coarsest lattice step (m) that carries an understory: the two nearer rings' chunks
/// (2 and 4 m). Ground cover ends at 60 m and the coarser ring starts farther out.
pub const UNDERSTORY_STEP: f32 = 4.0;

/// The steepest ground (its normal's height) an understory piece lies on.
pub(crate) const UNDERSTORY_SLOPE: f32 = 0.72;

/// How far (m) below its tree's foot a piece may lie: no further down a bank.
const UNDERSTORY_DROP: f32 = 1.2;

/// A weighted choice among entry keys.
type Weights = &'static [(&'static str, f32)];

const BROADLEAF_COVER: Weights = &[
    ("greyhaven-forest-floor.kit.leaf-litter", 0.22),
    ("greyhaven-forest-floor.kit.fern", 0.16),
    ("greyhaven-forest-floor.kit.bluebells", 0.13),
    ("greyhaven-forest-floor.kit.wood-anemone", 0.12),
    ("greyhaven-forest-floor.kit.fern-large", 0.1),
    ("greyhaven-forest-floor.kit.bracken", 0.07),
    ("greyhaven-forest-floor.kit.mushrooms", 0.06),
    ("greyhaven-old-growth.kit.fern-hartstongue", 0.06),
    ("greyhaven-old-growth.kit.fern-hartstongue-small", 0.04),
    ("greyhaven-old-growth.kit.fern-polypody", 0.04),
];

/// Alders stand on damp ground: big ferns and hart's-tongue.
const ALDER_COVER: Weights = &[
    ("greyhaven-forest-floor.kit.fern-large", 0.3),
    ("greyhaven-old-growth.kit.fern-hartstongue", 0.25),
    ("greyhaven-forest-floor.kit.fern", 0.2),
    ("greyhaven-old-growth.kit.fern-hartstongue-small", 0.1),
    ("greyhaven-forest-floor.kit.leaf-litter", 0.15),
];

/// Birches stand on poorer, open ground: bracken.
const BIRCH_COVER: Weights = &[
    ("greyhaven-forest-floor.kit.bracken", 0.4),
    ("greyhaven-forest-floor.kit.fern", 0.2),
    ("greyhaven-forest-floor.kit.leaf-litter", 0.15),
    ("greyhaven-forest-floor.kit.wood-anemone", 0.1),
    ("greyhaven-forest-floor.kit.mushrooms", 0.15),
];

/// Under conifers: no broadleaf litter or spring flowers.
const CONIFER_COVER: Weights = &[
    ("greyhaven-forest-floor.kit.fern-large", 0.27),
    ("greyhaven-forest-floor.kit.bracken", 0.25),
    ("greyhaven-old-growth.kit.fern-polypody", 0.15),
    ("greyhaven-forest-floor.kit.fern", 0.15),
    ("greyhaven-forest-floor.kit.mushrooms", 0.1),
    ("greyhaven-deadwood.kit.branches-scatter", 0.08),
];

const BROADLEAF_WOOD: Weights = &[
    ("greyhaven-deadwood.kit.log-oak", 0.24),
    ("greyhaven-deadwood.kit.stump-oak", 0.22),
    ("greyhaven-deadwood.kit.branch-pile", 0.14),
    ("greyhaven-deadwood.kit.branches-scatter", 0.14),
    ("greyhaven-deadwood.kit.log-hollow", 0.1),
    ("greyhaven-old-growth.kit.branches-mossy", 0.1),
    ("greyhaven-deadwood.kit.root-plate", 0.06),
];

const CONIFER_WOOD: Weights = &[
    ("greyhaven-deadwood.kit.log-pine", 0.4),
    ("greyhaven-deadwood.kit.stump-pine", 0.35),
    ("greyhaven-deadwood.kit.branches-scatter", 0.25),
];

fn choose(weights: Weights, unit: f32) -> &'static str {
    let total: f32 = weights.iter().map(|(_, w)| w).sum();
    let mut at = unit * total;
    for &(key, weight) in weights {
        if at < weight {
            return key;
        }
        at -= weight;
    }
    weights[weights.len() - 1].0
}

/// Whether a piece lies along the ground (litter, branches, logs) rather than standing
/// upright on it (ferns, flowers, mushrooms, stumps, the root plate).
fn lies_flat(key: &str) -> bool {
    ["litter", "branch", "log-"]
        .iter()
        .any(|part| key.contains(part))
}

/// The understory under `trees` on `ground` (#155 follow-up): per tree, a hash of its position
/// lays
/// - two or three ground-cover patches 1.2 to 4.5 m from its trunk, by its species (spring
///   flowers, litter and ferns under oaks and beeches, ferns and hart's-tongue by alders, bracken
///   by birches, big ferns and bracken under conifers);
/// - now and then (one tree in eight) dead wood 2.5 to 5 m out: a log, a stump, a root plate or
///   branches, oak or pine by the tree;
///
/// each turned and scaled 0.85 to 1.2 as the kits ask, tinted, and set on the chunk's drawn
/// ground: pieces that lie along it tilt with it, upright ones stand. Pieces off the lattice, on
/// steep ground, down a bank or in a building's clearing are left out. A chunk coarser than
/// [`UNDERSTORY_STEP`] has none. Deterministic, a pure function of the trees and the ground.
pub fn understory(trees: &[WorldInstance], ground: &Ground) -> Vec<Plant> {
    let Some((_, _, step)) = ground.frame() else {
        return Vec::new();
    };
    if step > UNDERSTORY_STEP + 1e-3 {
        return Vec::new();
    }
    let mut plants = Vec::new();
    for tree in trees {
        let Some(_) = plant_tree(tree) else {
            continue;
        };
        let Some(species) = tree.species else {
            continue;
        };
        let p = tree.position;
        let reach = 0.85 + 0.3 * tree_size(tree);
        let mut lay = |key: &str, distance: f32, stream: u32| {
            let angle = std::f32::consts::TAU * hash(p, stream);
            let (x, z) = (p[0] + distance * angle.cos(), p[2] + distance * angle.sin());
            let Some((height, normal)) = ground.sample(x, z) else {
                return;
            };
            if normal.y < UNDERSTORY_SLOPE
                || height < p[1] - UNDERSTORY_DROP
                || ground.built(x, z, 0.5)
                || ground.kept(x, z)
            {
                return;
            }
            let at = [x, height, z];
            let turn = Quat::from_rotation_y(std::f32::consts::TAU * hash(at, 1));
            let rotation = if lies_flat(key) {
                Quat::from_rotation_arc(Vec3::Y, normal) * turn
            } else {
                turn
            };
            let scale = 0.85 + 0.35 * hash(at, 10);
            let origin = Vec3::from_array(at);
            plants.push(Plant {
                model: Model {
                    entry: entry_of(key) as u8,
                    individual: 1,
                },
                world_from_local: Mat4::from_scale_rotation_translation(
                    Vec3::splat(scale),
                    rotation,
                    origin,
                ),
                origin,
                scale,
                tint: tint(at),
            });
        };
        let cover = match species {
            TreeSpecies::ScotsPine | TreeSpecies::Spruce => CONIFER_COVER,
            TreeSpecies::Alder => ALDER_COVER,
            TreeSpecies::Birch => BIRCH_COVER,
            TreeSpecies::Oak | TreeSpecies::Beech => BROADLEAF_COVER,
        };
        let patches = 2 + usize::from(hash(p, 20) < 0.5);
        for k in 0..patches as u32 {
            let key = choose(cover, hash(p, 21 + 3 * k));
            let distance = (1.2 + 3.3 * hash(p, 22 + 3 * k)) * reach;
            lay(key, distance, 23 + 3 * k);
        }
        let conifer = species.is_conifer();
        if hash(p, 43) < 0.125 {
            let wood = if conifer {
                CONIFER_WOOD
            } else {
                BROADLEAF_WOOD
            };
            lay(choose(wood, hash(p, 44)), 2.5 + 2.5 * hash(p, 45), 46);
        }
    }
    plants
}

/// The share of an understory piece's footprint the grass gives way in: its core, so the sward
/// closes round its edges.
pub const FLOOR_CLEARING: f32 = 0.6;

/// The ground the understory among `plants` keeps clear of grass, as the buildings' clearings
/// (`[x, z, half width, half depth, yaw]`, worldgen-core's `in_clearing`): the core of each
/// piece's footprint as `fit` has it ([`FLOOR_CLEARING`]), so ferns, flowers, litter and
/// dead wood show as patches of forest floor instead of drowning in the sward. Trees and bushes
/// clear nothing, nor do pieces too small to.
pub fn floor_clearings(plants: &[Plant], fit: &PlantFit) -> Vec<[f32; 5]> {
    plants
        .iter()
        .filter_map(|p| {
            let [width, depth] = fit.floor_footprint(p.model)?;
            let half = 0.5 * FLOOR_CLEARING * p.scale;
            let x_axis = p.world_from_local.x_axis;
            Some([
                p.origin.x,
                p.origin.z,
                width * half,
                depth * half,
                (-x_axis.z).atan2(x_axis.x),
            ])
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ENTRIES, KitName, Role};

    #[test]
    fn every_table_names_an_entry_of_its_role() {
        let tables = [
            (BROADLEAF_COVER, &[Role::Cover, Role::Wood][..]),
            (ALDER_COVER, &[Role::Cover]),
            (BIRCH_COVER, &[Role::Cover]),
            (CONIFER_COVER, &[Role::Cover, Role::Wood]),
            (BROADLEAF_WOOD, &[Role::Cover, Role::Wood]),
            (CONIFER_WOOD, &[Role::Wood]),
        ];
        for (table, roles) in tables {
            for &(key, weight) in table {
                assert!(weight > 0.0);
                assert!(roles.contains(&ENTRIES[entry_of(key)].role), "{key}");
            }
            assert_eq!(choose(table, 0.0), table[0].0);
            assert_eq!(choose(table, 0.999_999), table[table.len() - 1].0);
        }
        for kind in ["hazel", "holly", "bramble", "hawthorn", "juniper", "elder"] {
            for variant in [1, 2] {
                let e = ENTRIES[entry_of(&format!("woodland-bushes.kit.{kind}-{variant}"))];
                assert_eq!((e.kit, e.role), (KitName::WoodlandBushes, Role::Bush));
            }
        }
        // Every key is its kit's release's.
        for e in ENTRIES {
            let release = e.kit.release();
            let prefix = match e.kit {
                KitName::Nature => "greyhaven.nature".to_owned(),
                _ => format!("{release}.kit"),
            };
            assert!(e.key.starts_with(&prefix), "{}", e.key);
        }
    }
}
