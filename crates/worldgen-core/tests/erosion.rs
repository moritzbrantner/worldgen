//! Constraint-preserving erosion and drainage (#91) on synthetic flat, steep,
//! protected and valley fixtures. Set `WORLDGEN_GEOGRAPHY_FIXTURE` to a real
//! fixture's `fixture.json` (Delving Heights) to run the same invariants on it.

#[path = "../examples/support/synthetic.rs"]
mod synthetic;

use synthetic::Synthetic;
use worldgen_core::{
    AmplifiedGrid, AmplifiedTerrain, AmplifySettings, AuthoredConstraints, EROSION_BOUNDARY,
    EROSION_PROTECTED, EROSION_WATER, ErodedTerrain, ErosionError, ErosionProfile,
    ErosionProfileOverride, ErosionSettings, ErosionWorkbench, GeographyFixture, ImportedGeography,
    InputSurface, SampleRect,
};

fn amplify(geography: ImportedGeography) -> (AmplifiedTerrain, AmplifiedGrid) {
    let terrain = AmplifiedTerrain::new(
        geography,
        AmplifySettings::default(),
        AuthoredConstraints::default(),
    )
    .unwrap();
    let grid = terrain.generate(terrain.full_rect());
    (terrain, grid)
}

fn terrain(kind: Synthetic) -> (AmplifiedTerrain, AmplifiedGrid) {
    amplify(synthetic::import(synthetic::fixture(kind)))
}

/// The synthetic windows are small: count smaller channels.
fn settings() -> ErosionSettings {
    ErosionSettings {
        channel_area: 2_000.0,
        ..ErosionSettings::default()
    }
}

fn bake(kind: Synthetic, surface: InputSurface) -> ErodedTerrain {
    let (terrain, grid) = terrain(kind);
    ErosionWorkbench::new(&terrain, &grid, settings())
        .unwrap()
        .bake(surface)
        .unwrap()
}

/// Every invariant the real fixture must also meet.
fn assert_constrained(workbench: &ErosionWorkbench, eroded: &ErodedTerrain) {
    let checks = &eroded.checks;
    assert!(checks.holds(), "{checks:#?}");
    assert_eq!(checks.protected_changed, 0);
    assert_eq!(checks.boundary_changed, 0);
    assert_eq!(checks.water_changed, 0);
    assert_eq!(checks.profile_points_changed, 0);
    assert_eq!(checks.introduced_sinks, 0);
    assert_eq!(checks.introduced_uphill_links, 0);
    assert!(checks.sinks_output <= checks.sinks_input, "{checks:#?}");
    let input = workbench.input(eroded.surface);
    for (index, class) in workbench.class().iter().enumerate() {
        if class & 3 == EROSION_PROTECTED {
            assert_eq!(eroded.heights[index], input[index], "protected {index}");
        }
        if class & (EROSION_BOUNDARY | EROSION_WATER) != 0 {
            assert_eq!(class & 3, EROSION_PROTECTED);
        }
    }
    let settings = workbench.settings();
    let cap_mm = |metres: f64| (metres * 1000.0).round() as i64;
    assert!(checks.max_incision_mm <= cap_mm(settings.max_incision));
    let raise = cap_mm(settings.max_deposition).max(checks.max_correction_mm);
    assert!(checks.max_deposition_mm <= raise + cap_mm(settings.max_deposition));
}

#[test]
fn the_valley_erodes_measurably_without_touching_protected_ground() {
    let (terrain, grid) = terrain(Synthetic::Valley);
    let workbench = ErosionWorkbench::new(&terrain, &grid, settings()).unwrap();
    let eroded = workbench.bake(InputSurface::Amplified).unwrap();
    assert_constrained(&workbench, &eroded);
    let checks = &eroded.checks;
    assert!(checks.changed_over_10mm > 1_000, "{checks:#?}");
    assert!(checks.eroded_volume_m3 > 100.0, "{checks:#?}");
    assert!(checks.channel_samples_output > 0);
    assert!(checks.channel_overlap > 0.5, "{checks:#?}");
    assert!(checks.water_samples > 0);
    // The road, river, lake and pad are protected in both layers.
    let lattice = workbench.lattice();
    let sub = terrain.settings().subdivision as i64;
    let index = |c: i64, r: i64| (r * sub) as usize * lattice.columns as usize + (c * sub) as usize;
    let input = workbench.input(InputSurface::Amplified);
    for c in 1..synthetic::COLUMNS - 1 {
        let i = index(c, synthetic::ROAD_ROW);
        assert_eq!(eroded.heights[i], input[i]);
    }
    for r in 1..synthetic::ROWS - 1 {
        let i = index(synthetic::RIVER_COLUMN, r);
        assert_eq!(eroded.heights[i], input[i]);
    }
}

