//! Generation cost of a world chunk by semantic resource (#38).
//!
//! ```sh
//! cargo run --release -p worldgen-core --example chunk_stages
//! cargo run --release -p worldgen-core --example chunk_stages -- --seed canyon --repeats 5
//! cargo run --release -p worldgen-core --example chunk_stages -- --centre 289,-464
//! ```
//!
//! For every chunk of the browser's 7 × 7 ring (`worldgen-runtime`'s world
//! profile: 64 m chunks at resolution 32 within one chunk, 16 within two, 8
//! beyond) it times the whole `generate_chunk` and, separately, the two
//! stages it composes besides the ground pass: scenery placement
//! (`generate_instances`) and overhang meshes (`generate_overhang_mesh`).
//! The ground pass (heights, normals, colours, climate and water from the
//! same samples) is the remainder. It prints one JSON object with per-band
//! medians, shares and counts. Timings are a development diagnostic on one
//! thread, not a hardware-independent budget; the counts are deterministic.

use std::{env, time::Instant};

use worldgen_core::{
    ChunkConfig, ChunkCoord, TerrainSurface, WorldConfig, generate_chunk, generate_instances,
    generate_overhang_mesh,
};

const CHUNK_SIZE: f32 = 64.0;
/// (max Chebyshev distance, resolution) of the world profile's bands.
const BANDS: [(u32, u32); 3] = [(1, 32), (2, 16), (u32::MAX, 8)];
const RADIUS: i32 = 3;

#[derive(Default)]
struct Band {
    chunks: usize,
    total_ms: Vec<f64>,
    scenery_ms: Vec<f64>,
    overhang_ms: Vec<f64>,
    vertices: usize,
    instances: usize,
    overhang_triangles: usize,
}

fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted.get(sorted.len() / 2).copied().unwrap_or(0.0)
}

fn timed<T>(call: impl FnOnce() -> T) -> (T, f64) {
    let started = Instant::now();
    let value = call();
    (value, started.elapsed().as_secs_f64() * 1000.0)
}

fn main() {
    let mut seed = String::from("green hills");
    let mut repeats = 3;
    // The ring round the chunk holding this world point (a village, #263).
    let mut centre = [0i32; 2];
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--seed" => seed = args.next().expect("--seed needs a value"),
            "--repeats" => {
                repeats = args
                    .next()
                    .and_then(|value| value.parse().ok())
                    .expect("--repeats needs a number")
            }
            "--centre" => {
                let text = args.next().expect("--centre needs X,Z");
                let values: Vec<f32> = text.split(',').map(|v| v.trim().parse().unwrap()).collect();
                centre = [0, 1].map(|k| ((values[k] + 32.0) / 64.0).floor() as i32);
            }
            other => panic!("unknown argument {other}"),
        }
    }
    let world = WorldConfig::from_seed_text(&seed);
    let surface = TerrainSurface::new(world);
    let mut bands: Vec<Band> = BANDS.iter().map(|_| Band::default()).collect();

    for z in -RADIUS..=RADIUS {
        for x in -RADIUS..=RADIUS {
            let distance = x.unsigned_abs().max(z.unsigned_abs());
            let index = BANDS
                .iter()
                .position(|(max, _)| distance <= *max)
                .expect("last band is unbounded");
            let config = ChunkConfig::new(CHUNK_SIZE, BANDS[index].1).expect("valid config");
            let coord = ChunkCoord::new(centre[0] + x, centre[1] + z);
            let band = &mut bands[index];
            band.chunks += 1;
            for repeat in 0..repeats {
                let (chunk, total) =
                    timed(|| generate_chunk(world, coord, config).expect("valid chunk"));
                let ((trees, shrubs, rocks), scenery) =
                    timed(|| generate_instances(coord, config, &surface));
                let ((_, overhang_indices), overhang) =
                    timed(|| generate_overhang_mesh(coord, config, &surface));
                band.total_ms.push(total);
                band.scenery_ms.push(scenery);
                band.overhang_ms.push(overhang);
                if repeat == 0 {
                    band.vertices += chunk.positions.len() / 3;
                    band.instances += trees.len() + shrubs.len() + rocks.len();
                    band.overhang_triangles += overhang_indices.len() / 3;
                }
            }
        }
    }

    let rows: Vec<String> = bands
        .iter()
        .zip(BANDS)
        .map(|(band, (_, resolution))| {
            let total = median(&band.total_ms);
            let scenery = median(&band.scenery_ms);
            let overhang = median(&band.overhang_ms);
            let ground = (total - scenery - overhang).max(0.0);
            let share = |part: f64| if total > 0.0 { part / total } else { 0.0 };
            format!(
                concat!(
                    "{{\"resolution\":{},\"chunks\":{},\"medianMs\":{{\"total\":{:.3},",
                    "\"ground\":{:.3},\"scenery\":{:.3},\"overhang\":{:.3}}},",
                    "\"share\":{{\"ground\":{:.3},\"scenery\":{:.3},\"overhang\":{:.3}}},",
                    "\"vertices\":{},\"sceneryInstances\":{},\"overhangTriangles\":{}}}"
                ),
                resolution,
                band.chunks,
                total,
                ground,
                scenery,
                overhang,
                share(ground),
                share(scenery),
                share(overhang),
                band.vertices,
                band.instances,
                band.overhang_triangles,
            )
        })
        .collect();
    println!(
        "{{\"seed\":\"{}\",\"repeats\":{},\"bands\":[{}]}}",
        seed.replace(['"', '\\'], ""),
        repeats,
        rows.join(",")
    );
}
