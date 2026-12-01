//! Constrained amplification of an imported geography (#88), on a synthetic
//! fixture in the MMORPG geography-fixture format. Set
//! `WORLDGEN_GEOGRAPHY_FIXTURE` to a real fixture's `fixture.json` to run the
//! same invariants on it.

use serde_json::{Value, json};
use worldgen_core::{
    AmplifiedGrid, AmplifiedTerrain, AmplifyError, AmplifySettings, AuthoredConstraints,
    CONSTRAINT_FREE, CONSTRAINT_OVERRIDDEN, CONSTRAINT_PRESERVED, ChunkConfig, ConflictKind,
    FinalSurface, FindingKind, GeographyFixture, HeightOverride, ImportError, ImportedGeography,
    SampleRect, SurfaceSource, TerrainSurface, WorldConfig,
};

const COLUMNS: i64 = 40;
const ROWS: i64 = 32;
const STEP: i64 = 400;
const ORIGIN: [i64; 2] = [-2_000, 1_200];
const ROAD_ROW: i64 = 20;
const RIVER_COLUMN: i64 = 28;

fn height(c: i64, r: i64) -> i64 {
    if (8..12).contains(&c) && (8..12).contains(&r) {
        return 1_800;
    }
    1_000 + 30 * c - 12 * r + (c * 7 + r * 3) % 11 * 20
}

fn area(c: i64, r: i64) -> u16 {
    if c >= 34 {
        9
    } else if c * 2 + r < 50 {
        3
    } else {
        7
    }
}

fn protection(c: i64, r: i64) -> u8 {
    let pad = (8..12).contains(&c) && (8..12).contains(&r);
    let apron = (7..13).contains(&c) && (7..13).contains(&r);
    let lake = (c - 5).abs() <= 1 && (r - 25).abs() <= 1;
    if pad || r == ROAD_ROW || c == RIVER_COLUMN || lake {
        2
    } else if apron || (r - ROAD_ROW).abs() == 1 {
        1
    } else {
        0
    }
}

fn grid<T: Into<Value>>(value: impl Fn(i64, i64) -> T) -> Vec<Value> {
    (0..ROWS)
        .flat_map(|r| (0..COLUMNS).map(move |c| (c, r)))
        .map(|(c, r)| value(c, r).into())
        .collect()
}

fn at(c: i64, r: i64) -> (i64, i64) {
    (ORIGIN[0] + c * STEP, ORIGIN[1] + r * STEP)
}

/// The synthetic fixture: a slope with a level pad, a road, a river, a lake,
/// three areas and biome stripes unrelated to them.
fn fixture_json() -> Value {
    let mut fixture = json!({
        "format": "mmorpg.greyhaven.geography-fixture",
        "version": 1,
        "fingerprint": "synthetic",
        "contentRevision": "synthetic",
        "window": {"origin": ORIGIN, "step": STEP, "columns": COLUMNS, "rows": ROWS},
        "layers": {
            "height": grid(height),
            "area": grid(area),
            "biome": grid(|_, r| (r / 8 % 2) as u8),
            "rules": grid(|_, _| 0),
        },
        "protection": {
            "height": grid(protection),
            "erosion": grid(protection),
            "scatter": grid(|_, _| 0),
        },
        "subject": {"area": 3, "name": "Synthetic"},
        "seeds": {"region": {"value": "0x47524559"}},
    });
    // Profiles sampled from the authored ground, as the producer does.
    let geography = import(fixture.clone());
    let (_, road_z) = at(0, ROAD_ROW);
    let road: Vec<Value> = (0..(COLUMNS - 1) * STEP / 100)
        .map(|k| {
            let x = ORIGIN[0] + k * 100;
            json!([k * 100, x, road_z, geography.ground_at(x, road_z)])
        })
        .collect();
    let (river_x, _) = at(RIVER_COLUMN, 0);
    // The water surface descends downstream (+z) and stays above the bed.
    let mut surface = i64::MIN;
    let mut river: Vec<Value> = (0..(ROWS - 1) * STEP / 100)
        .rev()
        .map(|k| {
            let z = ORIGIN[1] + k * 100;
            let ground = i64::from(geography.ground_at(river_x, z));
            surface = surface.max(ground + 60);
            json!([k * 100, river_x, z, ground, surface])
        })
        .collect();
    river.reverse();
    let (lake_x, lake_z) = at(5, 25);
    let edge: Vec<Value> = (0..COLUMNS)
        .filter_map(|c| {
            let r = 50 - 2 * c;
            (0..ROWS).contains(&r).then(|| {
                let (x, z) = at(c, r);
                json!([x, z, geography.ground_at(x, z)])
            })
        })
        .collect();
    fixture["roads"] = json!([{"name": "Synthetic Road", "points": [], "profile": road}]);
    fixture["hydrology"] = json!({
        "riverDepth": 70,
        "rivers": [{"name": "Synthetic Run", "halfWidth": 200, "points": [], "profile": river}],
        "lakes": [{
            "name": "Synthetic Tarn",
            "centre": [lake_x, lake_z],
            "radii": [300, 300],
            "surface": geography.ground_at(lake_x, lake_z) + 100,
        }],
        "fords": [],
        "bridges": [],
    });
    fixture["edges"] = json!([{"neighbour": 7, "outer": false, "points": edge}]);
    fixture
}

