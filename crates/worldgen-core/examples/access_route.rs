//! Offline road and bridge corridor proposals over a persisted eroded candidate.
//! See docs/erosion.md for units, scope and replay.
use std::{env, fs, path::Path};
use worldgen_core::ErodedArtifact;

#[path = "support/access/mod.rs"]
mod access;
use access::{Ground, Request, roadside};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args().skip(1).collect();
    let (directory, request, parcels) = match args.as_slice() {
        [dir, req] => (dir, req, None),
        [op, dir, req, route, plots] if op == "parcels" => (dir, req, Some((route, plots))),
        _ => return Err("access_route ERODED_DIR REQUEST.json | parcels ERODED_DIR ROUTE_REQUEST ROUTE_RESULT PARCEL_REQUEST".into()),
    };
    let directory = Path::new(directory);
    let r: Request = serde_json::from_slice(&fs::read(request)?)?;
    let header = serde_json::from_slice(&fs::read(directory.join("eroded.json"))?)?;
    let body = fs::read(directory.join("eroded.bin"))?;
    let artifact = ErodedArtifact::open(&header, &body, &r.terrain_digest)?;
    let ground = Ground::from_artifact(&artifact);
    let proposal = if let Some((route, plots)) = parcels {
        let route = serde_json::from_slice(&fs::read(route)?)?;
        let plots = serde_json::from_slice(&fs::read(plots)?)?;
        roadside::allocate(&ground, &r, &route, &plots)?
    } else {
        ground.route(&r)?
    };
    println!("{}", serde_json::to_string_pretty(&proposal)?);
    Ok(())
}
