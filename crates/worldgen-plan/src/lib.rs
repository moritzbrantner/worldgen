//! Runs worldgen for a request and returns its files and their manifest
//! (`docs/studio-producer.md`). It touches no file system, so the
//! `worldgen-studio` command and the browser (`worldgen-plan-wasm`) share it.

mod outputs;
mod request;

use std::error::Error;

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use worldgen_core::ARTIFACT_REVISION;

use outputs::{Content, OUTPUTS};
use request::Request;

const MANIFEST_VERSION: u32 = 1;

/// What a request gives.
pub struct Plan {
    pub manifest: Value,
    pub files: Vec<File>,
}

pub struct File {
    /// Its name in the manifest's `files`.
    pub path: &'static str,
    pub bytes: Vec<u8>,
}

/// Generates what the request document asks for, or says what is wrong with it.
pub fn produce(request: &str) -> Result<Plan, Box<dyn Error>> {
    let world = Request::read(request)?.world()?;
    // As sent, so the caller can compare it with its own.
    let echo: Value = serde_json::from_str(request)?;
    let mut entries = Map::new();
    let mut files = Vec::new();
    for output in &OUTPUTS {
        let Content { bytes, facts } = (output.make)(&world)?;
        let mut entry = json!({
            "path": output.path,
            "sha256": sha256(&bytes),
            "byteLength": bytes.len(),
        });
        if let (Value::Object(entry), Value::Object(facts)) = (&mut entry, facts) {
            entry.extend(facts);
        }
        entries.insert(output.key.into(), entry);
        files.push(File {
            path: output.path,
            bytes,
        });
    }
    let grid = &world.grid;
    let manifest = json!({
        "version": MANIFEST_VERSION,
        "request": echo,
        "worldgen": {
            "commit": option_env!("WORLDGEN_COMMIT"),
            "artifactRevision": ARTIFACT_REVISION,
        },
        "grid": {
            "width": grid.width(),
            "height": grid.height(),
            "origin": grid.pixel_centre([0, 0]),
            "spacing": grid.metres_per_pixel(),
            "bounds": grid.bounds(),
        },
        "files": entries,
    });
    Ok(Plan { manifest, files })
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
