//! Ecological scattering (#90) on the synthetic valley: identity independent
//! of tiling, order and LOD; spacing, protection and corridor invariants;
//! seed isolation; accepted placements; refused inputs. Set
//! `WORLDGEN_GEOGRAPHY_FIXTURE` to a real fixture's `fixture.json` (Delving
//! Heights) to check the same invariants on it.

use worldgen_core::synthetic;

use serde_json::Value;
use synthetic::Synthetic;
use worldgen_core::{
    AmplifiedTerrain, AmplifySettings, AuthoredConstraints, ErosionSettings, ErosionWorkbench,
    GeographyFixture, ImportedGeography, InputSurface, Placement, PlacementKind, PlacementOrigin,
    ScatterConflictKind, ScatterError, ScatterGround, ScatterGuideSource, ScatterGuides,
    ScatterRect, ScatterSettings, ScatterWorkbench, placement_diff, sort_placements,
};
use worldgen_core::{
    Band, CanopySettings, GrassSpeciesSettings, SCATTER_CHANNELS, ScatterSpeciesSettings,
};

struct Setup {
    terrain: AmplifiedTerrain,
    ground: ScatterGround,
    guides: ScatterGuides,
}

fn setup_from(fixture: Value, channel_area: Option<f64>) -> Setup {
    let parsed: GeographyFixture = serde_json::from_value(fixture.clone()).unwrap();
    let geography = ImportedGeography::from_fixture(parsed).unwrap();
    let source: ScatterGuideSource = serde_json::from_value(fixture).unwrap();
    let guides = ScatterGuides::from_fixture(source).unwrap();
    let terrain = AmplifiedTerrain::new(
        geography,
        AmplifySettings::default(),
        AuthoredConstraints::default(),
    )
    .unwrap();
    let grid = terrain.generate(terrain.full_rect());
    let mut settings = ErosionSettings::default();
    if let Some(area) = channel_area {
        settings.channel_area = area;
    }
    let eroded = ErosionWorkbench::new(&terrain, &grid, settings)
        .unwrap()
        .bake(InputSurface::Amplified)
        .unwrap();
    Setup {
        ground: ScatterGround::from_eroded(&eroded),
        terrain,
        guides,
    }
}

fn valley() -> Setup {
    setup_from(synthetic::fixture(Synthetic::Valley), Some(2_000.0))
}

/// Dense settings so the small synthetic window holds every layer.
fn dense() -> ScatterSettings {
    let mut settings = ScatterSettings::default();
    for layer in &mut settings.layers {
        for species in &mut layer.species {
            species.density *= 4.0;
        }
    }
    settings
}

fn workbench(
    setup: &Setup,
    settings: ScatterSettings,
    accepted: Vec<Placement>,
) -> ScatterWorkbench {
    ScatterWorkbench::new(
        &setup.terrain,
        setup.ground.clone(),
        setup.guides.clone(),
        settings,
        accepted,
    )
    .unwrap()
}

fn tiles(window: ScatterRect, tile: i64) -> Vec<ScatterRect> {
    let mut tiles = Vec::new();
    for tz in window.min[1].div_euclid(tile)..=(window.max[1] - 1).div_euclid(tile) {
        for tx in window.min[0].div_euclid(tile)..=(window.max[0] - 1).div_euclid(tile) {
            tiles.push(ScatterRect {
                min: [tx * tile, tz * tile],
                max: [(tx + 1) * tile, (tz + 1) * tile],
            });
        }
    }
    tiles
}

