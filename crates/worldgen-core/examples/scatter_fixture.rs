//! The scatter workbench (#90): scatter trees, rocks, shrubs, debris and grass
//! coverage over an imported geography's eroded candidate, check the
//! candidate, compare it with the current scatter and write diagnostics.
//!
//! ```sh
//! cargo run --release -p worldgen-core --example scatter_fixture -- \
//!     path/to/delving-heights/fixture.json --out DIR \
//!     [--current path/to/content/greyhaven/dressing/nature.json] \
//!     [--settings scatter.json] [--surface eroded|amplified] [--tile 64] [--no-images]
//! cargo run --release -p worldgen-core --example scatter_fixture -- --synthetic --out DIR
//! ```
//!
//! Amplifies the fixture and bakes its erosion candidate with default
//! settings (#88, #91), then builds the scatter candidate and checks it:
//! the invariants, a repeat build, two tilings in shuffled orders against the
//! whole window, every LOD against the full set, a seed change per layer, a
//! regeneration that keeps an accepted set and refused inputs. Prints a JSON
//! report. With `--out` it writes the candidate (`scatter.json`,
//! `placements.json`), the MMORPG-shaped exports (`solids.dressing.json`,
//! `cosmetic.dressing.json`, `solids-collision.json`, `grass.json`),
//! `report.json` and PNG maps. It never writes anywhere else: candidates are
//! reviewed, not adopted. Timings are a development diagnostic, not a budget.

#[path = "support/png.rs"]
mod png;
#[path = "support/synthetic.rs"]
mod synthetic;

use std::{
    alloc::{GlobalAlloc, Layout, System},
    collections::{BTreeMap, HashMap},
    env, fs,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::atomic::{AtomicUsize, Ordering},
    time::Instant,
};

use png::write_png;
use serde_json::{Value, json};
use worldgen_core::{
    AmplifiedTerrain, AmplifySettings, AuthoredConstraints, ErosionSettings, ErosionWorkbench,
    GeographyFixture, GuideLayer, ImportedGeography, InputSurface, Placement, PlacementKind,
    Protection, ScatterCandidate, ScatterError, ScatterGround, ScatterGuideSource, ScatterGuides,
    ScatterRect, ScatterSettings, ScatterWorkbench, placement_diff, sort_placements,
};

struct Counting;

static CURRENT: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let pointer = unsafe { System.alloc(layout) };
        if !pointer.is_null() {
            let now = CURRENT.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
            PEAK.fetch_max(now, Ordering::Relaxed);
        }
        pointer
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) };
        CURRENT.fetch_sub(layout.size(), Ordering::Relaxed);
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn main() -> ExitCode {
    match run() {
        Ok(report) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&report).expect("the report serializes")
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("scatter_fixture: {error}");
            ExitCode::FAILURE
        }
    }
}

