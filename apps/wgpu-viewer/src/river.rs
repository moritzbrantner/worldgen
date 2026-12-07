//! The ordinary world's river route (#123): a fixed, seed-derived flight
//! along the river, and a same-seed digest of every chunk snapshot and
//! collision input it streams.
//!
//! The river's centre line runs along world z, so the route follows it
//! downstream from z = -320: low over the water, then fast across chunk
//! borders, then up to look down on the valley. The digest regenerates every
//! chunk the runtime plans along the route, independent of the renderer and
//! of streaming timing, so two captures of the same seed can show that a
//! renderer change left generation and collision untouched.

use glam::Vec3;
use serde_json::{Value, json};
use worldgen_core::{ChunkSnapshot, TerrainSurface, WorldConfig, WorldInstance, generate_chunk};
use worldgen_runtime::{ChunkKey, PlannedChunk, StreamingProfile, WorldRuntime};

use crate::route::{FPS, Pose};

pub const DEFAULT_SEED: &str = "green hills";
const ROUTE_SECONDS: f32 = 30.0;
/// Widest wet run taken for the river; lakes are wider.
const RIVER_WIDTH: f32 = 16.0;

/// Route key: time, distance downstream (world z), offset across the river,
/// height above the water, yaw offset from downstream, and pitch.
struct Key {
    t: f32,
    z: f32,
    across: f32,
    above: f32,
    turn: f32,
    pitch: f32,
}

const KEYS: [Key; 6] = [
    // Low over the water, slowly downstream.
    Key {
        t: 0.0,
        z: -320.0,
        across: 0.0,
        above: 5.0,
        turn: 0.0,
        pitch: -0.12,
    },
    Key {
        t: 6.0,
        z: -200.0,
        across: 0.0,
        above: 6.0,
        turn: 0.0,
        pitch: -0.1,
    },
    // Fast along the river across chunk borders.
    Key {
        t: 20.0,
        z: 420.0,
        across: 0.0,
        above: 10.0,
        turn: 0.0,
        pitch: -0.08,
    },
    // Rise to the side and look back down on the river.
    Key {
        t: 25.0,
        z: 520.0,
        across: -40.0,
        above: 60.0,
        turn: 0.45,
        pitch: -0.35,
    },
    Key {
        t: 28.0,
        z: 560.0,
        across: -50.0,
        above: 70.0,
        turn: 0.7,
        pitch: -0.4,
    },
    Key {
        t: 30.0,
        z: 575.0,
        across: -50.0,
        above: 72.0,
        turn: 0.8,
        pitch: -0.42,
    },
];

/// Stills of a capture run: route frame indices.
pub const STILLS: [(&str, u32); 4] = [
    ("low", 180),
    ("downstream", 720),
    ("rise", 1440),
    ("overview", 1740),
];

/// The river's centre line every 8 m of z from `from` to `to`: the middle of
/// the wet run no wider than [`RIVER_WIDTH`] nearest the previous centre.
fn river_axis(surface: &TerrainSurface, from: f32, to: f32) -> Vec<(f32, f32, f32)> {
    let mut previous = 0.0_f32;
    let mut axis = Vec::new();
    let mut z = from;
    while z <= to {
        let mut runs = Vec::new();
        let mut start = None;
        for i in 0..=280 {
            let x = -140.0 + i as f32;
            let wet = surface.water(x, z).is_wet();
            match (wet, start) {
                (true, None) => start = Some(x),
                (false, Some(s)) => {
                    runs.push((s, x - 1.0));
                    start = None;
                }
                _ => {}
            }
        }
        if let Some(s) = start {
            runs.push((s, 140.0));
        }
        let centre = runs
            .iter()
            .filter(|(a, b)| b - a <= RIVER_WIDTH)
            .map(|(a, b)| (a + b) * 0.5)
            .min_by(|a, b| (a - previous).abs().total_cmp(&(b - previous).abs()))
            .unwrap_or(previous);
        previous = centre;
        axis.push((z, centre, surface.water(centre, z).surface));
        z += 8.0;
    }
    // Smooth the centre and the water level over ±32 m.
    let raw = axis.clone();
    for (index, point) in axis.iter_mut().enumerate() {
        let window = &raw[index.saturating_sub(4)..(index + 5).min(raw.len())];
        let n = window.len() as f32;
        point.1 = window.iter().map(|p| p.1).sum::<f32>() / n;
        point.2 = window.iter().map(|p| p.2).sum::<f32>() / n;
    }
    axis
}

