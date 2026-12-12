//! Cost of the page's map tiles (#195) against the chunks they map.
//!
//! ```sh
//! cargo run --release -p worldgen-core --example map_tiles
//! cargo run --release -p worldgen-core --example map_tiles -- --seed canyon --radius 4
//! ```
//!
//! For every chunk of a square around the origin (64 m chunks, the browser's
//! world profile) it times `TerrainSurface::map_tile` at [`MAP_TILE_PIXELS`]
//! and, for comparison, `generate_chunk` at the nearest band's resolution
//! (32). It prints one JSON object with medians and the 90th percentile, in
//! milliseconds on one thread: a development diagnostic, not a budget.

use std::{env, time::Instant};

use worldgen_core::{
    ChunkConfig, ChunkCoord, MAP_TILE_PIXELS, TerrainSurface, WorldConfig, generate_chunk,
};

const CHUNK_SIZE: f32 = 64.0;

fn percentile(values: &[f64], share: f64) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let index = ((sorted.len() as f64 - 1.0) * share).round() as usize;
    sorted.get(index).copied().unwrap_or(0.0)
}

fn timed<T>(call: impl FnOnce() -> T) -> (T, f64) {
    let started = Instant::now();
    let value = call();
    (value, started.elapsed().as_secs_f64() * 1000.0)
}

fn main() {
    let mut seed = String::from("green hills");
    let mut radius = 3;
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--seed" => seed = args.next().expect("--seed needs a value"),
            "--radius" => {
                radius = args
                    .next()
                    .and_then(|value| value.parse().ok())
                    .expect("--radius needs a number")
            }
            other => panic!("unknown argument {other}"),
        }
    }
    let world = WorldConfig::from_seed_text(&seed);
    let surface = TerrainSurface::new(world);
    let config = ChunkConfig::new(CHUNK_SIZE, 32).expect("valid config");
    let (mut tiles, mut chunks) = (Vec::new(), Vec::new());
    for z in -radius..=radius {
        for x in -radius..=radius {
            let coord = ChunkCoord::new(x, z);
            let (_, tile) = timed(|| surface.map_tile(coord, CHUNK_SIZE, MAP_TILE_PIXELS));
            let (_, chunk) = timed(|| generate_chunk(world, coord, config).expect("valid chunk"));
            tiles.push(tile);
            chunks.push(chunk);
        }
    }
    println!(
        concat!(
            "{{\"seed\":\"{}\",\"chunks\":{},\"pixels\":{},",
            "\"tileMs\":{{\"median\":{:.3},\"p90\":{:.3}}},",
            "\"chunk32Ms\":{{\"median\":{:.3},\"p90\":{:.3}}}}}"
        ),
        seed.replace(['"', '\\'], ""),
        tiles.len(),
        MAP_TILE_PIXELS,
        percentile(&tiles, 0.5),
        percentile(&tiles, 0.9),
        percentile(&chunks, 0.5),
        percentile(&chunks, 0.9),
    );
}