const USAGE: &str = "usage: scatter_fixture (fixture.json | --synthetic) [--out DIR] \
[--current nature.json] [--settings FILE] [--surface eroded|amplified] [--tile M] [--no-images]";

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn run() -> Result<Value> {
    let mut args = env::args().skip(1);
    let mut fixture_path: Option<String> = None;
    let mut current_path: Option<String> = None;
    let mut synthetic = false;
    let mut settings = ScatterSettings::default();
    let mut eroded_surface = true;
    let mut tile_m = 64i64;
    let mut out: Option<PathBuf> = None;
    let mut images = true;
    let value = |args: &mut dyn Iterator<Item = String>, name: &str| {
        args.next().ok_or_else(|| format!("{name} needs a value"))
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--synthetic" => synthetic = true,
            "--current" => current_path = Some(value(&mut args, &arg)?),
            "--settings" => {
                settings = serde_json::from_str(&fs::read_to_string(value(&mut args, &arg)?)?)?
            }
            "--surface" => {
                eroded_surface = match value(&mut args, &arg)?.as_str() {
                    "eroded" => true,
                    "amplified" => false,
                    other => return Err(format!("unknown surface {other}; {USAGE}").into()),
                }
            }
            "--tile" => tile_m = value(&mut args, &arg)?.parse()?,
            "--out" => out = Some(value(&mut args, &arg)?.into()),
            "--no-images" => images = false,
            _ if arg.starts_with("--") => return Err(format!("unknown flag {arg}; {USAGE}").into()),
            _ => fixture_path = Some(arg),
        }
    }

    let (source, fixture_value) = if synthetic {
        (
            "synthetic valley".to_string(),
            synthetic::fixture(synthetic::Synthetic::Valley),
        )
    } else {
        let path = fixture_path.ok_or(USAGE)?;
        let text = fs::read_to_string(&path)?;
        (path, serde_json::from_str::<Value>(&text)?)
    };
    let fixture: GeographyFixture = serde_json::from_value(fixture_value.clone())?;
    let geography = ImportedGeography::from_fixture(fixture)?;
    let guide_source: ScatterGuideSource = serde_json::from_value(fixture_value.clone())?;
    let guides = ScatterGuides::from_fixture(guide_source)?;

    let start = Instant::now();
    let terrain = AmplifiedTerrain::new(
        geography.clone(),
        AmplifySettings::default(),
        AuthoredConstraints::default(),
    )?;
    let grid = terrain.generate(terrain.full_rect());
    let amplify_ms = elapsed_ms(start);
    let mut erosion_settings = ErosionSettings::default();
    if synthetic {
        erosion_settings.channel_area = 2_000.0;
    }
    let start = Instant::now();
    let erosion = ErosionWorkbench::new(&terrain, &grid, erosion_settings)?;
    let (ground, erosion_ms) = if eroded_surface {
        let eroded = erosion.bake(InputSurface::Amplified)?;
        (ScatterGround::from_eroded(&eroded), elapsed_ms(start))
    } else {
        (
            ScatterGround::from_amplified(&grid, Some(erosion.class())),
            0.0,
        )
    };
    drop(erosion);

    let heap_before = CURRENT.load(Ordering::Relaxed);
    PEAK.store(heap_before, Ordering::Relaxed);
    let start = Instant::now();
    let workbench = ScatterWorkbench::new(
        &terrain,
        ground.clone(),
        guides.clone(),
        settings.clone(),
        Vec::new(),
    )?;
    let context_ms = elapsed_ms(start);
    let context_heap = CURRENT.load(Ordering::Relaxed) - heap_before;
    let start = Instant::now();
    let candidate = workbench.candidate();
    let generate_ms = elapsed_ms(start);
    let generate_peak = PEAK.load(Ordering::Relaxed) - heap_before;

    let repeat = ScatterWorkbench::new(
        &terrain,
        ground.clone(),
        guides.clone(),
        settings.clone(),
        Vec::new(),
    )?
    .candidate();
    let repeat_identical = repeat == candidate;
    drop(repeat);

    let window = workbench.window_rect();
    let tiling = [
        compare_tiling(&workbench, &candidate, window, tile_m * 100, 0x5eed),
        compare_tiling(&workbench, &candidate, window, 3_700, 0xfeed),
    ];
    let lods = compare_lods(&workbench, &candidate, window);
    let isolation = seed_isolation(&terrain, &ground, &guides, &settings, &candidate)?;
    let accepted = accepted_regeneration(&terrain, &ground, &guides, &settings, &candidate)?;
    let failures = failure_cases(
        &terrain,
        &ground,
        &guides,
        &settings,
        &fixture_value,
        &candidate,
    );

    let header = workbench.header(&candidate);
    let exports = exports(&workbench, &candidate);
    let export_bytes: BTreeMap<&str, usize> = exports
        .iter()
        .map(|(name, value)| (*name, serde_json::to_vec(value).map_or(0, |v| v.len())))
        .collect();

    let current = match &current_path {
        Some(path) => Some(read_current(path, window)?),
        None => None,
    };
    let comparison = comparison(&workbench, &candidate, current.as_deref());
    let counts = layer_counts(&candidate);
    let area_km2 = ((window.max[0] - window.min[0]) as f64 / 100_000.0)
        * ((window.max[1] - window.min[1]) as f64 / 100_000.0);

    let report = json!({
        "source": {
            "path": source,
            "fixtureFingerprint": guides.fingerprint(),
            "guidesDigest": format!("{:016x}", guides.digest()),
            "ground": ground.source,
            "groundDigest": format!("{:016x}", ground.digest),
            "window": window,
            "areaKm2": area_km2,
            "groundLattice": ground.lattice,
        },
        "fingerprint": header.fingerprint,
        "digest": header.digest,
        "repeatIdentical": repeat_identical,
        "checks": candidate.checks,
        "checksHold": candidate.checks.holds(),
        "counts": counts,
        "timings": {
            "amplifyMs": amplify_ms,
            "erosionMs": erosion_ms,
            "scatterContextMs": context_ms,
            "scatterGenerateMs": generate_ms,
            "tiling": tiling.iter().map(|t| t["timing"].clone()).collect::<Vec<_>>(),
        },
        "memory": {
            "contextHeapBytes": context_heap,
            "generatePeakHeapBytes": generate_peak,
            "exportBytes": export_bytes,
            "gpuInstanceBytes": gpu_bytes(&candidate),
            "grassCoverageBytes": candidate.grass.coverage.len(),
        },
        "tiling": tiling,
        "lods": lods,
        "seedIsolation": isolation,
        "acceptedRegeneration": accepted,
        "refused": failures,
        "comparison": comparison,
    });

    if let Some(out) = &out {
        fs::create_dir_all(out)?;
        fs::write(
            out.join("scatter.json"),
            serde_json::to_string_pretty(&header)?,
        )?;
        fs::write(
            out.join("placements.json"),
            serde_json::to_string(&candidate.placements)?,
        )?;
        for (name, value) in &exports {
            fs::write(out.join(name), serde_json::to_string(value)?)?;
        }
        fs::write(
            out.join("report.json"),
            serde_json::to_string_pretty(&report)?,
        )?;
        if images {
            write_images(out, &workbench, &candidate, current.as_deref())?;
        }
    }
    Ok(report)
}

fn elapsed_ms(start: Instant) -> f64 {
    (start.elapsed().as_secs_f64() * 1000.0 * 10.0).round() / 10.0
}

fn layer_counts(candidate: &ScatterCandidate) -> BTreeMap<String, BTreeMap<String, usize>> {
    let mut counts: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    for p in &candidate.placements {
        *counts
            .entry(p.layer.clone())
            .or_default()
            .entry(p.species.clone())
            .or_default() += 1;
    }
    counts
}

/// A deterministic shuffle (no RNG dependency).
fn shuffle<T>(items: &mut [T], seed: u64) {
    let mut state = seed;
    for i in (1..items.len()).rev() {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        items.swap(i, (state >> 33) as usize % (i + 1));
    }
}

