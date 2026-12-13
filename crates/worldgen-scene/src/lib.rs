//! The scene composition (#193, `docs/ownership.md`): which layer, material and tint every
//! generated thing draws with in a render-engine `World`, written once for the native viewer
//! (`apps/wgpu-viewer`) and, compiled to wasm, both of the browser's lanes (`apps/web-render`):
//! on WebGPU in a `World` on the device, on WebGL 2 in a mirrored one that three-lighting draws
//! ([`chunks::ChunkScene::mirrored`], render-engine#551).
//!
//! - [`layers`]: the chunks' layers and their one material each (terrain, overhang, water, the
//!   primitives, the far terrain), the textured ground ([`layers::GroundLayers`]) and the
//!   surface-detail dressing;
//! - [`forest`], [`rocks`], [`meadow`] and [`outpost`]: the kits' layers, uploaded once, and a
//!   shown chunk's trees and shrubs, rocks, meadow patches and buildings as retained instances
//!   at their levels of detail;
//! - [`props`]: the primitives' shared meshes.
//!
//! Generation stays in the generation crates (`worldgen-core`, `worldgen-forest`,
//! `worldgen-meadow`, `worldgen-outpost`, `worldgen-rocks`), which do not depend on
//! render-engine; this crate owns no generation rules.

pub mod chunks;
pub mod forest;
pub mod kits;
pub mod layers;
pub mod meadow;
pub mod outpost;
pub mod props;
pub mod rocks;
