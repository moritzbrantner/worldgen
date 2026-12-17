//! How well the plants sit on the ground that is drawn, over the chunks the scene acceptance
//! route streams (`docs/scene-acceptance.md`), each at the level of detail the streaming
//! profile gives it from every camera of the flight and its close views:
//!
//!     cargo run --release -p worldgen-scene --example plant_grounding -- [SEED]
//!
//! Per kind (trees, bushes, understory) and lattice step: the plants, the largest height of a
//! base above the drawn triangulation at its foot (`float`) and below it (`sunk`), and for the
//! bushes the largest gap between the base and the lowest drawn ground under the rim of the
//! bush's footprint (`rim gap`, at 0.6 of its half-width: the lower leaves on the downhill
//! side), each twice: `before` at worldgen-core's exact surface (`WorldInstance::position`, as
//! the plants stood until they were rooted), `after` as `worldgen_forest::pack` roots them
//! (`worldgen_forest::root`), by the fit the fetched forest kits declare (#205). The worst bush
//! of each is printed with its position. Evidence, not a gate: worldgen-forest's tests check the
//! bounds.

use std::collections::{BTreeMap, BTreeSet};

use worldgen_core::{
    ChunkConfig, ChunkCoord, WorldConfig, acceptance_views, generate_chunk, river_route,
};
use worldgen_forest::{Ground, Plant, PlantFit, Source, pack, plant_shrub, plant_tree, unpack};
use worldgen_runtime::{ACTIVE_RADIUS, CHUNK_SIZE, StreamingProfile};

/// The plants' fit the fetched forest kits declare (`apps/web-three/scripts/fetch-*.sh`), read
/// as the native viewer reads it; without them the example stops, naming the fetch script.
fn fetched_fit() -> PlantFit {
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

#[derive(Default, Clone, Copy)]
struct Worst {
    float: (f32, [f32; 3]),
    sunk: (f32, [f32; 3]),
    rim: (f32, [f32; 3]),
    /// Bushes whose rim hangs more than 0.25 m over the drawn ground.
    hanging: usize,
}

impl Worst {
    fn add(&mut self, plant: &Plant, base: f32, ground: &Ground, fit: &PlantFit) {
        let o = plant.origin;
        let Some((height, _)) = ground.sample(o.x, o.z) else {
            return;
        };
        let at = [o.x, base, o.z];
        let offset = base - height;
        if offset > self.float.0 {
            self.float = (offset, at);
        }
        if -offset > self.sunk.0 {
            self.sunk = (-offset, at);
        }
        if plant.model.is_bush() {
            let rim = 0.6 * fit.reach(plant.model) * plant.scale;
            let lowest = (0..8)
                .filter_map(|i| {
                    let a = i as f32 * std::f32::consts::FRAC_PI_4;
                    ground.sample(o.x + rim * a.cos(), o.z + rim * a.sin())
                })
                .map(|(h, _)| h)
                .fold(f32::INFINITY, f32::min);
            self.hanging += usize::from(base - lowest > 0.25);
            if lowest.is_finite() && base - lowest > self.rim.0 {
                self.rim = (base - lowest, at);
            }
        }
    }
}

fn main() {
    let seed = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "green hills".to_owned());
    let world = WorldConfig::from_seed_text(&seed);
    let fit = fetched_fit();
    let profile = StreamingProfile::WORLD;
    let resolution = |distance: u32| {
        profile
            .bands
            .iter()
            .find(|band| distance <= band.max_distance)
            .unwrap_or(&profile.bands[2])
            .resolution
    };
    // Every chunk the route streams, at every level it is drawn at.
    let mut cameras: Vec<[f32; 3]> = river_route(world).iter().map(|p| p.position).collect();
    cameras.extend(
        acceptance_views(world, CHUNK_SIZE)
            .expect("acceptance views available")
            .iter()
            .map(|v| v.pose.position),
    );
    let chunk_of = |v: f32| ((v + CHUNK_SIZE * 0.5) / CHUNK_SIZE).floor() as i32;
    let mut keys = BTreeSet::new();
    for [x, _, z] in cameras {
        let (cx, cz) = (chunk_of(x), chunk_of(z));
        for dz in -ACTIVE_RADIUS..=ACTIVE_RADIUS {
            for dx in -ACTIVE_RADIUS..=ACTIVE_RADIUS {
                let distance = dx.unsigned_abs().max(dz.unsigned_abs());
                keys.insert((cx + dx, cz + dz, resolution(distance)));
            }
        }
    }
    let mut worst: BTreeMap<(&str, u32), (usize, Worst, Worst)> = BTreeMap::new();
    for &(cx, cz, res) in &keys {
        let config = ChunkConfig::new(CHUNK_SIZE, res).expect("a chunk config");
        let chunk = generate_chunk(world, ChunkCoord::new(cx, cz), config).expect("a chunk");
        let ground = Ground::of(&chunk);
        let packed = pack(&chunk.trees, &chunk.shrubs, &ground, &fit);
        for (source, plant) in unpack(&packed).into_iter().flatten() {
            // Where it stood before it was rooted: worldgen-core's exact surface for trees and
            // shrubs; the understory always stood on the drawn ground.
            let (kind, before) = match source {
                Source::Tree(i) => (
                    "trees",
                    plant_tree(&chunk.trees[i]).map_or(plant.origin.y, |p| p.origin.y),
                ),
                Source::Shrub(i) => (
                    "bushes",
                    plant_shrub(&chunk.shrubs[i], &chunk.trees).origin.y,
                ),
                Source::Cover(_) => ("understory", plant.origin.y),
                Source::Overgrowth(_) => continue,
            };
            let (count, was, is) = worst.entry((kind, res)).or_default();
            *count += 1;
            was.add(&plant, before, &ground, &fit);
            is.add(&plant, plant.origin.y, &ground, &fit);
        }
    }
    println!(
        "seed {seed:?}: {} chunk levels along the route and its views",
        keys.len()
    );
    println!(
        "| kind | step m | plants | float m before → after | sunk m before → after | rim gap m before → after | rims > 0.25 m before → after | worst rim before at |"
    );
    println!("| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |");
    for ((kind, res), (count, was, is)) in &worst {
        let step = CHUNK_SIZE / *res as f32;
        let bushes = *kind == "bushes";
        let rim = if bushes {
            format!(
                "{:.2} → {:.2} | {} → {}",
                was.rim.0, is.rim.0, was.hanging, is.hanging
            )
        } else {
            "– | –".to_owned()
        };
        let at = if bushes {
            let [x, y, z] = was.rim.1;
            format!("{x:.1}, {y:.1}, {z:.1}")
        } else {
            "–".to_owned()
        };
        println!(
            "| {kind} | {step} | {count} | {:.2} → {:.2} | {:.2} → {:.2} | {rim} | {at} |",
            was.float.0, is.float.0, was.sunk.0, is.sunk.0
        );
    }
}