/// Generates the window in `tile`-centimetre tiles, in a shuffled order, and
/// compares the union with the whole-window candidate.
fn compare_tiling(
    workbench: &ScatterWorkbench,
    candidate: &ScatterCandidate,
    window: ScatterRect,
    tile: i64,
    seed: u64,
) -> Value {
    let mut tiles = Vec::new();
    // Tiles on the global grid: a window edge cuts the first and last ones.
    let first = [
        window.min[0].div_euclid(tile),
        window.min[1].div_euclid(tile),
    ];
    let last = [
        (window.max[0] - 1).div_euclid(tile),
        (window.max[1] - 1).div_euclid(tile),
    ];
    for tz in first[1]..=last[1] {
        for tx in first[0]..=last[0] {
            tiles.push(ScatterRect {
                min: [tx * tile, tz * tile],
                max: [(tx + 1) * tile, (tz + 1) * tile],
            });
        }
    }
    shuffle(&mut tiles, seed);
    let mut union = Vec::new();
    let mut times = Vec::new();
    for rect in &tiles {
        let start = Instant::now();
        union.extend(workbench.generate(*rect, u8::MAX));
        times.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    let total = union.len();
    sort_placements(&mut union, workbench.settings());
    let mut ids: Vec<&str> = union.iter().map(|p| p.id.as_str()).collect();
    ids.sort_unstable();
    let before = ids.len();
    ids.dedup();
    let diff = placement_diff(&candidate.placements, &union);
    let identical = union == candidate.placements;
    times.sort_by(f64::total_cmp);
    json!({
        "tileMetres": tile as f64 / 100.0,
        "tiles": tiles.len(),
        "order": format!("shuffled {seed:#x}"),
        "placements": total,
        "duplicateIds": before - ids.len(),
        "identicalToWholeWindow": identical,
        "diff": diff,
        "timing": {
            "tileMetres": tile as f64 / 100.0,
            "meanMs": times.iter().sum::<f64>() / times.len().max(1) as f64,
            "p95Ms": times.get(times.len() * 95 / 100).copied().unwrap_or(0.0),
            "maxMs": times.last().copied().unwrap_or(0.0),
        },
    })
}

fn compare_lods(
    workbench: &ScatterWorkbench,
    candidate: &ScatterCandidate,
    window: ScatterRect,
) -> Value {
    let levels = workbench
        .settings()
        .layers
        .iter()
        .map(|l| l.lod_levels)
        .max()
        .unwrap_or(1);
    let mut results = Vec::new();
    let mut previous: Option<Vec<Placement>> = None;
    for lod in 0..levels {
        let placements = workbench.generate(window, lod);
        let expected: Vec<Placement> = candidate
            .placements
            .iter()
            .filter(|p| p.lod <= lod)
            .cloned()
            .collect();
        let nested = previous.as_ref().is_none_or(|coarser| {
            let ids: std::collections::HashSet<&str> =
                placements.iter().map(|p| p.id.as_str()).collect();
            coarser.iter().all(|p| ids.contains(p.id.as_str()))
        });
        let mut by_layer: BTreeMap<&str, usize> = BTreeMap::new();
        for p in &placements {
            *by_layer.entry(p.layer.as_str()).or_default() += 1;
        }
        results.push(json!({
            "lod": lod,
            "placements": placements.len(),
            "byLayer": by_layer,
            "identicalToFullSetFiltered": placements == expected,
            "containsCoarser": nested,
            "solidsComplete": placements.iter().filter(|p| p.kind == PlacementKind::Solid).count()
                == candidate.checks.solids,
        }));
        previous = Some(placements);
    }
    Value::Array(results)
}

/// Layers that (transitively) keep clear of `layer`: a seed change there may
/// reach them, and nothing else.
fn dependents(settings: &ScatterSettings, layer: &str) -> Vec<String> {
    let mut affected = vec![layer.to_string()];
    for l in &settings.layers {
        if l.clear_of.iter().any(|other| affected.contains(other)) && !affected.contains(&l.id) {
            affected.push(l.id.clone());
        }
    }
    affected
}

fn seed_isolation(
    terrain: &AmplifiedTerrain,
    ground: &ScatterGround,
    guides: &ScatterGuides,
    settings: &ScatterSettings,
    candidate: &ScatterCandidate,
) -> Result<Value> {
    let mut results = Vec::new();
    for (index, layer) in settings.layers.iter().enumerate() {
        let mut changed = settings.clone();
        changed.layers[index].seed = Some(0x00c0_ffee ^ index as u64);
        let other =
            ScatterWorkbench::new(terrain, ground.clone(), guides.clone(), changed, Vec::new())?
                .candidate();
        let diff = placement_diff(&candidate.placements, &other.placements);
        let allowed = dependents(settings, &layer.id);
        let isolated = diff
            .iter()
            .all(|(l, d)| allowed.contains(l) || d.is_unchanged());
        let grass_unchanged = other.grass == candidate.grass;
        results.push(json!({
            "pinned": layer.id,
            "mayAffect": allowed,
            "diff": diff,
            "isolated": isolated,
            "grassUnchanged": grass_unchanged,
            "checksHold": other.checks.holds(),
        }));
    }
    let mut changed = settings.clone();
    changed.grass.seed = Some(0x00c0_ffee);
    let other =
        ScatterWorkbench::new(terrain, ground.clone(), guides.clone(), changed, Vec::new())?
            .candidate();
    let changed_samples = other
        .grass
        .coverage
        .iter()
        .zip(&candidate.grass.coverage)
        .filter(|(a, b)| a != b)
        .count();
    results.push(json!({
        "pinned": "grass",
        "placementsUnchanged": other.placements == candidate.placements,
        "grassSamplesChanged": changed_samples,
    }));
    Ok(Value::Array(results))
}

/// Accepts every solid of the candidate, changes both solid layers' seeds and
/// regenerates: the accepted solids must come back unchanged, and the new
/// candidate must still hold every invariant.
fn accepted_regeneration(
    terrain: &AmplifiedTerrain,
    ground: &ScatterGround,
    guides: &ScatterGuides,
    settings: &ScatterSettings,
    candidate: &ScatterCandidate,
) -> Result<Value> {
    let accepted: Vec<Placement> = candidate
        .placements
        .iter()
        .filter(|p| p.kind == PlacementKind::Solid)
        .enumerate()
        .filter(|(i, _)| i % 2 == 0)
        .map(|(_, p)| p.clone())
        .collect();
    let mut changed = settings.clone();
    for (index, layer) in changed.layers.iter_mut().enumerate() {
        if layer.kind == PlacementKind::Solid {
            layer.seed = Some(0x0bad_5eed ^ index as u64);
        }
    }
    let workbench = ScatterWorkbench::new(
        terrain,
        ground.clone(),
        guides.clone(),
        changed,
        accepted.clone(),
    )?;
    let other = workbench.candidate();
    let output: HashMap<&str, &Placement> = other
        .placements
        .iter()
        .map(|p| (p.id.as_str(), p))
        .collect();
    let preserved = accepted
        .iter()
        .filter(|a| {
            output.get(a.id.as_str()).is_some_and(|p| {
                p.position == a.position
                    && p.asset == a.asset
                    && p.yaw == a.yaw
                    && p.scale == a.scale
            })
        })
        .count();
    let generated_solids = other
        .placements
        .iter()
        .filter(|p| {
            p.kind == PlacementKind::Solid && p.origin == worldgen_core::PlacementOrigin::Generated
        })
        .count();
    Ok(json!({
        "accepted": accepted.len(),
        "preserved": preserved,
        "generatedSolidsAround": generated_solids,
        "checks": other.checks,
        "checksHold": other.checks.holds(),
    }))
}

fn failure_cases(
    terrain: &AmplifiedTerrain,
    ground: &ScatterGround,
    guides: &ScatterGuides,
    settings: &ScatterSettings,
    fixture: &Value,
    candidate: &ScatterCandidate,
) -> Value {
    let describe = |result: std::result::Result<(), String>| match result {
        Ok(()) => json!({"refused": false}),
        Err(message) => json!({"refused": true, "error": message}),
    };
    let mut missing = fixture.clone();
    missing["protection"]
        .as_object_mut()
        .map(|p| p.remove("scatter"));
    let no_scatter = describe(
        serde_json::from_value::<ScatterGuideSource>(missing)
            .map_err(|e| e.to_string())
            .and_then(|s| {
                ScatterGuides::from_fixture(s)
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            }),
    );
    let mut no_collision = settings.clone();
    no_collision.layers[0].species[0].collision = None;
    let solid_without_collision = describe(
        ScatterWorkbench::new(
            terrain,
            ground.clone(),
            guides.clone(),
            no_collision,
            Vec::new(),
        )
        .map(|_| ())
        .map_err(|e| e.to_string()),
    );
    // An accepted tree moved onto exactly protected ground fails closed.
    let probe = ScatterWorkbench::new(
        terrain,
        ground.clone(),
        guides.clone(),
        settings.clone(),
        Vec::new(),
    );
    let on_exact = probe.ok().and_then(|workbench| {
        let lattice = workbench.ground().lattice;
        (0..lattice.len()).find_map(|i| {
            let (x, z) = (
                lattice.x((i % lattice.columns as usize) as i64),
                lattice.z((i / lattice.columns as usize) as i64),
            );
            (workbench.protection_at(GuideLayer::Scatter, x, z) == Protection::Exact)
                .then_some((x, z))
        })
    });
    let accepted_on_exact = match (
        on_exact,
        candidate
            .placements
            .iter()
            .find(|p| p.kind == PlacementKind::Solid),
    ) {
        (Some((x, z)), Some(tree)) => {
            let mut moved = tree.clone();
            moved.position = [x, moved.position[1], z];
            match ScatterWorkbench::new(
                terrain,
                ground.clone(),
                guides.clone(),
                settings.clone(),
                vec![moved],
            ) {
                Err(ScatterError::Conflicts(conflicts)) => {
                    json!({"refused": true, "conflicts": conflicts})
                }
                Err(other) => json!({"refused": true, "error": other.to_string()}),
                Ok(_) => json!({"refused": false}),
            }
        }
        _ => Value::Null,
    };
    json!({
        "missingScatterProtection": no_scatter,
        "solidWithoutCollision": solid_without_collision,
        "acceptedOnExactProtection": accepted_on_exact,
    })
}

/// The MMORPG dressing format (`content/greyhaven/dressing/*.json`, v1) for
/// solids and cosmetic detail, the solids' collision requirements and the
/// grass coverage in asset-tooling's terrain-patch mask layout.
fn exports(
    workbench: &ScatterWorkbench,
    candidate: &ScatterCandidate,
) -> Vec<(&'static str, Value)> {
    let cull = |p: &Placement| match (p.kind, p.layer.as_str()) {
        (PlacementKind::Solid, "tree") => "Far",
        (PlacementKind::Solid, _) => "Always",
        (PlacementKind::Cosmetic, _) => "Mid",
    };
    let dressing = |kind: PlacementKind, area: &str| {
        json!({
            "version": 1,
            "area": area,
            "placements": candidate.placements.iter().filter(|p| p.kind == kind).map(|p| json!({
                "id": p.id,
                "asset": p.asset,
                "position": p.position,
                "yaw": p.yaw,
                "scale": p.scale,
                "cull": cull(p),
            })).collect::<Vec<_>>(),
        })
    };
    let collision = json!({
        "version": 1,
        "note": "Every solid needs collision from the MMORPG's art/collision authority before adoption \
    (content/greyhaven/authoring/collision.py); the generator allocates no collider IDs and builds no collision.",
        "solids": candidate.placements.iter().filter(|p| p.kind == PlacementKind::Solid).map(|p| json!({
            "id": p.id,
            "asset": p.asset,
            "collision": p.collision,
            "footprint": p.footprint,
        })).collect::<Vec<_>>(),
    });
    let lattice = candidate.grass.lattice;
    let grass = json!({
        "version": 1,
        "origin": lattice.origin,
        "step": lattice.step,
        "columns": lattice.columns,
        "rows": lattice.rows,
        "note": "Runtime grass coverage, linear UNORM8 (0 none, 255 full), columns along +X, rows along +Z; \
    the renderer expands blades (Grass Lab #78).",
        "producerFingerprint": format!("{:016x}", workbench.fingerprint()),
        "grass": candidate.grass.coverage,
    });
    vec![
        (
            "solids.dressing.json",
            dressing(PlacementKind::Solid, "worldgen-scatter-solids"),
        ),
        (
            "cosmetic.dressing.json",
            dressing(PlacementKind::Cosmetic, "worldgen-scatter-cosmetic"),
        ),
        ("solids-collision.json", collision),
        ("grass.json", grass),
    ]
}

fn gpu_bytes(candidate: &ScatterCandidate) -> Value {
    // One 4×4 f32 instance matrix per placement, plus the grass mask.
    let mut by_layer: BTreeMap<&str, usize> = BTreeMap::new();
    for p in &candidate.placements {
        *by_layer.entry(p.layer.as_str()).or_default() += 64;
    }
    json!({"instanceMatrixBytesByLayer": by_layer, "grassMaskBytes": candidate.grass.coverage.len()})
}

/// One placement of the current scatter, classified like the candidate's layers.
#[derive(Debug, Clone)]
struct Current {
    layer: &'static str,
    x: i64,
    z: i64,
    /// Horizontal scale, thousandths.
    scale: u32,
}

fn read_current(path: &str, window: ScatterRect) -> Result<Vec<Current>> {
    let value: Value = serde_json::from_str(&fs::read_to_string(path)?)?;
    let mut current = Vec::new();
    for p in value["placements"].as_array().ok_or("no placements")? {
        let asset = p["asset"].as_str().unwrap_or_default();
        let position = &p["position"];
        let (x, z) = (
            position[0].as_i64().unwrap_or(i64::MIN),
            position[2].as_i64().unwrap_or(i64::MIN),
        );
        if !window.contains(x, z) {
            continue;
        }
        let layer = if asset.contains(".tree.") {
            "tree"
        } else if asset.contains(".bush.") {
            "shrub"
        } else if asset.contains("rocks") || asset.contains("stones") {
            "boulder"
        } else {
            "other"
        };
        let scale = p["scale"][0].as_u64().unwrap_or(1_000) as u32;
        current.push(Current { layer, x, z, scale });
    }
    Ok(current)
}

fn percentile(values: &mut [f64], p: usize) -> f64 {
    values.sort_by(f64::total_cmp);
    values
        .get((values.len() * p / 100).min(values.len().saturating_sub(1)))
        .copied()
        .unwrap_or(0.0)
}

/// Nearest-neighbour distance per point, metres, within one class.
fn nearest(points: &[(i64, i64)]) -> Vec<f64> {
    let bucket = 2_000i64;
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, (x, z)) in points.iter().enumerate() {
        grid.entry((x.div_euclid(bucket), z.div_euclid(bucket)))
            .or_default()
            .push(i);
    }
    points
        .iter()
        .enumerate()
        .map(|(i, (x, z))| {
            let mut best = f64::INFINITY;
            for dz in -1..=1 {
                for dx in -1..=1 {
                    for &j in grid
                        .get(&(x.div_euclid(bucket) + dx, z.div_euclid(bucket) + dz))
                        .into_iter()
                        .flatten()
                    {
                        if j != i {
                            let (ex, ez) = ((points[j].0 - x) as f64, (points[j].1 - z) as f64);
                            best = best.min((ex * ex + ez * ez).sqrt() / 100.0);
                        }
                    }
                }
            }
            best
        })
        .filter(|d| d.is_finite())
        .collect()
}