#[test]
fn every_layer_scatters_and_every_invariant_holds() {
    let setup = valley();
    let candidate = workbench(&setup, dense(), Vec::new()).candidate();
    let checks = &candidate.checks;
    assert!(checks.holds(), "{checks:#?}");
    for layer in ["tree", "boulder", "shrub", "debris"] {
        assert!(
            candidate.placements.iter().any(|p| p.layer == layer),
            "no {layer} placed"
        );
    }
    assert!(checks.solids > 0 && checks.cosmetic > 0);
    for p in &candidate.placements {
        assert_eq!(
            p.kind == PlacementKind::Solid,
            p.collision.is_some(),
            "{p:?}"
        );
        let [layer, cx, cz, k]: [&str; 4] = p.id.split(':').collect::<Vec<_>>().try_into().unwrap();
        assert_eq!(layer, p.layer);
        // The root lies in its dart-throwing cell of side (least spacing +
        // 2 cm) / √2, floored to whole centimetres.
        let settings = dense();
        let layer = settings.layers.iter().find(|l| l.id == layer).unwrap();
        let least = layer
            .species
            .iter()
            .map(|s| s.spacing.unwrap_or(layer.spacing))
            .fold(f64::INFINITY, f64::min);
        let cell = ((least * 100.0).round() + 2.0) * std::f64::consts::FRAC_1_SQRT_2;
        for (at, c) in [(p.position[0], cx), (p.position[2], cz)] {
            let c: f64 = c.parse().unwrap();
            assert!(
                (c * cell).floor() <= at as f64 && (at as f64) < (c + 1.0) * cell,
                "{p:?}"
            );
        }
        assert!(k.parse::<u32>().unwrap() < layer.candidates);
    }
    assert!(candidate.grass.coverage.iter().any(|&c| c > 0));
}

#[test]
fn tiles_in_any_order_and_size_give_the_whole_window() {
    let setup = valley();
    let workbench = workbench(&setup, dense(), Vec::new());
    let whole = workbench.generate(workbench.window_rect(), u8::MAX);
    for tile in [1_000, 2_300, 6_400] {
        let mut union = Vec::new();
        for rect in tiles(workbench.window_rect(), tile).into_iter().rev() {
            union.extend(workbench.generate(rect, u8::MAX));
        }
        sort_placements(&mut union, workbench.settings());
        assert_eq!(union, whole, "tile {tile}");
    }
    // A shifted, odd window over the same ground decides the same placements
    // where they overlap: the grid is global, not window-relative.
    let window = workbench.window_rect();
    let inner = ScatterRect {
        min: [window.min[0] + 1_234, window.min[1] + 777],
        max: [window.max[0] - 999, window.max[1] - 1_501],
    };
    let part = workbench.generate(inner, u8::MAX);
    let expected: Vec<Placement> = whole
        .iter()
        .filter(|p| inner.contains(p.position[0], p.position[2]))
        .cloned()
        .collect();
    assert_eq!(part, expected);
}

#[test]
fn coarser_lods_are_subsets_with_identical_records() {
    let setup = valley();
    let workbench = workbench(&setup, dense(), Vec::new());
    let window = workbench.window_rect();
    let full = workbench.generate(window, u8::MAX);
    let mut previous = 0;
    for lod in 0..3 {
        let level = workbench.generate(window, lod);
        let expected: Vec<Placement> = full.iter().filter(|p| p.lod <= lod).cloned().collect();
        assert_eq!(level, expected, "lod {lod}");
        assert!(level.len() >= previous);
        assert_eq!(
            level
                .iter()
                .filter(|p| p.kind == PlacementKind::Solid)
                .count(),
            full.iter()
                .filter(|p| p.kind == PlacementKind::Solid)
                .count(),
            "solids exist at every LOD"
        );
        previous = level.len();
    }
}