fn import(fixture: Value) -> ImportedGeography {
    let fixture: GeographyFixture = serde_json::from_value(fixture).unwrap();
    ImportedGeography::from_fixture(fixture).unwrap()
}

fn build(
    fixture: Value,
    settings: AmplifySettings,
    constraints: AuthoredConstraints,
) -> Result<AmplifiedTerrain, AmplifyError> {
    AmplifiedTerrain::new(import(fixture), settings, constraints)
}

fn terrain() -> AmplifiedTerrain {
    build(
        fixture_json(),
        AmplifySettings::default(),
        AuthoredConstraints::default(),
    )
    .unwrap()
}

fn conflicts(result: Result<AmplifiedTerrain, AmplifyError>) -> Vec<ConflictKind> {
    match result {
        Err(AmplifyError::Conflicts(report)) => report
            .conflicts
            .iter()
            .map(|conflict| conflict.kind)
            .collect(),
        other => panic!("expected conflicts, got {other:?}"),
    }
}

/// Every invariant the real fixture must also meet.
fn assert_constrained(terrain: &AmplifiedTerrain, whole: &AmplifiedGrid) {
    let geography = terrain.geography();
    let window = geography.window();
    let sub = terrain.settings().subdivision;
    for row in 0..window.rows {
        for column in 0..window.columns {
            let source = geography.heights()[(row * window.columns + column) as usize];
            assert_eq!(
                whole.heights[whole.index(column * sub, row * sub)],
                source * 10,
                "source sample {column},{row}"
            );
        }
    }
    let lattice = whole.lattice;
    let (mut preserved, mut changed) = (0, 0);
    for row in 0..lattice.rows {
        for column in 0..lattice.columns {
            let index = whole.index(column, row);
            let (x, z) = (lattice.x(i64::from(column)), lattice.z(i64::from(row)));
            let ground = terrain.ground_mm(x, z);
            if whole.constraint[index] & 3 >= CONSTRAINT_PRESERVED {
                preserved += 1;
                assert_eq!(whole.heights[index], ground, "preserved {x},{z}");
            } else {
                changed += usize::from(whole.heights[index] != ground);
            }
        }
    }
    assert!(preserved > 0 && changed > 0, "{preserved} {changed}");
    let profiles = geography
        .roads()
        .iter()
        .flat_map(|road| road.profile.iter().map(|p| (p[1], p[2], p[3])))
        .chain(
            geography
                .rivers()
                .iter()
                .flat_map(|river| river.profile.iter().map(|p| (p[1], p[2], p[3]))),
        );
    let mut corridor = 0;
    for (x, z, ground) in profiles {
        if geography.contains(x, z) {
            corridor += 1;
            assert!(terrain.is_preserved(x, z), "corridor {x},{z} is protected");
            assert_eq!(i64::from(terrain.height_mm(x, z)), ground * 10, "{x},{z}");
        }
    }
    assert!(corridor > 0);
    let header = terrain.header(whole);
    assert_eq!(header.water.rivers, geography.rivers());
    assert_eq!(header.water.lakes, geography.lakes());
}