fn class_stats(workbench: &ScatterWorkbench, points: &[(i64, i64)], area_km2: f64) -> Value {
    let (mut exact, mut blend, mut water, mut corridor, mut forest, mut rockfield) =
        (0, 0, 0, 0, 0, 0);
    let guides = workbench.guides();
    let forest_bit = guides.rule_bit("forest");
    let rock_bit = guides.rule_bit("rockfield");
    let mut by_area: BTreeMap<u16, usize> = BTreeMap::new();
    for &(x, z) in points {
        match workbench.protection_at(GuideLayer::Scatter, x, z) {
            Protection::Exact => exact += 1,
            Protection::Blend => blend += 1,
            Protection::Free => {}
        }
        water += usize::from(workbench.water_at(x, z));
        corridor += usize::from(workbench.in_corridor(x, z, 100));
        let rules = workbench.rules_at(x, z);
        forest += usize::from(forest_bit.is_some_and(|b| rules >> b & 1 == 1));
        rockfield += usize::from(rock_bit.is_some_and(|b| rules >> b & 1 == 1));
        *by_area.entry(workbench.area_at_point(x, z)).or_default() += 1;
    }
    let mut distances = nearest(points);
    json!({
        "count": points.len(),
        "perKm2": points.len() as f64 / area_km2,
        "onExactScatterProtection": exact,
        "onBlend": blend,
        "onWater": water,
        "within1mOfRoadOrRiverCorridor": corridor,
        "inForestGuide": forest,
        "inRockfieldGuide": rockfield,
        "byArea": by_area,
        "nearestNeighbourMetres": {
            "min": percentile(&mut distances, 0),
            "p5": percentile(&mut distances, 5),
            "median": percentile(&mut distances, 50),
        },
    })
}

