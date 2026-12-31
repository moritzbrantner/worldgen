use glam::Vec3;

use super::*;
use crate::{entries::species_entries, fit::FLOOR_PIECE, understory::UNDERSTORY_SLOPE};
use worldgen_core::{
    ChunkConfig, ChunkCoord, TreeSpecies, WorldConfig, WorldInstance, generate_chunk,
};

/// The fit these tests plant with, as the apps would hand it over from the kits: explicit
/// footprints (m) and fitted lengths, about the kits' sizes, so the tests run without kits.
/// The apps' table is the kits' own (`worldgen_scene::forest::plant_fit`, checked against
/// fetched kits there).
pub(crate) fn fit() -> PlantFit {
    PlantFit::from_fn(|model| {
        let piece = model.entry().key.rsplit('.').next().unwrap_or_default();
        let fitted = |footprint, fitted| PieceFit {
            footprint,
            fitted,
            trunk: None,
        };
        // The ivy and moss pieces: their heights and `fit` matter to placement.
        match piece {
            "wall-patch" => return fitted([2.316, 0.364, 2.007], 0.0),
            "runner" => return fitted([0.654, 0.237, 1.066], 0.0),
            "corner-wrap" => return fitted([1.633, 2.436, 2.938], 1.32),
            "column-wrap" => return fitted([1.222, 0.904, 2.702], 0.42),
            "ground-creeper" => return fitted([3.458, 2.366, 0.109], 0.0),
            "top-cap" => return fitted([0.82, 1.632, 0.038], 0.0),
            "foot-ring" => return fitted([1.36, 0.86, 0.04], 0.34),
            "step-strip" => return fitted([1.15, 0.225, 0.038], 0.0),
            "corner-strip" => return fitted([0.8, 0.15, 0.034], 0.0),
            "ground-mat" => return fitted([2.3, 1.4, 0.036], 0.0),
            "scatter" => return fitted([1.7, 1.25, 0.02], 0.0),
            _ => {}
        }
        let kind = piece.rsplit_once('-').map_or(piece, |(kind, _)| kind);
        let square = |side: f32| [side, side];
        let [width, depth] = match (model.role(), piece) {
            (Role::Tree, "oak") => square(12.0),
            (Role::Tree, "beech") => square(11.0),
            (Role::Tree, "oak-young" | "beech-young") => square(6.0),
            (Role::Tree, "scots-pine" | "scots-pine-windswept") => square(8.0),
            (Role::Tree, "spruce-young") => square(4.0),
            (Role::Tree, "ancient-oak" | "ancient-beech") => square(18.0),
            (Role::Tree, "ancient-yew") => square(12.0),
            (Role::Tree, _) => square(7.0),
            (Role::Bush, _) => match kind {
                "hazel" => [2.9, 2.7],
                "holly" => [1.9, 1.9],
                "bramble" => [2.2, 2.2],
                "hawthorn" => [3.2, 3.0],
                "juniper" => [1.4, 1.4],
                "elder" => [2.6, 2.6],
                _ => square(2.0),
            },
            (_, "fern") => [2.3, 1.1],
            (_, "fern-large") => [2.9, 1.7],
            (_, "bracken") => [4.6, 2.2],
            (_, "bluebells") => [2.1, 1.0],
            (_, "wood-anemone") => [1.7, 1.1],
            (_, "leaf-litter") => [2.6, 1.7],
            (_, "branches-mossy") => [2.8, 2.4],
            (_, "fern-polypody") => [1.2, 1.0],
            (_, "log-oak") => [4.8, 0.9],
            (_, "log-pine") => [6.1, 0.8],
            (_, "log-hollow") => [3.6, 1.4],
            (_, "stump-oak") => [2.1, 2.0],
            (_, "stump-pine") => [1.4, 1.3],
            (_, "root-plate") => [1.7, 3.1],
            (_, "branch-pile") => [3.1, 2.6],
            (_, "branches-scatter") => [3.0, 2.1],
            // Hart's-tongue and mushrooms: too small to clear grass.
            _ => [0.8, 0.8],
        };
        // The grown broadleaves', Scots pines', snags' and giants' kits declare a trunk.
        let trunk = match piece {
            "oak" | "beech" | "birch" | "alder" | "scots-pine" | "pine-dead"
            | "scots-pine-giant" | "spruce-giant" => Some([0.36, 0.26, 0.05, -0.04]),
            _ => None,
        };
        PieceFit {
            trunk,
            ..fitted([width, depth, 1.0], 0.0)
        }
    })
}

