//! Debug views and costs of the regional context (#180).
//!
//! `cargo run --release -p worldgen-core --example region_views -- OUT_DIR [SEED…]`
//! writes `OUT_DIR/region-<seed>.png` per seed (default: three representative
//! seeds) and prints JSON. Each image has four panels over the same
//! 7.7 km square, sampled through the canonical final-surface sampler of the
//! opt-in regional profile:
//!
//! 1. the final surface, hillshaded from its normals and tinted by height;
//! 2. rock hardness (dark soft, light hard) of the exposed stratum;
//! 3. strata: alternating bands per stratum index;
//! 4. fracture strike as hue, with the region tiles' borders in white.
//!
//! The JSON reports, per seed: tile generation time and size, resident
//! bytes and their bound, whether shuffled requests through a one-tile
//! residency (constant eviction and re-entry) give bit-identical samples, and
//! the near-chunk generation cost of the seed demo and the regional profile
//! (cold context, then warm). Timings are a development diagnostic.

use std::{hint::black_box, path::PathBuf, time::Instant};

use worldgen_core::{
    ChunkConfig, ChunkCoord, RegionContext, RegionSettings, TerrainSurface, WorldConfig,
};

#[path = "support/png.rs"]
mod png;

const PANEL: usize = 384;
const METRES_PER_PIXEL: f32 = 20.0;
const SEEDS: [&str; 3] = ["green hills", "same seed", "moor"];

fn main() {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().unwrap_or_else(|| {
        eprintln!("usage: region_views OUT_DIR [SEED…]");
        std::process::exit(2)
    }));
    let mut seeds: Vec<String> = args.collect();
    if seeds.is_empty() {
        seeds = SEEDS.map(String::from).to_vec();
    }
    std::fs::create_dir_all(&out).expect("output directory");
    let settings = RegionSettings::default();
    let mut reports = Vec::new();
    for seed in &seeds {
        let world = WorldConfig::from_seed_text(seed);
        let surface = TerrainSurface::new(world)
            .regional(settings)
            .expect("default settings are valid");
        let (image, range) = views(&surface, &settings);
        let path = out.join(format!("region-{}.png", seed.replace(' ', "-")));
        png::write_png(&path, PANEL * 4, PANEL, &image).expect("write png");
        let context = surface.region_context().expect("regional profile");
        let view_stats = context.stats();

        // Tile generation cost on a fresh context.
        let fresh = TerrainSurface::new(world).regional(settings).unwrap();
        let context_fresh = fresh.region_context().unwrap();
        let tiles = 6;
        let started = Instant::now();
        for index in 0..tiles {
            black_box(context_fresh.tile(worldgen_core::RegionId([index, -index])));
        }
        let tile_ms = started.elapsed().as_secs_f64() * 1e3 / f64::from(tiles);

        // Shuffled requests through one resident tile against a warm context.
        let tight = TerrainSurface::new(world)
            .regional(RegionSettings {
                resident_tiles: 1,
                ..settings
            })
            .unwrap();
        let points: Vec<[f32; 2]> = (0..4_000)
            .map(|index| {
                let t = index as f32;
                [
                    (t * 977.3) % 9_000.0 - 4_500.0,
                    (t * 613.1) % 9_000.0 - 4_500.0,
                ]
            })
            .collect();
        let identical = points
            .iter()
            .rev()
            .all(|&[x, z]| tight.height(x, z).to_bits() == surface.height(x, z).to_bits());
        let tight_stats = tight.region_context().unwrap().stats();

        let near = |surface: &TerrainSurface| {
            let started = Instant::now();
            for index in 0..4 {
                black_box(
                    surface
                        .generate_chunk(ChunkCoord::new(index - 2, 1), ChunkConfig::DEMO)
                        .unwrap(),
                );
            }
            started.elapsed().as_secs_f64() * 1e3 / 4.0
        };
        let demo_ms = near(&TerrainSurface::new(world));
        let cold = TerrainSurface::new(world).regional(settings).unwrap();
        let cold_ms = near(&cold);
        let warm_ms = near(&cold);

        let identity = surface.region(100.0, 100.0).unwrap();
        reports.push(format!(
            concat!(
                "{{\"seed\":{:?},\"image\":{:?},\"fingerprint\":\"{:#018x}\",",
                "\"tileMs\":{:.3},\"tileBytes\":{},\"tileNodes\":{},",
                "\"residentBoundBytes\":{},\"viewStats\":{},",
                "\"shuffledOneTileIdentical\":{},\"oneTileStats\":{},",
                "\"nearChunkMs\":{{\"seedDemo\":{:.2},\"regionalCold\":{:.2},\"regionalWarm\":{:.2}}},",
                "\"heightRange\":[{:.1},{:.1}],\"sampleAt100\":{}}}"
            ),
            seed,
            path.display().to_string(),
            context.fingerprint(),
            tile_ms,
            settings.tile_bytes(),
            settings.tile_side().pow(2),
            settings.resident_bytes_bound(),
            serde_json::to_string(&view_stats).unwrap(),
            identical,
            serde_json::to_string(&tight_stats).unwrap(),
            demo_ms,
            cold_ms,
            warm_ms,
            range[0],
            range[1],
            serde_json::to_string(&identity).unwrap(),
        ));
    }
    println!("[{}]", reports.join(",\n"));
}