fn comparison(
    workbench: &ScatterWorkbench,
    candidate: &ScatterCandidate,
    current: Option<&[Current]>,
) -> Value {
    let window = workbench.window_rect();
    let area_km2 = ((window.max[0] - window.min[0]) as f64 / 100_000.0)
        * ((window.max[1] - window.min[1]) as f64 / 100_000.0);
    let mut out = serde_json::Map::new();
    for layer in ["tree", "boulder", "shrub", "debris"] {
        let generated: Vec<(i64, i64)> = candidate
            .placements
            .iter()
            .filter(|p| p.layer == layer)
            .map(|p| (p.position[0], p.position[2]))
            .collect();
        let mut entry = json!({"candidate": class_stats(workbench, &generated, area_km2)});
        if let Some(current) = current {
            let existing: Vec<(i64, i64)> = current
                .iter()
                .filter(|c| c.layer == layer)
                .map(|c| (c.x, c.z))
                .collect();
            entry["current"] = class_stats(workbench, &existing, area_km2);
        }
        out.insert(layer.into(), entry);
    }
    let grass = &candidate.grass.coverage;
    let covered = grass.iter().filter(|&&c| c > 0).count();
    out.insert(
        "grass".into(),
        json!({
            "coveredShare": covered as f64 / grass.len().max(1) as f64,
            "meanCoverage": grass.iter().map(|&c| f64::from(c)).sum::<f64>() / grass.len().max(1) as f64 / 255.0,
        }),
    );
    Value::Object(out)
}

