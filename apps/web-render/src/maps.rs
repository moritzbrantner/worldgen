//! The kits' KTX2 maps transcoded off the main thread (render-engine#559): `kitFiles.worker.ts` runs
//! [`transcode_kit_map`], and the page hands the result to `WorldRenderer.addKitMap`.

use render_engine_kits::texture::{Decoded, Encoding, transcode};
use wasm_bindgen::prelude::*;

/// A transcoded map: its size and its levels in one buffer.
#[wasm_bindgen]
pub struct KitMap(Decoded);

#[wasm_bindgen]
impl KitMap {
    #[wasm_bindgen(getter)]
    pub fn width(&self) -> u32 {
        self.0.width()
    }

    #[wasm_bindgen(getter)]
    pub fn height(&self) -> u32 {
        self.0.height()
    }

    pub fn levels(&self) -> Vec<u8> {
        self.0.to_bytes()
    }
}

fn encoding(name: &str) -> Result<Encoding, JsValue> {
    Encoding::from_name(name)
        .ok_or_else(|| JsValue::from_str(&format!("unknown texture encoding {name}")))
}

/// A kit's KTX2 file transcoded to `encoding` (`WorldRenderer.kitEncoding`).
#[wasm_bindgen(js_name = transcodeKitMap)]
pub fn transcode_kit_map(bytes: &[u8], encoding_name: &str) -> Result<KitMap, JsValue> {
    transcode(bytes, encoding(encoding_name)?)
        .map(KitMap)
        .map_err(|e| JsValue::from_str(&e))
}

pub(crate) fn decoded(
    encoding_name: &str,
    width: u32,
    height: u32,
    levels: &[u8],
) -> Result<Decoded, JsValue> {
    Decoded::from_bytes(width, height, encoding(encoding_name)?, levels)
        .map_err(|e| JsValue::from_str(&e))
}
