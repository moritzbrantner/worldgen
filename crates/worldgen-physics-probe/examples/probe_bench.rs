//! Measures the probe's terrain against the former box columns and against Rapier's trimesh
//! colliders (the demo's terrain) over the same generated near field:
//! `cargo run --release -p worldgen-physics-probe --example probe_bench [out.json]`.
//!
//! Timings are wall-clock medians on the machine that runs it (advisory, never a gate); memory
//! is live heap bytes from a counting allocator; accuracy is against the drawn mesh.

#[path = "../tests/support/rapier_scene.rs"]
mod rapier_scene;

use std::{
    alloc::{GlobalAlloc, Layout, System},
    hint::black_box,
    sync::atomic::{AtomicUsize, Ordering},
    time::Instant,
};

use rapier_scene::RapierScene;
use rapier3d::prelude::*;
use serde_json::{Value, json};
use worldgen_core::{ChunkConfig, ChunkCoord, ChunkSnapshot, WorldConfig};
use worldgen_physics_probe::{
    CHARACTER_HALF_SEGMENT, CHARACTER_RADIUS, ChunkGeometry, PhysicsProbe, PreparedChunk,
    physics_engine::{
        BodyId,
        approximate::{
            Body as EngineBody, Config, Material, QueryFilter, QueryPose, RayCast, Shape,
            ShapeCast, Vector as V, World,
        },
    },
    reference,
};

struct Counting;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let live = LIVE.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
        PEAK.fetch_max(live, Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

const SEED: u64 = 42;
const RUNS: usize = 15;

fn chunk(x: i32, z: i32) -> ChunkSnapshot {
    worldgen_core::generate_chunk(
        WorldConfig::new(SEED),
        ChunkCoord { x, z },
        ChunkConfig::new(64.0, 32).unwrap(),
    )
    .unwrap()
}

fn ring(cx: i32, cz: i32) -> Vec<ChunkSnapshot> {
    (-1..=1)
        .flat_map(|dz| (-1..=1).map(move |dx| chunk(cx + dx, cz + dz)))
        .collect()
}

fn geometry(chunk: &ChunkSnapshot) -> ChunkGeometry<'_> {
    ChunkGeometry {
        chunk_x: chunk.coord.x,
        chunk_z: chunk.coord.z,
        resolution: chunk.config.resolution,
        positions: &chunk.positions,
        overhang_positions: &chunk.cave_positions,
        overhang_indices: &chunk.cave_indices,
    }
}

fn median(mut samples: Vec<f64>) -> f64 {
    samples.sort_by(f64::total_cmp);
    samples[samples.len() / 2]
}

fn percentile(mut samples: Vec<f64>, p: f64) -> f64 {
    samples.sort_by(f64::total_cmp);
    samples[((samples.len() - 1) as f64 * p).round() as usize]
}

/// Runs `f` `RUNS` times; returns the median milliseconds, the live bytes its last result
/// retains and the peak bytes above the starting point.
fn measure<T>(mut f: impl FnMut() -> T) -> (f64, usize, usize, T) {
    let mut times = Vec::new();
    let mut last = None;
    let mut retained = 0;
    let mut peak = 0;
    for _ in 0..RUNS {
        drop(last.take());
        let before = LIVE.load(Ordering::Relaxed);
        PEAK.store(before, Ordering::Relaxed);
        let start = Instant::now();
        let value = black_box(f());
        times.push(start.elapsed().as_secs_f64() * 1e3);
        retained = LIVE.load(Ordering::Relaxed).saturating_sub(before);
        peak = PEAK.load(Ordering::Relaxed).saturating_sub(before);
        last = Some(value);
    }
    (median(times), retained, peak, last.unwrap())
}