#[test]
fn a_plant_fit_goes_over_as_floats_and_reads_its_footprints() {
    let fit = fit();
    let floats = fit.to_floats();
    assert_eq!(floats.len(), Model::all().count() * PlantFit::FLOATS);
    assert_eq!(PlantFit::from_floats(&floats), Ok(fit.clone()));
    assert!(PlantFit::from_floats(&floats[1..]).is_err());
    let mut offset = floats.clone();
    offset[4..8].copy_from_slice(&[0.4, 0.3, -0.07, 0.02]);
    assert_eq!(PlantFit::from_floats(&offset).unwrap().to_floats(), offset);
    offset[5] = 0.0;
    assert!(PlantFit::from_floats(&offset).is_err());
    let mut negative = floats.clone();
    negative[3] = -1.0;
    assert!(PlantFit::from_floats(&negative).is_err());
    for (index, model) in Model::all().enumerate() {
        assert_eq!(model.index(), index);
        let piece = fit.piece(model);
        let [width, depth, height] = piece.footprint;
        assert_eq!(fit.footprint(model), [width, depth]);
        assert_eq!(
            floats[PlantFit::FLOATS * index..PlantFit::FLOATS * index + 4],
            [width, depth, height, piece.fitted]
        );
        let half = 0.5 * width.max(depth);
        match model.role() {
            // A bush's foot is half the wider side of its footprint, a tree's its trunk.
            Role::Bush => assert_eq!(fit.reach(model), half),
            Role::Tree => {
                assert!(fit.reach(model) <= 1.0);
                assert_eq!(fit.crown_reach(model), half);
            }
            Role::Climber | Role::Mat => assert_eq!(fit.reach(model), 0.0),
            Role::Cover | Role::Wood => {
                assert_eq!(fit.reach(model), 0.0);
                assert_eq!(
                    fit.floor_footprint(model).is_some(),
                    width.max(depth) >= FLOOR_PIECE
                );
            }
        }
        if matches!(
            model.role(),
            Role::Tree | Role::Bush | Role::Climber | Role::Mat
        ) {
            assert_eq!(fit.floor_footprint(model), None);
        }
    }
}

/// A wood holds every age, and each piece stands for its own species and size.
#[test]
fn trees_are_drawn_by_their_age() {
    let key = |plant: Plant| plant.model.entry().key.rsplit('.').next().unwrap();
    let keys = |species, size: f32| -> std::collections::BTreeMap<&str, usize> {
        let mut found = std::collections::BTreeMap::new();
        for i in 0..2000 {
            let position = [i as f32 * 1.7, 0.0, i as f32 * -0.9];
            let tree = instance(position, 0.58 + size * 1.2, Some(species));
            *found.entry(key(plant_tree(&tree).unwrap())).or_default() += 1;
        }
        found
    };
    let only = |species, size| keys(species, size).into_keys().collect::<Vec<_>>();
    use TreeSpecies::{Alder, Beech, Birch, Oak, ScotsPine, Spruce};
    for species in [Oak, Beech, Birch, Alder] {
        assert_eq!(only(species, 0.03), ["sapling"]);
    }
    assert_eq!(only(ScotsPine, 0.03), ["pine-sapling"]);
    assert_eq!(only(Spruce, 0.03), ["spruce-young"]);
    assert_eq!(only(Oak, 0.3), ["oak"]);
    assert_eq!(only(Oak, 0.6), ["dead-oak", "oak"]);
    assert_eq!(only(Birch, 0.9), ["birch"]);
    assert_eq!(
        only(Beech, 0.9),
        ["ancient-beech", "ancient-yew", "beech", "dead-oak"]
    );
    assert_eq!(
        only(ScotsPine, 0.9),
        ["pine-dead", "scots-pine", "scots-pine-giant"]
    );
    let spruces = keys(Spruce, 0.9);
    let share = |key: &str| spruces[key] as f32 / 2000.0;
    assert!(
        (share("spruce-giant") - ANCIENT_SHARE).abs() < 0.03,
        "{spruces:?}"
    );
    let dead = DEAD_SHARE * (1.0 - ANCIENT_SHARE);
    assert!((share("pine-dead") - dead).abs() < 0.02, "{spruces:?}");
}

fn instance(position: [f32; 3], scale: f32, species: Option<TreeSpecies>) -> WorldInstance {
    WorldInstance {
        position,
        rotation: 0.5,
        scale,
        species,
        rock: None,
    }
}

