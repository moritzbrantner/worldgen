//! The fetched kits (`apps/web-three/scripts/fetch-*.sh`) through render-engine's kit reader,
//! natively from their directories and as the page reads them: over only the files
//! [`wanted`] names. Skipped where a kit was not fetched.

use std::collections::HashMap;

use render_engine::{headless::Headless, material::NormalMapSpace, world::World};
use render_engine_kits::{Files, Kit, Loader};
use worldgen_forest::{KitName as ForestKitName, Model, PlantFit};
use worldgen_meadow::Species;
use worldgen_rocks::{KitName as RockKitName, PIECES};

use super::*;
use crate::{
    forest::{ForestKit, fit_of, kit_footprints, plant_fit},
    layers::{Dressing, GroundLayers},
    meadow::Kit as MeadowKit,
    outpost::BuildingLayer,
    rocks::{MAX_EDGE, RockKit},
};

/// Where `apps/web-three/scripts/fetch-*.sh` put the kits.
fn fetched() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/web-three/public/kits")
}

/// Every kit of `layer` from its directory, `None` (with a note) unless all were fetched.
fn kits(layer: KitLayer) -> Option<Kits> {
    let (kits, missing) = Kits::dir(&fetched(), [layer]);
    if !missing.is_empty() {
        eprintln!("{layer:?}: skipped ({missing:?})");
        return None;
    }
    Some(kits)
}

fn headless() -> Option<Headless> {
    Headless::new()
        .inspect_err(|e| eprintln!("no GPU adapter: skipped ({e:?})"))
        .ok()
}

/// `release` as the page reads it: its manifest, its descriptor and the files [`wanted`] names,
/// fetched (here: read) from its directory, and nothing else.
fn as_fetched(release: &str) -> HashMap<String, Vec<u8>> {
    let dir = Dir(fetched().join(release));
    let mut files = HashMap::new();
    let manifest = dir.read("manifest.json").unwrap().into_owned();
    for path in Kit::<HashMap<String, Vec<u8>>>::descriptor_paths(&manifest).unwrap() {
        files.insert(path.clone(), dir.read(&path).unwrap().into_owned());
    }
    files.insert("manifest.json".to_owned(), manifest);
    let kit = Kit::open(&files).unwrap();
    let wanted = wanted(release, &kit, &KitLayer::ALL);
    drop(kit);
    for path in wanted {
        let bytes = dir.read(&path).unwrap_or_else(|e| panic!("{release}: {e}"));
        files.insert(path, bytes.into_owned());
    }
    files
}

/// The plants' fit generation is given (#205) is what the fetched forest kits declare: natively
/// from their directories ([`plant_fit`]) and as the page reads it from their manifests and
/// descriptors alone, before any model ([`kit_footprints`]), through the floats the page hands
/// its generation worker; each model's footprint the descriptor's own, a bush's foot half its
/// wider side. Skipped where a forest kit was not fetched.
#[test]
fn generation_is_given_the_fit_the_kits_declare() {
    let Some(kits) = kits(KitLayer::Forest) else {
        return;
    };
    let fit = plant_fit(&kits).expect("every forest kit declares its fit");
    let mut staged = BTreeMap::new();
    for name in ForestKitName::ALL {
        let dir = Dir(fetched().join(name.release()));
        let manifest = dir.read("manifest.json").unwrap().into_owned();
        let mut files = HashMap::new();
        for path in Kit::<HashMap<String, Vec<u8>>>::descriptor_paths(&manifest).unwrap() {
            files.insert(path.clone(), dir.read(&path).unwrap().into_owned());
        }
        files.insert("manifest.json".to_owned(), manifest);
        staged.extend(kit_footprints(name, &Kit::open(&files).unwrap()).unwrap());
    }
    assert_eq!(fit_of(&staged).as_ref(), Some(&fit));
    assert_eq!(PlantFit::from_floats(&fit.to_floats()), Ok(fit.clone()));
    let mut bushes = 0;
    for model in Model::all() {
        let release = model.entry().kit.release();
        let piece = kits.get(release).unwrap().piece(&model.key()).unwrap();
        let declared = &piece.json["footprint"];
        let side = |name: &str| declared[name].as_f64().unwrap() as f32;
        let [width, depth] = fit.footprint(model);
        assert_eq!([width, depth], [side("width"), side("depth")], "{model:?}");
        if model.is_bush() {
            assert_eq!(fit.reach(model), 0.5 * width.max(depth), "{model:?}");
            bushes += 1;
        }
    }
    assert!(bushes >= 12, "{bushes} bushes");
}