/// The former probe terrain: at most 8×8 fixed box columns per chunk, topped at the mean of
/// each column's four corner heights, 8 m deep.
fn box_columns(world: &mut World, chunk: &ChunkSnapshot) -> Vec<BodyId> {
    let resolution = chunk.config.resolution;
    let side = resolution as usize + 1;
    let vertex = |row: u32, column: u32| {
        let i = (row as usize * side + column as usize) * 3;
        [
            chunk.positions[i],
            chunk.positions[i + 1],
            chunk.positions[i + 2],
        ]
    };
    let stride = resolution.div_ceil(8).max(1);
    let mut ids = Vec::new();
    for row in (0..resolution).step_by(stride as usize) {
        let end_row = (row + stride).min(resolution);
        for column in (0..resolution).step_by(stride as usize) {
            let end_column = (column + stride).min(resolution);
            let corners = [
                vertex(row, column),
                vertex(row, end_column),
                vertex(end_row, column),
                vertex(end_row, end_column),
            ];
            let top = corners.iter().map(|c| c[1]).sum::<f32>() * 0.25;
            let (p00, p11) = (corners[0], corners[3]);
            let mut body = EngineBody::new(
                Shape::Box(V((p11[0] - p00[0]) * 0.5, 4.0, (p11[2] - p00[2]) * 0.5)),
                V((p00[0] + p11[0]) * 0.5, top - 4.0, (p00[2] + p11[2]) * 0.5),
                0.0,
            );
            body.rotation_locked = true;
            body.friction = 0.9;
            ids.push(world.add_body(body).unwrap());
        }
    }
    ids
}

fn engine_config() -> Config {
    Config {
        gravity: V(0.0, -24.0, 0.0),
        substeps: 2,
        velocity_iterations: 6,
        fixed_position_iterations: 1,
        sleep_speed: 0.15,
        sleep_seconds: 0.75,
        ..Config::default()
    }
}

fn probe_of(chunks: &[ChunkSnapshot]) -> PhysicsProbe {
    let mut probe = PhysicsProbe::new().unwrap();
    for chunk in chunks {
        probe.replace_chunk(geometry(chunk)).unwrap();
    }
    probe
}

/// Drawn mesh height at `(x, z)` (the chunk containing it).
fn drawn(chunks: &[ChunkSnapshot], x: f32, z: f32) -> f32 {
    let chunk = chunks
        .iter()
        .find(|c| {
            let (x0, z0) = (c.positions[0], c.positions[2]);
            (x0..x0 + 64.0).contains(&x) && (z0..z0 + 64.0).contains(&z)
        })
        .unwrap();
    let side = 33usize;
    let (x0, z0) = (chunk.positions[0], chunk.positions[2]);
    let (column, row) = (
        (((x - x0) / 2.0) as usize).min(31),
        (((z - z0) / 2.0) as usize).min(31),
    );
    let h = |r: usize, c: usize| chunk.positions[(r * side + c) * 3 + 1];
    worldgen_core::interpolate_cell(
        [
            h(row, column),
            h(row, column + 1),
            h(row + 1, column),
            h(row + 1, column + 1),
        ],
        (x - x0) / 2.0 - column as f32,
        (z - z0) / 2.0 - row as f32,
    )
}

fn sample_points(chunks: &[ChunkSnapshot]) -> Vec<(f32, f32)> {
    let x0 = chunks
        .iter()
        .map(|c| c.positions[0])
        .fold(f32::MAX, f32::min);
    let z0 = chunks
        .iter()
        .map(|c| c.positions[2])
        .fold(f32::MAX, f32::min);
    (0..100)
        .flat_map(|r| {
            (0..100).map(move |c| (x0 + 0.3 + c as f32 * 1.913, z0 + 0.7 + r as f32 * 1.907))
        })
        .collect()
}