// ---------------------------------------------------------------------------
// Images

#[derive(Clone, Copy)]
struct Canvas {
    width: usize,
    height: usize,
    /// Centimetres per pixel.
    scale: i64,
    origin: [i64; 2],
}

impl Canvas {
    fn pixel(&self, x: i64, z: i64) -> Option<(usize, usize)> {
        let (px, pz) = (
            (x - self.origin[0]).div_euclid(self.scale),
            (z - self.origin[1]).div_euclid(self.scale),
        );
        (px >= 0 && pz >= 0 && (px as usize) < self.width && (pz as usize) < self.height)
            .then_some((px as usize, pz as usize))
    }

    fn world(&self, px: usize, pz: usize) -> (i64, i64) {
        (
            self.origin[0] + px as i64 * self.scale + self.scale / 2,
            self.origin[1] + pz as i64 * self.scale + self.scale / 2,
        )
    }
}

fn disc(rgb: &mut [u8], canvas: Canvas, x: i64, z: i64, radius: i64, colour: [u8; 3]) {
    let r = (radius / canvas.scale).max(0);
    let Some((cx, cz)) = canvas.pixel(x, z) else {
        return;
    };
    for dz in -r..=r {
        for dx in -r..=r {
            if dx * dx + dz * dz > r * r {
                continue;
            }
            let (px, pz) = (cx as i64 + dx, cz as i64 + dz);
            if px < 0 || pz < 0 || px as usize >= canvas.width || pz as usize >= canvas.height {
                continue;
            }
            let i = (pz as usize * canvas.width + px as usize) * 3;
            rgb[i..i + 3].copy_from_slice(&colour);
        }
    }
}

fn colour_of(layer: &str) -> [u8; 3] {
    match layer {
        "tree" => [20, 90, 30],
        "boulder" => [235, 235, 225],
        "shrub" => [120, 200, 80],
        "debris" => [150, 140, 125],
        _ => [255, 0, 255],
    }
}

