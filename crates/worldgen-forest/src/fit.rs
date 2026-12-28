//! The footprints the kits declare for their models, as planting reads them.

use crate::{KitName, Model, Role};

/// What a forest model's kit declares of its fit, as placement reads it (#205): its footprint
/// (`assets[].footprint`) and, for the ivy and moss pieces fitted to a host, the length they are
/// sized for (`assets[].fit`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PieceFit {
    /// Width along its x, depth along its z and height (m, unscaled).
    pub footprint: [f32; 3],
    /// The length its `fit` declares it is sized for (m, unscaled), by how it attaches: a
    /// column's `radius` (`column-wrap`), a corner's `front` (`corner-wrap`) and the `halfWidth`
    /// of the stone or trunk a foot ring rings (`foot-ring`); 0 for every other piece.
    pub fitted: f32,
    /// A tree's bark (`assets[].trunk`): its radius about the trunk's axis at the foot
    /// (0.15–0.25 m up) and at 0.8–1.6 m, and the axis' offset (x, z) there (m, unscaled).
    /// `None` where the kit declares none: no one trunk stands free there, as on a spruce whose
    /// boughs reach the ground, so neither ivy nor moss is fitted to it.
    pub trunk: Option<[f32; 4]>,
}

/// What the forests' kits declare of each model's fit, as placement reads it (#205): its
/// [`PieceFit`]. Generation reads no kit: the apps read the fits through render-engine's kit
/// reader where they load the kits (`worldgen_scene::forest::plant_fit`) and hand them over as
/// these plain numbers, natively to the generation pool and in the browser to the generation
/// worker ([`Self::to_floats`]). Placement is deterministic for a given seed, configuration and
/// table. There is no default table: without the forests' kits nothing is planted.
#[derive(Clone, Debug, PartialEq)]
pub struct PlantFit {
    /// By [`Model::index`].
    pieces: Vec<PieceFit>,
}

/// A trunk's flare (m, unscaled), which no kit declares: how far a tree's foot spreads over the
/// ground ([`PlantFit::reach`]).
const TRUNK_FLARE: f32 = 0.45;

/// An ancient or giant tree's flare (m, unscaled): its buttresses.
const ANCIENT_FLARE: f32 = 1.0;

/// The narrowest piece of the understory (the wider side of its footprint, m, unscaled) that
/// clears any grass ([`PlantFit::floor_footprint`]): hart's-tongue and mushrooms are smaller.
pub(crate) const FLOOR_PIECE: f32 = 1.0;

impl PlantFit {
    /// Floats per model in [`Self::to_floats`]: its footprint's width, depth and height, and its
    /// fitted length and four trunk measurements (zero when absent).
    pub const FLOATS: usize = 8;

    /// The fit `piece` gives every model of [`Model::all`].
    pub fn from_fn(piece: impl FnMut(Model) -> PieceFit) -> Self {
        Self {
            pieces: Model::all().map(piece).collect(),
        }
    }

    /// The table as the browser hands it to its generation worker: [`Self::FLOATS`] per model,
    /// in [`Model::all`]'s order.
    pub fn to_floats(&self) -> Vec<f32> {
        self.pieces
            .iter()
            .flat_map(|p| {
                let [width, depth, height] = p.footprint;
                {
                    let [foot, middle, x, z] = p.trunk.unwrap_or_default();
                    [width, depth, height, p.fitted, foot, middle, x, z]
                }
            })
            .collect()
    }

    /// The table [`Self::to_floats`] gave, or why `floats` is not one.
    pub fn from_floats(floats: &[f32]) -> Result<Self, String> {
        let models = Model::all().count();
        if floats.len() != models * Self::FLOATS {
            return Err(format!(
                "a plant fit has {} floats, not {}",
                models * Self::FLOATS,
                floats.len()
            ));
        }
        for row in floats.chunks_exact(Self::FLOATS) {
            if row.iter().any(|v| !v.is_finite())
                || row[..6].iter().any(|v| *v < 0.0)
                || (row[4..] != [0.0; 4] && (row[4] == 0.0 || row[5] == 0.0))
            {
                return Err(format!("invalid plant fit {row:?}"));
            }
        }
        Ok(Self {
            pieces: floats
                .chunks_exact(Self::FLOATS)
                .map(|f| PieceFit {
                    footprint: [f[0], f[1], f[2]],
                    fitted: f[3],
                    trunk: (f[4] > 0.0).then_some([f[4], f[5], f[6], f[7]]),
                })
                .collect(),
        })
    }

    /// What `model`'s kit declares of its fit.
    pub fn piece(&self, model: Model) -> PieceFit {
        self.pieces[model.index()]
    }

    /// The footprint `model`'s kit declares: width along its x and depth along its z (m,
    /// unscaled).
    pub fn footprint(&self, model: Model) -> [f32; 2] {
        let [width, depth, _] = self.piece(model).footprint;
        [width, depth]
    }

    /// Half the wider side of `model`'s footprint (m, unscaled).
    fn half_width(&self, model: Model) -> f32 {
        let [width, depth] = self.footprint(model);
        0.5 * width.max(depth)
    }

    /// How far (m, unscaled) `model`'s foot spreads from its origin over the ground: half the
    /// wider side of a bush's footprint, a trunk's flare for a tree, nothing for the understory,
    /// which [`understory`] sets on the drawn ground itself. [`root`] lowers a plant on sloping
    /// ground so this much of its foot meets the ground ([`Ground::foot`]).
    pub fn reach(&self, model: Model) -> f32 {
        match (model.role(), model.entry().kit) {
            (Role::Tree, KitName::OldGrowth) => ANCIENT_FLARE,
            (Role::Tree, _) if model.entry().key.ends_with("-giant") => ANCIENT_FLARE,
            (Role::Tree, _) => TRUNK_FLARE,
            (Role::Bush, _) => self.half_width(model),
            (Role::Cover | Role::Wood | Role::Climber | Role::Mat, _) => 0.0,
        }
    }

    /// How far (m, unscaled) a tree's crown spreads about its trunk: half the wider side of its
    /// footprint. The litter lies under it ([`canopy`]) and it shades the grass ([`shade`]).
    pub fn crown_reach(&self, model: Model) -> f32 {
        self.half_width(model)
    }

    /// An understory piece's footprint, `None` for pieces too small to clear any grass
    /// ([`FLOOR_PIECE`]) and for trees and bushes.
    pub(crate) fn floor_footprint(&self, model: Model) -> Option<[f32; 2]> {
        let [width, depth] = self.footprint(model);
        (matches!(model.role(), Role::Cover | Role::Wood) && width.max(depth) >= FLOOR_PIECE)
            .then_some([width, depth])
    }
}
