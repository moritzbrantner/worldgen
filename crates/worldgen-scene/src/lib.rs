//! The scene composition (#193, `docs/ownership.md`): which layer, material and tint every
//! generated thing draws with in a render-engine `World`, written once for the native viewer
//! (`apps/wgpu-viewer`) and, compiled to wasm, both of the browser's lanes (`apps/web-render`):
//! on WebGPU in a `World` on the device, on WebGL 2 in a mirrored one that three-lighting draws
//! ([`chunks::ChunkScene::mirrored`], render-engine#551).
//!
//! - [`layers`]: the chunks' own layers and their one material each (terrain, water, the far
//!   terrain), the textured ground ([`layers::GroundLayers`]) and the surface-detail dressing;
//! - [`forest`], [`rocks`], [`meadow`] and [`outpost`]: the kits' layers, uploaded once, and a
//!   shown chunk's trees and shrubs, rocks, meadow patches and buildings as retained instances
//!   at their levels of detail; the forests' layer draws the ivy and moss too;
//! - [`sites`]: where the ivy and moss fit on the trees and rocks, measured on the kits' meshes
//!   until those kits declare it (a bridge, `docs/ivy-and-moss.md`);
//! - [`trample`]: the bodies that push the grass field aside and leave a trail (#254), handed to
//!   the `World` once a frame ([`chunks::ChunkScene::set_grass_interactors`]);
//! - [`figure`]: the people walking the world, the player first: a dressed humanoid per walker,
//!   posed from how its body moves ([`chunks::ChunkScene::update_figures`], `docs/player.md`).
//!
//! The kits are required (#194): trees, shrubs, rocks and buildings are drawn from them alone,
//! and a kit that is not there is an error naming its fetch script
//! ([`chunks::ChunkScene::load_kits`]), never a stand-in shape.
//!
//! Generation stays in the generation crates (`worldgen-core`, `worldgen-forest`,
//! `worldgen-meadow`, `worldgen-outpost`, `worldgen-rocks`), which do not depend on
//! render-engine; this crate owns no generation rules.

pub mod chunks;
pub mod figure;
pub mod forest;
pub mod kits;
pub mod layers;
pub mod meadow;
pub mod outpost;
pub mod rocks;
pub mod sites;
pub mod splash;
pub mod studio;
pub mod trample;
mod transition;
pub mod water;
pub mod ways;

/// The coarse levels' object-space normal maps (#158), as the consumers hand them over.
pub use worldgen_core::NormalMap;

#[cfg(test)]
mod supplied_maps;