/// The route's camera pose at every frame. A pure function of the seed.
pub fn river_route(world: WorldConfig) -> Vec<Pose> {
    let surface = TerrainSurface::new(world);
    let first = KEYS[0].z - 64.0;
    let axis = river_axis(&surface, first, KEYS[KEYS.len() - 1].z + 64.0);
    let along = |z: f32| {
        let position = ((z - first) / 8.0).clamp(0.0, (axis.len() - 1) as f32);
        let index = (position.floor() as usize).min(axis.len() - 2);
        let s = position - index as f32;
        let (a, b) = (axis[index], axis[index + 1]);
        (a.1 + (b.1 - a.1) * s, a.2 + (b.2 - a.2) * s)
    };
    // Highest ground around a point, so the camera never dips into a bank.
    let ground_max = |x: f32, z: f32| {
        [(0.0, 0.0), (4.0, 0.0), (-4.0, 0.0), (0.0, 4.0), (0.0, -4.0)]
            .iter()
            .map(|(dx, dz)| surface.height(x + dx, z + dz))
            .fold(f32::MIN, f32::max)
    };
    let frames = (ROUTE_SECONDS * FPS as f32) as usize;
    let mut poses: Vec<Pose> = (0..frames)
        .map(|frame| {
            let t = frame as f32 / FPS as f32;
            let segment = KEYS
                .windows(2)
                .find(|pair| t <= pair[1].t)
                .unwrap_or(&KEYS[KEYS.len() - 2..]);
            let (a, b) = (&segment[0], &segment[1]);
            let s = ((t - a.t) / (b.t - a.t)).clamp(0.0, 1.0);
            let lerp = |p: f32, q: f32| p + (q - p) * s;
            let z = lerp(a.z, b.z);
            let (centre, water) = along(z);
            // Downstream along the axis: the tangent of the centre line.
            let (ahead, _) = along(z + 24.0);
            let (behind, _) = along(z - 24.0);
            let yaw = (48.0_f32).atan2(ahead - behind) + lerp(a.turn, b.turn);
            let x = centre + lerp(a.across, b.across);
            Pose {
                position: Vec3::new(x, water + lerp(a.above, b.above), z),
                yaw,
                pitch: lerp(a.pitch, b.pitch),
            }
        })
        .collect();
    // Smooth the height, then keep the camera clear of the ground.
    let heights: Vec<f32> = poses.iter().map(|pose| pose.position.y).collect();
    for (index, pose) in poses.iter_mut().enumerate() {
        let window = &heights[index.saturating_sub(15)..(index + 16).min(heights.len())];
        let smoothed = window.iter().sum::<f32>() / window.len() as f32;
        let floor = ground_max(pose.position.x, pose.position.z) + 2.0;
        pose.position.y = smoothed.max(floor);
    }
    poses
}

/// FNV-1a over 64 bits: stable across runs, platforms and Rust versions.
#[derive(Clone, Copy)]
struct Fnv(u64);

