use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub fn generate_world(seed: &str) -> Result<JsValue, JsValue> {
    console_error_panic_hook::set_once();
    serde_wasm_bindgen::to_value(&worldgen_core::generate_world(seed))
        .map_err(|error| JsValue::from_str(&error.to_string()))
}

/// Generates one deterministic world chunk. The generation algorithm stays in
/// `worldgen-core`; this adapter only translates JavaScript values at the WASM
/// boundary.
#[wasm_bindgen]
pub fn generate_chunk(
    seed: &str,
    coordinate: JsValue,
    config: JsValue,
) -> Result<JsValue, JsValue> {
    console_error_panic_hook::set_once();
    let coordinate = serde_wasm_bindgen::from_value(coordinate)
        .map_err(|error| JsValue::from_str(&error.to_string()))?;
    let config = serde_wasm_bindgen::from_value(config)
        .map_err(|error| JsValue::from_str(&error.to_string()))?;
    let world = worldgen_core::WorldConfig::from_seed_text(seed);
    let chunk = worldgen_core::generate_chunk(world, coordinate, config)
        .map_err(|error| JsValue::from_str(&error.to_string()))?;

    serde_wasm_bindgen::to_value(&chunk).map_err(|error| JsValue::from_str(&error.to_string()))
}