#[test]
fn a_layer_seed_reaches_only_that_layer_and_its_declared_dependents() {
    let setup = valley();
    let base = workbench(&setup, dense(), Vec::new()).candidate();
    for (index, pinned, unaffected) in [
        (2usize, "shrub", vec!["tree", "boulder", "debris"]),
        (3, "debris", vec!["tree", "boulder", "shrub"]),
        (1, "boulder", vec!["tree"]),
    ] {
        let mut settings = dense();
        settings.layers[index].seed = Some(0x5eed_0000 + index as u64);
        let other = workbench(&setup, settings, Vec::new()).candidate();
        let diff = placement_diff(&base.placements, &other.placements);
        assert!(!diff[pinned].is_unchanged(), "{pinned} must change");
        for layer in unaffected {
            assert!(
                diff[layer].is_unchanged(),
                "{pinned} changed {layer}: {diff:?}"
            );
        }
        assert_eq!(other.grass, base.grass);
        assert!(other.checks.holds());
    }
    let mut settings = dense();
    settings.grass.seed = Some(7);
    let other = workbench(&setup, settings, Vec::new()).candidate();
    assert_eq!(other.placements, base.placements);
    assert_ne!(other.grass, base.grass);
}

#[test]
fn accepted_placements_survive_a_reroll_exactly() {
    let setup = valley();
    let base = workbench(&setup, dense(), Vec::new()).candidate();
    let accepted: Vec<Placement> = base
        .placements
        .iter()
        .filter(|p| p.kind == PlacementKind::Solid)
        .step_by(2)
        .cloned()
        .collect();
    assert!(!accepted.is_empty());
    let mut settings = dense();
    settings.layers[0].seed = Some(99);
    settings.layers[1].seed = Some(98);
    let other = workbench(&setup, settings, accepted.clone()).candidate();
    assert!(other.checks.holds(), "{:#?}", other.checks);
    assert_eq!(other.checks.accepted, accepted.len());
    for a in &accepted {
        let kept = other.placements.iter().find(|p| p.id == a.id).unwrap();
        assert_eq!(kept.origin, PlacementOrigin::Accepted);
        assert_eq!(
            (kept.position, kept.yaw, kept.scale, &kept.asset),
            (a.position, a.yaw, a.scale, &a.asset)
        );
    }
}

#[test]
fn exclusions_only_remove_and_protected_ground_stays_clear() {
    let setup = valley();
    let candidate = workbench(&setup, dense(), Vec::new()).candidate();
    let (sx, sz) = synthetic::at(synthetic::SITE.0, synthetic::SITE.1);
    let (px, pz) = synthetic::at(synthetic::PLACEMENT.0, synthetic::PLACEMENT.1);
    let (river_x, _) = synthetic::at(synthetic::RIVER_COLUMN, 0);
    let (_, road_z) = synthetic::at(0, synthetic::ROAD_ROW);
    for p in &candidate.placements {
        let (x, z) = (p.position[0], p.position[2]);
        let reach = i64::from(p.footprint) + 100;
        assert!(
            (x - sx).pow(2) + (z - sz).pow(2) >= reach * reach,
            "{p:?} at the site"
        );
        assert!(
            (x - px).pow(2) + (z - pz).pow(2) >= reach * reach,
            "{p:?} at the crate"
        );
        assert!(
            (x - river_x).abs() >= 200 + i64::from(p.footprint),
            "{p:?} in the river"
        );
        if p.kind == PlacementKind::Solid {
            assert!((z - road_z).abs() >= 200, "{p:?} on the road");
        }
    }

    // Without guides there is more: guides never add or move placements.
    let mut fixture = synthetic::fixture(Synthetic::Valley);
    let samples = fixture["protection"]["scatter"].as_array().unwrap().len();
    fixture["protection"]["scatter"] = Value::from(vec![0u8; samples]);
    fixture["protection"]["cosmetic"] = Value::from(vec![0u8; samples]);
    fixture["layers"]["rules"] = Value::from(vec![0u64; samples]);
    fixture["edits"] = Value::Array(Vec::new());
    fixture["sites"] = Value::Array(Vec::new());
    fixture["roads"] = Value::Array(Vec::new());
    let mut free = valley();
    free.guides = ScatterGuides::from_fixture(serde_json::from_value(fixture).unwrap()).unwrap();
    // Density guides (forest, rockfield) are gone too, so compare one layer
    // that reads none of them: river stones near water.
    let mut settings = dense();
    settings.layers[3]
        .species
        .retain(|s| s.id == "river-stones");
    settings.layers[3].clear_of.clear();
    let guided = workbench(&setup, settings.clone(), Vec::new()).candidate();
    let unguided = workbench(&free, settings, Vec::new()).candidate();
    let stones = |c: &worldgen_core::ScatterCandidate| -> Vec<Placement> {
        c.placements
            .iter()
            .filter(|p| p.layer == "debris")
            .cloned()
            .collect()
    };
    let (guided, unguided) = (stones(&guided), stones(&unguided));
    assert!(guided.len() < unguided.len());
    for p in &guided {
        assert!(unguided.contains(p), "{p:?} was moved or added by a guide");
    }
}