fn assert_tiles_match(terrain: &AmplifiedTerrain, whole: &AmplifiedGrid, tile: u32) {
    let lattice = whole.lattice;
    let mut rects = Vec::new();
    for row in (0..lattice.rows).step_by(tile as usize) {
        for column in (0..lattice.columns).step_by(tile as usize) {
            rects.push(SampleRect {
                column: i64::from(column),
                row: i64::from(row),
                columns: tile.min(lattice.columns - column),
                rows: tile.min(lattice.rows - row),
            });
        }
    }
    // Reverse, then interleave: no tile depends on another having run.
    rects.reverse();
    let (even, odd): (Vec<_>, Vec<_>) = rects.iter().enumerate().partition(|(i, _)| i % 2 == 0);
    let mut covered = 0;
    for (_, rect) in odd.into_iter().chain(even) {
        let tile = terrain.generate_tile(*rect, 1);
        for row in 1..tile.lattice.rows - 1 {
            for column in 1..tile.lattice.columns - 1 {
                let x = tile.lattice.x(i64::from(column));
                let z = tile.lattice.z(i64::from(row));
                let [wc, wr] = whole
                    .address(x, z)
                    .expect("tile interiors lie in the window");
                let (t, w) = (tile.index(column, row), whole.index(wc, wr));
                assert_eq!(tile.heights[t], whole.heights[w], "{x},{z}");
                assert_eq!(tile.constraint[t], whole.constraint[w], "{x},{z}");
                if let Some(normal) = whole.normal(wc, wr) {
                    assert_eq!(tile.normal(column, row), Some(normal), "{x},{z}");
                }
                covered += 1;
            }
        }
    }
    assert_eq!(covered, lattice.len());
}

#[test]
fn imports_reject_unknown_formats_versions_and_inconsistent_layers() {
    let error = |fixture: Value| {
        let fixture: GeographyFixture = serde_json::from_value(fixture).unwrap();
        ImportedGeography::from_fixture(fixture).unwrap_err()
    };
    let mut fixture = fixture_json();
    fixture["format"] = json!("something.else");
    assert!(matches!(error(fixture), ImportError::Format(_)));
    let mut fixture = fixture_json();
    fixture["version"] = json!(2);
    assert_eq!(error(fixture), ImportError::Version(2));
    let mut fixture = fixture_json();
    fixture["layers"]["area"].as_array_mut().unwrap().pop();
    assert!(matches!(
        error(fixture),
        ImportError::LayerLength { layer: "area", .. }
    ));
    let mut fixture = fixture_json();
    fixture["protection"]["height"][5] = json!(3);
    assert_eq!(
        error(fixture),
        ImportError::ProtectionClass {
            layer: "height",
            index: 5,
            class: 3
        }
    );
}

#[test]
fn source_samples_protection_and_corridors_stay_unchanged() {
    let terrain = terrain();
    let whole = terrain.generate(terrain.full_rect());
    assert_eq!(whole.lattice.step, 100);
    assert_eq!(whole.lattice.columns, 157);
    assert_constrained(&terrain, &whole);
    // Every point of a cell with a pad corner (cells 7 to 11) keeps the authored ground.
    let (x0, z0) = at(7, 7);
    let (x1, z1) = at(12, 12);
    for z in (z0..z1).step_by(50) {
        for x in (x0..x1).step_by(50) {
            assert_eq!(terrain.height_mm(x, z), terrain.ground_mm(x, z), "{x},{z}");
        }
    }
}

