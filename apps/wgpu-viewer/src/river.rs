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
use worldgen_core::{ChunkSnapshot, TerrainSurface, WorldConfig, WorldInstance};
use worldgen_runtime::{ChunkKey, PlannedChunk, StreamingProfile, WorldRuntime};

use crate::route::Pose;

pub const DEFAULT_SEED: &str = "green hills";
pub use worldgen_core::RIVER_ROUTE_STILLS as STILLS;

/// Browser and native flights share the same sampled river and camera path.
pub fn river_route(world: WorldConfig) -> Vec<Pose> {
    worldgen_core::river_route(world)
        .into_iter()
        .map(|pose| Pose {
            position: Vec3::from_array(pose.position),
            yaw: pose.yaw,
            pitch: pose.pitch,
        })
        .collect()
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
pub fn same_seed_digest(world: &TerrainSurface, route: &[Pose]) -> Value {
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
                            let chunk = world
                                .generate_chunk(planned.coord, planned.config)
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
    use crate::route::FPS;
    use worldgen_core::RIVER_ROUTE_SECONDS as ROUTE_SECONDS;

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
        let first = same_seed_digest(&TerrainSurface::new(world), &route);
        assert_eq!(first, same_seed_digest(&TerrainSurface::new(world), &route));
        assert!(first["collision"]["chunks"].as_u64() >= Some(9));
        let other = same_seed_digest(
            &TerrainSurface::new(WorldConfig::from_seed_text("other")),
            &route,
        );
        assert_ne!(first["snapshotDigest"], other["snapshotDigest"]);
        assert_ne!(first["collision"]["digest"], other["collision"]["digest"]);
    }
}
