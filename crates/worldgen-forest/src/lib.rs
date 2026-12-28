//! The forests (#155): worldgen-core's trees and shrubs drawn from asset-tooling's Greyhaven kits
//! instead of shared primitives, as render-engine's vegetation benchmark draws worldgen's
//! synthetic valley (render-engine `examples/vegetation.rs`).
//!
//! - **Species to kit entries.** Each tree carries the species worldgen-core grew there from the
//!   ground's ecology ([`worldgen_core::tree_species`]); [`plant_tree`] maps it to a kit entry,
//!   a young or windswept one for the smallest trees. A few of the largest oaks and beeches are
//!   the old-growth kit's ancient oak, beech or yew ([`plant_tree`]).
//! - **Bushes.** Shrubs are `woodland-bushes`' hazel, holly, bramble, hawthorn, juniper and elder,
//!   chosen by the trees around them ([`plant_shrub`]): juniper and holly under conifers, elder
//!   by the alders of damp ground, hazel and holly under broadleaves, hawthorn and bramble in the
//!   open.
//! - **Understory.** Under each tree [`understory`] lays the forest floor from the forest-floor,
//!   old-growth and deadwood kits: ferns, bracken, bluebells, wood anemones, mushrooms and leaf
//!   litter by the tree's species, and now and
//!   then a fallen log, a stump or a pile of branches, set on the chunk's drawn ground.
//! - **Individuals.** Every tree entry has three individuals with their own silhouettes
//!   (`<key>`, `<key>-2`, `<key>-3`, asset-tooling#987); a hash of the placement picks one, and
//!   a lighter or darker, warmer or cooler tint.
//! - **Levels of detail.** The kits' levels switch at the distances their descriptor declares
//!   for an unscaled instance at 60° (`referenceMaxDistance`), scaled by the instance and the
//!   quality profile ([`lod_scale`]), with a dithered cross-fade over the last [`FADE_BAND`] of
//!   each switch distance ([`levels_at`]).
//!
//! Planting has no renderer types, so the browser's generation worker plants a chunk through
//! `worldgen-wasm` for the WebGL 2 lane; `worldgen-scene`'s forest layer draws plants through
//! render-engine for the native viewer and the browser's WebGPU lane. Presentation only:
//! placement, scale and collision stay worldgen-core's.

mod canopy;
mod entries;
mod fit;
mod ground;
mod levels;
pub mod overgrowth;
mod packed;
mod planting;
#[cfg(test)]
mod tests;
mod understory;

pub use canopy::{canopy, chunk_canopy, floor_canopy, litter, shade};
pub use entries::{ENTRIES, Entry, KitName, Model, Role};
pub use fit::{PieceFit, PlantFit};
pub use ground::{COARSE_STEP, FOOT_RING, FOOT_SINK, Ground, root, rooted};
pub use levels::{
    BUSH_SWITCH, FADE_BAND, FADE_STEPS, LevelState, TREE_SWITCH, levels_at, lod_scale,
};
pub use overgrowth::overgrowth;
pub use packed::{PLANT_FLOATS, Source, pack, unpack};
pub use planting::{
    ANCIENT_SHARE, ANCIENT_SIZE, DEAD_SHARE, DEAD_SIZE, Plant, SAPLING, YOUNG, plant_shrub,
    plant_tree, plants,
};
pub use understory::{FLOOR_CLEARING, UNDERSTORY_STEP, floor_clearings, understory};
