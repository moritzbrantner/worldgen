//! `worldgen-studio REQUEST.json OUT_DIR`: runs worldgen for a request, writes
//! its files into `OUT_DIR` and prints their manifest to stdout, for a
//! procgen-studio project adapter to spawn (`docs/studio-producer.md`).
//! `worldgen-studio --print-default-rules` prints the settlement rules a request
//! overrides, `worldgen-studio --print-default-biomes` the biome rules.

use std::{error::Error, fs, path::Path, process::ExitCode};

use serde_json::Value;
use worldgen_core::{BiomeRules, SettlementRules};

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
    let plan = worldgen_plan::produce(&text).map_err(|error| at(request, &error))?;
    fs::create_dir_all(out).map_err(|error| at(out, &error))?;
    for file in &plan.files {
        let path = out.join(file.path);
        fs::write(&path, &file.bytes).map_err(|error| at(&path, &error))?;
    }
    Ok(plan.manifest)
}
