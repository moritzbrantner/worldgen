//! A map of the areas ([`worldgen_core::AreaId`]) over the biomes they are computed from, one PNG
//! per seed, and how often each kind occurs:
//!
//!     cargo run --release -p worldgen-core --example area_map -- OUT_DIR [SEED ...]

#[path = "support/png.rs"]
mod png;

use std::{collections::BTreeMap, path::PathBuf};

use worldgen_core::{AreaId, AreaKind, Biome, TerrainSurface, WorldConfig};

/// The map's side (m), its side in pixels, and the grid of areas the shares are counted over.
const SIDE: f32 = 16_000.0;
const PIXELS: usize = 800;
const GRID: i32 = 12;

fn main() -> std::io::Result<()> {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().expect("an output directory"));
    std::fs::create_dir_all(&out)?;
    let mut seeds: Vec<String> = args.collect();
    if seeds.is_empty() {
        seeds = ["green hills", "other"].map(str::to_owned).to_vec();
    }
    for seed in seeds {
        let surface = TerrainSurface::new(WorldConfig::from_seed_text(&seed));
        let mut shares: BTreeMap<AreaKind, usize> = BTreeMap::new();
        for q in -GRID..=GRID {
            for r in -GRID..=GRID {
                *shares
                    .entry(surface.area_kind(AreaId { q, r }))
                    .or_default() += 1;
            }
        }
        println!("{seed}: {shares:?}");
        for kind in AreaKind::ALL {
            let nearest = (-GRID..=GRID)
                .flat_map(|q| (-GRID..=GRID).map(move |r| AreaId { q, r }))
                .filter(|area| surface.area_kind(*area) == kind)
                .map(AreaId::centre)
                .min_by(|a, b| a[0].hypot(a[1]).total_cmp(&b[0].hypot(b[1])));
            println!("  nearest {kind:?}: {nearest:.0?}");
        }
        let mut kinds: BTreeMap<AreaId, AreaKind> = BTreeMap::new();
        let mut rgb = Vec::with_capacity(PIXELS * PIXELS * 3);
        let step = SIDE / PIXELS as f32;
        for row in 0..PIXELS {
            for column in 0..PIXELS {
                let [x, z] = [column, row].map(|p| (p as f32 + 0.5) * step - SIDE / 2.0);
                let area = AreaId::at(x, z);
                let kind = *kinds.entry(area).or_insert_with(|| surface.area_kind(area));
                let base: [f32; 3] = match kind {
                    AreaKind::RiverValley => [86.0, 156.0, 196.0],
                    AreaKind::LowlandBroadleaf => [122.0, 178.0, 84.0],
                    AreaKind::UplandConifer => [120.0, 128.0, 158.0],
                    AreaKind::DryPine => [214.0, 178.0, 96.0],
                };
                let shade = match surface.biome_at(x, z) {
                    Biome::Forest => 0.78,
                    Biome::Plains => 1.0,
                    Biome::Drylands => 1.12,
                    Biome::Alpine => 0.68,
                    Biome::Tundra => 0.9,
                };
                let edge = [[step, 0.0], [0.0, step]]
                    .iter()
                    .any(|[u, v]| AreaId::at(x + u * 1.5, z + v * 1.5) != area);
                let river = (surface.river_axis_x(z) - x).abs() < 30.0;
                rgb.extend(base.map(|c| match (river, edge) {
                    (true, _) => 30,
                    (_, true) => 245,
                    _ => (c * shade).min(255.0) as u8,
                }));
            }
        }
        let path = out.join(format!("areas-{}.png", seed.replace(' ', "-")));
        png::write_png(&path, PIXELS, PIXELS, &rgb)?;
        println!("{}", path.display());
    }
    Ok(())
}
