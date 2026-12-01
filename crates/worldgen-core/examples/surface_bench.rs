//! Repeated-sampling benchmark for the final-surface sampler (#86).
//!
//! `cargo run --release -p worldgen-core --example surface_bench` prints JSON:
//! the cost per call of each sampler entry point, the demo chunk's generation
//! time, how far the triangulated mesh departs from the field between lattice
//! points, and how many demo-chunk normals the sampler corrected.
//! Timings are a development diagnostic, not a hardware-independent budget.

use std::{hint::black_box, time::Instant};

use worldgen_core::{
    ChunkConfig, ChunkCoord, GRADIENT_EPSILON, TerrainSurface, WorldConfig, generate_chunk,
};

const GRID: i32 = 256;
const SPACING: f32 = 0.93;

fn nanoseconds_per_call(mut call: impl FnMut(f32, f32) -> f32) -> f64 {
    let start = Instant::now();
    let mut sink = 0.0;
    for row in 0..GRID {
        for column in 0..GRID {
            sink += call(
                (column - GRID / 2) as f32 * SPACING,
                (row - GRID / 2) as f32 * SPACING,
            );
        }
    }
    black_box(sink);
    start.elapsed().as_secs_f64() * 1e9 / f64::from(GRID * GRID)
}

fn main() {
    let world = WorldConfig::from_seed_text("same seed");
    let surface = TerrainSurface::new(world);
    let demo = ChunkConfig::DEMO;

    let height = nanoseconds_per_call(|x, z| surface.height(x, z));
    let natural = nanoseconds_per_call(|x, z| surface.natural_height(x, z));
    let sample = nanoseconds_per_call(|x, z| surface.sample(x, z).height);
    let gradient = nanoseconds_per_call(|x, z| surface.gradient(x, z).slope);
    let mesh = nanoseconds_per_call(|x, z| surface.mesh_height(demo, x, z));

    let chunks = 8;
    let start = Instant::now();
    for index in 0..chunks {
        black_box(generate_chunk(world, ChunkCoord::new(index - 4, -1), demo).unwrap());
    }
    let chunk_ms = start.elapsed().as_secs_f64() * 1e3 / f64::from(chunks);

    // Largest mesh-vs-field difference per resolution, split by where the
    // field has steps: carved banks (cells touching water) and biome borders
    // (the height formula switches per biome); "smooth" is everything else.
    let mut mesh_error = Vec::new();
    for resolution in [32, 128, 256] {
        let config = ChunkConfig::new(demo.size, resolution).unwrap();
        let step = demo.size / resolution as f32;
        let (mut smooth, mut biome_edge, mut water) = (0.0_f32, 0.0_f32, 0.0_f32);
        for row in 0..400 {
            for column in 0..400 {
                let (x, z) = (column as f32 * 0.6 - 120.0, row as f32 * 0.6 - 120.0);
                let error = (surface.mesh_height(config, x, z) - surface.height(x, z)).abs();
                let around = [
                    (0.0, 0.0),
                    (step, 0.0),
                    (-step, 0.0),
                    (0.0, step),
                    (0.0, -step),
                ]
                .map(|(dx, dz)| surface.sample(x + dx, z + dz));
                let worst = if around.iter().any(|sample| sample.water.is_wet()) {
                    &mut water
                } else if around.iter().any(|sample| sample.biome != around[0].biome) {
                    &mut biome_edge
                } else {
                    &mut smooth
                };
                *worst = worst.max(error);
            }
        }
        mesh_error.push(format!(
            "\"{resolution}\": {{\"smooth\": {smooth:.4}, \"biomeEdge\": {biome_edge:.4}, \"water\": {water:.4}}}"
        ));
    }

    // Demo-chunk normals that differ from the old pre-carve normals.
    let chunk = generate_chunk(world, ChunkCoord::ORIGIN, demo).unwrap();
    let epsilon = GRADIENT_EPSILON;
    let corrected = chunk
        .positions
        .as_chunks::<3>()
        .0
        .iter()
        .zip(chunk.normals.as_chunks::<3>().0)
        .filter(|(position, normal)| {
            let (x, z) = (position[0], position[2]);
            let gradient_x = (surface.natural_height(x + epsilon, z)
                - surface.natural_height(x - epsilon, z))
                / (2.0 * epsilon);
            let gradient_z = (surface.natural_height(x, z + epsilon)
                - surface.natural_height(x, z - epsilon))
                / (2.0 * epsilon);
            let length = (gradient_x * gradient_x + 1.0 + gradient_z * gradient_z).sqrt();
            normal[0] != -gradient_x / length || normal[2] != -gradient_z / length
        })
        .count();

    println!(
        "{{\"nsPerCall\": {{\"naturalHeight\": {natural:.0}, \"height\": {height:.0}, \"sample\": {sample:.0}, \"gradient\": {gradient:.0}, \"meshHeight\": {mesh:.0}}}, \"demoChunkMs\": {chunk_ms:.1}, \"maxMeshFieldError\": {{{}}}, \"demoChunkCorrectedNormals\": {corrected}, \"demoChunkVertices\": {}}}",
        mesh_error.join(", "),
        chunk.positions.len() / 3
    );
}
