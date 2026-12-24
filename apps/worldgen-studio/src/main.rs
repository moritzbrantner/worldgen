//! `worldgen-studio REQUEST.json OUT_DIR`: runs worldgen for a request, writes
//! its files into `OUT_DIR` and prints their manifest to stdout, for a
//! procgen-studio project adapter to spawn (`docs/studio-producer.md`).
//! `worldgen-studio --print-default-rules` prints the settlement rules a request
//! overrides, `worldgen-studio --print-default-biomes` the biome rules.

mod outputs;
mod request;

use std::{error::Error, fs, path::Path, process::ExitCode};

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use worldgen_core::{ARTIFACT_REVISION, BiomeRules, SettlementRules};

use outputs::{Content, OUTPUTS};
use request::Request;

const MANIFEST_VERSION: u32 = 1;

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let printed = match args.as_slice() {
        [flag] if flag == "--print-default-rules" => {
            serde_json::to_string_pretty(&SettlementRules::MEDIEVAL).map_err(Into::into)
        }
        [flag] if flag == "--print-default-biomes" => {
            serde_json::to_string_pretty(&BiomeRules::DEFAULT).map_err(Into::into)
        }
        [request, out] => {
            produce(Path::new(request), Path::new(out)).map(|manifest| format!("{manifest:#}"))
        }
        _ => {
            eprintln!(
                "usage: worldgen-studio REQUEST.json OUT_DIR\n       worldgen-studio --print-default-rules\n       worldgen-studio --print-default-biomes"
            );
            return ExitCode::from(2);
        }
    };
    match printed {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("worldgen-studio: {error}");
            ExitCode::FAILURE
        }
    }
}

fn produce(request: &Path, out: &Path) -> Result<Value, Box<dyn Error>> {
    let at = |path: &Path, error: &dyn std::fmt::Display| format!("{}: {error}", path.display());
    let text = fs::read_to_string(request).map_err(|error| at(request, &error))?;
    let read = Request::read(&text).map_err(|error| at(request, &error))?;
    let world = read.world().map_err(|error| at(request, &error))?;
    // As sent, so the caller can compare it with its own.
    let echo: Value = serde_json::from_str(&text)?;
    fs::create_dir_all(out).map_err(|error| at(out, &error))?;
    let mut files = Map::new();
    for output in &OUTPUTS {
        let Content { bytes, facts } = (output.make)(&world)?;
        let path = out.join(output.path);
        fs::write(&path, &bytes).map_err(|error| at(&path, &error))?;
        let mut entry = json!({
            "path": output.path,
            "sha256": sha256(&bytes),
            "byteLength": bytes.len(),
        });
        if let (Value::Object(entry), Value::Object(facts)) = (&mut entry, facts) {
            entry.extend(facts);
        }
        files.insert(output.key.into(), entry);
    }
    let grid = &world.grid;
    Ok(json!({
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
        "files": files,
    }))
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
