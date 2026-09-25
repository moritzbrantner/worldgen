use wasm_bindgen::prelude::*;
use worldgen_physics_probe::PhysicsProbe as NativePhysicsProbe;

#[wasm_bindgen]
pub struct PhysicsProbe {
    inner: NativePhysicsProbe,
}

#[wasm_bindgen]
impl PhysicsProbe {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Result<PhysicsProbe, JsValue> {
        console_error_panic_hook::set_once();
        NativePhysicsProbe::new()
            .map(|inner| Self { inner })
            .map_err(|error| JsValue::from_str(&error.to_string()))
    }

    #[wasm_bindgen(js_name = replaceChunk)]
    pub fn replace_chunk(
        &mut self,
        chunk_x: i32,
        chunk_z: i32,
        resolution: u32,
        positions: &[f32],
    ) -> Result<(), JsValue> {
        self.inner
            .replace_chunk(chunk_x, chunk_z, resolution, positions)
            .map_err(|error| JsValue::from_str(&error.to_string()))
    }

    #[wasm_bindgen(js_name = removeChunk)]
    pub fn remove_chunk(&mut self, chunk_x: i32, chunk_z: i32) {
        self.inner.remove_chunk(chunk_x, chunk_z);
    }

    #[wasm_bindgen(js_name = recenter)]
    pub fn recenter(
        &mut self,
        focus_x: f64,
        focus_y: f64,
        focus_z: f64,
    ) -> Result<(), JsValue> {
        self.inner
            .recenter([focus_x, focus_y, focus_z])
            .map_err(|error| JsValue::from_str(&error.to_string()))
    }

    pub fn step(&mut self) -> Result<JsValue, JsValue> {
        let diagnostics = self
            .inner
            .step()
            .map_err(|error| JsValue::from_str(&error.to_string()))?;
        serde_wasm_bindgen::to_value(&diagnostics)
            .map_err(|error| JsValue::from_str(&error.to_string()))
    }
}
