//! Prints `worldgen_forest::overgrowth`'s `ROCK_TOPS` from the fetched kits,
//! measured through render-engine's kit reader (`worldgen_scene::sites`):
//!
//!   cargo run --release -p worldgen-scene --example overgrowth_sites [KITS]
//!
//! `KITS` defaults to `apps/web-three/public/kits`. A bridge until every rock kit
//! declares the sites moss lies on (`docs/ivy-and-moss.md`).

use std::path::PathBuf;

use worldgen_scene::{
    kits::{KitLayer, Kits, fetched_dir},
    sites::{self, Surface},
};

/// The solid rock pieces moss caps lie on.
const ROCKS: [&str; 14] = [
    "limestone-rocks.kit.outcrop-1",
    "limestone-rocks.kit.outcrop-2",
    "limestone-rocks.kit.ledge",
    "limestone-rocks.kit.block-1",
    "limestone-rocks.kit.block-2",
    "limestone-rocks.kit.block-3",
    "crag.kit.outcrop-buttress-1",
    "crag.kit.outcrop-buttress-2",
    "crag.kit.outcrop-spire",
    "crag.kit.outcrop-talus-1",
    "crag.kit.outcrop-talus-2",
    "river-stones.kit.boulder-1",
    "river-stones.kit.boulder-2",
    "river-stones.kit.boulder-3",
];

fn main() -> Result<(), String> {
    let root = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(fetched_dir);
    let (kits, missing) = Kits::dir(&root, [KitLayer::Forest, KitLayer::Rocks]);
    if !missing.is_empty() {
        return Err(format!("kits missing: {missing:?}"));
    }
    let f = |v: f32| format!("{v:.3}");
    let cap = sites::moss_cap(kits.get("moss").ok_or("moss")?).ok_or("no moss top-cap")?;
    println!("pub const ROCK_TOPS: &[RockTop] = &[");
    for key in ROCKS {
        let piece = worldgen_rocks::PIECES
            .iter()
            .find(|p| p.key == key)
            .ok_or(key)?;
        let release = piece.kit.release();
        let kit = kits.get(release).ok_or(release)?;
        let surface = Surface::of(kit, key)?;
        for site in sites::rock_tops(&surface, cap, sites::float_tolerance(release)) {
            println!(
                "    top(\"{key}\", [{}, {}, {}], [{}, {}, {}], {}, {}),",
                f(site.centre.x),
                f(site.centre.y),
                f(site.centre.z),
                f(site.normal.x),
                f(site.normal.y),
                f(site.normal.z),
                f(site.scale),
                f(site.turn)
            );
        }
    }
    println!("];");
    Ok(())
}
