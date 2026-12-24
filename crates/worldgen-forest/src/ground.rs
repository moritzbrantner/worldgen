//! The chunk's drawn ground, and setting plants on it.

use glam::Vec3;
use worldgen_core::{BuildingPlacement, ChunkSnapshot, WorldInstance};

use crate::{Plant, PlantFit, plant_shrub, plant_tree};

/// The ground a chunk's understory stands on: its lattice as it is drawn (`positions`, x, y, z
/// each, row-major along +Z with `resolution + 1` vertices a side; the cells split along their
/// `b`–`c` diagonal, as the chunk's `indices` and the Rapier heightfield do), its buildings,
/// whose clearings stay bare, and what the ivy and moss grow on and by ([`overgrowth`]): its
/// rocks, and per lattice vertex its wetness (1 under water) and biome.
#[derive(Clone, Copy, Debug)]
pub struct Ground<'a> {
    pub positions: &'a [f32],
    pub resolution: u32,
    pub buildings: &'a [BuildingPlacement],
    pub rocks: &'a [WorldInstance],
    pub wetness: &'a [f32],
    pub biomes: &'a [u8],
    /// How far people tend and keep bare the ground at each vertex, `0..=255`
    /// (`ChunkSnapshot::tended`, `bare`; empty: none): no forest floor lies in a garden, a yard
    /// or on a path (#268).
    pub tended: &'a [u8],
    pub bare: &'a [u8],
}

impl<'a> Ground<'a> {
    pub fn of(chunk: &'a ChunkSnapshot) -> Self {
        Self {
            positions: &chunk.positions,
            resolution: chunk.config.resolution,
            buildings: &chunk.buildings,
            rocks: &chunk.rocks,
            wetness: &chunk.wetness,
            biomes: &chunk.biomes,
            tended: &chunk.tended,
            bare: &chunk.bare,
        }
    }

    /// The lattice's first vertex (x, z) and its step (m); `None` for a degenerate lattice.
    pub(crate) fn frame(&self) -> Option<(f32, f32, f32)> {
        let side = self.resolution as usize + 1;
        if self.resolution == 0 || self.positions.len() < side * side * 3 {
            return None;
        }
        let step = self.positions[3] - self.positions[0];
        (step > 0.0).then_some((self.positions[0], self.positions[2], step))
    }

    /// The drawn ground's height and normal at `(x, z)`, `None` off the lattice.
    pub fn sample(&self, x: f32, z: f32) -> Option<(f32, Vec3)> {
        self.sample_every(1, x, z)
    }

    /// Every how many vertices the lattice holds the [`COARSE_STEP`] lattice's, `None` where
    /// it does not hold it whole.
    fn coarse_stride(&self) -> Option<usize> {
        let (_, _, step) = self.frame()?;
        let stride = (COARSE_STEP / step).round().max(1.0) as usize;
        let exact = (stride as f32 * step - COARSE_STEP).abs() < 1e-3;
        (exact && (self.resolution as usize).is_multiple_of(stride)).then_some(stride)
    }

    /// The ground's height and normal at `(x, z)` on the [`COARSE_STEP`] lattice the chunk's
    /// finer lattices all hold: the same at every level of detail, so what [`overgrowth`]
    /// decides by it is. `None` off the lattice or where it does not hold that lattice.
    pub fn coarse(&self, x: f32, z: f32) -> Option<(f32, Vec3)> {
        self.sample_every(self.coarse_stride()?, x, z)
    }

    /// The wettest of the [`COARSE_STEP`] lattice's vertices round `(x, z)` (1 under water),
    /// the same at every level of detail; 1 off the lattice.
    pub fn coarse_wetness(&self, x: f32, z: f32) -> f32 {
        self.coarse_corners(x, z)
            .and_then(|corners| {
                corners
                    .into_iter()
                    .map(|i| self.wetness.get(i).copied())
                    .try_fold(0.0f32, |wet, w| Some(wet.max(w?)))
            })
            .unwrap_or(1.0)
    }

    /// Whether any of the [`COARSE_STEP`] lattice's vertices round `(x, z)` is of `biome`
    /// (`worldgen_core::Biome` as a byte).
    pub fn coarse_biome(&self, x: f32, z: f32, biome: u8) -> bool {
        self.coarse_corners(x, z).is_some_and(|corners| {
            corners
                .into_iter()
                .any(|i| self.biomes.get(i) == Some(&biome))
        })
    }

    /// The four vertices of the [`COARSE_STEP`] lattice's cell under `(x, z)`, as indices
    /// into the chunk's per-vertex fields.
    fn coarse_corners(&self, x: f32, z: f32) -> Option<[usize; 4]> {
        let stride = self.coarse_stride()?;
        let (x0, z0, step) = self.frame()?;
        let cells = self.resolution as usize / stride;
        let big = step * stride as f32;
        let (fx, fz) = ((x - x0) / big, (z - z0) / big);
        if !(0.0..=cells as f32).contains(&fx) || !(0.0..=cells as f32).contains(&fz) {
            return None;
        }
        let (c, r) = ((fx as usize).min(cells - 1), (fz as usize).min(cells - 1));
        let side = self.resolution as usize + 1;
        let at = |r: usize, c: usize| r * stride * side + c * stride;
        Some([at(r, c), at(r, c + 1), at(r + 1, c), at(r + 1, c + 1)])
    }