#[test]
fn every_species_maps_to_entries_of_the_tree_kits() {
    for species in TreeSpecies::ALL {
        for entry in species_entries(species) {
            let kit = ENTRIES[entry].kit;
            let expected = if species.is_conifer() {
                KitName::Pines
            } else {
                KitName::Trees
            };
            assert_eq!(kit, expected, "{species:?}");
        }
    }
    // Sixteen tree entries of three individuals, then one each: the nature kit's three bushes,
    // twelve woodland bushes, three ancient trees, four old-growth, seven forest-floor and
    // eight deadwood pieces, five ivy and six moss pieces.
    assert_eq!(
        Model::all().count(),
        16 * 3 + 3 + 12 + 3 + 4 + 7 + 8 + 5 + 6
    );
    let model = Model {
        entry: 0,
        individual: 3,
    };
    assert_eq!(model.key(), "greyhaven-trees.kit.oak-3");
    assert_eq!(model.first().key(), "greyhaven-trees.kit.oak");
}

#[test]
fn plants_are_deterministic_and_mix_individuals_and_tints() {
    let world = WorldConfig::from_seed_text("green hills");
    let config = ChunkConfig::new(64.0, 16).unwrap();
    let mut individuals = [0u32; 3];
    let mut young = 0;
    let mut all = Vec::new();
    for (x, z) in [(0, 0), (1, 0), (2, 1), (-3, 2), (4, -4)] {
        let chunk = generate_chunk(world, ChunkCoord::new(x, z), config).unwrap();
        let first = plants(&chunk.trees, &chunk.shrubs);
        assert_eq!(first, plants(&chunk.trees, &chunk.shrubs));
        assert_eq!(first.len(), chunk.trees.len() + chunk.shrubs.len());
        for (plant, tree) in first.iter().zip(&chunk.trees) {
            assert!(!plant.model.is_bush());
            assert_eq!(plant.origin, Vec3::from_array(tree.position));
            // Rooted where worldgen-core placed it, turned as it turned it.
            let root = plant.world_from_local.transform_point3(Vec3::ZERO);
            assert!((root - plant.origin).length() < 1e-4);
            individuals[usize::from(plant.model.individual) - 1] += 1;
            if ENTRIES[usize::from(plant.model.entry)]
                .key
                .ends_with("young")
            {
                young += 1;
            }
        }
        all.extend(first);
    }
    assert!(individuals.iter().all(|&n| n > 0), "{individuals:?}");
    assert!(young > 0);
    let tints: Vec<_> = all.iter().map(|p| p.tint).collect();
    assert!(tints.iter().any(|t| *t != tints[0]));
    assert!(
        tints
            .iter()
            .all(|t| t.min_element() > 0.8 && t.max_element() < 1.25)
    );
    // Shrubs are bushes; a tree without a species has no plant.
    assert!(
        plant_shrub(&instance([1.0, 2.0, 3.0], 0.5, None), &[])
            .model
            .is_bush()
    );
    assert_eq!(plant_tree(&instance([1.0, 2.0, 3.0], 1.0, None)), None);
}

/// What the WebGL 2 lane's mirror (`apps/web-three/src/render/forest.ts`) must agree with.
fn forest_fixture() -> serde_json::Value {
    let round = |v: f32| (f64::from(v) * 1e6).round() / 1e6;
    let switch = [60.0, 200.0];
    let distances = [
        0.0, 10.0, 55.0, 56.0, 57.5, 58.0, 59.0, 59.9, 60.0, 61.0, 150.0, 184.0, 190.0, 199.0,
        200.0, 1000.0,
    ];
    let levels: Vec<_> = [3, 2]
        .into_iter()
        .flat_map(|levels| {
            distances.map(|distance| {
                let state = levels_at(&switch, levels, distance);
                serde_json::json!({
                    "levels": levels,
                    "distance": distance,
                    "state": [state.level, state.step],
                    "draws": state.draws().map(|(l, f)| [l as f64, f64::from(round(f))]).collect::<Vec<_>>(),
                })
            })
        })
        .collect();
    let litter_samples = [0u8, 64, 128, 255].map(|c| {
        serde_json::json!({ "canopy": c, "tinted": super::litter([0.3, 0.4, 0.2], c).map(round) })
    });
    let lod_scales = ["low", "medium", "high"].map(|p| serde_json::json!([p, lod_scale(p)]));
    serde_json::json!({
        "entries": ENTRIES.iter().map(|e| serde_json::json!({
            "kit": e.kit.release(),
            "key": e.key,
            "individuals": e.individuals,
            "role": format!("{:?}", e.role).to_lowercase(),
        })).collect::<Vec<_>>(),
        "plantFloats": PLANT_FLOATS,
        "fade": { "band": round(FADE_BAND), "steps": FADE_STEPS },
        "switch": { "tree": TREE_SWITCH, "bush": BUSH_SWITCH },
        "lodScale": lod_scales,
        "switchAt": switch,
        "levels": levels,
        "litter": {
            "color": litter::COLOR,
            "strength": round(litter::STRENGTH),
            "samples": litter_samples,
        },
    })
}

