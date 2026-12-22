//! apps/web-three's world composition (#123, #193): the page's streamed chunks in one
//! render-engine `World`, composed once (`worldgen-scene`) for both lanes that
//! render-engine's `selectBackend` picks between: on WebGPU render-engine draws it through
//! render-engine-web ([`page`]'s `WorldRenderer`); on WebGL 2 the same `World` is mirrored and
//! three-lighting's `WorldMirror` draws it ([`mirror`]'s `MirroredWorld`, render-engine#551).
//!
//! [`scene`] (the chunks in one render-engine `World`) and [`compose`] (the page's composition)
//! build on every target so their tests run natively; the wasm-bindgen adapters are the
//! browser's only. Generation stays in `worldgen-core`; this crate only composes and draws.

pub mod compose;
pub mod coverage;
pub mod scene;

#[cfg(target_arch = "wasm32")]
mod maps;
#[cfg(target_arch = "wasm32")]
mod mirror;
#[cfg(target_arch = "wasm32")]
mod page;
#[cfg(target_arch = "wasm32")]
pub use maps::{KitMap, transcode_kit_map};
#[cfg(target_arch = "wasm32")]
pub use mirror::MirroredWorld;
#[cfg(target_arch = "wasm32")]
pub use page::{LaneState, WorldRenderer};

/// Panics go to the page's console.
#[cfg(target_arch = "wasm32")]
fn panic_to_console() {
    std::panic::set_hook(Box::new(|info| {
        web_sys::console::error_1(&wasm_bindgen::JsValue::from_str(&info.to_string()));
    }));
}