#[test]
fn contradictions_fail_closed() {
    let setup = valley();
    // Missing scatter protection: exclusions undecided.
    let mut fixture = synthetic::fixture(Synthetic::Valley);
    fixture["protection"]
        .as_object_mut()
        .unwrap()
        .remove("scatter");
    let source: ScatterGuideSource = serde_json::from_value(fixture).unwrap();
    assert!(matches!(
        ScatterGuides::from_fixture(source),
        Err(ScatterError::Guides(_))
    ));
    // Rule bits that disagree with the class.
    let mut fixture = synthetic::fixture(Synthetic::Valley);
    fixture["protection"]["scatter"][0] = Value::from(2);
    let source: ScatterGuideSource = serde_json::from_value(fixture).unwrap();
    assert!(ScatterGuides::from_fixture(source).is_err());
    // A solid without collision.
    let mut settings = dense();
    settings.layers[0].species[0].collision = None;
    assert!(matches!(
        ScatterWorkbench::new(
            &setup.terrain,
            setup.ground.clone(),
            setup.guides.clone(),
            settings,
            Vec::new()
        ),
        Err(ScatterError::Settings(_))
    ));
    // An accepted tree on the road.
    let tree = workbench(&setup, dense(), Vec::new())
        .candidate()
        .placements
        .into_iter()
        .find(|p| p.layer == "tree")
        .unwrap();
    let (x, z) = synthetic::at(20, synthetic::ROAD_ROW);
    let mut on_road = tree.clone();
    on_road.position = [x, tree.position[1], z];
    let mut twice = vec![tree.clone(), tree];
    twice[1].position[0] += 1_000;
    for (accepted, kind) in [
        (vec![on_road], ScatterConflictKind::ExactProtection),
        (twice, ScatterConflictKind::DuplicateId),
    ] {
        match ScatterWorkbench::new(
            &setup.terrain,
            setup.ground.clone(),
            setup.guides.clone(),
            dense(),
            accepted,
        ) {
            Err(ScatterError::Conflicts(conflicts)) => {
                assert!(conflicts.iter().any(|c| c.kind == kind), "{conflicts:?}")
            }
            other => panic!("expected a conflict, got {:?}", other.map(|_| ())),
        }
    }
}

#[test]
fn the_same_inputs_give_the_same_candidate() {
    let setup = valley();
    let a = workbench(&setup, dense(), Vec::new());
    let b = workbench(&setup, dense(), Vec::new());
    assert_eq!(a.fingerprint(), b.fingerprint());
    assert_eq!(a.candidate().digest(), b.candidate().digest());
    let mut settings = dense();
    settings.blend_weight = 0.5;
    assert_ne!(
        workbench(&setup, settings, Vec::new()).fingerprint(),
        a.fingerprint()
    );
}