fn views(surface: &TerrainSurface, settings: &RegionSettings) -> (Vec<u8>, [f32; 2]) {
    let context: &RegionContext = surface.region_context().unwrap();
    let mut rgb = vec![0u8; PANEL * 4 * PANEL * 3];
    let half = PANEL as f32 * METRES_PER_PIXEL * 0.5;
    let tile = settings.tile_size();
    let light = normalize([-0.6, 0.7, -0.4]);
    let mut range = [f32::MAX, f32::MIN];
    for row in 0..PANEL {
        for column in 0..PANEL {
            let x = column as f32 * METRES_PER_PIXEL - half;
            let z = row as f32 * METRES_PER_PIXEL - half;
            let height = surface.height(x, z);
            // Hillshade with the usual 3x vertical exaggeration of relief maps.
            let [nx, ny, nz] = surface.gradient(x, z).normal;
            let normal = normalize([nx * 3.0, ny, nz * 3.0]);
            range = [range[0].min(height), range[1].max(height)];
            let region = surface.region(x, z).unwrap();
            let shade = dot(normal, light).max(0.0) * 0.8 + 0.2;
            let t =
                ((height - context.floor_level()) / (settings.ridge_height * 1.1)).clamp(0.0, 1.0);
            let tint = mix([0.32, 0.45, 0.26], [0.72, 0.66, 0.58], t);
            let border = [x, z]
                .iter()
                .any(|value| value.rem_euclid(tile) < METRES_PER_PIXEL);
            let band = if region.stratum.rem_euclid(2) == 0 {
                0.85
            } else {
                0.45
            };
            let strata = mix([0.55, 0.42, 0.3], [0.9, 0.85, 0.7], region.hardness);
            let panels = [
                tint.map(|c| c * shade),
                [region.hardness; 3],
                strata.map(|c| c * band * (0.6 + 0.4 * shade)),
                if border {
                    [1.0; 3]
                } else {
                    hue(region.fracture.rem_euclid(std::f32::consts::PI) / std::f32::consts::PI)
                        .map(|c| c * (0.5 + 0.5 * shade))
                },
            ];
            for (panel, colour) in panels.iter().enumerate() {
                let index = (row * PANEL * 4 + panel * PANEL + column) * 3;
                for lane in 0..3 {
                    rgb[index + lane] = (colour[lane].clamp(0.0, 1.0) * 255.0) as u8;
                }
            }
        }
    }
    (rgb, range)
}

fn hue(h: f32) -> [f32; 3] {
    [0.0, 1.0 / 3.0, 2.0 / 3.0]
        .map(|offset| 0.5 + 0.5 * (std::f32::consts::TAU * (h + offset)).cos())
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let length = dot(v, v).sqrt();
    v.map(|c| c / length)
}