/// The page's fetch set reads every layer as the directories do.
#[test]
fn the_page_fetches_what_the_layers_read() {
    for layer in KitLayer::ALL {
        let Some(from_dirs) = kits(layer) else {
            continue;
        };
        let mut fetched = Kits::default();
        for release in layer.releases() {
            fetched.insert(release, as_fetched(release)).unwrap();
        }
        match layer {
            KitLayer::Rocks => {
                let (a, failed_a) = RockKit::load(&from_dirs);
                let (b, failed_b) = RockKit::load(&fetched);
                assert_eq!((failed_a, failed_b), (vec![], vec![]));
                assert_eq!(a.pieces.len(), b.pieces.len());
                assert_eq!(a.textures.len(), b.textures.len());
            }
            KitLayer::Meadow => {
                let a = MeadowKit::read(from_dirs.get(MEADOW).unwrap()).unwrap();
                let b = MeadowKit::read(fetched.get(MEADOW).unwrap()).unwrap();
                assert_eq!(a.triangles(), b.triangles());
            }
            _ => {
                let Some(gpu) = headless() else { return };
                let mut world = World::new(gpu.renderer());
                for kits in [&from_dirs, &fetched] {
                    let mut loader = Loader::default();
                    let kit = |release| kits.get(release).unwrap();
                    match layer {
                        KitLayer::Forest => {
                            let (forest, failed) = ForestKit::load(&mut world, &mut loader, kits);
                            assert_eq!(failed, Vec::<String>::new());
                            assert_eq!(forest.models.len(), Model::all().count());
                        }
                        KitLayer::Buildings => {
                            BuildingLayer::load(&mut world, &mut loader, kit(OUTPOST)).unwrap();
                        }
                        KitLayer::Ground => {
                            GroundLayers::load(&mut world, kit(TERRAIN)).unwrap();
                        }
                        _ => {
                            Dressing::load(&mut world, &mut loader, kit(SURFACE_DETAIL)).unwrap();
                        }
                    }
                }
            }
        }
    }
}

/// The forests' kits load whole: every model at its levels, coarser each, with `_WIND` on the
/// trees and the descriptors' switch distances; ground cover ends at its kit's distance.
#[test]
fn the_fetched_forest_kits_load() {
    let Some(kits) = kits(KitLayer::Forest) else {
        return;
    };
    let Some(gpu) = headless() else { return };
    let mut world = World::new(gpu.renderer());
    let (forest, failed) = ForestKit::load(&mut world, &mut Loader::default(), &kits);
    assert_eq!(failed, Vec::<String>::new());
    assert_eq!(forest.models.len(), Model::all().count());
    for (model, source) in &forest.models {
        assert_eq!(source.levels.len(), source.switch.len() + 1, "{model:?}");
        assert!(source.switch.windows(2).all(|w| w[0] < w[1]), "{model:?}");
        let triangles: Vec<usize> = source.levels.iter().map(|l| l.triangles).collect();
        assert!(
            triangles.windows(2).all(|w| w[1] < w[0]),
            "{model:?} {triangles:?}"
        );
        if matches!(
            model.entry().kit,
            ForestKitName::Trees | ForestKitName::Pines
        ) {
            assert!(source.levels.iter().all(|l| l.wind_weights()), "{model:?}");
            assert_eq!(source.switch[..2], [90.0, 300.0], "{model:?}");
            let crown = source.crown.expect("declared crown");
            assert!(crown.center.y - crown.radii.y > 0.0, "{model:?} {crown:?}");
        }
        if model.entry().kit == ForestKitName::ForestFloor {
            assert_eq!(source.switch, vec![40.0, 60.0], "{model:?}");
            assert!(source.levels.last().is_some_and(|l| l.parts.is_empty()));
        }
    }
    // The tree kits' baked levels: object-space normal maps, occlusion on `TEXCOORD_1`.
    let baked = forest
        .models
        .values()
        .flat_map(|m| &m.levels)
        .flat_map(|l| &l.parts)
        .any(|p| {
            p.standard.normal_map_space == NormalMapSpace::Object
                && p.standard.occlusion_texture.is_some()
        });
    assert!(
        baked,
        "the reader draws the trees' baked levels as the kits state them"
    );
}

/// The rock kits load whole: every piece the rocks draw at its levels, coarser each, with
/// tangents wherever a tangent-space normal map is drawn, textures at most [`MAX_EDGE`].
#[test]
fn the_fetched_rock_kits_load() {
    let Some(kits) = kits(KitLayer::Rocks) else {
        return;
    };
    let (kit, failed) = RockKit::load(&kits);
    assert_eq!(failed, Vec::<String>::new());
    assert_eq!(kit.pieces.len(), PIECES.len());
    for (&index, piece) in &kit.pieces {
        let key = PIECES[index].key;
        assert!(piece.levels.len() >= 2, "{key}");
        assert_eq!(piece.levels.len(), piece.switch.len() + 1, "{key}");
        let triangles: Vec<usize> = piece
            .levels
            .iter()
            .map(|parts| parts.iter().map(|p| p.mesh.indices.len() / 3).sum())
            .collect();
        assert!(
            triangles.windows(2).all(|w| w[1] < w[0]),
            "{key} {triangles:?}"
        );
        for part in piece.levels.iter().flatten() {
            let material = &kit.materials[part.material];
            if material.normal_texture.is_some()
                && material.material.normal_map_space == NormalMapSpace::Tangent
            {
                assert_eq!(part.mesh.tangents.len(), part.mesh.positions.len(), "{key}");
            }
        }
    }
    let pebbles = PIECES
        .iter()
        .position(|p| p.key.ends_with("pebbles"))
        .unwrap();
    assert_eq!(kit.pieces[&pebbles].max_distance, Some(60.0));
    assert!(kit.materials.iter().any(|m| {
        m.kit == RockKitName::CragKit && m.material.normal_map_space == NormalMapSpace::Object
    }));
    assert!(
        kit.textures
            .iter()
            .all(|t| t.width <= MAX_EDGE && t.height <= MAX_EDGE && t.levels.len() > 1)
    );
}