#[test]
fn the_real_fixture_holds_every_invariant() {
    let Ok(path) = std::env::var("WORLDGEN_GEOGRAPHY_FIXTURE") else {
        eprintln!("WORLDGEN_GEOGRAPHY_FIXTURE is not set: skipping the real fixture");
        return;
    };
    let fixture: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let setup = setup_from(fixture, None);
    let workbench = workbench(&setup, ScatterSettings::default(), Vec::new());
    let candidate = workbench.candidate();
    assert!(candidate.checks.holds(), "{:#?}", candidate.checks);
    let mut union = Vec::new();
    for rect in tiles(workbench.window_rect(), 6_400).into_iter().rev() {
        union.extend(workbench.generate(rect, u8::MAX));
    }
    sort_placements(&mut union, workbench.settings());
    assert_eq!(union, candidate.placements);
}

// --- vegetation ecology (#137) ----------------------------------------------

/// The dense settings with every ecology feature on: trees on deeper soil,
/// shrubs in sunnier ground, crowns shading the grass, and the grass split
/// into a sun-loving meadow and a shade-tolerant woodland floor.
fn ecology() -> ScatterSettings {
    let mut settings = dense();
    for layer in &mut settings.layers {
        for species in &mut layer.species {
            match layer.id.as_str() {
                "tree" => species.soil = Band::new(Some([0.15, 0.4]), None),
                "shrub" => species.sun = Band::new(Some([0.2, 0.6]), None),
                _ => {}
            }
        }
    }
    settings.grass.canopy = Some(CanopySettings {
        layers: vec!["tree".into()],
        radius: 3.5,
        shade: 0.8,
        edge: 0.6,
    });
    settings.grass.species = vec![
        GrassSpeciesSettings {
            sun: Band::new(Some([0.35, 0.8]), None),
            ..GrassSpeciesSettings::new("meadow")
        },
        GrassSpeciesSettings {
            weight: 0.6,
            sun: Band::new(None, Some([0.3, 0.9])),
            ..GrassSpeciesSettings::new("woodland")
        },
    ];
    settings
}

#[test]
fn ecology_off_by_default_changes_no_json_and_no_output() {
    let json = serde_json::to_value(ScatterSettings::default()).unwrap();
    assert!(json.get("sun").is_none() && json.get("sunReach").is_none());
    for key in ["sun", "soil", "canopy", "species", "scatter"] {
        assert!(json["grass"].get(key).is_none(), "grass.{key}");
    }
    for layer in json["layers"].as_array().unwrap() {
        for species in layer["species"].as_array().unwrap() {
            assert!(species.get("sun").is_none() && species.get("soil").is_none());
        }
    }
    // Unused fields compute nothing: another sun changes no placement or grass byte.
    let setup = valley();
    let a = workbench(&setup, dense(), Vec::new());
    let mut other = dense();
    other.sun = [-0.3, 0.9, 0.2];
    let b = workbench(&setup, other, Vec::new());
    assert!(a.sun_field().is_empty() && a.soil_field().is_empty());
    assert_eq!(a.candidate().digest(), b.candidate().digest());
    assert!(a.grass_species().is_empty());
    assert!(a.scatter_species().is_empty() && a.scatter_channels().channels.is_empty());
}

#[test]
fn ecology_tiles_in_any_order_give_the_whole_window_and_repeat() {
    let setup = valley();
    let a = workbench(&setup, ecology(), Vec::new());
    let whole = a.generate(a.window_rect(), u8::MAX);
    for tile in [1_000, 2_300, 6_400] {
        let mut union = Vec::new();
        for rect in tiles(a.window_rect(), tile).into_iter().rev() {
            union.extend(a.generate(rect, u8::MAX));
        }
        sort_placements(&mut union, a.settings());
        assert_eq!(union, whole, "tile {tile}");
    }
    let b = workbench(&setup, ecology(), Vec::new());
    assert_eq!(a.candidate().digest(), b.candidate().digest());
    assert_eq!(a.grass_species(), b.grass_species());
    assert!(a.check(&whole).holds(), "{:#?}", a.check(&whole));
    // The ecology changes the scatter: a different fingerprint and placements.
    assert_ne!(
        a.fingerprint(),
        workbench(&setup, dense(), Vec::new()).fingerprint()
    );
}

