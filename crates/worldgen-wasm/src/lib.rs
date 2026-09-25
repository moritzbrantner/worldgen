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

/// Stateful logical streaming policy. Platform execution, rendering, physics,
/// and GPU resources remain owned by the application adapters.
#[wasm_bindgen]
pub struct WorldStreamingRuntime {
    inner: worldgen_runtime::WorldRuntime,
}

impl Default for WorldStreamingRuntime {
    fn default() -> Self {
        Self {
            inner: worldgen_runtime::WorldRuntime::new(),
        }
    }
}

#[wasm_bindgen]
impl WorldStreamingRuntime {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset_world(&mut self) -> Result<JsValue, JsValue> {
        serde_wasm_bindgen::to_value(&self.inner.reset_world())
            .map_err(|error| JsValue::from_str(&error.to_string()))
    }

    pub fn plan_view(&mut self, x: f32, z: f32) -> Result<JsValue, JsValue> {
        let plan = self
            .inner
            .plan_view(x, z)
            .map_err(|error| JsValue::from_str(&error.to_string()))?;
        serde_wasm_bindgen::to_value(&plan).map_err(|error| JsValue::from_str(&error.to_string()))
    }

    pub fn complete_chunk(
        &mut self,
        x: i32,
        z: i32,
        resolution: u32,
        revision: u32,
    ) -> Result<JsValue, JsValue> {
        let completion = self.inner.complete_chunk(
            worldgen_runtime::ChunkKey::new(x, z, resolution),
            revision,
        );
        serde_wasm_bindgen::to_value(&completion)
            .map_err(|error| JsValue::from_str(&error.to_string()))
    }

    pub fn fail_chunk(&mut self, x: i32, z: i32, resolution: u32, revision: u32) -> bool {
        self.inner.fail_chunk(
            worldgen_runtime::ChunkKey::new(x, z, resolution),
            revision,
        )
    }
}