#[test]
fn erosion_protection_is_its_own_layer_and_height_locks_win() {
    let (terrain, grid) = terrain(Synthetic::Valley);
    let workbench = ErosionWorkbench::new(&terrain, &grid, settings()).unwrap();
    let eroded = workbench.bake(InputSurface::Amplified).unwrap();
    let lattice = workbench.lattice();
    let sub = terrain.settings().subdivision as i64;
    let input = workbench.input(InputSurface::Amplified);
    let [c0, r0, c1, r1] = synthetic::ROCK_GARDEN;
    let mut amplified_detail = 0;
    for r in r0 * sub..(r1 - 1) * sub {
        for c in c0 * sub..(c1 - 1) * sub {
            let i = r as usize * lattice.columns as usize + c as usize;
            // Height free (amplified), erosion exact (kept).
            assert_eq!(eroded.heights[i], input[i]);
            assert_eq!(workbench.class()[i] & 3, EROSION_PROTECTED);
            amplified_detail +=
                usize::from(input[i] != workbench.input(InputSurface::Unamplified)[i]);
        }
    }
    assert!(amplified_detail > 0, "the block's height layer is free");
}

#[test]
fn a_flat_plain_does_not_change_and_drains() {
    let eroded = bake(Synthetic::Flat, InputSurface::Unamplified);
    assert!(eroded.checks.holds());
    assert_eq!(eroded.checks.changed_samples, 0, "{:#?}", eroded.checks);
    assert_eq!(eroded.checks.sinks_output, 0);
}

#[test]
fn a_steep_slope_relaxes_within_the_caps() {
    let (terrain, grid) = terrain(Synthetic::Steep);
    let workbench = ErosionWorkbench::new(&terrain, &grid, settings()).unwrap();
    for surface in [InputSurface::Amplified, InputSurface::Unamplified] {
        let eroded = workbench.bake(surface).unwrap();
        assert_constrained(&workbench, &eroded);
        assert!(eroded.checks.changed_over_10mm > 0, "{:#?}", eroded.checks);
    }
}

#[test]
fn locked_ground_never_changes() {
    let eroded = bake(Synthetic::Locked, InputSurface::Amplified);
    assert!(eroded.checks.holds());
    assert_eq!(eroded.checks.changed_samples, 0);
    assert_eq!(eroded.heights, eroded.input);
}

#[test]
fn repeat_bakes_hash_identically_and_inputs_move_the_hashes() {
    let (terrain, grid) = terrain(Synthetic::Valley);
    let first = ErosionWorkbench::new(&terrain, &grid, settings()).unwrap();
    let second = ErosionWorkbench::new(&terrain, &grid, settings()).unwrap();
    let a = first.bake(InputSurface::Amplified).unwrap();
    let b = second.bake(InputSurface::Amplified).unwrap();
    assert_eq!(a, b);
    assert_eq!(a.digest(), b.digest());
    assert_eq!(first.header(&a).fingerprint, second.header(&b).fingerprint);
    let baseline = first.bake(InputSurface::Unamplified).unwrap();
    assert_ne!(baseline.digest(), a.digest());
    assert_ne!(
        first.fingerprint(InputSurface::Amplified),
        first.fingerprint(InputSurface::Unamplified)
    );
    let variants = [
        ErosionSettings {
            erodibility: 8e-4,
            ..settings()
        },
        ErosionSettings {
            seed: Some(0x5eed_0091),
            ..settings()
        },
        ErosionSettings {
            thermal_iterations: 0,
            ..settings()
        },
        ErosionSettings {
            coarse_stride: 1,
            ..settings()
        },
    ];
    for variant in variants {
        let workbench = ErosionWorkbench::new(&terrain, &grid, variant.clone()).unwrap();
        assert_ne!(
            workbench.fingerprint(InputSurface::Amplified),
            first.fingerprint(InputSurface::Amplified),
            "{variant:?}"
        );
        let eroded = workbench.bake(InputSurface::Amplified).unwrap();
        assert!(eroded.checks.holds());
        assert_ne!(eroded.digest(), a.digest(), "{variant:?}");
    }
}

