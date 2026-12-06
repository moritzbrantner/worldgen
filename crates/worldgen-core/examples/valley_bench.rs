//! CPU benchmark for the geological valley's source-density tiers.
//!
//! ```sh
//! cargo run --release -p worldgen-core --example valley_bench -- 10m
//! cargo run --release -p worldgen-core --example valley_bench -- 1m --threads 1 --seed canyon
//! ```
//!
//! Generates every chunk of the bounded benchmark scene at the tier's detail
//! resolution (plus its collision heightfield), counts the source triangles
//! and prints one JSON object. Meshes are dropped as soon as they are counted,
//! so the 100M tier never needs to be resident at once.

use std::{
    env,
    sync::atomic::{AtomicUsize, Ordering},
    thread,
    time::Instant,
};

use worldgen_core::{
    ChunkConfig, TerrainSurface, ValleyDensityTier, WorldConfig, generate_valley_detail,
    valley_scene_coords,
};

struct ChunkResult {
    detail_triangles: u64,
    detail_vertices: u64,
    collision_triangles: u64,
    checksum: u64,
    detail_ms: f64,
    collision_ms: f64,
}

fn main() {
    let mut tier = ValleyDensityTier::OneMillion;
    let mut threads = thread::available_parallelism().map_or(1, usize::from);
    let mut seed = String::from("geological valley");
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--threads" => {
                threads = args
                    .next()
                    .and_then(|value| value.parse().ok())
                    .filter(|&value| value > 0)
                    .unwrap_or_else(|| usage("--threads needs a positive integer"));
            }
            "--seed" => seed = args.next().unwrap_or_else(|| usage("--seed needs a value")),
            name => {
                tier = ValleyDensityTier::from_name(name)
                    .unwrap_or_else(|| usage(&format!("unknown tier {name}")));
            }
        }
    }

    let world = WorldConfig::from_seed_text(&seed);
    let coords = valley_scene_coords();
    let detail = ChunkConfig::new(ChunkConfig::DEMO.size, tier.detail_resolution())
        .expect("tier detail config is valid");
    let surface = TerrainSurface::new(world).geological_valley();
    let surface = &surface;
    let next = AtomicUsize::new(0);
    let started = Instant::now();
    let mut results: Vec<(usize, ChunkResult)> = thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(&coord) = coords.get(index) else {
                            break done;
                        };
                        let collision_started = Instant::now();
                        let collision = surface
                            .generate_chunk(coord, ChunkConfig::DEMO)
                            .expect("demo config is valid");
                        let collision_ms = collision_started.elapsed().as_secs_f64() * 1000.0;
                        let detail_started = Instant::now();
                        let mesh = generate_valley_detail(world, coord, detail)
                            .expect("tier config is valid");
                        let detail_ms = detail_started.elapsed().as_secs_f64() * 1000.0;
                        done.push((
                            index,
                            ChunkResult {
                                detail_triangles: mesh.triangle_count() as u64,
                                detail_vertices: mesh.vertex_count() as u64,
                                collision_triangles: (collision.indices.len() / 3) as u64,
                                checksum: checksum(&mesh.positions),
                                detail_ms,
                                collision_ms,
                            },
                        ));
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().expect("worker panicked"))
            .collect()
    });
    let total_ms = started.elapsed().as_secs_f64() * 1000.0;
    results.sort_by_key(|(index, _)| *index);

    let sum = |field: fn(&ChunkResult) -> u64| results.iter().map(|(_, r)| field(r)).sum::<u64>();
    let source_triangles = sum(|r| r.detail_triangles);
    let scene_checksum = results
        .iter()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, (_, r)| {
            (hash ^ r.checksum).wrapping_mul(0x0000_0100_0000_01b3)
        });
    let detail = timing(results.iter().map(|(_, r)| r.detail_ms).collect());
    let collision = timing(results.iter().map(|(_, r)| r.collision_ms).collect());

    println!(
        concat!(
            "{{\"source\":\"geologicalValley\",\"tier\":\"{}\",\"seed\":\"{}\",",
            "\"chunks\":{},\"chunkSize\":{},\"detailResolution\":{},",
            "\"nominalSourceTriangles\":{},\"expectedSourceTriangles\":{},",
            "\"sourceTriangles\":{},\"sourceVertices\":{},\"collisionTriangles\":{},",
            "\"threads\":{},\"wallMs\":{:.1},",
            "\"detailChunkMs\":{},\"collisionChunkMs\":{},",
            "\"positionChecksum\":\"{:016x}\"}}"
        ),
        tier.name(),
        seed.replace(['"', '\\'], ""),
        results.len(),
        ChunkConfig::DEMO.size,
        tier.detail_resolution(),
        tier.nominal_triangles(),
        tier.source_triangles(),
        source_triangles,
        sum(|r| r.detail_vertices),
        sum(|r| r.collision_triangles),
        threads,
        total_ms,
        detail,
        collision,
        scene_checksum,
    );
    assert_eq!(source_triangles, tier.source_triangles());
}

/// Per-chunk CPU time summary (milliseconds) as a JSON object.
fn timing(mut values: Vec<f64>) -> String {
    values.sort_by(f64::total_cmp);
    let percentile = |p: f64| values[((values.len() - 1) as f64 * p).round() as usize];
    format!(
        "{{\"total\":{:.1},\"median\":{:.2},\"p95\":{:.2},\"max\":{:.2}}}",
        values.iter().sum::<f64>(),
        percentile(0.5),
        percentile(0.95),
        percentile(1.0),
    )
}

fn checksum(values: &[f32]) -> u64 {
    values
        .iter()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, value| {
            (hash ^ u64::from(value.to_bits())).wrapping_mul(0x0000_0100_0000_01b3)
        })
}

fn usage(error: &str) -> ! {
    eprintln!("{error}\nusage: valley_bench [1m|10m|100m] [--threads N] [--seed TEXT]");
    std::process::exit(2);
}