impl Fnv {
    fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    fn bytes(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = (self.0 ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }

    fn floats(&mut self, values: &[f32]) {
        self.bytes(&(values.len() as u64).to_le_bytes());
        for value in values {
            self.bytes(&value.to_bits().to_le_bytes());
        }
    }

    fn indices(&mut self, values: &[u32]) {
        self.bytes(&(values.len() as u64).to_le_bytes());
        for value in values {
            self.bytes(&value.to_le_bytes());
        }
    }

    fn instances(&mut self, values: &[WorldInstance]) {
        self.bytes(&(values.len() as u64).to_le_bytes());
        for instance in values {
            self.floats(&instance.position);
            self.floats(&[instance.rotation, instance.scale]);
        }
    }

    fn hex(self) -> String {
        format!("{:016x}", self.0)
    }
}

fn key_bytes(key: ChunkKey) -> [u8; 12] {
    let mut bytes = [0; 12];
    bytes[..4].copy_from_slice(&key.x.to_le_bytes());
    bytes[4..8].copy_from_slice(&key.z.to_le_bytes());
    bytes[8..].copy_from_slice(&key.resolution.to_le_bytes());
    bytes
}

/// Every channel of a snapshot.
fn snapshot_hash(hash: &mut Fnv, chunk: &ChunkSnapshot) {
    hash.floats(&chunk.positions);
    hash.floats(&chunk.normals);
    hash.floats(&chunk.colors);
    hash.bytes(&chunk.biomes);
    hash.floats(&chunk.temperatures);
    hash.floats(&chunk.moistures);
    hash.floats(&chunk.continentalness);
    hash.indices(&chunk.indices);
    hash.floats(&chunk.water_positions);
    hash.indices(&chunk.water_indices);
    hash.floats(&chunk.water_depths);
    hash.floats(&chunk.cave_positions);
    hash.indices(&chunk.cave_indices);
    hash.instances(&chunk.trees);
    hash.instances(&chunk.shrubs);
    hash.instances(&chunk.rocks);
}

/// The collision inputs of a near-field chunk: the heightfield's lattice and
/// triangulation and the overhang trimesh (`docs/terrain-collision.md`).
fn collision_hash(hash: &mut Fnv, chunk: &ChunkSnapshot) {
    hash.bytes(&chunk.config.resolution.to_le_bytes());
    hash.floats(&chunk.positions);
    hash.indices(&chunk.indices);
    hash.floats(&chunk.cave_positions);
    hash.indices(&chunk.cave_indices);
}

/// The chunks the world's runtime plans along `route` (every 10th pose), in
/// key order.
pub fn planned_along(route: &[Pose]) -> Vec<PlannedChunk> {
    let mut runtime = WorldRuntime::with_profile(StreamingProfile::WORLD);
    let mut planned = std::collections::BTreeMap::new();
    for pose in route.iter().step_by(10) {
        let Ok(plan) = runtime.plan_view(pose.position.x, pose.position.z) else {
            continue;
        };
        for chunk in plan.desired {
            planned.entry(chunk.key).or_insert(chunk);
        }
    }
    planned.into_values().collect()
}

/// The same-seed check: digests of every snapshot and of every near-field
/// chunk's collision inputs along the route, with their topology counts.
pub fn same_seed_digest(world: WorldConfig, route: &[Pose]) -> Value {
    let planned = planned_along(route);
    let chunks: Vec<(PlannedChunk, ChunkSnapshot)> = std::thread::scope(|scope| {
        let workers = crate::streaming::default_worker_count();
        let slices: Vec<_> = planned
            .chunks(planned.len().div_ceil(workers).max(1))
            .map(|slice| {
                scope.spawn(move || {
                    slice
                        .iter()
                        .map(|planned| {
                            let chunk = generate_chunk(world, planned.coord, planned.config)
                                .expect("planned chunks generate");
                            (planned.clone(), chunk)
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        slices
            .into_iter()
            .flat_map(|handle| handle.join().expect("digest worker"))
            .collect()
    });

    let (mut snapshots, mut collision) = (Fnv::new(), Fnv::new());
    let mut counts = [0u64; 9];
    for (planned, chunk) in &chunks {
        snapshots.bytes(&key_bytes(planned.key));
        snapshot_hash(&mut snapshots, chunk);
        counts[0] += chunk.indices.len() as u64 / 3;
        counts[1] += chunk.water_indices.len() as u64 / 3;
        counts[2] += chunk.cave_indices.len() as u64 / 3;
        counts[3] += chunk.trees.len() as u64;
        counts[4] += chunk.shrubs.len() as u64;
        counts[5] += chunk.rocks.len() as u64;
        if planned.collision {
            collision.bytes(&key_bytes(planned.key));
            collision_hash(&mut collision, chunk);
            counts[6] += 1;
            counts[7] += u64::from(chunk.config.resolution).pow(2);
            counts[8] += chunk.cave_indices.len() as u64 / 3;
        }
    }
    json!({
        "chunks": chunks.len(),
        "snapshotDigest": snapshots.hex(),
        "terrainTriangles": counts[0],
        "waterTriangles": counts[1],
        "overhangTriangles": counts[2],
        "trees": counts[3],
        "shrubs": counts[4],
        "rocks": counts[5],
        "collision": {
            "chunks": counts[6],
            "digest": collision.hex(),
            "heightfieldCells": counts[7],
            "overhangTriangles": counts[8],
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn route_is_deterministic_follows_the_river_and_stays_above_the_ground() {
        let world = WorldConfig::from_seed_text(DEFAULT_SEED);
        let route = river_route(world);
        assert_eq!(route.len(), (ROUTE_SECONDS * FPS as f32) as usize);
        let again = river_route(world);
        let surface = TerrainSurface::new(world);
        for (pose, repeat) in route.iter().zip(&again).step_by(37) {
            assert_eq!(pose.position, repeat.position);
            assert!(pose.position.y > surface.height(pose.position.x, pose.position.z) + 1.0);
        }
        // Along the river for the first 20 s: the camera is over water.
        let over_water = route[..20 * FPS as usize]
            .iter()
            .step_by(30)
            .filter(|pose| surface.water(pose.position.x, pose.position.z).is_wet())
            .count();
        assert!(over_water >= 30, "{over_water} of 40");
        // It crosses many chunk rows.
        let rows: std::collections::BTreeSet<i32> = route
            .iter()
            .map(|pose| (pose.position.z / worldgen_runtime::CHUNK_SIZE).floor() as i32)
            .collect();
        assert!(rows.len() >= 12, "{rows:?}");
    }

    #[test]
    fn digest_is_stable_for_a_seed_and_changes_with_it() {
        let world = WorldConfig::from_seed_text(DEFAULT_SEED);
        let route: Vec<Pose> = river_route(world).into_iter().take(40).collect();
        let first = same_seed_digest(world, &route);
        assert_eq!(first, same_seed_digest(world, &route));
        assert!(first["collision"]["chunks"].as_u64() >= Some(9));
        let other = same_seed_digest(WorldConfig::from_seed_text("other"), &route);
        assert_ne!(first["snapshotDigest"], other["snapshotDigest"]);
        assert_ne!(first["collision"]["digest"], other["collision"]["digest"]);
    }
}
