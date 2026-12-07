//! apps/web-three's WebGPU lane (#123): the page's streamed chunks drawn by
//! render-engine through render-engine-web. The WebGL 2 lane draws the same
//! composition with three-lighting; render-engine's `selectBackend` picks one.
//!
//! [`scene`] (the chunks in one render-engine `World`) builds on every target
//! so its tests run natively; the wasm-bindgen page adapter is the browser's
//! only. Generation stays in `worldgen-core`; this crate only draws.

pub mod scene;

#[cfg(target_arch = "wasm32")]
mod page;
#[cfg(target_arch = "wasm32")]
pub use page::{LaneState, WorldRenderer};