#[test]
fn crowns_thin_the_grass_and_shade_turns_meadow_into_woodland_floor() {
    let setup = valley();
    let mut open = ecology();
    open.grass.canopy = None;
    let shaded = workbench(&setup, ecology(), Vec::new());
    let open = workbench(&setup, open, Vec::new());
    let canopy = shaded.canopy_field();
    let (with, without) = (shaded.grass(), open.grass());
    let mut under = 0;
    for (i, (&w, &o)) in with.coverage.iter().zip(&without.coverage).enumerate() {
        let shade = f64::from(canopy[i]);
        let bound = (f64::from(o) * (1.0 - shade)).round() + 1.0;
        assert!(
            f64::from(w) <= bound,
            "sample {i}: {w} > {o} × (1 − {shade})"
        );
        if shade > 0.5 {
            under += 1;
        }
    }
    assert!(under > 100, "{under} samples under crowns");
    // The species share the coverage, and the woodland floor takes over under crowns.
    let species = shaded.grass_species();
    let (meadow, woodland) = (&species[0].coverage.coverage, &species[1].coverage.coverage);
    let (mut shade_woodland, mut open_meadow, mut shade_n, mut open_n) = (0.0, 0.0, 0, 0);
    for i in 0..with.coverage.len() {
        let total = u32::from(meadow[i]) + u32::from(woodland[i]);
        assert!(
            total.abs_diff(u32::from(with.coverage[i])) <= 1,
            "sample {i}"
        );
        if total == 0 {
            continue;
        }
        let woodland_share = f64::from(woodland[i]) / f64::from(total);
        if canopy[i] > 0.6 {
            shade_woodland += woodland_share;
            shade_n += 1;
        } else if canopy[i] == 0.0 {
            open_meadow += 1.0 - woodland_share;
            open_n += 1;
        }
    }
    assert!(shade_n > 0 && open_n > 0);
    assert!(
        shade_woodland / f64::from(shade_n) > 0.6,
        "woodland under crowns"
    );
    assert!(open_meadow / f64::from(open_n) > 0.5, "meadow in the open");
}

#[test]
fn the_sun_field_follows_the_slopes_aspect() {
    let setup = setup_from(synthetic::fixture(Synthetic::Steep), None);
    let mut settings = ecology();
    settings.grass.canopy = None;
    // The steep fixture falls towards +x: a sun in the +x sky lights it more.
    settings.sun = [1.0, 0.8, 0.0];
    let towards = workbench(&setup, settings.clone(), Vec::new());
    settings.sun = [-1.0, 0.8, 0.0];
    let away = workbench(&setup, settings, Vec::new());
    let mean = |w: &ScatterWorkbench| {
        w.sun_field().iter().map(|&v| f64::from(v)).sum::<f64>() / w.sun_field().len() as f64
    };
    assert!(
        mean(&towards) > 1.05 && mean(&away) < 0.95,
        "{} {}",
        mean(&towards),
        mean(&away)
    );
    assert!(towards.soil_field().iter().all(|s| (0.0..=1.0).contains(s)));
}

// --- scatter species through the grass (#173) --------------------------------

/// The ecology with render-engine's vegetation benchmark's scatter channels
/// (render-engine#368): meadow flowers among the meadow grass in the open,
/// the woodland floor under the crowns' shade, and stony ground on thin soil
/// and along the water's edge, both on channel 2.
fn scatter_ecology() -> ScatterSettings {
    let mut settings = ecology();
    settings.grass.scatter = vec![
        ScatterSpeciesSettings {
            grass: Some("meadow".into()),
            canopy: Band::new(None, Some([0.1, 0.6])),
            ..ScatterSpeciesSettings::new("flowers", 0)
        },
        ScatterSpeciesSettings {
            canopy: Band::new(Some([0.1, 0.6]), None),
            ..ScatterSpeciesSettings::new("woodland-floor", 1)
        },
        ScatterSpeciesSettings {
            soil: Band::new(None, Some([0.12, 0.3])),
            ..ScatterSpeciesSettings::new("thin-soil-stones", 2)
        },
        ScatterSpeciesSettings {
            coverage: 0.8,
            water_distance: Band::new(None, Some([1.0, 3.5])),
            ..ScatterSpeciesSettings::new("bank-stones", 2)
        },
    ];
    settings
}

