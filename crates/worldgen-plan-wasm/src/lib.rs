//! `worldgen-plan` at the WASM boundary: the request and the manifest cross it
//! as JSON text, the files as bytes. No rules here.

use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub struct Plan(worldgen_plan::Plan);

#[wasm_bindgen]
impl Plan {
    /// The manifest, as JSON.
    #[wasm_bindgen(getter)]
    pub fn manifest(&self) -> String {
        self.0.manifest.to_string()
    }

    /// The bytes of the file the manifest calls `path`.
    pub fn file(&self, path: &str) -> Option<Vec<u8>> {
        let file = self.0.files.iter().find(|file| file.path == path)?;
        Some(file.bytes.clone())
    }
}

/// Generates what the request, JSON as `worldgen-studio` reads it, asks for.
#[wasm_bindgen]
pub fn produce(request: &str) -> Result<Plan, JsError> {
    console_error_panic_hook::set_once();
    worldgen_plan::produce(request)
        .map(Plan)
        .map_err(|error| JsError::new(&error.to_string()))
}
