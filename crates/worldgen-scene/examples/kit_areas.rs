//! Measurement only: which kit files the chunks round a place draw, and what they weigh.
use std::collections::{BTreeMap, BTreeSet};

use worldgen_core::{ChunkConfig, ChunkCoord, TerrainSurface, WorldConfig, generate_chunk};
use worldgen_forest::{Ground, Model, pack, unpack};
use worldgen_rocks::{PIECES, piece_of};
use worldgen_scene::kits::{
    KitLayer, Kits, fetched_dir, forest_levels, releases, rock_levels, wanted,
};

const SIZE: f32 = 64.0;
type Set = BTreeSet<String>;

fn main() {
    let root = fetched_dir();
    let (kits, missing) = Kits::dir(&root, KitLayer::ALL);
    println!("missing {missing:?}");
    let weigh = |set: &Set| -> f64 {
        set.iter()
            .map(|p| std::fs::metadata(root.join(p)).map_or(0, |m| m.len()) as f64)
            .sum::<f64>()
            / 1e6
    };
    println!("== files the page asks for now, per layer (MB)");
    let mut always = Set::new();
    let mut all = Set::new();
    for layer in KitLayer::ALL {
        let mut set = Set::new();
        for release in releases([layer]) {
            let kit = kits.get(release).unwrap();
            let one: Set = wanted(release, kit, &[layer])
                .into_iter()
                .map(|f| format!("{release}/{f}"))
                .collect();
            println!(
                "  {layer:?} {release} {:.1} MB, {} files",
                weigh(&one),
                one.len()
            );
            set.extend(one);
        }
        if !matches!(
            layer,
            KitLayer::Forest | KitLayer::Rocks | KitLayer::Buildings
        ) {
            always.extend(set.iter().cloned());
        }
        all.extend(set);
    }
    println!(
        "total {:.1} MB; ground, meadow, detail and people {:.1} MB",
        weigh(&all),
        weigh(&always)
    );
    let of = |release: &str, key: &str, variants: Vec<String>| -> Set {
        let kit = kits.get(release).unwrap();
        variants
            .iter()
            .flat_map(|v| kit.files_of(key, v))
            .map(|f| format!("{release}/{f}"))
            .collect()
    };
    let models: BTreeMap<Model, Set> = Model::all()
        .filter_map(|m| {
            let release = m.entry().kit.release();
            let levels = forest_levels(kits.get(release)?, m)?;
            Some((m, of(release, &m.key(), levels.variants)))
        })
        .collect();
    let pieces: Vec<Set> = PIECES
        .iter()
        .map(|p| {
            let release = p.kit.release();
            rock_levels(kits.get(release).unwrap(), p.kit, p.key)
                .map_or_else(Set::new, |l| of(release, p.key, l.variants))
        })
        .collect();
    let outpost: Set = wanted(
        "outpost",
        kits.get("outpost").unwrap(),
        &[KitLayer::Buildings],
    )
    .into_iter()
    .map(|f| format!("outpost/{f}"))
    .collect();
    println!("== weight of one species or stone alone (MB)");
    let mut by_entry: BTreeMap<&str, Set> = BTreeMap::new();
    for (m, files) in &models {
        by_entry
            .entry(m.entry().key)
            .or_default()
            .extend(files.iter().cloned());
    }
    let mut weights: Vec<_> = by_entry.iter().map(|(k, f)| (weigh(f), *k)).collect();
    weights.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (w, k) in weights.iter().take(16) {
        println!("  {w:.1} {k}");
    }

    let fit = worldgen_scene::forest::plant_fit(&kits).unwrap();
    let config = ChunkConfig::new(SIZE, 8).unwrap();
    for seed in ["green hills", "other", "valley", "north"] {
        let world = WorldConfig::from_seed_text(seed);
        let surface = TerrainSurface::new(world);
        let mut everywhere = Set::new();
        let mut rows: Vec<(f64, f64, usize, String)> = Vec::new();
        for gz in -2..=2 {
            for gx in -2..=2 {
                let centre = [gx * 16, gz * 16];
                let mut ring = Set::new();
                let mut near = Set::new();
                let mut used = BTreeSet::new();
                let mut biomes: BTreeMap<String, usize> = BTreeMap::new();
                for dz in -3..=3i32 {
                    for dx in -3..=3i32 {
                        let coord = ChunkCoord::new(centre[0] + dx, centre[1] + dz);
                        let chunk = generate_chunk(world, coord, config).unwrap();
                        let mut set = Set::new();
                        let packed = pack(&chunk.trees, &chunk.shrubs, &Ground::of(&chunk), &fit);
                        for (_, plant) in unpack(&packed).into_iter().flatten() {
                            used.insert(plant.model.entry().key);
                            if let Some(files) = models.get(&plant.model) {
                                set.extend(files.iter().cloned());
                            }
                        }
                        for rock in &chunk.rocks {
                            if let Some(p) = rock.rock.and_then(piece_of) {
                                set.extend(pieces[p].iter().cloned());
                            }
                        }
                        if !chunk.buildings.is_empty() {
                            set.extend(outpost.iter().cloned());
                        }
                        let s = surface
                            .sample((coord.x as f32 + 0.5) * SIZE, (coord.z as f32 + 0.5) * SIZE);
                        *biomes.entry(format!("{:?}", s.biome)).or_default() += 1;
                        if dx.abs() <= 1 && dz.abs() <= 1 {
                            near.extend(set.iter().cloned());
                        }
                        ring.extend(set);
                    }
                }
                let mut b: Vec<_> = biomes.into_iter().collect();
                b.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
                rows.push((weigh(&ring), weigh(&near), used.len(), format!("{b:?}")));
                everywhere.extend(ring);
            }
        }
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        println!(
            "== {seed}: 25 places 1 km apart; all of them together {:.1} MB",
            weigh(&everywhere)
        );
        for i in [0, 3, 6, 12, 18, 24] {
            let (w, n, u, b) = &rows[i];
            println!(
                "  rank {i}: ring {w:.1} MB, nearest 9 chunks {n:.1} MB, {u} plant entries, {b}"
            );
        }
    }
}