/// The committed fixture the WebGL 2 lane's mirror is checked against
/// (`apps/web-three/tests/forest.test.ts`) holds these values; `WORLDGEN_WRITE_FIXTURES=1`
/// rewrites it.
#[test]
fn the_forest_fixture_holds_the_entries_and_levels() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/forest.json");
    let expected = forest_fixture();
    if std::env::var_os("WORLDGEN_WRITE_FIXTURES").is_some() {
        let text = serde_json::to_string_pretty(&expected).expect("json");
        std::fs::write(path, text + "\n").expect("write the fixture");
    }
    let committed: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).expect("the fixture")).expect("json");
    assert_eq!(
        committed, expected,
        "the forest changed: WORLDGEN_WRITE_FIXTURES=1 rewrites {path}"
    );
}

#[test]
fn packed_plants_unpack_to_the_same_plants() {
    let world = WorldConfig::from_seed_text("green hills");
    let chunk = generate_chunk(
        world,
        ChunkCoord::new(1, 0),
        ChunkConfig::new(64.0, 16).unwrap(),
    )
    .unwrap();
    let ground = Ground::of(&chunk);
    let packed = pack(&chunk.trees, &chunk.shrubs, &ground, &fit());
    let cover = understory(&chunk.trees, &ground);
    assert!(!cover.is_empty());
    assert_eq!(
        packed.len(),
        (chunk.trees.len()
            + chunk.shrubs.len()
            + cover.len()
            + overgrowth(&chunk.trees, &ground, &fit()).len())
            * PLANT_FLOATS
    );
    let unpacked: Vec<_> = unpack(&packed).into_iter().map(Option::unwrap).collect();
    let (trees, shrubs) = rooted(&chunk.trees, &chunk.shrubs, &ground, &fit());
    let mut expected: Vec<Plant> = trees.into_iter().flatten().chain(shrubs).collect();
    let first_cover = expected.len();
    expected.extend(cover);
    assert_eq!(unpacked[first_cover].0, Source::Cover(0));
    let first_overgrowth = expected.len();
    expected.extend(overgrowth(&chunk.trees, &ground, &fit()));
    if first_overgrowth < unpacked.len() {
        assert_eq!(unpacked[first_overgrowth].0, Source::Overgrowth(0));
    }
    assert_eq!(
        unpacked.iter().map(|(_, p)| *p).collect::<Vec<_>>(),
        expected
    );
    assert_eq!(unpacked[0].0, Source::Tree(0));
    if !chunk.shrubs.is_empty() {
        assert_eq!(unpacked[chunk.trees.len()].0, Source::Shrub(0));
    }
    // A row naming no model is refused.
    let mut broken = packed[..PLANT_FLOATS].to_vec();
    broken[2] = 99.0;
    assert_eq!(unpack(&broken), vec![None]);
}

#[test]
fn neighbouring_crowns_cover_both_sides_of_the_same_edge() {
    let world = WorldConfig::from_seed_text("green hills");
    let config = ChunkConfig::new(64.0, 32).unwrap();
    let mut covered = 0;
    for x in -4..4 {
        let field = |x| {
            let chunk = generate_chunk(world, ChunkCoord::new(x, 0), config).unwrap();
            chunk_canopy(&chunk, &[], &fit())
        };
        let left = field(x);
        let right = field(x + 1);
        for row in 0..=32 {
            assert_eq!(left[33 * row + 32], right[33 * row]);
            covered += usize::from(right[33 * row] > 0);
        }
    }
    assert!(covered > 0, "an empty strip at every chunk edge");
    assert_eq!(litter([0.3, 0.4, 0.2], 0), [0.3, 0.4, 0.2]);
    let full = litter([0.3, 0.4, 0.2], 255);
    assert!(full[1] < 0.4 && full[1] > litter::COLOR[1]);
}

#[test]
fn small_trees_take_the_young_entries() {
    let small = plant_tree(&instance([5.0, 0.0, 5.0], 0.6, Some(TreeSpecies::Spruce))).unwrap();
    let grown = plant_tree(&instance([5.0, 0.0, 5.0], 1.5, Some(TreeSpecies::Spruce))).unwrap();
    assert_eq!(small.model.entry().key, "greyhaven-pines.kit.spruce-young");
    assert_eq!(grown.model.entry().key, "greyhaven-pines.kit.spruce");
    assert!(grown.scale > 1.0);
}