#[test]
fn per_area_profiles_change_only_their_area_and_its_band() {
    let (terrain, grid) = terrain(Synthetic::Valley);
    let reference = ErosionWorkbench::new(&terrain, &grid, settings())
        .unwrap()
        .bake(InputSurface::Amplified)
        .unwrap();
    let mut soft = settings();
    soft.area_profiles.insert(
        9,
        ErosionProfileOverride {
            hardness: Some(0.4),
            ..ErosionProfileOverride::default()
        },
    );
    let workbench = ErosionWorkbench::new(&terrain, &grid, soft).unwrap();
    let softened = workbench.bake(InputSurface::Amplified).unwrap();
    assert!(softened.checks.holds());
    assert!(softened.checks.eroded_volume_m3 > reference.checks.eroded_volume_m3);
    assert_eq!(
        ErosionProfileOverride::default().apply(ErosionProfile::default()),
        ErosionProfile::default()
    );
}

#[test]
fn the_local_stage_tiles_with_its_halo_and_export_tiles_share_edges() {
    let (terrain, grid) = terrain(Synthetic::Steep);
    let settings = ErosionSettings {
        thermal_iterations: 4,
        profile: ErosionProfile {
            talus: 0.2,
            ..ErosionProfile::default()
        },
        ..settings()
    };
    let workbench = ErosionWorkbench::new(&terrain, &grid, settings).unwrap();
    let stage = workbench.catchment(InputSurface::Amplified);
    let lattice = workbench.lattice();
    let full = SampleRect {
        column: 0,
        row: 0,
        columns: lattice.columns,
        rows: lattice.rows,
    };
    let whole = workbench.relax(&stage, full, 0);
    let tile = 40u32;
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
    let differing = |halo: u32| {
        let mut differing = 0;
        for rect in rects.iter().rev() {
            for (k, value) in workbench.relax(&stage, *rect, halo).iter().enumerate() {
                let column = rect.column as usize + k % rect.columns as usize;
                let row = rect.row as usize + k / rect.columns as usize;
                let index = row * lattice.columns as usize + column;
                differing += usize::from(value.to_bits() != whole[index].to_bits());
            }
        }
        differing
    };
    assert_eq!(differing(4), 0);
    assert!(differing(1) > 0, "a short halo must show");

    let eroded = workbench.finish(&stage, &whole).unwrap();
    assert_eq!(eroded, workbench.bake(InputSurface::Amplified).unwrap());
    let west = eroded.tile(SampleRect {
        column: 0,
        row: 0,
        columns: 41,
        rows: lattice.rows,
    });
    let east = eroded.tile(SampleRect {
        column: 40,
        row: 0,
        columns: 41,
        rows: lattice.rows,
    });
    for row in 0..lattice.rows as usize {
        assert_eq!(west.heights[row * 41 + 40], east.heights[row * 41]);
        assert_eq!(west.area[row * 41 + 40], east.area[row * 41]);
    }
}