#[test]
fn scatter_species_grow_by_their_own_responses_on_shared_channels() {
    let setup = valley();
    let a = workbench(&setup, scatter_ecology(), Vec::new());
    let species = a.scatter_species();
    let channels = a.scatter_channels();
    let grass = a.grass_species();
    let canopy = a.canopy_field();
    let meadow = &grass[0].coverage.coverage;
    assert_eq!(species.len(), 4);
    assert_eq!(channels.channels.len(), a.ground().lattice.len());
    let (mut open, mut shaded, mut stones) = (0u64, 0u64, 0u64);
    for (i, sample) in channels.channels.iter().enumerate() {
        // Each channel is the largest of its species; channel 3 grows nothing.
        for (k, &value) in sample.iter().enumerate() {
            let max = species
                .iter()
                .filter(|s| usize::from(s.channel) == k)
                .map(|s| s.coverage.coverage[i])
                .max()
                .unwrap_or(0);
            assert_eq!(value, max, "sample {i} channel {k}");
        }
        // Nothing grows in water; flowers never outgrow their meadow grass.
        if a.ground().water[i] {
            assert_eq!(*sample, [0; SCATTER_CHANNELS], "sample {i} in water");
        }
        assert!(sample[0] <= meadow[i].saturating_add(1), "sample {i}");
        if canopy[i] > 0.6 {
            shaded += u64::from(sample[1]);
            assert_eq!(sample[0], 0, "no flowers under deep shade at {i}");
        } else if canopy[i] == 0.0 {
            open += u64::from(sample[1]);
        }
        stones += u64::from(sample[2]);
    }
    assert!(shaded > 0 && open == 0, "woodland floor {shaded} / {open}");
    assert!(channels.channels.iter().any(|s| s[0] > 0), "no flowers");
    assert!(stones > 0, "no stony ground");
    // Deterministic, and part of the settings' identity.
    let b = workbench(&setup, scatter_ecology(), Vec::new());
    assert_eq!(channels, b.scatter_channels());
    assert_ne!(
        a.fingerprint(),
        workbench(&setup, ecology(), Vec::new()).fingerprint()
    );
    // The scatter changes no placement or grass byte.
    let without = workbench(&setup, ecology(), Vec::new());
    assert_eq!(a.candidate().digest(), without.candidate().digest());
    assert_eq!(a.grass_species(), without.grass_species());
    // Round-trips through the settings' JSON.
    let json = serde_json::to_value(scatter_ecology()).unwrap();
    let back: ScatterSettings = serde_json::from_value(json).unwrap();
    assert_eq!(back, scatter_ecology());
}

#[test]
fn scatter_species_fail_closed() {
    let setup = valley();
    let refused = |edit: fn(&mut ScatterSpeciesSettings)| {
        let mut settings = scatter_ecology();
        edit(&mut settings.grass.scatter[0]);
        matches!(
            ScatterWorkbench::new(
                &setup.terrain,
                setup.ground.clone(),
                setup.guides.clone(),
                settings,
                Vec::new()
            ),
            Err(ScatterError::Settings(_))
        )
    };
    assert!(refused(|s| s.channel = 4));
    assert!(refused(|s| s.coverage = 1.5));
    assert!(refused(|s| s.grass = Some("moss".into())));
    assert!(refused(|s| s.id = "woodland-floor".into()));
    assert!(refused(|s| s.canopy = Band::new(Some([0.6, 0.1]), None)));
}