#[test]
fn levels_switch_with_a_cross_fade_before_each_switch() {
    let switch = [60.0, 200.0];
    let at = |d| levels_at(&switch, 3, d);
    assert_eq!(at(10.0), LevelState { level: 0, step: 0 });
    // Inside the band before 60 m the outgoing level dissolves into the next.
    let mid = at(60.0 * (1.0 - FADE_BAND / 2.0));
    assert_eq!(
        mid,
        LevelState {
            level: 0,
            step: FADE_STEPS / 2
        }
    );
    let fades: Vec<_> = mid.draws().collect();
    assert_eq!(fades, vec![(0, 0.5), (1, -0.5)]);
    // At the switch the next level is whole, and stays whole until its own band.
    assert_eq!(at(60.0), LevelState { level: 1, step: 0 });
    assert_eq!(at(150.0), LevelState { level: 1, step: 0 });
    assert_eq!(at(150.0).draws().collect::<Vec<_>>(), vec![(1, 1.0)]);
    // The last level never fades out.
    assert_eq!(at(1000.0), LevelState { level: 2, step: 0 });
    // Fewer levels than switches: the last one stays.
    assert_eq!(
        levels_at(&switch, 2, 199.0),
        LevelState { level: 1, step: 0 }
    );
    // The step only grows with the distance across a band.
    let steps: Vec<u8> = (0..=100).map(|i| at(55.0 + i as f32 * 0.05).step).collect();
    assert!(steps.windows(2).all(|w| w[1] >= w[0] || w[1] == 0));
}

/// A flat lattice over the chunk at the origin, 64 m across.
fn lattice(resolution: u32) -> Vec<f32> {
    let step = 64.0 / resolution as f32;
    (0..=resolution)
        .flat_map(|row| {
            (0..=resolution).flat_map(move |column| {
                [column as f32 * step - 32.0, 0.0, row as f32 * step - 32.0]
            })
        })
        .collect()
}

#[test]
fn crowns_shade_the_grass_by_how_densely_they_leaf() {
    // A grown beech and a grown birch, apart, and a bush.
    let trees = [
        instance([-12.0, 0.0, 0.0], 1.5, Some(TreeSpecies::Beech)),
        instance([12.0, 0.0, 0.0], 1.5, Some(TreeSpecies::Birch)),
    ];
    let shrubs = [instance([0.0, 0.0, 12.0], 0.6, None)];
    let planted = plants(&trees, &shrubs);
    let positions = lattice(32);
    let shaded = shade(&positions, 64.0, 32, &planted, &fit());
    let at =
        |x: f32, z: f32| shaded[((z + 32.0) / 2.0) as usize * 33 + ((x + 32.0) / 2.0) as usize];
    // Deep under the beech, light under the birch, open beside and under the bush.
    assert!(at(-12.0, 0.0) > 0.85, "{}", at(-12.0, 0.0));
    assert!((0.3..0.4).contains(&at(12.0, 0.0)), "{}", at(12.0, 0.0));
    assert_eq!(at(0.0, 0.0), 0.0);
    assert_eq!(at(0.0, 12.0), 0.0);
    // A coarse lattice sees each cell's mean shade: less than at the trunk, more than none.
    let coarse = shade(&lattice(8), 64.0, 8, &planted, &fit());
    let beech = coarse[4 * 9 + 2];
    assert!(beech > 0.1 && beech < at(-12.0, 0.0), "{beech}");
}

#[test]
fn the_understory_clears_the_grass_along_its_pieces() {
    let world = WorldConfig::from_seed_text("green hills");
    let chunk = generate_chunk(
        world,
        ChunkCoord::new(1, 0),
        ChunkConfig::new(64.0, 32).unwrap(),
    )
    .unwrap();
    let cover = understory(&chunk.trees, &Ground::of(&chunk));
    let clearings = floor_clearings(&cover, &fit());
    assert!(!clearings.is_empty());
    // Litter lies where the grass gives way, over the crowns' own, never on the border.
    let crowns = canopy(&chunk.positions, &chunk.trees, &fit());
    let floor = floor_canopy(&chunk.positions, &chunk.trees, &cover, &fit());
    assert_eq!(
        floor,
        floor_canopy(&chunk.positions, &chunk.trees, &cover, &fit())
    );
    assert!(floor.iter().zip(&crowns).all(|(f, c)| f >= c));
    assert!(floor.iter().zip(&crowns).any(|(f, c)| f > c));
    for (vertex, p) in chunk.positions.chunks_exact(3).enumerate() {
        let (row, column) = (vertex / 33, vertex % 33);
        if row == 0 || column == 0 || row == 32 || column == 32 {
            assert_eq!(floor[vertex], crowns[vertex]);
        } else if clearings
            .iter()
            .any(|c| worldgen_core::in_clearing(c, p[0], p[2]))
        {
            assert_eq!(floor[vertex], 255);
        }
    }
    // Trees and bushes clear nothing.
    assert!(floor_clearings(&plants(&chunk.trees, &chunk.shrubs), &fit()).is_empty());
    let sized: Vec<_> = cover
        .iter()
        .filter(|p| fit().floor_footprint(p.model).is_some())
        .collect();
    assert_eq!(sized.len(), clearings.len());
    for (plant, clearing) in sized.iter().zip(&clearings) {
        let [width, _] = fit().floor_footprint(plant.model).unwrap();
        assert!(worldgen_core::in_clearing(
            clearing,
            plant.origin.x,
            plant.origin.z
        ));
        // Along the piece's own x, inside its core and beyond it.
        let along = |d: f32| {
            plant
                .world_from_local
                .transform_point3(Vec3::new(d, 0.0, 0.0))
        };
        let inside = along(0.45 * FLOOR_CLEARING * width);
        let outside = along(0.55 * width);
        assert!(worldgen_core::in_clearing(clearing, inside.x, inside.z));
        assert!(!worldgen_core::in_clearing(clearing, outside.x, outside.z));
    }
}