fn main() {
    let out = std::env::args().nth(1);
    // The 3×3 near field around the first overhang west/north of the origin.
    let centre = (1..12)
        .flat_map(|d| (0..=d).map(move |k| (-d + k, -k)))
        .map(|(x, z)| chunk(x, z))
        .find(|c| !c.cave_indices.is_empty())
        .unwrap();
    let chunks = ring(centre.coord.x, centre.coord.z);
    let points = sample_points(&chunks);
    let overhang_points = points
        .iter()
        .filter(|&&(x, z)| {
            let (lo, hi) = centre.cave_positions.as_chunks::<3>().0.iter().fold(
                ([f32::MAX; 2], [f32::MIN; 2]),
                |(lo, hi), p| {
                    (
                        [lo[0].min(p[0]), lo[1].min(p[2])],
                        [hi[0].max(p[0]), hi[1].max(p[2])],
                    )
                },
            );
            (lo[0]..=hi[0]).contains(&x) && (lo[1]..=hi[1]).contains(&z)
        })
        .count();

    // Admission: preparation plus admitting 9 chunks into a fresh world.
    let (columns_ms, columns_bytes, columns_peak, columns_world) = measure(|| {
        let mut world = World::new(engine_config()).unwrap();
        let ids: usize = chunks
            .iter()
            .map(|c| box_columns(&mut world, c).len())
            .sum();
        (world, ids)
    });
    let (prepare_ms, prepare_bytes, prepare_peak, prepared) = measure(|| {
        chunks
            .iter()
            .map(|c| PreparedChunk::new(geometry(c)).unwrap())
            .collect::<Vec<_>>()
    });
    drop(prepared);
    let (shapes_ms, shapes_bytes, shapes_peak, probe) = measure(|| probe_of(&chunks));
    let (rapier_ms, rapier_bytes, rapier_peak, rapier) = measure(|| RapierScene::new(&chunks));

    // Vertical rays: time per ray and accuracy against the drawn mesh (overhang points aside).
    let ray_accuracy = |height: &dyn Fn(f32, f32) -> Option<f32>| {
        let mut worst = 0.0f32;
        let mut misses = 0;
        for &(x, z) in &points {
            match height(x, z) {
                Some(y) => {
                    let d = (y - drawn(&chunks, x, z)).abs();
                    if d < 5.0 {
                        worst = worst.max(d);
                    }
                }
                None => misses += 1,
            }
        }
        (worst, misses)
    };
    let columns_ray = |x: f32, z: f32| {
        columns_world
            .0
            .cast_ray_first(
                RayCast::new(V(x, 500.0, z), V(0.0, -1000.0, 0.0)),
                QueryFilter::default(),
            )
            .unwrap()
            .map(|hit| hit.point.1)
    };
    let shapes_ray = |x: f32, z: f32| {
        probe
            .ground_ray(x, z, 500.0, 1000.0)
            .unwrap()
            .map(|h| h.point[1])
    };
    let rapier_ray = |x: f32, z: f32| {
        rapier
            .ray([x, 500.0, z], [0.0, -1.0, 0.0], 1000.0)
            .map(|h| 500.0 - h.distance)
    };
    let per_ray = |f: &dyn Fn(f32, f32) -> Option<f32>| {
        let (ms, _, _, _) = measure(|| {
            points
                .iter()
                .map(|&(x, z)| f(x, z))
                .filter(Option::is_some)
                .count()
        });
        ms * 1e3 / points.len() as f64
    };
    let rays = json!({
        "points": points.len(),
        "overheadOverhangPoints": overhang_points,
        "boxColumns": { "microsPerRay": per_ray(&columns_ray), "worstDepartureFromDrawnMesh": ray_accuracy(&columns_ray).0, "misses": ray_accuracy(&columns_ray).1 },
        "preparedShapes": { "microsPerRay": per_ray(&shapes_ray), "worstDepartureFromDrawnMesh": ray_accuracy(&shapes_ray).0, "misses": ray_accuracy(&shapes_ray).1 },
        "rapierTrimesh": { "microsPerRay": per_ray(&rapier_ray), "worstDepartureFromDrawnMesh": ray_accuracy(&rapier_ray).0, "misses": ray_accuracy(&rapier_ray).1 },
    });

    // Capsule sweeps: down from 4 m above the drawn ground, 8 m.
    let sweep_points: Vec<_> = points.iter().step_by(4).copied().collect();
    let columns_sweep = |x: f32, z: f32| {
        let mut hits = Vec::new();
        columns_world
            .0
            .cast_shape(
                ShapeCast::new(
                    QueryPose::new(
                        Shape::capsule(CHARACTER_HALF_SEGMENT, CHARACTER_RADIUS),
                        V(x, drawn(&chunks, x, z) + 4.0, z),
                    ),
                    V(0.0, -8.0, 0.0),
                ),
                QueryFilter::default(),
                &mut hits,
            )
            .unwrap();
        hits.first().map(|h| h.fraction * 8.0)
    };
    let shapes_sweep = |x: f32, z: f32| {
        probe
            .capsule_sweep(
                V(x, drawn(&chunks, x, z) + 4.0, z),
                V(0.0, -8.0, 0.0),
                CHARACTER_HALF_SEGMENT,
                CHARACTER_RADIUS,
            )
            .unwrap()
            .map(|h| h.fraction * 8.0)
    };
    let rapier_sweep = |x: f32, z: f32| {
        rapier
            .capsule([x, drawn(&chunks, x, z) + 4.0, z], [0.0, -1.0, 0.0], 8.0)
            .map(|h| h.distance)
    };
    let sweep_stats = |f: &dyn Fn(f32, f32) -> Option<f32>| {
        let (ms, _, _, _) = measure(|| {
            sweep_points
                .iter()
                .map(|&(x, z)| f(x, z))
                .filter(Option::is_some)
                .count()
        });
        let mut worst = 0.0f32;
        for &(x, z) in &sweep_points {
            if let (Some(a), Some(b)) = (f(x, z), rapier_sweep(x, z))
                && b > 0.0
            {
                worst = worst.max((a - b).abs());
            }
        }
        json!({ "microsPerSweep": ms * 1e3 / sweep_points.len() as f64, "worstDifferenceFromRapier": worst })
    };
    let sweeps = json!({
        "sweeps": sweep_points.len(),
        "boxColumns": sweep_stats(&columns_sweep),
        "preparedShapes": sweep_stats(&shapes_sweep),
        "rapierTrimesh": sweep_stats(&rapier_sweep),
    });

    // Stepping the probe workload: 48 bodies and 4 walking characters, 600 steps.
    let focus = {
        let (x, z) = (centre.positions[0] + 40.0, centre.positions[2] + 20.0);
        [
            f64::from(x),
            f64::from(drawn(&chunks, x, z)) + 1.0,
            f64::from(z),
        ]
    };
    let mut stepping = probe_of(&chunks);
    stepping.recenter(focus).unwrap();
    let mut step_ms = Vec::new();
    let mut last = None;
    for _ in 0..600 {
        let start = Instant::now();
        last = Some(stepping.step().unwrap());
        step_ms.push(start.elapsed().as_secs_f64() * 1e3);
    }
    let columns_steps = bodies_only_step_times(&chunks, focus, true);
    let shapes_bodies_steps = bodies_only_step_times(&chunks, focus, false);
    let rapier_steps = rapier_step_times(&chunks, focus);
    let steps = json!({
        "steps": 600,
        "preparedShapes": { "meanMs": step_ms.iter().sum::<f64>() / 600.0, "p95Ms": percentile(step_ms.clone(), 0.95), "last": last },
        "boxColumnsBodiesOnly": { "meanMs": columns_steps.iter().sum::<f64>() / 600.0, "p95Ms": percentile(columns_steps, 0.95) },
        "preparedShapesBodiesOnly": { "meanMs": shapes_bodies_steps.iter().sum::<f64>() / 600.0, "p95Ms": percentile(shapes_bodies_steps, 0.95) },
        "rapier": { "meanMs": rapier_steps.iter().sum::<f64>() / 600.0, "p95Ms": percentile(rapier_steps, 0.95) },
    });

    let (reference_ms, _, _, reference_report) = measure(|| reference::run_reference().unwrap());
    let report = json!({
        "nearField": { "centre": [centre.coord.x, centre.coord.z], "chunks": 9, "resolution": 32, "chunkSize": 64.0 },
        "admission": {
            "boxColumns": { "medianMs": columns_ms, "retainedBytes": columns_bytes, "peakBytes": columns_peak, "fixedBodies": columns_world.1 },
            "preparation": { "medianMs": prepare_ms, "retainedBytes": prepare_bytes, "peakBytes": prepare_peak },
            "preparedShapes": { "medianMs": shapes_ms, "retainedBytes": shapes_bytes, "peakBytes": shapes_peak, "fixedBodies": probe.terrain_keys().len() },
            "rapierTrimesh": { "medianMs": rapier_ms, "retainedBytes": rapier_bytes, "peakBytes": rapier_peak, "colliders": rapier.kinds.len() },
        },
        "rays": rays,
        "capsuleSweeps": sweeps,
        "stepping": steps,
        "streaming": streaming(),
        "reference": { "medianMs": reference_ms, "report": reference_report },
    });
    let text = serde_json::to_string_pretty(&report).unwrap();
    match out {
        Some(path) => std::fs::write(path, &text).unwrap(),
        None => println!("{text}"),
    }
}

