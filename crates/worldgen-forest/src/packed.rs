//! A chunk's plants as floats, as the page's generation worker hands them to both lanes.

use glam::{Mat4, Vec3};
use worldgen_core::WorldInstance;

use crate::{ENTRIES, Ground, Model, Plant, PlantFit, overgrowth, rooted, understory};

/// What a packed plant stands for: a chunk's tree or shrub, by index, or a piece of its
/// [`understory`] or its [`overgrowth`], which have no primitive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Tree(usize),
    Shrub(usize),
    Cover(usize),
    Overgrowth(usize),
}

/// Floats per packed plant ([`pack`]): its source (0 a tree, 1 a shrub, 2 understory, 3 ivy
/// and moss) and index, its model's entry and individual, its scale, its tint (RGB) and its
/// `world_from_local` (column-major).
pub const PLANT_FLOATS: usize = 24;

/// A chunk's plants packed for the browser ([`PLANT_FLOATS`] floats each), as the page's
/// generation worker hands them to both lanes: its trees (those with a species), its shrubs, its
/// [`understory`] and its ivy and moss ([`overgrowth`]), all set on `ground` ([`rooted`] by
/// `fit`).
pub fn pack(
    trees: &[WorldInstance],
    shrubs: &[WorldInstance],
    ground: &Ground,
    fit: &PlantFit,
) -> Vec<f32> {
    let (tree_plants, shrub_plants) = rooted(trees, shrubs, ground, fit);
    let planted_trees = tree_plants
        .into_iter()
        .enumerate()
        .filter_map(|(i, plant)| Some((0.0, i, plant?)));
    let shrubs = shrub_plants
        .into_iter()
        .enumerate()
        .map(|(i, plant)| (1.0, i, plant));
    let cover = understory(trees, ground)
        .into_iter()
        .enumerate()
        .map(|(i, plant)| (2.0, i, plant));
    let overgrown = overgrowth(trees, ground, fit)
        .into_iter()
        .enumerate()
        .map(|(i, plant)| (3.0, i, plant));
    let mut packed = Vec::new();
    for (source, index, plant) in planted_trees.chain(shrubs).chain(cover).chain(overgrown) {
        packed.extend([
            source,
            index as f32,
            f32::from(plant.model.entry),
            f32::from(plant.model.individual),
            plant.scale,
        ]);
        packed.extend(plant.tint.to_array());
        packed.extend(plant.world_from_local.to_cols_array());
    }
    packed
}

/// The plants [`pack`] packed, with what each stands for; `None` for a malformed row.
pub fn unpack(packed: &[f32]) -> Vec<Option<(Source, Plant)>> {
    packed
        .chunks_exact(PLANT_FLOATS)
        .map(|row| {
            let index = row[1] as usize;
            let source = match row[0] as u8 {
                0 => Source::Tree(index),
                1 => Source::Shrub(index),
                2 => Source::Cover(index),
                _ => Source::Overgrowth(index),
            };
            let model = Model {
                entry: row[2] as u8,
                individual: row[3] as u8,
            };
            let valid = usize::from(model.entry) < ENTRIES.len()
                && (1..=model.entry().individuals).contains(&model.individual);
            let world_from_local = Mat4::from_cols_slice(&row[8..24]);
            valid.then(|| {
                (
                    source,
                    Plant {
                        model,
                        world_from_local,
                        origin: world_from_local.w_axis.truncate(),
                        scale: row[4],
                        tint: Vec3::new(row[5], row[6], row[7]),
                    },
                )
            })
        })
        .collect()
}
