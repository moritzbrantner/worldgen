//! The grass field's coverage by kind of ground (#168), over the chunks around the origin of a
//! seed's world at a lattice resolution, as the viewers build it (`grass_cover` with the crowns'
//! shade and the ground's wetness):
//!
//!     cargo run --release -p worldgen-scene --example grass_coverage -- [SEED] [RADIUS] [RESOLUTION]
//!
//! Defaults: `green hills`, chunks −6..=6 on both axes (832 m square), resolution 32 (2 m, the
//! nearest ring's). Per kind: its lattice vertices, their mean coverage (the species' sum,
//! at most 1), the shares at a sward (≥ 0.85) and bare (≤ 0.15), its mean bloom
//! (`worldgen_meadow::bloom`), the share in full bloom (> 0.9) and the mean mown lawn (#255).
//! The crowns shade by the fit the fetched forest kits declare (#205). Evidence, not a gate.

use std::collections::BTreeMap;

use worldgen_core::{ChunkConfig, ChunkCoord, WorldConfig, generate_chunk};
use worldgen_meadow::{
    Source, bloom,
    field::{FieldSpecies, grass_cover},
};

/// The plants' fit the fetched forest kits declare (`apps/web-three/scripts/fetch-*.sh`), read
/// as the native viewer reads it; without them the example stops, naming the fetch script.
fn fetched_fit() -> worldgen_forest::PlantFit {
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/web-three/public/kits");
    let (kits, _) =
        worldgen_scene::kits::Kits::dir(&root, [worldgen_scene::kits::KitLayer::Forest]);
    worldgen_scene::forest::plant_fit(&kits).unwrap_or_else(|errors| {
        for error in errors {
            eprintln!("error: kits: {error}");
        }
        std::process::exit(1)
    })
}

#[derive(Default)]
struct Kind {
    vertices: usize,
    sum: f64,
    sward: usize,
    bare: usize,
    bloom: f64,
    lawn: f64,
    blooming: usize,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let seed = args.first().map_or("green hills", String::as_str);
    let radius: i32 = args.get(1).and_then(|a| a.parse().ok()).unwrap_or(6);
    let resolution: u32 = args.get(2).and_then(|a| a.parse().ok()).unwrap_or(32);
    let world = WorldConfig::from_seed_text(seed);
    let fit = fetched_fit();
    let config = ChunkConfig::new(64.0, resolution).expect("a chunk config");
    let mut kinds: BTreeMap<&str, Kind> = BTreeMap::new();
    for cz in -radius..=radius {
        for cx in -radius..=radius {
            let chunk = generate_chunk(world, ChunkCoord::new(cx, cz), config).expect("a chunk");
            let clearings: Vec<[f32; 5]> =
                chunk.buildings.iter().map(|b| b.grass_clearing()).collect();
            let shade = worldgen_forest::shade(
                &chunk.positions,
                config.size,
                resolution,
                &worldgen_forest::plants(&chunk.trees, &[]),
                &fit,
            );
            let source = Source {
                coord: [cx, cz],
                size: config.size,
                resolution,
                positions: &chunk.positions,
                normals: &chunk.normals,
                biomes: &chunk.biomes,
                moistures: &chunk.moistures,
                water_depths: &chunk.water_depths,
                wetness: &chunk.wetness,
                shade: &shade,
                clearings: &clearings,
                tended: &chunk.tended,
                flowers: &chunk.flowers,
                bare: &chunk.bare,
            };
            for (vertex, cover) in grass_cover(&source).iter().enumerate() {
                if chunk.water_depths[vertex] > 0.0 {
                    continue;
                }
                let total = (cover.iter().map(|&c| f32::from(c)).sum::<f32>() / 255.0).min(1.0);
                let upright = chunk.normals[vertex * 3 + 1];
                let height = chunk.positions[vertex * 3 + 1];
                let (biome, moisture) = (chunk.biomes[vertex], chunk.moistures[vertex]);
                let (wet, shade) = (chunk.wetness[vertex], shade[vertex]);
                let flat = upright >= 0.95;
                let blooms = bloom(&source, vertex);
                let lawn = f32::from(cover[FieldSpecies::Lawn as usize]) / 255.0;
                let tended = chunk.tended.get(vertex).copied().unwrap_or(0);
                let mut add = |name| {
                    let kind = kinds.entry(name).or_default();
                    kind.vertices += 1;
                    kind.sum += f64::from(total);
                    kind.sward += usize::from(total >= 0.85);
                    kind.bare += usize::from(total <= 0.15);
                    kind.bloom += f64::from(blooms);
                    kind.blooming += usize::from(blooms > 0.9);
                    kind.lawn += f64::from(lawn);
                };
                add("all dry ground");
                match biome {
                    0 if flat && shade < 0.05 && moisture > -0.1 => add("open meadow, moist"),
                    0 if flat && shade < 0.05 => add("open meadow, dry"),
                    1 if shade < 0.05 => add("forest floor, open"),
                    1 if shade < 0.5 => add("forest floor, light crowns"),
                    1 => add("forest floor, dense crowns"),
                    2 => add("drylands"),
                    3 => add("alpine"),
                    4 => add("tundra"),
                    _ => {}
                }
                if upright < 0.86 {
                    add("steep (over 31°)");
                }
                if wet > 0.5 {
                    add("wet margin by water");
                }
                if height > 8.0 {
                    add("rock (above 8 m)");
                }
                // The gardens round the houses (#255), beyond their clearings.
                let [x, z] = [0, 2].map(|k| chunk.positions[vertex * 3 + k]);
                match tended {
                    _ if source.cleared(x, z) => {}
                    0 => {}
                    255 => add("garden, tended in full"),
                    _ => add("garden's edge"),
                }
            }
        }
    }
    println!("{seed}: chunks -{radius}..={radius}, resolution {resolution}");
    println!(
        "{:<28} {:>8} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6}",
        "ground", "vertices", "mean", "sward", "bare", "bloom", "full", "lawn"
    );
    for (name, kind) in &kinds {
        let n = kind.vertices as f64;
        println!(
            "{name:<28} {:>8} {:>6.2} {:>5.0}% {:>5.0}% {:>6.2} {:>5.0}% {:>6.2}",
            kind.vertices,
            kind.sum / n,
            100.0 * kind.sward as f64 / n,
            100.0 * kind.bare as f64 / n,
            kind.bloom / n,
            100.0 * kind.blooming as f64 / n,
            kind.lawn / n,
        );
    }
}