/// The same 48 bodies without characters, over the box columns (the old workload) or over the
/// prepared shapes admitted directly.
fn bodies_only_step_times(chunks: &[ChunkSnapshot], focus: [f64; 3], columns: bool) -> Vec<f64> {
    let mut world = World::new(engine_config()).unwrap();
    for chunk in chunks {
        if columns {
            box_columns(&mut world, chunk);
        } else {
            let prepared = PreparedChunk::new(geometry(chunk)).unwrap();
            world
                .add_prepared_heightfield(&prepared.heightfield, Material::default(), None)
                .unwrap();
            if let Some(mesh) = &prepared.overhang {
                world
                    .add_prepared_triangle_mesh(mesh, V::ZERO, Material::default(), None)
                    .unwrap();
            }
        }
    }
    add_engine_bodies(&mut world, focus);
    (0..600)
        .map(|_| {
            let start = Instant::now();
            world.step(1.0 / 60.0).unwrap();
            start.elapsed().as_secs_f64() * 1e3
        })
        .collect()
}

fn add_engine_bodies(world: &mut World, focus: [f64; 3]) {
    for offset in 0..48u32 {
        let (column, row) = ((offset % 8) as f32, (offset / 8) as f32);
        let sphere = offset % 2 == 1;
        let mut body = EngineBody::new(
            if sphere {
                Shape::Sphere(0.45)
            } else {
                Shape::Box(V(0.45, 0.45, 0.45))
            },
            V(
                focus[0] as f32 + (column - 3.5) * 1.35,
                focus[1] as f32 + 6.0 + (offset % 3) as f32 * 1.1,
                focus[2] as f32 + (row - 2.5) * 1.35,
            ),
            1.0,
        );
        body.friction = 0.7;
        body.restitution = 0.08;
        body.ccd = sphere;
        world.add_body(body).unwrap();
    }
}