#[test]
fn hillslope_creep_widens_valleys_and_keeps_every_invariant() {
    let (terrain, grid) = terrain(Synthetic::Valley);
    let carve = ErosionSettings {
        erodibility: 4e-3,
        thermal_iterations: 12,
        ..settings()
    };
    let bake = |hillslope_creep: f64| {
        let settings = ErosionSettings {
            hillslope_creep,
            ..carve.clone()
        };
        let workbench = ErosionWorkbench::new(&terrain, &grid, settings).unwrap();
        let eroded = workbench.bake(InputSurface::Amplified).unwrap();
        assert_constrained(&workbench, &eroded);
        (workbench, eroded)
    };
    let (plain_bench, plain) = bake(0.0);
    let (creep_bench, creep) = bake(0.3);
    assert_ne!(
        plain_bench.fingerprint(InputSurface::Amplified),
        creep_bench.fingerprint(InputSurface::Amplified)
    );
    // The carving spreads: more ground moves, and the deepest cut is no deeper.
    assert!(
        creep.checks.changed_over_10mm > plain.checks.changed_over_10mm,
        "{:#?}",
        creep.checks
    );
    assert!(creep.checks.max_incision_mm <= plain.checks.max_incision_mm);

    // The local stage still tiles with a halo of its iterations.
    let stage = creep_bench.catchment(InputSurface::Amplified);
    let lattice = creep_bench.lattice();
    let whole = creep_bench.relax(
        &stage,
        SampleRect {
            column: 0,
            row: 0,
            columns: lattice.columns,
            rows: lattice.rows,
        },
        0,
    );
    let rect = SampleRect {
        column: 40,
        row: 40,
        columns: 40,
        rows: 40,
    };
    let tile = creep_bench.relax(&stage, rect, 12);
    for (k, value) in tile.iter().enumerate() {
        let index = (40 + k / 40) * lattice.columns as usize + 40 + k % 40;
        assert_eq!(value.to_bits(), whole[index].to_bits());
    }
}

#[test]
fn settings_and_partial_windows_are_refused() {
    let (terrain, grid) = terrain(Synthetic::Valley);
    let bad = [
        ErosionSettings {
            hillslope_creep: 0.6,
            ..settings()
        },
        ErosionSettings {
            thermal_rate: 0.6,
            ..settings()
        },
        ErosionSettings {
            strata: 1.0,
            ..settings()
        },
        ErosionSettings {
            erodibility: -1.0,
            ..settings()
        },
        ErosionSettings {
            channel_area: 0.0,
            ..settings()
        },
        ErosionSettings {
            coarse_stride: 3,
            ..settings()
        },
        ErosionSettings {
            profile: ErosionProfile {
                hardness: 0.0,
                ..ErosionProfile::default()
            },
            ..settings()
        },
    ];
    for settings in bad {
        assert!(
            matches!(
                ErosionWorkbench::new(&terrain, &grid, settings.clone()),
                Err(ErosionError::Settings(_))
            ),
            "{settings:?}"
        );
    }
    let partial = terrain.generate(SampleRect {
        column: 0,
        row: 0,
        columns: 9,
        rows: 9,
    });
    assert!(matches!(
        ErosionWorkbench::new(&terrain, &partial, settings()),
        Err(ErosionError::Settings(_))
    ));
}

#[test]
fn the_body_and_header_describe_the_candidate() {
    let (terrain, grid) = terrain(Synthetic::Valley);
    let workbench = ErosionWorkbench::new(&terrain, &grid, settings()).unwrap();
    let eroded = workbench.bake(InputSurface::Amplified).unwrap();
    let header = workbench.header(&eroded);
    assert_eq!(header.format, "worldgen.eroded-terrain");
    assert_eq!(header.body_bytes, eroded.body_bytes().len());
    assert_eq!(header.digest, format!("{:016x}", eroded.digest()));
    assert_eq!(
        header.source.amplified_digest,
        format!("{:016x}", grid.digest())
    );
    assert_eq!(header.erosion_seed, workbench.seed());
}

/// The real Delving Heights fixture from moenarch-games/mmorpg#1411.
#[test]
fn real_fixture_meets_the_same_invariants() {
    let Ok(path) = std::env::var("WORLDGEN_GEOGRAPHY_FIXTURE") else {
        eprintln!("WORLDGEN_GEOGRAPHY_FIXTURE is not set; skipping the real fixture");
        return;
    };
    let text = std::fs::read_to_string(path).unwrap();
    let fixture: GeographyFixture = serde_json::from_str(&text).unwrap();
    let (terrain, grid) = amplify(ImportedGeography::from_fixture(fixture).unwrap());
    let workbench = ErosionWorkbench::new(&terrain, &grid, ErosionSettings::default()).unwrap();
    for surface in [InputSurface::Amplified, InputSurface::Unamplified] {
        let eroded = workbench.bake(surface).unwrap();
        assert_constrained(&workbench, &eroded);
        assert!(eroded.checks.changed_over_10mm > 0);
    }
}
