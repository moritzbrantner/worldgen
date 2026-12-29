//! The fetched kits (`apps/web-three/scripts/fetch-*.sh`) through render-engine's kit reader,
//! natively from their directories and as the page reads them: over only the files
//! [`wanted`] names. Skipped where a kit was not fetched.

use std::collections::HashMap;

use render_engine::{headless::Headless, material::NormalMapSpace, world::World};
use render_engine_kits::{Files, Kit, Loader, texture::Encoding};
use worldgen_forest::{KitName as ForestKitName, Model, PlantFit};
use worldgen_meadow::Species;
use worldgen_rocks::{KitName as RockKitName, PIECES};

use super::*;
use crate::{
    figure::{BODY, CLOTHING, FigureLayer},
    forest::{ForestKit, fit_of, kit_footprints, plant_fit},
    layers::{Dressing, GroundLayers},
    meadow::Kit as MeadowKit,
    outpost::BuildingLayer,
    rocks::{MAX_EDGE, RockKit},
    supplied_maps::SuppliedMaps,
};

/// Every kit of `layer` from its directory, `None` (with a note) unless all were fetched.
fn kits(layer: KitLayer) -> Option<Kits> {
    let (kits, missing) = Kits::dir(&fetched_dir(), [layer]);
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
    let dir = Dir(fetched_dir().join(release));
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
        let dir = Dir(fetched_dir().join(name.release()));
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
        let [width, depth, height] = fit.piece(model).footprint;
        assert_eq!(
            [width, depth, height],
            [side("width"), side("depth"), side("height")],
            "{model:?}"
        );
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
                let (a, failed_a) = RockKit::load(&from_dirs, Encoding::Rgba8);
                let (b, failed_b) = RockKit::load(&fetched, Encoding::Rgba8);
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
                        KitLayer::Figures => {
                            let (body, clothing) = (kit(BODY), kit(CLOTHING));
                            FigureLayer::load(&mut world, &mut loader, body, clothing).unwrap();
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

/// No layer transcodes a map the page's workers transcoded: with every fetched kit's maps
/// supplied in the encoding the page asks for ([`map_encoding`]), and their files unreadable,
/// each layer loads.
#[test]
fn every_layer_takes_the_maps_the_page_supplies() {
    for layer in KitLayer::ALL {
        let mut supplied = Kits::default();
        let mut fetched_all = true;
        for release in layer.releases() {
            let dir = fetched_dir().join(release);
            fetched_all &= dir.join("manifest.json").exists();
            if fetched_all {
                supplied
                    .insert(release, SuppliedMaps::new(Dir(dir)))
                    .unwrap();
            }
        }
        if !fetched_all {
            eprintln!("{layer:?}: skipped, not fetched");
            continue;
        }
        let kit = |release| supplied.get(release).unwrap();
        let (world, loader) = (&mut World::mirrored(), &mut Loader::new(Encoding::Bc7));
        match layer {
            KitLayer::Rocks => {
                assert_eq!(RockKit::load(&supplied, Encoding::Bc7).1, [""; 0]);
            }
            KitLayer::Meadow => {
                MeadowKit::read_with_encoding(kit(MEADOW), Encoding::Bc7).unwrap();
            }
            KitLayer::Forest => {
                assert_eq!(ForestKit::load(world, loader, &supplied).1, [""; 0]);
            }
            KitLayer::Buildings => {
                BuildingLayer::load(world, loader, kit(OUTPOST)).unwrap();
            }
            KitLayer::Ground => {
                GroundLayers::load(world, kit(TERRAIN)).unwrap();
            }
            KitLayer::SurfaceDetail => {
                Dressing::load(world, loader, kit(SURFACE_DETAIL)).unwrap();
            }
            KitLayer::Figures => {
                FigureLayer::load(world, loader, kit(BODY), kit(CLOTHING)).unwrap();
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
            let kit = kits.get(model.entry().kit.release()).unwrap();
            let declared = kit.lod_chain(&model.key()).expect("tree LOD policy");
            let distances = declared.levels[..2]
                .iter()
                .map(|level| level.reference_max_distance.unwrap())
                .collect::<Vec<_>>();
            assert_eq!(source.switch, distances, "{model:?}");
            assert!(distances[0] >= 60.0 && distances[1] >= 180.0, "{model:?}");
            if model.entry().kit == ForestKitName::Pines {
                assert_eq!(distances, [90.0, 300.0], "{model:?}");
            }
            // A dead tree has no crown.
            let dead = model.key().contains("dead");
            assert_eq!(source.crown.is_none(), dead, "{}", model.key());
            assert!(
                source.crown.is_none_or(|c| c.center.y - c.radii.y > 0.0),
                "{}",
                model.key()
            );
        }
        if model.entry().kit == ForestKitName::ForestFloor {
            assert_eq!(source.switch, vec![40.0, 60.0], "{model:?}");
            assert!(source.levels.last().is_some_and(|l| l.parts.is_empty()));
        }
    }
    // Check the material path each producer actually declares on each model.
    for (model, source) in &forest.models {
        let kit = kits.get(model.entry().kit.release()).unwrap();
        let Some(piece) = kit.piece(&model.key()) else {
            continue;
        };
        let parts = &source.levels[0].parts;
        if piece.json["growth"]["generator"] == "MTree" {
            assert_eq!(parts.len(), 2, "{} bark and leaf atlases", model.key());
            assert!(
                parts
                    .iter()
                    .all(|p| p.standard.normal_map_space == NormalMapSpace::Tangent
                        && p.standard.normal_map_texture.is_some()),
                "{}",
                model.key()
            );
        }
        if piece.json.get("highToLow").is_some() && model.entry().kit == ForestKitName::Trees {
            assert!(
                parts
                    .iter()
                    .any(|p| p.standard.normal_map_space == NormalMapSpace::Object
                        && p.standard.occlusion_texture.is_some()),
                "{} baked wood",
                model.key()
            );
        }
    }
}

/// The rock kits load whole: every piece the rocks draw at its levels, coarser each, with
/// tangents wherever a tangent-space normal map is drawn, textures at most [`MAX_EDGE`].
#[test]
fn the_fetched_rock_kits_load() {
    let Some(kits) = kits(KitLayer::Rocks) else {
        return;
    };
    let (kit, failed) = RockKit::load(&kits, Encoding::Rgba8);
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

/// Something a Rapier collider can be made of.
fn assert_solid(key: &str, collision: &Collision) {
    let (vertices, few) = match collision {
        Collision::Pieces { vertices, pieces } => (vertices, pieces.is_empty()),
        Collision::Mesh {
            vertices,
            triangles,
            ..
        } => (vertices, triangles.len() < 12 || triangles.len() % 3 != 0),
    };
    assert!(
        vertices.len() >= 12 && vertices.len() % 3 == 0 && !few,
        "{key}"
    );
}

/// Every solid rock piece's kit declares what the page's Rapier colliders take (`docs/rocks.md`),
/// read from the descriptor alone (as the page has it before any map).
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
        let Some((_, collision)) = collisions.iter().find(|(i, _)| *i == index) else {
            panic!("{}: no collision", piece.key);
        };
        assert_solid(piece.key, collision);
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
    assert!(piece_collision(&kit, key).is_some());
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
    let compressed =
        MeadowKit::read_with_encoding(kits.get(MEADOW).unwrap(), Encoding::Bc7).unwrap();
    assert_eq!(kit.triangles(), compressed.triangles());
    assert_eq!(compressed.atlas.levels.len(), kit.atlas.levels.len());
    assert_eq!(
        compressed.atlas.format,
        render_engine::wgpu::TextureFormat::Bc7RgbaUnormSrgb
    );
    for (level, bytes) in compressed.atlas.levels.iter().enumerate() {
        let w = (kit.atlas.width >> level).max(1);
        let h = (kit.atlas.height >> level).max(1);
        assert_eq!(bytes.len(), (w.div_ceil(4) * h.div_ceil(4) * 16) as usize);
        assert_eq!(kit.atlas.levels[level].len(), (w * h * 4) as usize);
    }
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
        // The set declares every layer hex tiled (render-engine#550), each with its own seed.
        let layers =
            std::iter::once(base).chain(ground.surface.overlays.iter().flatten().map(|o| o.layer));
        let seeds: Vec<u32> = layers
            .map(|layer| match layer.stochastic {
                render_engine::material::Stochastic::Hex(hex) => hex.seed,
                other => panic!("not hex tiled: {other:?}"),
            })
            .collect();
        assert_eq!(seeds, crate::layers::GROUND_HEX_SEEDS);
        // The ways' surfaces (#266): each the rules draw, in the same arrays; a hex-tiled one
        // with its own seed, the cobbles (a structured layer) plain as the set declares.
        for surface in crate::ways::way_surfaces() {
            let layer = ground.way(surface).expect("a way layer the rules draw");
            match layer.stochastic {
                render_engine::material::Stochastic::Hex(hex) => assert_eq!(
                    hex.seed,
                    crate::layers::WAY_HEX_SEEDS[usize::from(surface.index())]
                ),
                render_engine::material::Stochastic::None => {
                    assert_eq!(surface, worldgen_core::settlements::WaySurface::Cobble)
                }
            }
        }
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

#[test]
fn outpost_cross_fades_only_the_levels_allowed_on_each_tier() {
    use crate::outpost::{LodView, ShownBuildings};
    use worldgen_outpost::{BuildingPlacement, BuildingPlan, RoofVariant, Tier};

    let Some(kits) = kits(KitLayer::Buildings) else {
        return;
    };
    let mut world = World::mirrored();
    let layer = BuildingLayer::load(
        &mut world,
        &mut Loader::default(),
        kits.get(OUTPOST).unwrap(),
    )
    .unwrap();
    let house = BuildingPlacement {
        position: [0.; 3],
        yaw: 0.0,
        plan: BuildingPlan::Farmhouse,
        roof: RoofVariant::Slate,
        ground_rise: 1.7,
        foundation: 1.3,
        door_drop: 0.6,
    };
    for (tier, first) in [(Tier::High, 0), (Tier::Low, 1)] {
        let view = |x| LodView {
            eye: glam::Vec3::new(x, 3., 0.),
            tan_half_fov: 30f32.to_radians().tan(),
            tier,
        };
        let mut shown = ShownBuildings::default();
        let houses = std::slice::from_ref(&house);
        let edge = (5..300)
            .find(|&x| layer.level(&house, &view(x as f32)) != first)
            .unwrap();
        let mid = view(edge as f32 * 0.96);
        shown.update(&mut world, &layer, houses, &mid);
        let next = layer.level(&house, &view(edge as f32));
        assert_eq!(
            shown.instances(),
            layer.instances(&house, first).len() + layer.instances(&house, next).len()
        );
        assert_eq!(shown.update(&mut world, &layer, houses, &mid), 0);
        shown.update(&mut world, &layer, houses, &view(5.));
        assert_eq!(shown.instances(), layer.instances(&house, first).len());
        shown.clear(&mut world);
    }
}

/// One piece's descriptor entry (`assets[]`), read beside the reader, which does not state
/// `attach` and `fit` (render-engine#566's bridge, as for the footprints).
fn entry<'a, F: Files>(kit: &'a Kit<F>, key: &str) -> &'a serde_json::Value {
    &kit.piece(key)
        .unwrap_or_else(|| panic!("{key} not in its kit"))
        .json
}

fn close(value: &serde_json::Value, expected: f32, what: &str) {
    let value = value.as_f64().unwrap_or_else(|| panic!("{what}: {value}")) as f32;
    assert!(
        (value - expected).abs() < 2e-3,
        "{what}: the kit has {value}, placement {expected}"
    );
}

/// The ivy and moss kits' fits and sizes `worldgen_forest::overgrowth` places by: what the
/// fetched descriptors declare, through the plants' fit generation is given ([`plant_fit`],
/// `Sizes`), agrees with the meshes, and the few bounds no kit declares are the meshes'. Each
/// piece goes where its `attach` says its origin goes. Skipped where they were not fetched.
#[test]
fn the_overgrowth_fits_are_the_fetched_kits() {
    use worldgen_forest::overgrowth::*;
    let Some(kits) = kits(KitLayer::Forest) else {
        return;
    };
    let (ivy, moss) = (kits.get("ivy").unwrap(), kits.get("moss").unwrap());
    let attach = [
        (ivy, "ivy.kit.wall-patch", "wall"),
        (ivy, "ivy.kit.runner", "wall"),
        (ivy, "ivy.kit.corner-wrap", "corner"),
        (ivy, "ivy.kit.column-wrap", "column"),
        (ivy, "ivy.kit.ground-creeper", "ground"),
        (moss, "moss.kit.top-cap", "top"),
        (moss, "moss.kit.foot-ring", "foot"),
        (moss, "moss.kit.step-strip", "block-foot"),
        (moss, "moss.kit.corner-strip", "block-foot"),
        (moss, "moss.kit.ground-mat", "ground"),
        (moss, "moss.kit.scatter", "ground"),
    ];
    for (kit, key, expected) in attach {
        assert_eq!(entry(kit, key)["attach"], expected, "{key}");
    }
    let sizes = Sizes::of(&plant_fit(&kits).expect("every forest kit declares its fit"));
    let bounds = |kit, key| kit_bounds(kit, key);
    close(
        &entry(ivy, "ivy.kit.column-wrap")["fit"]["radius"],
        sizes.wrap_radius,
        "wrap radius",
    );
    close(
        &entry(ivy, "ivy.kit.corner-wrap")["fit"]["front"],
        sizes.corner_front,
        "corner front",
    );
    let (min, max) = bounds(ivy, "ivy.kit.corner-wrap");
    assert!((-min.z - CORNER_SIDE).abs() < 2e-3, "{min}");
    assert!((max.y - sizes.corner_height).abs() < 2e-3, "{max}");
    for (key, left, ([lo, hi], height)) in [
        ("ivy.kit.wall-patch", WALL_PATCH_LEFT, sizes.wall_patch),
        ("ivy.kit.runner", RUNNER_LEFT, sizes.runner),
    ] {
        let (min, max) = bounds(ivy, key);
        let found = [min.x, min.x, max.x, max.y];
        let expected = [left, lo, hi, height];
        assert!(
            found
                .iter()
                .zip(expected)
                .all(|(f, e)| (f - e).abs() < 2e-3),
            "{key}: {found:?} {expected:?}"
        );
    }
    let (min, _) = bounds(ivy, "ivy.kit.ground-creeper");
    assert!((-min.z - CREEPER_BACK).abs() < 2e-3, "{min}");
    close(
        &entry(moss, "moss.kit.foot-ring")["fit"]["halfWidth"],
        sizes.ring_half_width,
        "ring",
    );
    for (key, half) in [
        ("moss.kit.step-strip", sizes.step_strip_half),
        ("moss.kit.corner-strip", sizes.corner_strip_half),
    ] {
        let (min, max) = bounds(moss, key);
        assert!(
            (max.x - half).abs() < 2e-3 && (min.x + half).abs() < 2e-3,
            "{key}"
        );
    }
}

fn kit_bounds<F: Files>(kit: &Kit<F>, key: &str) -> (glam::Vec3, glam::Vec3) {
    kit.piece(key)
        .and_then(|p| p.bounds())
        .unwrap_or_else(|| panic!("{key}: no bounds"))
}

/// The openings the ivy and moss keep clear of are the outpost kit's: every window, door and
/// chimney its compositions put in a wall. Skipped where the kit was not fetched.
#[test]
fn the_overgrowth_openings_are_the_fetched_compositions() {
    use worldgen_core::BuildingPlan;
    use worldgen_forest::overgrowth::{Side, openings};
    let Some(kits) = kits(KitLayer::Buildings) else {
        return;
    };
    let descriptor = kits.get(OUTPOST).unwrap().descriptor().unwrap();
    for plan in BuildingPlan::ALL {
        let composition = &descriptor["compositions"][plan.composition()];
        let [width, depth] = plan.footprint();
        let mut found = Vec::new();
        for item in composition["items"].as_array().unwrap() {
            let module = item["key"].as_str().unwrap().rsplit('.').next().unwrap();
            if !matches!(module, "wall-window" | "wall-door" | "chimney") {
                continue;
            }
            let t = &item["translation"];
            let (x, z) = (t[0].as_f64().unwrap() as f32, t[2].as_f64().unwrap() as f32);
            let (side, s) = if (z - depth * 0.5).abs() < 1e-3 {
                (Side::Front, x)
            } else if (z + depth * 0.5).abs() < 1e-3 {
                (Side::Back, x)
            } else if (x - width * 0.5).abs() < 1e-3 {
                (Side::East, z)
            } else {
                assert!((x + width * 0.5).abs() < 1e-3, "{plan:?} {item}");
                (Side::West, z)
            };
            found.push((side, s, module));
        }
        assert_eq!(found.len(), openings(plan).len(), "{plan:?} {found:?}");
        for (side, s, module) in found {
            assert!(
                openings(plan)
                    .iter()
                    .any(|&(o, c, _)| o == side && (c - s).abs() < 1e-3),
                "{plan:?}: {module} at {side:?} {s} is not an opening"
            );
        }
    }
}

/// The outward planes of the convex hull of a few `corners`, each as its normal and distance: those
/// through three corners that have no other before them.
fn hull_planes(corners: &[glam::Vec3]) -> Vec<glam::Vec4> {
    let mut planes: Vec<glam::Vec4> = Vec::new();
    for (i, &a) in corners.iter().enumerate() {
        for (j, &b) in corners.iter().enumerate().skip(i + 1) {
            for &c in &corners[j + 1..] {
                let normal = (b - a).cross(c - a);
                // Three corners almost in a line have no direction to trust.
                if normal.length() < 1e-3 {
                    continue;
                }
                let normal = normal.normalize();
                for normal in [normal, -normal] {
                    let plane = normal.extend(-normal.dot(a));
                    if !planes.iter().any(|known| known.abs_diff_eq(plane, 1e-3))
                        && corners.iter().all(|&p| normal.dot(p - a) < 1e-3)
                    {
                        planes.push(plane);
                    }
                }
            }
        }
    }
    planes
}

/// What a player collides with stands where the houses and their furniture are drawn: next to no
/// drawn point lies further than 8 cm out of the solids, at whatever roof, steps and foundation.
/// Leaves are walked through. Skipped where the kit was not fetched.
#[test]
fn the_houses_solids_cover_what_is_drawn() {
    use worldgen_core::{BuildingPlacement, BuildingPlan, Furnishing, RoofVariant};
    let Some(kits) = kits(KitLayer::Buildings) else {
        return;
    };
    let kit = kits.get(OUTPOST).unwrap();
    let compositions = Compositions::from_descriptor(kit.descriptor().unwrap()).unwrap();
    let variants: BTreeMap<_, _> = worldgen_core::interior_assets().collect();
    for (plan, roof) in BuildingPlan::ALL.into_iter().zip([
        RoofVariant::Shingle,
        RoofVariant::Slate,
        RoofVariant::Shingle,
    ]) {
        for (door_drop, foundation) in [(0.0, 0.0), (0.3, 0.3), (0.95, 1.2)] {
            let building = BuildingPlacement {
                position: [0.0; 3],
                yaw: 0.0,
                plan,
                roof,
                ground_rise: 0.0,
                foundation,
                door_drop,
            };
            let solids: Vec<_> = worldgen_core::building_solids(&building)
                .iter()
                .map(|solid| {
                    let corners = solid.as_chunks::<3>().0.iter().map(|&p| p.into());
                    hull_planes(&corners.collect::<Vec<_>>())
                })
                .collect();
            let shell = compositions
                .placed(&building, 0, |(key, variant)| kit.has(key, variant))
                .into_iter()
                .map(|part| (part.key.0, part.key.1, part.transform));
            let room = plan
                .fixtures()
                .into_iter()
                .filter(|item| !matches!(item.kind, Furnishing::Plant | Furnishing::Flower))
                .map(|item| {
                    let key = item.kind.key();
                    (key.to_owned(), variants[key].to_owned(), item.transform())
                });
            let (mut points, mut out) = (0, Vec::new());
            for (key, variant, transform) in shell.chain(room) {
                for part in &kit.scene(&key, &variant).unwrap().parts {
                    for &p in &part.mesh.positions {
                        let p = transform.transform_point3(p);
                        points += 1;
                        let before = |plane: &glam::Vec4| plane.dot(p.extend(1.0));
                        let off = solids
                            .iter()
                            .map(|planes| planes.iter().map(before).fold(f32::MIN, f32::max))
                            .fold(f32::MAX, f32::min);
                        if off > 0.08 {
                            out.push((off, key.clone(), p));
                        }
                    }
                }
            }
            assert!(points > 5000, "{plan:?}: {points} points");
            assert!(
                out.len() * 200 < points && out.iter().all(|(off, ..)| *off < 0.15),
                "{plan:?}, {door_drop} m to the door: {} of {points}, {:?}",
                out.len(),
                out.iter().max_by(|a, b| a.0.total_cmp(&b.0))
            );
        }
    }
}

/// `worldgen_forest::overgrowth`'s measured table against the fetched kits' meshes: every
/// moss cap hangs nowhere over its stone by more than its tolerance. Skipped where the kits were not fetched.
#[test]
fn the_overgrowth_sites_are_the_fetched_meshes() {
    use crate::sites::{self, Site, Surface};
    use worldgen_forest::overgrowth::ROCK_TOPS;
    let (Some(forest), Some(rocks)) = (kits(KitLayer::Forest), kits(KitLayer::Rocks)) else {
        return;
    };
    let cap = sites::moss_cap(forest.get("moss").unwrap()).unwrap();
    let mut surfaces = HashMap::new();
    for top in ROCK_TOPS {
        let piece = PIECES.iter().find(|p| p.key == top.key).unwrap();
        let release = piece.kit.release();
        let surface = surfaces
            .entry(top.key)
            .or_insert_with(|| Surface::of(rocks.get(release).unwrap(), top.key).unwrap());
        let site = Site {
            centre: glam::Vec3::from_array(top.centre),
            normal: glam::Vec3::from_array(top.normal),
            scale: top.scale,
            turn: top.turn,
        };
        let (gap, poking) = sites::cap_gap(surface, cap, site)
            .unwrap_or_else(|| panic!("{top:?}: runs off its stone"));
        // The table rounds to the millimetre.
        assert!(
            gap <= sites::float_tolerance(release) + 0.004,
            "{top:?}: hangs {gap} m over"
        );
        assert!(poking <= 0.05, "{top:?}: the stone pokes through {poking}");
    }
}

/// Every tree the forests plant collides: as its kit's convex pieces, or as the trunk's mesh of a
/// kit from before those. Dead wood does as pieces or not at all, and branch piles never do.
#[test]
fn the_fetched_trees_say_what_they_collide_as() {
    let Some(kits) = kits(KitLayer::Forest) else {
        return;
    };
    let collisions = tree_collisions(&kits);
    for model in Model::all().filter(|m| m.is_tree()) {
        let (_, collision) = collisions
            .iter()
            .find(|(m, _)| *m == model)
            .unwrap_or_else(|| panic!("{}: no collision", model.key()));
        assert_solid(&model.key(), collision);
    }
    for (model, collision) in wood_collisions(&kits) {
        assert_solid(&model.key(), &collision);
        assert!(matches!(collision, Collision::Pieces { .. }));
        assert!(!model.key().contains("branch"), "{}", model.key());
    }
}

/// A kit's convex pieces are read whole or not at all, so a tree without them, or with one that
/// names a vertex that is not there, falls back to its trunk's mesh.
#[test]
fn collision_pieces_are_read_whole_or_not_at_all() {
    let read = |pieces: serde_json::Value| {
        read_pieces(&serde_json::json!({
            "vertices": [[0, 0, 0], [1, 0, 0], [0, 1, 0], [0, 0, 1.5], [1, 1, 1]],
            "pieces": pieces,
        }))
    };
    let (vertices, pieces) = read(serde_json::json!([[0, 1, 2, 3], [1, 2, 3, 4]])).unwrap();
    assert_eq!(vertices[9..12], [0.0, 0.0, 1.5]);
    assert_eq!(pieces, [[0, 1, 2, 3], [1, 2, 3, 4]]);
    assert_eq!(read(serde_json::json!([[0, 1, 2, 5]])), None);
    assert_eq!(read(serde_json::json!([[0, 1, 2]])), None);
    assert_eq!(read(serde_json::json!([])), None);
    assert_eq!(read_pieces(&serde_json::Value::Null), None);
}