/// The same bodies and four controller-driven characters in Rapier over the trimeshes.
fn rapier_step_times(chunks: &[ChunkSnapshot], focus: [f64; 3]) -> Vec<f64> {
    let mut scene = RapierScene::new(chunks);
    scene.world.gravity = Vector::new(0.0, -24.0, 0.0);
    scene.world.integration_parameters.dt = 1.0 / 60.0;
    for offset in 0..48u32 {
        let (column, row) = ((offset % 8) as f32, (offset / 8) as f32);
        let sphere = offset % 2 == 1;
        let body = scene.world.bodies.insert(
            RigidBodyBuilder::dynamic()
                .translation(Vector::new(
                    focus[0] as f32 + (column - 3.5) * 1.35,
                    focus[1] as f32 + 6.0 + (offset % 3) as f32 * 1.1,
                    focus[2] as f32 + (row - 2.5) * 1.35,
                ))
                .ccd_enabled(sphere),
        );
        let collider = if sphere {
            ColliderBuilder::ball(0.45)
        } else {
            ColliderBuilder::cuboid(0.45, 0.45, 0.45)
        };
        let world = &mut scene.world;
        world.colliders.insert_with_parent(
            collider.friction(0.7).restitution(0.08).build(),
            body,
            &mut world.bodies,
        );
    }
    let controller = RapierScene::controller();
    let shape = Capsule::new_y(CHARACTER_HALF_SEGMENT, CHARACTER_RADIUS);
    let headings = [(1.0f32, 0.0f32), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)];
    let mut walkers: Vec<(Vector, f32, bool)> = headings
        .iter()
        .map(|&(dx, dz)| {
            (
                Vector::new(
                    focus[0] as f32 + 3.0 * dx,
                    focus[1] as f32 + 2.0,
                    focus[2] as f32 + 3.0 * dz,
                ),
                0.0,
                false,
            )
        })
        .collect();
    let dt = 1.0f32 / 60.0;
    (0..600u32)
        .map(|step| {
            let start = Instant::now();
            let sign = if (step % 300 / 120) % 2 == 0 {
                1.0
            } else {
                -1.0
            };
            for (index, walker) in walkers.iter_mut().enumerate() {
                let (dx, dz) = headings[index];
                let dy = if walker.2 {
                    walker.1 = 0.0;
                    -worldgen_physics_probe::GROUND_STICK
                } else {
                    walker.1 = (walker.1 - 24.0 * dt).max(-40.0);
                    walker.1 * dt
                };
                let movement = controller.move_shape(
                    dt,
                    &scene.queries(),
                    &shape,
                    &Pose::from_translation(walker.0),
                    Vector::new(-dz * 4.0 * sign * dt, dy, dx * 4.0 * sign * dt),
                    |_| {},
                );
                walker.0 += movement.translation;
                walker.2 = movement.grounded;
            }
            scene.world.step();
            start.elapsed().as_secs_f64() * 1e3
        })
        .collect()
}