/// Every solid rock piece's kit declares the closed collision mesh the page's Rapier colliders
/// take (`docs/rocks.md`), read from the descriptor alone (as the page has it before any map).
#[test]
fn the_fetched_rock_kits_declare_their_collision() {
    let Some(kits) = kits(KitLayer::Rocks) else {
        return;
    };
    let collisions = rock_collisions(&kits);
    for (index, piece) in PIECES.iter().enumerate() {
        if piece.collider() == worldgen_rocks::Collider::None {
            continue;
        }
        let Some((_, vertices, triangles)) = collisions.iter().find(|(i, ..)| *i == index) else {
            panic!("{}: no collisionMesh", piece.key);
        };
        assert!(
            vertices.len() >= 12 && vertices.len() % 3 == 0,
            "{}",
            piece.key
        );
        assert!(
            triangles.len() >= 12 && triangles.len() % 3 == 0,
            "{}",
            piece.key
        );
    }
    // As the page reads it: the descriptor without the scenes and maps.
    let release = RockKitName::Limestone.release();
    let files = as_fetched(release);
    let manifest = files["manifest.json"].clone();
    let mut descriptor_only: HashMap<String, Vec<u8>> =
        Kit::<HashMap<String, Vec<u8>>>::descriptor_paths(&manifest)
            .unwrap()
            .into_iter()
            .map(|path| (path.clone(), files[&path].clone()))
            .collect();
    descriptor_only.insert("manifest.json".to_owned(), manifest);
    let kit = Kit::open(descriptor_only).unwrap();
    let key = PIECES
        .iter()
        .find(|p| p.kit == RockKitName::Limestone && p.collider() != worldgen_rocks::Collider::None)
        .unwrap()
        .key;
    assert!(rock_collision(&kit, key).is_some());
}

/// The meadow kit reads whole: each species at full detail and `lod1`, feet at the root.
#[test]
fn the_fetched_meadow_kit_loads() {
    let Some(kits) = kits(KitLayer::Meadow) else {
        return;
    };
    let kit = MeadowKit::read(kits.get(MEADOW).unwrap()).unwrap();
    assert_eq!(kit.meshes.len(), Species::ALL.len());
    for [full, lod1] in &kit.meshes {
        assert!(lod1.indices.len() < full.indices.len());
        for mesh in [full, lod1] {
            let low = mesh.positions.iter().map(|p| p.y).fold(f32::MAX, f32::min);
            let high = mesh.positions.iter().map(|p| p.y).fold(f32::MIN, f32::max);
            assert!((-0.05..=0.0).contains(&low) && high < 0.9, "{low} {high}");
        }
    }
    assert!(kit.atlas.levels.len() > 1);
}

/// The textured ground's four layers, the surface detail's maps and the buildings load.
#[test]
fn the_fetched_ground_detail_and_buildings_load() {
    let Some(gpu) = headless() else { return };
    let mut world = World::new(gpu.renderer());
    let mut loader = Loader::default();
    if let Some(kits) = kits(KitLayer::Ground) {
        let ground =
            GroundLayers::load(&mut world, kits.get(TERRAIN).unwrap()).expect("the terrain set");
        for mean in ground.means {
            assert!(mean.min_element() > 0.0 && mean.max_element() < 1.0);
        }
        let base = ground.surface.base;
        assert!(base.normal.is_some() && (0.2..=1.0).contains(&base.perceptual_roughness));
    }
    if let Some(kits) = kits(KitLayer::SurfaceDetail) {
        let dressing = Dressing::load(&mut world, &mut loader, kits.get(SURFACE_DETAIL).unwrap())
            .expect("the surface-detail set");
        assert!(dressing.terrain.is_some() && dressing.rock.is_some());
        assert!(dressing.trunk.is_some() && dressing.bark_broadleaf.is_some());
    }
    if let Some(kits) = kits(KitLayer::Buildings) {
        BuildingLayer::load(&mut world, &mut loader, kits.get(OUTPOST).unwrap())
            .expect("the outpost kit");
    }
}