#[test]
fn water_levels_and_river_direction_are_carried_unchanged() {
    let terrain = terrain();
    let geography = terrain.geography();
    let river = &geography.rivers()[0];
    assert!(
        river
            .profile
            .windows(2)
            .all(|pair| pair[1][4] <= pair[0][4])
    );
    for &[_, x, z, ground, surface] in &river.profile {
        let bed = i64::from(terrain.height_mm(x, z));
        assert_eq!(bed, ground * 10);
        assert!(bed < surface * 10);
    }
    let lake = &geography.lakes()[0];
    let [x, z] = lake.centre.map(i64::from);
    assert!(terrain.is_preserved(x, z));
    assert!(terrain.height_mm(x, z) < lake.surface * 10);
    assert!(terrain.findings().is_empty());

    // A river whose authored bed already lies above its water is reported and
    // kept as it is, not repaired or refused.
    let mut fixture = fixture_json();
    fixture["hydrology"]["rivers"][0]["profile"][3][4] = json!(-100_000);
    let terrain = build(
        fixture,
        AmplifySettings::default(),
        AuthoredConstraints::default(),
    )
    .unwrap();
    assert_eq!(terrain.findings().len(), 1);
    assert_eq!(
        terrain.findings()[0].kind,
        FindingKind::RiverBedAboveSurface
    );
    let whole = terrain.generate(terrain.full_rect());
    assert_eq!(terrain.header(&whole).findings, terrain.findings());
}

#[test]
fn whole_window_and_halo_tiles_agree_in_any_order() {
    let terrain = terrain();
    let whole = terrain.generate(terrain.full_rect());
    for tile in [17, 50] {
        assert_tiles_match(&terrain, &whole, tile);
    }
}

#[test]
fn adjacent_areas_generated_in_either_order_agree() {
    let terrain = terrain();
    let (a, b) = (terrain.area_rect(3).unwrap(), terrain.area_rect(7).unwrap());
    let paint = |order: [SampleRect; 2]| {
        let mut canvas = std::collections::BTreeMap::new();
        let mut shared = 0;
        for rect in order {
            let grid = terrain.generate(rect);
            for row in 0..grid.lattice.rows {
                for column in 0..grid.lattice.columns {
                    let key = (
                        grid.lattice.x(i64::from(column)),
                        grid.lattice.z(i64::from(row)),
                    );
                    let height = grid.heights[grid.index(column, row)];
                    if let Some(previous) = canvas.insert(key, height) {
                        assert_eq!(previous, height, "{key:?}");
                        shared += 1;
                    }
                }
            }
        }
        (canvas, shared)
    };
    let (ab, shared) = paint([a, b]);
    let (ba, _) = paint([b, a]);
    assert!(shared > 1_000, "{shared}");
    assert_eq!(ab, ba);
}

#[test]
fn a_pinned_area_seed_changes_only_that_area_and_its_band_without_steps() {
    let base = terrain();
    let mut settings = AmplifySettings::default();
    settings.area_seeds.insert(7, 0x0bad_5eed);
    let pinned = build(fixture_json(), settings, AuthoredConstraints::default()).unwrap();
    assert_eq!(
        pinned.seeds().iter().find(|s| s.area == 7).unwrap().seed,
        0x0bad_5eed
    );
    let (before, after) = (
        base.generate(base.full_rect()),
        pinned.generate(pinned.full_rect()),
    );
    assert_constrained(&pinned, &after);
    let band = i64::from(AmplifySettings::default().region_blend_cells + 1) * STEP;
    let lattice = before.lattice;
    let mut changed = 0;
    for row in 0..lattice.rows {
        for column in 0..lattice.columns {
            let index = before.index(column, row);
            if before.heights[index] == after.heights[index] {
                continue;
            }
            changed += 1;
            // Within the band of some source sample of area 7.
            let (x, z) = (lattice.x(i64::from(column)), lattice.z(i64::from(row)));
            let near = (0..ROWS).any(|r| {
                (0..COLUMNS).any(|c| {
                    let (sx, sz) = at(c, r);
                    area(c, r) == 7 && (sx - x).abs() <= band && (sz - z).abs() <= band
                })
            });
            assert!(near, "{x},{z} changed outside area 7's band");
        }
    }
    assert!(changed > 0);
    // Detail steps across area borders stay within those inside areas.
    for (terrain, grid) in [(&base, &before), (&pinned, &after)] {
        let report = terrain.continuity(grid);
        assert!(report.area_borders.pairs > 0);
        assert!(
            report.area_borders.max_detail_step_mm <= report.elsewhere.max_detail_step_mm,
            "{report:?}"
        );
    }
}