/// Streaming the near field 12 chunks east and back: per-move admission time, resident
/// colliders, and the live heap of the probe against a bare world that only adds and removes
/// the same prepared heightfields (Physics Engine retains removed heightfields).
fn streaming() -> Value {
    let route: Vec<i32> = (0..12).chain((0..12).rev()).collect();
    let rings: Vec<Vec<ChunkSnapshot>> = route.iter().map(|&cx| ring(cx - 6, 3)).collect();
    let base = LIVE.load(Ordering::Relaxed);
    let mut probe = PhysicsProbe::new().unwrap();
    let mut resident: Vec<(i32, i32)> = Vec::new();
    let mut move_ms = Vec::new();
    let mut live = Vec::new();
    let mut colliders = Vec::new();
    for (index, ring) in rings.iter().enumerate() {
        let start = Instant::now();
        let wanted: Vec<(i32, i32)> = ring.iter().map(|c| (c.coord.x, c.coord.z)).collect();
        for coord in resident.iter().filter(|c| !wanted.contains(c)) {
            probe.remove_chunk(coord.0, coord.1);
        }
        for chunk in ring {
            probe.replace_chunk(geometry(chunk)).unwrap();
        }
        resident = wanted;
        probe
            .recenter([f64::from(route[index] - 6) * 64.0, 40.0, 192.0])
            .unwrap();
        move_ms.push(start.elapsed().as_secs_f64() * 1e3);
        colliders.push(probe.terrain_keys().len());
        live.push(LIVE.load(Ordering::Relaxed).saturating_sub(base));
    }
    let report = probe.step().unwrap();
    drop(probe);

    // The bare world: remove and re-admit prepared heightfields without rebuilding.
    let base = LIVE.load(Ordering::Relaxed);
    let mut world = World::new(engine_config()).unwrap();
    let mut bare_live = Vec::new();
    let mut ids: Vec<((i32, i32), BodyId)> = Vec::new();
    for ring in &rings {
        let wanted: Vec<(i32, i32)> = ring.iter().map(|c| (c.coord.x, c.coord.z)).collect();
        ids.retain(|(coord, id)| {
            let keep = wanted.contains(coord);
            if !keep {
                world.remove_body(*id);
            }
            keep
        });
        for chunk in ring {
            let coord = (chunk.coord.x, chunk.coord.z);
            if !ids.iter().any(|(c, _)| *c == coord) {
                let prepared = PreparedChunk::new(geometry(chunk)).unwrap();
                let id = world
                    .add_prepared_heightfield(&prepared.heightfield, Material::default(), None)
                    .unwrap();
                ids.push((coord, id));
            }
        }
        bare_live.push(LIVE.load(Ordering::Relaxed).saturating_sub(base));
    }
    json!({
        "moves": route.len(),
        "moveMedianMs": median(move_ms.clone()),
        "moveMaxMs": move_ms.iter().cloned().fold(0.0, f64::max),
        "residentColliders": { "min": colliders.iter().min(), "max": colliders.iter().max() },
        "probeLiveBytes": { "first": live[0], "max": live.iter().max(), "last": live.last() },
        "bareWorldLiveBytes": { "first": bare_live[0], "max": bare_live.iter().max(), "last": bare_live.last() },
        "final": report,
    })
}
