//! CPU-only replay of the retained forest using the installed kits and a fixed 7×7 neighbourhood.
use glam::Vec3;
use render_engine::world::World;
use render_engine_kits::Loader;
use std::{path::Path, time::Instant};
use worldgen_core::{ChunkConfig, ChunkCoord, WorldConfig, generate_chunk, river_route};
use worldgen_forest::{Ground, pack, unpack};
use worldgen_scene::{
    forest::{Bark, ForestKit, ForestLayer, ShownForest, plant_fit},
    kits::{KitLayer, Kits},
};

fn main() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/web-three/public/kits");
    let (kits, errors) = Kits::dir(&dir, [KitLayer::Forest]);
    assert!(errors.is_empty(), "{errors:?}");
    let fit = plant_fit(&kits).unwrap();
    let mut world = World::mirrored();
    let (kit, errors) = ForestKit::load(&mut world, &mut Loader::default(), &kits);
    assert!(errors.is_empty(), "{errors:?}");
    let layer = ForestLayer::new(&mut world, kit, Bark::default(), 1.0);
    let config = WorldConfig::from_seed_text("green hills");
    let route = river_route(config);
    let mut chunks = Vec::new();
    for x in -3i32..=3 {
        for z in -3i32..=3 {
            let resolution = if x.abs().max(z.abs()) <= 1 { 32 } else { 16 };
            let chunk = generate_chunk(
                config,
                ChunkCoord::new(x, z),
                ChunkConfig::new(64., resolution).unwrap(),
            )
            .unwrap();
            let data = pack(&chunk.trees, &chunk.shrubs, &Ground::of(&chunk), &fit);
            let plants = unpack(&data)
                .into_iter()
                .flatten()
                .map(|(_, plant)| plant)
                .filter(|plant| layer.draws(plant))
                .collect::<Vec<_>>();
            chunks.push((ShownForest::default(), plants));
        }
    }
    let count: usize = chunks.iter().map(|(_, plants)| plants.len()).sum();
    assert!(count > 0);
    for moving in [true, false] {
        let mut elapsed = std::time::Duration::ZERO;
        let mut hash = 0u64;
        let mut edits = 0;
        for pose in &route {
            let eye = if moving {
                Vec3::from_array(pose.position)
            } else {
                Vec3::ZERO
            };
            let start = Instant::now();
            for (shown, plants) in &mut chunks {
                edits += shown.update(&mut world, &layer, plants, eye).edits;
            }
            elapsed += start.elapsed();
            for (shown, _) in &chunks {
                for s in shown.states() {
                    hash = hash
                        .wrapping_mul(31)
                        .wrapping_add(u64::from(s.level) * 256 + u64::from(s.step));
                }
            }
        }
        println!(
            "moving={moving} plants={count} edits={edits} levels={hash:x} us/frame={:.2}",
            elapsed.as_secs_f64() * 1e6 / route.len() as f64
        );
    }
}