fn write_images(
    out: &Path,
    workbench: &ScatterWorkbench,
    candidate: &ScatterCandidate,
    current: Option<&[Current]>,
) -> Result<()> {
    let ground = workbench.ground();
    let lattice = ground.lattice;
    let (width, height) = (lattice.columns as usize, lattice.rows as usize);
    let step_m = lattice.step as f64 / 100.0;
    let (low, high) = ground
        .heights
        .iter()
        .fold((i32::MAX, i32::MIN), |(lo, hi), &h| (lo.min(h), hi.max(h)));
    let shade = |c: usize, r: usize| -> [u8; 3] {
        let at = |c: usize, r: usize| f64::from(ground.heights[r * width + c]) / 1000.0;
        let (l, rr) = (c.saturating_sub(1), (c + 1).min(width - 1));
        let (u, d) = (r.saturating_sub(1), (r + 1).min(height - 1));
        let gx = (at(rr, r) - at(l, r)) / ((rr - l) as f64 * step_m);
        let gz = (at(c, d) - at(c, u)) / ((d - u) as f64 * step_m);
        let length = (gx * gx + 1.0 + gz * gz).sqrt();
        let normal = [-gx / length, 1.0 / length, -gz / length];
        let light = [-0.7f64, 0.45, -0.55];
        let norm = (light[0] * light[0] + light[1] * light[1] + light[2] * light[2]).sqrt();
        let lit = ((normal[0] * light[0] + normal[1] * light[1] + normal[2] * light[2]) / norm)
            .clamp(0.0, 1.0);
        let t = f64::from(ground.heights[r * width + c] - low) / f64::from((high - low).max(1));
        if ground.water[r * width + c] {
            return [70, 110, 170];
        }
        let tint = [0.55 + 0.35 * t, 0.6 + 0.25 * t, 0.45 + 0.45 * t];
        tint.map(|k| (255.0 * (0.3 + 0.7 * lit) * k).clamp(0.0, 255.0) as u8)
    };
    let full = Canvas {
        width,
        height,
        scale: lattice.step,
        origin: [
            lattice.origin[0] - lattice.step / 2,
            lattice.origin[1] - lattice.step / 2,
        ],
    };
    let ramp = |t: f64| -> [u8; 3] {
        let t = t.clamp(0.0, 1.0);
        [
            (255.0 * t.sqrt()) as u8,
            (255.0 * t) as u8,
            (255.0 * (0.4 + 0.6 * (1.0 - t)) * (1.0 - t * 0.5)) as u8,
        ]
    };
    let render = |name: &str, pixel: &dyn Fn(usize, usize) -> [u8; 3]| -> std::io::Result<()> {
        let mut rgb = Vec::with_capacity(width * height * 3);
        for r in 0..height {
            for c in 0..width {
                rgb.extend_from_slice(&pixel(c, r));
            }
        }
        write_png(&out.join(name), width, height, &rgb)
    };
    let moisture = workbench.moisture_field();
    let water = workbench.water_distance_field();
    let slope = workbench.slope_field();
    render("field-moisture.png", &|c, r| {
        ramp(f64::from(moisture[r * width + c]))
    })?;
    render("field-water-distance.png", &|c, r| {
        ramp(1.0 - (f64::from(water[r * width + c]) / 60.0).min(1.0))
    })?;
    render("field-slope.png", &|c, r| {
        ramp(f64::from(slope[r * width + c]) / 1.5)
    })?;
    let guides = workbench.guides();
    let forest = guides.rule_bit("forest");
    let rock = guides.rule_bit("rockfield");
    let protection = |c: usize, r: usize| -> [u8; 3] {
        let (x, z) = full.world(c, r);
        let base = shade(c, r);
        let rules = workbench.rules_at(x, z);
        let mix = |a: [u8; 3], b: [u8; 3], t: f64| {
            [0, 1, 2].map(|k| (f64::from(a[k]) * (1.0 - t) + f64::from(b[k]) * t) as u8)
        };
        let mut colour = base;
        if forest.is_some_and(|b| rules >> b & 1 == 1) {
            colour = mix(colour, [40, 140, 50], 0.35);
        }
        if rock.is_some_and(|b| rules >> b & 1 == 1) {
            colour = mix(colour, [120, 120, 160], 0.35);
        }
        match workbench.protection_at(GuideLayer::Scatter, x, z) {
            Protection::Exact => [220, 40, 40],
            Protection::Blend
                if forest.is_none_or(|b| rules >> b & 1 == 0)
                    && rock.is_none_or(|b| rules >> b & 1 == 0) =>
            {
                mix(colour, [240, 170, 40], 0.6)
            }
            _ => colour,
        }
    };
    render("protection-scatter.png", &protection)?;
    for (layer, name) in [(0usize, "tree"), (1, "boulder"), (2, "shrub")] {
        if layer >= workbench.settings().layers.len() {
            continue;
        }
        let max = workbench.settings().layers[layer]
            .species
            .iter()
            .map(|s| s.density * s.guides.values().fold(1.0f64, |m, v| m.max(*v)))
            .fold(0.0f64, f64::max)
            .max(1e-9);
        render(&format!("density-{name}.png"), &|c, r| {
            let (x, z) = full.world(c, r);
            ramp(workbench.density_at(layer, x, z) / max)
        })?;
    }
    let grass = &candidate.grass.coverage;
    render("grass-coverage.png", &|c, r| {
        let g = f64::from(grass[r * width + c]) / 255.0;
        let base = shade(c, r);
        [0, 1, 2].map(|k| {
            (f64::from(base[k]) * (1.0 - g * 0.7) + [70.0, 170.0, 50.0][k] * g * 0.7) as u8
        })
    })?;

    // Placements over the hillshade, full window.
    let base: Vec<u8> = (0..height)
        .flat_map(|r| (0..width).flat_map(move |c| shade(c, r)))
        .collect();
    let mut rgb = base.clone();
    for p in candidate.placements.iter().rev() {
        let radius = if p.kind == PlacementKind::Solid {
            i64::from(p.footprint).max(100)
        } else {
            0
        };
        disc(
            &mut rgb,
            full,
            p.position[0],
            p.position[2],
            radius,
            colour_of(&p.layer),
        );
    }
    write_png(&out.join("placements-candidate.png"), width, height, &rgb)?;
    if let Some(current) = current {
        let mut rgb = base.clone();
        for c in current {
            let radius = if matches!(c.layer, "tree" | "boulder") {
                100
            } else {
                0
            };
            disc(&mut rgb, full, c.x, c.z, radius, colour_of(c.layer));
        }
        write_png(&out.join("placements-current.png"), width, height, &rgb)?;
        // Solid density per 16 m block: candidate minus current.
        let block = 1_600i64;
        let mut counts: HashMap<(i64, i64), (i32, i32)> = HashMap::new();
        for p in candidate
            .placements
            .iter()
            .filter(|p| p.kind == PlacementKind::Solid)
        {
            counts
                .entry((
                    p.position[0].div_euclid(block),
                    p.position[2].div_euclid(block),
                ))
                .or_default()
                .0 += 1;
        }
        for c in current
            .iter()
            .filter(|c| matches!(c.layer, "tree" | "boulder"))
        {
            counts
                .entry((c.x.div_euclid(block), c.z.div_euclid(block)))
                .or_default()
                .1 += 1;
        }
        render("solids-density-difference.png", &|c, r| {
            let (x, z) = full.world(c, r);
            let (generated, existing) = counts
                .get(&(x.div_euclid(block), z.div_euclid(block)))
                .copied()
                .unwrap_or((0, 0));
            let t = (f64::from(generated - existing) / 6.0).clamp(-1.0, 1.0);
            let lit = shade(c, r);
            let tint = if t >= 0.0 {
                [40.0, 160.0, 60.0]
            } else {
                [200.0, 60.0, 160.0]
            };
            [0, 1, 2].map(|k| {
                (f64::from(lit[k]) * (1.0 - t.abs() * 0.8) + tint[k] * t.abs() * 0.8) as u8
            })
        })?;
    }

    // Game-scale crops: 120 m at 4 px/m. Panels: current | candidate |
    // candidate over protection with the 64 m tile seams.
    let crop = |name: &str, centre: (i64, i64)| -> std::io::Result<()> {
        let size = 12_000i64;
        let zoom = 25i64; // cm per pixel
        let px = (size / zoom) as usize;
        let canvas = Canvas {
            width: px,
            height: px,
            scale: zoom,
            origin: [centre.0 - size / 2, centre.1 - size / 2],
        };
        let lattice_pixel = |x: i64, z: i64| -> (usize, usize) {
            let c = ((x - lattice.origin[0]) as f64 / lattice.step as f64)
                .round()
                .clamp(0.0, (width - 1) as f64) as usize;
            let r = ((z - lattice.origin[1]) as f64 / lattice.step as f64)
                .round()
                .clamp(0.0, (height - 1) as f64) as usize;
            (c, r)
        };
        let background = |overlay: bool| -> Vec<u8> {
            let mut rgb = Vec::with_capacity(px * px * 3);
            for r in 0..px {
                for c in 0..px {
                    let (x, z) = canvas.world(c, r);
                    let (lc, lr) = lattice_pixel(x, z);
                    let mut colour = if overlay {
                        protection(lc, lr)
                    } else {
                        shade(lc, lr)
                    };
                    if overlay && (x.rem_euclid(6_400) < zoom || z.rem_euclid(6_400) < zoom) {
                        colour = [255, 255, 255];
                    }
                    rgb.extend_from_slice(&colour);
                }
            }
            rgb
        };
        let mut panels = Vec::new();
        let mut left = background(false);
        if let Some(current) = current {
            for c in current {
                let radius = display_radius(c.layer, c.scale);
                disc(&mut left, canvas, c.x, c.z, radius, colour_of(c.layer));
            }
        }
        panels.push(left);
        for overlay in [false, true] {
            let mut rgb = background(overlay);
            for p in candidate.placements.iter().rev() {
                let radius = display_radius(&p.layer, p.scale[0]);
                disc(
                    &mut rgb,
                    canvas,
                    p.position[0],
                    p.position[2],
                    radius,
                    colour_of(&p.layer),
                );
            }
            panels.push(rgb);
        }
        let total = panels.len() * px + (panels.len() - 1) * 4;
        let mut rgb = Vec::with_capacity(total * px * 3);
        for r in 0..px {
            for (k, panel) in panels.iter().enumerate() {
                if k > 0 {
                    rgb.extend_from_slice(&[255; 12]);
                }
                rgb.extend_from_slice(&panel[r * px * 3..(r + 1) * px * 3]);
            }
        }
        write_png(&out.join(name), total, px, &rgb)
    };
    let corridors = guides.corridors();
    // The middle of the part of a corridor that lies well inside the window.
    let inner = workbench.window_rect().grow(-6_000);
    let middle = |name: &str, river: bool| {
        corridors
            .iter()
            .filter(|c| c.river == river && (name.is_empty() || c.name == name))
            .find_map(|c| {
                let inside: Vec<&[i64; 2]> = c
                    .points
                    .iter()
                    .filter(|p| inner.contains(p[0], p[1]))
                    .collect();
                inside.get(inside.len() / 2).map(|p| (p[0], p[1]))
            })
    };
    if let Some(road) = middle("", false) {
        crop("crop-road.png", road)?;
    }
    if let Some(river) = middle("Delving Run", true).or_else(|| middle("", true)) {
        crop("crop-river.png", river)?;
    }
    let find_rule = |bit: Option<u32>| -> Option<(i64, i64)> {
        let bit = bit?;
        let mut best: Option<(usize, (i64, i64))> = None;
        // The guide sample with the most guided neighbours: deep inside it.
        let w = guides.window();
        let bits = guides.rule_bits();
        let at = |c: i64, r: i64| {
            c >= 0
                && r >= 0
                && c < i64::from(w.columns)
                && r < i64::from(w.rows)
                && bits[(r * i64::from(w.columns) + c) as usize] >> bit & 1 == 1
        };
        for r in (0..i64::from(w.rows)).step_by(7) {
            for c in (0..i64::from(w.columns)).step_by(7) {
                if !at(c, r) {
                    continue;
                }
                let score = (-6..=6)
                    .flat_map(|dr| (-6..=6).map(move |dc| (dc, dr)))
                    .filter(|(dc, dr)| at(c + dc, r + dr))
                    .count();
                if best.is_none_or(|(s, _)| score > s) {
                    best = Some((
                        score,
                        (
                            i64::from(w.origin[0]) + c * i64::from(w.step),
                            i64::from(w.origin[1]) + r * i64::from(w.step),
                        ),
                    ));
                }
            }
        }
        best.map(|(_, p)| p)
    };
    if let Some(p) = find_rule(forest) {
        crop("crop-forest.png", p)?;
    }
    if let Some(p) = find_rule(rock) {
        crop("crop-rockfield.png", p)?;
    }
    if let Some(point) = guides
        .points()
        .iter()
        .find(|p| p.kind == worldgen_core::PointKind::Placement)
    {
        crop("crop-hand-placement.png", (point.at[0], point.at[1]))?;
    }
    // A tile corner near the window centre.
    let window = workbench.window_rect();
    let centre = (
        ((window.min[0] + window.max[0]) / 2).div_euclid(6_400) * 6_400,
        ((window.min[1] + window.max[1]) / 2).div_euclid(6_400) * 6_400,
    );
    crop("crop-tile-seam.png", centre)?;
    Ok(())
}

/// Drawn radius at game scale, centimetres: tree crowns, rock and bush
/// sizes from the horizontal scale (thousandths), not collision footprints.
fn display_radius(layer: &str, scale: u32) -> i64 {
    let base = match layer {
        "tree" => 260,
        "boulder" => 55,
        "shrub" => 70,
        _ => 40,
    };
    (base * i64::from(scale) / 1_000).max(12)
}