    /// [`Self::sample`] on the lattice of every `stride`th vertex.
    fn sample_every(&self, stride: usize, x: f32, z: f32) -> Option<(f32, Vec3)> {
        let (x0, z0, fine) = self.frame()?;
        let step = fine * stride as f32;
        let last = self.resolution as usize / stride;
        if last == 0 {
            return None;
        }
        let (fx, fz) = ((x - x0) / step, (z - z0) / step);
        if !(0.0..=last as f32).contains(&fx) || !(0.0..=last as f32).contains(&fz) {
            return None;
        }
        let (column, row) = ((fx as usize).min(last - 1), (fz as usize).min(last - 1));
        let (u, v) = (fx - column as f32, fz - row as f32);
        let side = self.resolution as usize + 1;
        let h = |r: usize, c: usize| self.positions[(r * stride * side + c * stride) * 3 + 1];
        let (a, b, c, d) = (
            h(row, column),
            h(row, column + 1),
            h(row + 1, column),
            h(row + 1, column + 1),
        );
        let (height, dx, dz) = if u + v <= 1.0 {
            (a + u * (b - a) + v * (c - a), b - a, c - a)
        } else {
            (d + (1.0 - u) * (c - d) + (1.0 - v) * (b - d), d - c, d - b)
        };
        Some((height, Vec3::new(-dx / step, 1.0, -dz / step).normalize()))
    }

    /// Where a plant whose foot spreads `reach` metres from `(x, z)` stands on the drawn
    /// ground: the drawn height at `(x, z)`, lowered to the lowest drawn ground under the lower
    /// rim of its foot (eight points round it at [`FOOT_RING`] of its reach), at most
    /// [`FOOT_SINK`] of its reach, so on a slope its downhill side meets the ground instead of
    /// hanging over it, and a fold of the lattice under it does not lift it. `None` off the
    /// lattice.
    pub fn foot(&self, x: f32, z: f32, reach: f32) -> Option<f32> {
        let (centre, _) = self.sample(x, z)?;
        if reach <= 0.0 {
            return Some(centre);
        }
        let lowest = (0..8)
            .filter_map(|i| {
                let ring = FOOT_RING * reach;
                let angle = i as f32 * std::f32::consts::FRAC_PI_4;
                self.sample(x + ring * angle.cos(), z + ring * angle.sin())
            })
            .map(|(height, _)| height)
            .fold(centre, f32::min);
        // A bank can break just outside the inner ring. Keep the outer foliage
        // within half a metre of the surface, subject to the same sink cap.
        let lowest = (0..8)
            .filter_map(|i| {
                let angle = i as f32 * std::f32::consts::FRAC_PI_4;
                self.sample(x + 0.6 * reach * angle.cos(), z + 0.6 * reach * angle.sin())
            })
            .map(|(height, _)| height + 0.5)
            .fold(lowest, f32::min);
        Some(centre - (centre - lowest).min(FOOT_SINK * reach))
    }

    /// Whether a building's clearing, `margin` wider, covers `(x, z)`.
    /// Whether people keep the ground at the lattice vertex nearest `(x, z)` (#268): mown or
    /// bare by half or more.
    pub(crate) fn kept(&self, x: f32, z: f32) -> bool {
        let Some((x0, z0, step)) = self.frame() else {
            return false;
        };
        let side = self.resolution as usize + 1;
        let index =
            |v: f32, origin: f32| (((v - origin) / step).round().max(0.0) as usize).min(side - 1);
        let vertex = index(z, z0) * side + index(x, x0);
        let at = |layer: &[u8]| layer.get(vertex).copied().unwrap_or(0) >= 128;
        at(self.tended) || at(self.bare)
    }

    pub(crate) fn built(&self, x: f32, z: f32, margin: f32) -> bool {
        self.buildings.iter().any(|b| b.clears(x, z, margin))
    }
}

/// The lattice step (m) of a chunk's coarsest ring, which its finer lattices hold every 2nd or
/// 4th vertex of ([`Ground::coarse`]).
pub const COARSE_STEP: f32 = 8.0;

/// Where [`Ground::foot`] looks for the lowest ground under a plant's foot, as a share of its
/// reach: its lower leaves on the downhill side.
pub const FOOT_RING: f32 = 0.4;

/// The most [`Ground::foot`] lowers a plant, as a share of its reach: 0.5 m for a grown hazel.
/// Deeper, a bush on a bank's lip vanishes into the bank and the grass in front of it.
pub const FOOT_SINK: f32 = 0.3;

/// `plant` set on the ground that is drawn: its base moved, height only, to
/// [`Ground::foot`] of its model's [`PlantFit::reach`] at its scale. worldgen-core roots its trees
/// and shrubs on the exact surface, which the chunk's lattice draws as flat triangles 2, 4 or
/// 8 m across: between its vertices the two differ by up to a metre or more on folded ground,
/// so a plant stood on the one floated over or sank into the other. The plant's model, turn,
/// scale and tint are still hashed from worldgen-core's placement, so they are the same at every
/// level of detail of its chunk. A plant off the lattice keeps its height.
pub fn root(mut plant: Plant, ground: &Ground, fit: &PlantFit) -> Plant {
    let reach = fit.reach(plant.model) * plant.scale;
    if let Some(height) = ground.foot(plant.origin.x, plant.origin.z, reach) {
        plant.origin.y = height;
        plant.world_from_local.w_axis.y = height;
    }
    plant
}

/// A chunk's trees and shrubs planted ([`plant_tree`], [`plant_shrub`]) and set on `ground`
/// ([`root`]) by `fit`: one entry per tree (`None` for a tree without a species, which no kit
/// draws) and one per shrub, in their order.
pub fn rooted(
    trees: &[WorldInstance],
    shrubs: &[WorldInstance],
    ground: &Ground,
    fit: &PlantFit,
) -> (Vec<Option<Plant>>, Vec<Plant>) {
    (
        trees
            .iter()
            .map(|tree| plant_tree(tree).map(|plant| root(plant, ground, fit)))
            .collect(),
        shrubs
            .iter()
            .map(|shrub| root(plant_shrub(shrub, trees), ground, fit))
            .collect(),
    )
}