#[test]
fn shrubs_take_the_bush_of_the_trees_they_grow_by() {
    let shrub = |x: f32| instance([x, 0.0, 0.0], 0.5, None);
    let kind = |plant: Plant| {
        let key = plant.model.entry().key;
        let piece = key.strip_prefix("woodland-bushes.kit.").expect(key);
        piece.rsplit_once('-').expect(piece).0.to_owned()
    };
    let kinds = |species: Option<TreeSpecies>| {
        (0..64)
            .map(|i| {
                let s = shrub(i as f32 * 40.0);
                let trees: Vec<_> = species
                    .map(|sp| instance([i as f32 * 40.0 + 3.0, 0.0, 0.0], 1.2, Some(sp)))
                    .into_iter()
                    .collect();
                kind(plant_shrub(&s, &trees))
            })
            .collect::<std::collections::BTreeSet<_>>()
    };
    let set = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect();
    assert_eq!(kinds(Some(TreeSpecies::Spruce)), set(&["holly", "juniper"]));
    assert_eq!(kinds(Some(TreeSpecies::Alder)), set(&["elder", "hazel"]));
    assert_eq!(kinds(Some(TreeSpecies::Beech)), set(&["hazel", "holly"]));
    assert_eq!(kinds(None), set(&["bramble", "elder", "hawthorn"]));
    // A tree beyond the neighbourhood leaves the shrub in the open.
    let far = instance([20.0, 0.0, 0.0], 1.2, Some(TreeSpecies::Spruce));
    let open = kind(plant_shrub(&shrub(0.0), &[far]));
    assert!(kinds(None).contains(&open), "{open}");
    // On the heights every bush is an evergreen, in the open too.
    for i in 0..64 {
        let high = instance([i as f32 * 40.0, 8.5, 0.0], 0.5, None);
        let bush = kind(plant_shrub(&high, &[]));
        assert!(["holly", "juniper"].contains(&bush.as_str()), "{bush}");
    }
}

#[test]
fn a_few_of_the_largest_oaks_and_beeches_are_ancient() {
    let mut ancient = std::collections::BTreeMap::new();
    let mut large = 0;
    for i in 0..2000 {
        let species = if i % 2 == 0 {
            TreeSpecies::Oak
        } else {
            TreeSpecies::Beech
        };
        let tree = instance([i as f32 * 7.3, 0.0, (i % 13) as f32], 1.7, Some(species));
        let plant = plant_tree(&tree).unwrap();
        large += 1;
        if plant.model.entry().kit == KitName::OldGrowth {
            assert_eq!(plant.model.role(), Role::Tree);
            assert!((0.6..0.85).contains(&plant.scale));
            *ancient.entry(plant.model.entry().key).or_insert(0) += 1;
        }
    }
    let total: i32 = ancient.values().sum();
    let share = total as f32 / large as f32;
    assert!((0.1..0.22).contains(&share), "{share}");
    assert_eq!(ancient.len(), 3, "{ancient:?}");
    // Small trees and conifers never are.
    for species in [TreeSpecies::Spruce, TreeSpecies::Birch, TreeSpecies::Alder] {
        for i in 0..200 {
            let tree = instance([i as f32 * 3.1, 0.0, 0.0], 1.7, Some(species));
            assert_ne!(
                plant_tree(&tree).unwrap().model.entry().kit,
                KitName::OldGrowth
            );
        }
    }
    for i in 0..200 {
        let tree = instance([i as f32 * 3.1, 0.0, 0.0], 1.0, Some(TreeSpecies::Oak));
        assert_ne!(
            plant_tree(&tree).unwrap().model.entry().kit,
            KitName::OldGrowth
        );
    }
}