#[test]
fn biome_labels_never_shape_the_ground() {
    let mut fixture = fixture_json();
    fixture["layers"]["biome"] = json!(grid(|c, r| ((c + r) % 5) as u8));
    let relabelled = build(
        fixture,
        AmplifySettings::default(),
        AuthoredConstraints::default(),
    )
    .unwrap();
    let base = terrain();
    assert_eq!(
        base.generate(base.full_rect()).heights,
        relabelled.generate(relabelled.full_rect()).heights
    );
    let report = base.continuity(&base.generate(base.full_rect()));
    assert!(report.biome_borders.pairs > 0);
    assert!(report.biome_borders.max_detail_step_mm <= report.elsewhere.max_detail_step_mm);
}

#[test]
fn repeat_builds_hash_identically_and_every_input_moves_the_hashes() {
    let (first, second) = (terrain(), terrain());
    let whole = first.generate(first.full_rect());
    assert_eq!(first.fingerprint(), second.fingerprint());
    assert_eq!(whole.digest(), second.generate(second.full_rect()).digest());
    assert_eq!(whole.body_bytes().len(), whole.lattice.len() * 5);

    let mut fixture = fixture_json();
    fixture["layers"]["height"][0] = json!(999);
    let moved = build(
        fixture,
        AmplifySettings::default(),
        AuthoredConstraints::default(),
    )
    .unwrap();
    assert_ne!(
        moved.geography().input_digest(),
        first.geography().input_digest()
    );
    assert_ne!(moved.fingerprint(), first.fingerprint());
    assert_ne!(moved.generate(moved.full_rect()).digest(), whole.digest());

    let settings = AmplifySettings {
        protection_ramp_cells: 3,
        ..AmplifySettings::default()
    };
    let resettled = build(fixture_json(), settings, AuthoredConstraints::default()).unwrap();
    assert_ne!(resettled.fingerprint(), first.fingerprint());
}

#[test]
fn locks_win_over_overrides_and_unordered_overrides_fail_closed() {
    let edit = |c: u32, r: u32, height: i32, source: &str| HeightOverride {
        cell: [c, r],
        height,
        source: source.to_string(),
    };
    // An override on the exact pad.
    let result = build(
        fixture_json(),
        AmplifySettings::default(),
        AuthoredConstraints {
            overrides: vec![edit(9, 9, 2_500, "sculpt")],
            precedence: Vec::new(),
        },
    );
    assert_eq!(conflicts(result), [ConflictKind::OverrideOnLock]);

    // Two sources claiming one free sample differently, without an order.
    let clash = vec![edit(2, 2, 1_500, "sculpt"), edit(2, 2, 1_700, "paint")];
    let result = build(
        fixture_json(),
        AmplifySettings::default(),
        AuthoredConstraints {
            overrides: clash.clone(),
            precedence: Vec::new(),
        },
    );
    assert_eq!(conflicts(result), [ConflictKind::OverrideClash]);

    // With an order, the stronger source wins and its sample is kept.
    let terrain = build(
        fixture_json(),
        AmplifySettings::default(),
        AuthoredConstraints {
            overrides: clash,
            precedence: vec!["paint".to_string(), "sculpt".to_string()],
        },
    )
    .unwrap();
    let (x, z) = at(2, 2);
    assert_eq!(terrain.height_mm(x, z), 17_000);
    let sample = terrain.sample(x + 50, z + 50);
    assert_eq!(sample.constraint & 3, CONSTRAINT_OVERRIDDEN);
    assert_eq!(sample.height, sample.ground);
    let whole = terrain.generate(terrain.full_rect());
    assert!(
        whole
            .constraint
            .iter()
            .any(|class| class & 3 == CONSTRAINT_FREE)
    );

    // A protected corridor profile that disagrees with the ground it crosses.
    let mut fixture = fixture_json();
    fixture["roads"][0]["profile"][10][3] = json!(123_456);
    let result = build(
        fixture,
        AmplifySettings::default(),
        AuthoredConstraints::default(),
    );
    assert_eq!(conflicts(result), [ConflictKind::CorridorMismatch]);
}

