//! Offline review of a hierarchical seed spec (#87).
//!
//! `cargo run -p worldgen-core --example seed_plan -- spec.json [ledger.json] [node…]`
//! prints JSON: every resolved seed with its origin, and the regeneration plan
//! against the ledger (empty when omitted) for the named nodes (all when none
//! are named). It only reads; accepting candidates is a separate, explicit step.

use std::{env, fs, process::ExitCode};

use worldgen_core::{RegenerationScope, ReviewLedger, SeedSpec, SeedTree, plan_regeneration};

fn main() -> ExitCode {
    match run() {
        Ok(output) => {
            println!("{output}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("seed_plan: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<String, Box<dyn std::error::Error>> {
    let mut args = env::args().skip(1);
    let spec_path = args
        .next()
        .ok_or("usage: seed_plan spec.json [ledger.json] [node…]")?;
    let spec: SeedSpec = serde_json::from_str(&fs::read_to_string(spec_path)?)?;
    let tree = SeedTree::resolve(&spec)?;
    let mut nodes: Vec<String> = args.collect();
    let ledger = match nodes.first() {
        Some(path) if path.ends_with(".json") => {
            let path = nodes.remove(0);
            serde_json::from_str(&fs::read_to_string(path)?)?
        }
        _ => ReviewLedger::new(),
    };
    let scope = RegenerationScope {
        nodes,
        layers: Vec::new(),
    };
    let plan = plan_regeneration(&tree, &ledger, &scope)?;
    Ok(serde_json::to_string_pretty(&serde_json::json!({
        "seeds": tree,
        "plan": plan,
    }))?)
}