#[test]
fn the_ground_is_the_drawn_triangulation() {
    // A lattice tilted along x (h = x) and bent along the b–c diagonal at one cell.
    let mut positions = lattice(4);
    for p in positions.chunks_exact_mut(3) {
        p[1] = p[0] * 0.5;
    }
    let ground = Ground {
        positions: &positions,
        resolution: 4,
        buildings: &[],
        rocks: &[],
        wetness: &[],
        biomes: &[],
        tended: &[],
        bare: &[],
    };
    let (h, n) = ground.sample(3.0, 5.0).unwrap();
    assert!((h - 1.5).abs() < 1e-5);
    assert!((n - Vec3::new(-0.5, 1.0, 0.0).normalize()).length() < 1e-5);
    assert_eq!(ground.sample(40.0, 0.0), None);
    // Raise one vertex: only its two triangles move, split along b–c.
    positions[(2 * 5 + 2) * 3 + 1] += 4.0;
    let ground = Ground {
        positions: &positions,
        resolution: 4,
        buildings: &[],
        rocks: &[],
        wetness: &[],
        biomes: &[],
        tended: &[],
        bare: &[],
    };
    // Cell (row 1, column 1) spans x, z -16..0; its d corner is the raised vertex.
    let (below, _) = ground.sample(-12.0, -12.0).unwrap(); // a-b-c triangle
    assert!((below - -6.0).abs() < 1e-5, "{below}");
    let (above, _) = ground.sample(-2.0, -2.0).unwrap(); // b-c-d triangle
    assert!((above - 2.0).abs() < 1e-5, "{above}");
}

#[test]
fn the_understory_lies_on_the_drawn_ground_under_the_trees() {
    let world = WorldConfig::from_seed_text("green hills");
    let mut by_kit = std::collections::BTreeMap::new();
    let mut pieces = 0;
    for resolution in [32, 16] {
        let config = ChunkConfig::new(64.0, resolution).unwrap();
        for (x, z) in [(0, 0), (1, 0), (2, 1), (-3, 2), (-1, -1), (0, -1)] {
            let chunk = generate_chunk(world, ChunkCoord::new(x, z), config).unwrap();
            let ground = Ground::of(&chunk);
            let cover = understory(&chunk.trees, &ground);
            assert_eq!(cover, understory(&chunk.trees, &ground));
            for plant in &cover {
                let role = plant.model.role();
                assert!(!plant.model.entry().key.contains(".roots-"));
                assert!(matches!(role, Role::Cover | Role::Wood), "{role:?}");
                let (height, normal) = ground.sample(plant.origin.x, plant.origin.z).unwrap();
                assert!((plant.origin.y - height).abs() < 1e-4);
                assert!(normal.y >= UNDERSTORY_SLOPE);
                assert!(!ground.built(plant.origin.x, plant.origin.z, 0.5));
                assert!((0.85..=1.2).contains(&plant.scale));
                // Under a tree: within 6 m of a trunk.
                assert!(chunk.trees.iter().any(|t| {
                    let d = Vec3::from_array(t.position) - plant.origin;
                    (d.x * d.x + d.z * d.z).sqrt() < 6.0
                }));
                *by_kit.entry(plant.model.entry().kit).or_insert(0) += 1;
            }
            pieces += cover.len();
        }
    }
    assert!(pieces > 100, "{pieces}");
    for kit in [KitName::OldGrowth, KitName::ForestFloor, KitName::Deadwood] {
        assert!(by_kit.get(&kit).copied().unwrap_or(0) > 0, "{by_kit:?}");
    }
    // The coarsest ring carries none.
    let coarse = generate_chunk(
        world,
        ChunkCoord::new(0, 0),
        ChunkConfig::new(64.0, 8).unwrap(),
    )
    .unwrap();
    assert!(understory(&coarse.trees, &Ground::of(&coarse)).is_empty());
}