#[test]
fn settings_are_validated() {
    for settings in [
        AmplifySettings {
            subdivision: 3,
            ..AmplifySettings::default()
        },
        AmplifySettings {
            blend_weight: 1.5,
            ..AmplifySettings::default()
        },
    ] {
        assert!(matches!(
            build(fixture_json(), settings, AuthoredConstraints::default()),
            Err(AmplifyError::Settings(_))
        ));
    }
    let settings: AmplifySettings = serde_json::from_value(json!({
        "subdivision": 2,
        "areaSeeds": {"7": 5},
        "areaProfiles": {"9": {"roughness": 1.2}},
        "regionBlendCells": 2,
        "protectionRampCells": 1,
        "blendWeight": 0.5,
    }))
    .unwrap();
    let terrain = build(fixture_json(), settings, AuthoredConstraints::default()).unwrap();
    assert_constrained(&terrain, &terrain.generate(terrain.full_rect()));
}

#[test]
fn both_profiles_meet_the_final_surface_contract() {
    let seeded = TerrainSurface::new(WorldConfig::from_seed_text("same seed"));
    assert_eq!(seeded.source(), SurfaceSource::SeedDemo);
    for i in -20..20 {
        let (x, z) = (i as f32 * 3.7, i as f32 * -2.3);
        assert_eq!(
            FinalSurface::height(&seeded, x, z),
            TerrainSurface::height(&seeded, x, z)
        );
        assert_eq!(
            FinalSurface::gradient(&seeded, x, z),
            TerrainSurface::gradient(&seeded, x, z)
        );
        let config = ChunkConfig::DEMO;
        assert_eq!(
            FinalSurface::mesh_height(&seeded, config, x, z),
            TerrainSurface::mesh_height(&seeded, config, x, z)
        );
    }

    let terrain = terrain();
    assert!(matches!(
        terrain.source(),
        SurfaceSource::Imported { version: 1, .. }
    ));
    let whole = terrain.generate(terrain.full_rect());
    for (column, row) in [(0, 0), (31, 17), (100, 90), (156, 124)] {
        let (x, z) = (
            whole.lattice.x(column) as f32 / 100.0,
            whole.lattice.z(row) as f32 / 100.0,
        );
        let expected = whole.heights[whole.index(column as u32, row as u32)];
        assert_eq!(terrain.height(x, z), (f64::from(expected) / 1000.0) as f32);
        assert!(terrain.gradient(x, z).normal[1] > 0.0);
    }
}

#[test]
fn real_fixture_meets_the_same_invariants() {
    let Ok(path) = std::env::var("WORLDGEN_GEOGRAPHY_FIXTURE") else {
        eprintln!("WORLDGEN_GEOGRAPHY_FIXTURE is unset: skipping the real-fixture run");
        return;
    };
    let text = std::fs::read_to_string(path).unwrap();
    let fixture: GeographyFixture = serde_json::from_str(&text).unwrap();
    let geography = ImportedGeography::from_fixture(fixture).unwrap();
    let terrain = AmplifiedTerrain::new(
        geography,
        AmplifySettings::default(),
        AuthoredConstraints::default(),
    )
    .unwrap();
    let whole = terrain.generate(terrain.full_rect());
    assert_constrained(&terrain, &whole);
    assert_tiles_match(&terrain, &whole, 300);
    let report = terrain.continuity(&whole);
    assert!(report.area_borders.max_detail_step_mm <= report.elsewhere.max_detail_step_mm);
}