/// Every packed plant's base against the drawn triangulation under it, at every ring's
/// lattice step, on the river route's folded ground (`examples/plant_grounding.rs` measures
/// the whole route): none floats; a tree or bush sinks no deeper than its foot's slope asks
/// ([`FOOT_SINK`] of its reach); and a bush's downhill rim (0.6 of its half-width) hangs at
/// most half a metre over the drawn ground. worldgen-core's exact surface left bushes up to
/// 0.8 m above the 2 m lattice, 2 m above the 4 m one and their rims up to 3 m.
#[test]
fn plants_stand_on_the_drawn_ground() {
    let world = WorldConfig::from_seed_text("green hills");
    let (mut bushes, mut sunk, mut steep) = (0, 0, 0);
    for resolution in [32, 16, 8] {
        let config = ChunkConfig::new(64.0, resolution).unwrap();
        // Along the river (route chunks), the bank-edge holly at (102.8, 77.4) among them.
        for (x, z) in [
            (1, 1),
            (2, 1),
            (-2, -3),
            (-2, -6),
            (-4, -6),
            (0, 10),
            (-3, 11),
        ] {
            let chunk = generate_chunk(world, ChunkCoord::new(x, z), config).unwrap();
            let ground = Ground::of(&chunk);
            let (trees, shrubs) = rooted(&chunk.trees, &chunk.shrubs, &ground, &fit());
            for (source, plant) in unpack(&pack(&chunk.trees, &chunk.shrubs, &ground, &fit()))
                .into_iter()
                .flatten()
            {
                // `pack` packs the rooted plants.
                match source {
                    Source::Tree(i) => assert_eq!(Some(plant), trees[i]),
                    Source::Shrub(i) => assert_eq!(plant, shrubs[i]),
                    Source::Cover(_) => {}
                    // On trunks, walls and rocks: `overgrowth`'s tests.
                    Source::Overgrowth(_) => continue,
                }
                let o = plant.origin;
                assert_eq!(o, plant.world_from_local.w_axis.truncate());
                let (height, normal) = ground.sample(o.x, o.z).unwrap();
                let reach = fit().reach(plant.model) * plant.scale;
                assert!(o.y <= height + 1e-3, "{o} floats over {height}");
                assert!(
                    o.y >= height - FOOT_SINK * reach - 1e-3,
                    "{o} under {height}"
                );
                sunk += usize::from(o.y < height - 0.05);
                if plant.model.is_bush() {
                    bushes += 1;
                    // On drawn ground steeper than about 45 degrees, or on a bank's lip where
                    // the foot sank its most, the rim may still hang: counted, not bounded.
                    let capped = o.y <= height - FOOT_SINK * reach + 1e-3;
                    if normal.y < 0.7 || capped {
                        steep += 1;
                        continue;
                    }
                    let rim = 0.6 * reach;
                    for i in 0..8 {
                        let a = i as f32 * std::f32::consts::FRAC_PI_4;
                        if let Some((h, _)) =
                            ground.sample(o.x + rim * a.cos(), o.z + rim * a.sin())
                        {
                            assert!(o.y - h < 0.55, "{o}: rim {} over the ground", o.y - h);
                        }
                    }
                }
            }
        }
    }
    assert!(bushes > 100 && sunk > 0, "{bushes} bushes, {sunk} sunk");
    assert!(
        steep * 10 < bushes,
        "{steep} of {bushes} bushes on steep ground or a lip"
    );
}

/// The same seed, configuration and table plant the same; another table roots the same
/// plants at other heights, never elsewhere.
#[test]
fn planting_is_a_function_of_the_table() {
    let world = WorldConfig::from_seed_text("green hills");
    let chunk = generate_chunk(
        world,
        ChunkCoord::new(-2, -3),
        ChunkConfig::new(64.0, 16).unwrap(),
    )
    .unwrap();
    let ground = Ground::of(&chunk);
    let packed = pack(&chunk.trees, &chunk.shrubs, &ground, &fit());
    assert_eq!(packed, pack(&chunk.trees, &chunk.shrubs, &ground, &fit()));
    let wide = PlantFit::from_fn(|model| {
        let mut piece = fit().piece(model);
        piece.footprint = piece.footprint.map(|side| 2.0 * side);
        piece
    });
    let other = pack(&chunk.trees, &chunk.shrubs, &ground, &wide);
    assert_ne!(packed, other);
    for (a, b) in unpack(&packed).iter().zip(&unpack(&other)) {
        let ((_, a), (_, b)) = (a.unwrap(), b.unwrap());
        assert_eq!(
            (a.model, a.origin.x, a.origin.z),
            (b.model, b.origin.x, b.origin.z)
        );
    }
}

#[test]
fn rooting_keeps_a_plants_choices() {
    let world = WorldConfig::from_seed_text("green hills");
    let coord = ChunkCoord::new(1, 1);
    let fine = generate_chunk(world, coord, ChunkConfig::new(64.0, 32).unwrap()).unwrap();
    let coarse = generate_chunk(world, coord, ChunkConfig::new(64.0, 8).unwrap()).unwrap();
    let (_, fine_bushes) = rooted(&fine.trees, &fine.shrubs, &Ground::of(&fine), &fit());
    let (_, coarse_bushes) = rooted(&coarse.trees, &coarse.shrubs, &Ground::of(&coarse), &fit());
    assert_eq!(fine_bushes.len(), coarse_bushes.len());
    for (a, b) in fine_bushes.iter().zip(&coarse_bushes) {
        assert_eq!((a.model, a.scale, a.tint), (b.model, b.scale, b.tint));
        assert_eq!((a.origin.x, a.origin.z), (b.origin.x, b.origin.z));
    }
}
