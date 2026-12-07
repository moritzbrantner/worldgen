//! The erosion workbench (#91): erode an imported geography fixture's
//! amplified terrain and its unamplified baseline, and report on them.
//!
//! ```sh
//! cargo run --release -p worldgen-core --example erode_fixture -- \
//!     path/to/fixture.json --out DIR [--subdivision 4] [--settings erosion.json] \
//!     [--seed N] [--erodibility K] [--deposition G] [--coarse-iterations N] \
//!     [--fine-iterations N] [--thermal-iterations N] [--stride N] \
//!     [--max-incision M] [--max-deposition M] [--tile 256] [--no-sweep] [--no-images]
//! cargo run --release -p worldgen-core --example erode_fixture -- --synthetic --out DIR
//! ```
//!
//! Amplifies the fixture (#88, default settings), bakes the erosion candidate
//! twice (the repeat must hash the same) and the unamplified baseline once,
//! compares the local stage on halo tiles in reverse order with the whole
//! window, cuts export tiles and checks their shared edges, and sweeps the
//! main parameters. Prints a JSON report: resolutions, timings, peak heap,
//! bytes, input and output hashes, the invariant checks of every bake and the
//! sensitivity sweep. With `--out` it writes both candidates
//! (`eroded.{json,bin}`, `baseline-eroded.{json,bin}`), `report.json` and
//! matched PNG maps and game-scale crops (`docs/erosion.md`). It never writes
//! anywhere else: candidates are reviewed, not adopted. Timings are a
//! development diagnostic, not a budget.

#[path = "support/synthetic.rs"]
mod synthetic;

use std::{
    alloc::{GlobalAlloc, Layout, System},
    env, fs,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::atomic::{AtomicUsize, Ordering},
    time::Instant,
};

use serde_json::{Value, json};
use worldgen_core::{
    AmplifiedTerrain, AmplifySettings, AuthoredConstraints, EROSION_BOUNDARY, EROSION_CORRECTED,
    EROSION_PROTECTED, EROSION_WATER, EROSION_WEIGHTED, ErodedTerrain, ErosionSettings,
    ErosionWorkbench, GeographyFixture, ImportedGeography, InputSurface, SampleRect,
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
            eprintln!("erode_fixture: {error}");
            ExitCode::FAILURE
        }
    }
}

const USAGE: &str = "usage: erode_fixture (fixture.json | --synthetic) [--out DIR] [--subdivision N] \
[--settings FILE] [--seed N] [--erodibility K] [--deposition G] [--coarse-iterations N] \
[--fine-iterations N] [--thermal-iterations N] [--stride N] [--max-incision M] \
[--max-deposition M] [--tile N] [--no-sweep] [--no-images]";

fn run() -> Result<Value, Box<dyn std::error::Error>> {
    let mut args = env::args().skip(1);
    let mut fixture_path: Option<String> = None;
    let mut synthetic = false;
    let mut amplify = AmplifySettings::default();
    let mut settings = ErosionSettings::default();
    let mut tile = 256u32;
    let mut out: Option<PathBuf> = None;
    let (mut images, mut sweep) = (true, true);
    let value = |args: &mut dyn Iterator<Item = String>, name: &str| {
        args.next().ok_or_else(|| format!("{name} needs a value"))
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--synthetic" => synthetic = true,
            "--subdivision" => amplify.subdivision = value(&mut args, &arg)?.parse()?,
            "--settings" => {
                settings = serde_json::from_str(&fs::read_to_string(value(&mut args, &arg)?)?)?
            }
            "--seed" => settings.seed = Some(parse_seed(&value(&mut args, &arg)?)?),
            "--erodibility" => settings.erodibility = value(&mut args, &arg)?.parse()?,
            "--deposition" => settings.deposition = value(&mut args, &arg)?.parse()?,
            "--coarse-iterations" => {
                settings.coarse_iterations = value(&mut args, &arg)?.parse()?
            }
            "--fine-iterations" => settings.fine_iterations = value(&mut args, &arg)?.parse()?,
            "--thermal-iterations" => {
                settings.thermal_iterations = value(&mut args, &arg)?.parse()?
            }
            "--stride" => settings.coarse_stride = value(&mut args, &arg)?.parse()?,
            "--max-incision" => settings.max_incision = value(&mut args, &arg)?.parse()?,
            "--max-deposition" => settings.max_deposition = value(&mut args, &arg)?.parse()?,
            "--tile" => tile = value(&mut args, &arg)?.parse()?,
            "--out" => out = Some(value(&mut args, &arg)?.into()),
            "--no-images" => images = false,
            "--no-sweep" => sweep = false,
            _ if arg.starts_with("--") => return Err(format!("unknown flag {arg}; {USAGE}").into()),
            _ => fixture_path = Some(arg),
        }
    }

    if synthetic && settings.channel_area == ErosionSettings::default().channel_area {
        // The synthetic window is about 6 ha: count smaller channels.
        settings.channel_area = 2_000.0;
    }
    let start = Instant::now();
    let (source, geography) = if synthetic {
        let fixture = synthetic::fixture(synthetic::Synthetic::Valley);
        ("synthetic valley".to_string(), synthetic::import(fixture))
    } else {
        let path = fixture_path.ok_or(USAGE)?;
        let text = fs::read_to_string(&path)?;
        let fixture: GeographyFixture = serde_json::from_str(&text)?;
        (path, ImportedGeography::from_fixture(fixture)?)
    };
    let terrain =
        AmplifiedTerrain::new(geography.clone(), amplify, AuthoredConstraints::default())?;
    let grid = terrain.generate(terrain.full_rect());
    let amplify_ms = elapsed_ms(start);

    let start = Instant::now();
    let workbench = ErosionWorkbench::new(&terrain, &grid, settings.clone())?;
    let context_ms = elapsed_ms(start);
    let peak_before = PEAK.load(Ordering::Relaxed);

    let start = Instant::now();
    let stage = workbench.catchment(InputSurface::Amplified);
    let catchment_ms = elapsed_ms(start);
    let start = Instant::now();
    let lattice = workbench.lattice();
    let full = SampleRect {
        column: 0,
        row: 0,
        columns: lattice.columns,
        rows: lattice.rows,
    };
    let relaxed = workbench.relax(&stage, full, 0);
    let local_ms = elapsed_ms(start);
    let start = Instant::now();
    let eroded = workbench.finish(&stage, &relaxed)?;
    let finish_ms = elapsed_ms(start);
    let peak_after = PEAK.load(Ordering::Relaxed);

    let repeat =
        ErosionWorkbench::new(&terrain, &grid, settings.clone())?.bake(InputSurface::Amplified)?;
    let repeat_identical = repeat == eroded;
    drop(repeat);

    let start = Instant::now();
    let baseline = workbench.bake(InputSurface::Unamplified)?;
    let baseline_ms = elapsed_ms(start);

    let local_tiles = compare_local_tiles(&workbench, &stage, &relaxed, tile);
    let export_tiles = compare_export_tiles(&eroded, tile);
    drop(stage);

    let header = workbench.header(&eroded);
    let header_text = serde_json::to_string_pretty(&header)?;
    let baseline_header = workbench.header(&baseline);
    let body = eroded.body_bytes();

    let sensitivity = if sweep {
        sensitivity(&terrain, &grid, &settings, &eroded)?
    } else {
        Value::Null
    };
    let failures = failure_cases(&terrain, &grid, &settings, &geography);

    let window = geography.window();
    let report = json!({
        "source": {
            "path": source,
            "fingerprint": geography.source_fingerprint(),
            "contentRevision": geography.content_revision(),
            "inputDigest": format!("{:016x}", geography.input_digest()),
            "resolutionMetres": f64::from(window.step) / 100.0,
            "samples": [window.columns, window.rows],
        },
        "target": {
            "resolutionMetres": lattice.step as f64 / 100.0,
            "samples": [lattice.columns, lattice.rows],
            "count": lattice.len(),
            "coarseStride": workbench.coarse_stride(),
        },
        "erosionSeed": workbench.seed(),
        "candidate": {
            "fingerprint": header.fingerprint,
            "inputDigest": header.input_digest,
            "catchmentDigest": header.catchment_digest,
            "outputDigest": header.digest,
            "repeatBuildIdentical": repeat_identical,
            "checks": eroded.checks,
        },
        "baseline": {
            "fingerprint": baseline_header.fingerprint,
            "inputDigest": baseline_header.input_digest,
            "outputDigest": baseline_header.digest,
            "checks": baseline.checks,
        },
        "comparison": compare_surfaces(&workbench, &eroded, &baseline),
        "timingsMs": {
            "amplify": amplify_ms,
            "context": context_ms,
            "catchmentStage": catchment_ms,
            "localStage": local_ms,
            "finish": finish_ms,
            "baselineBake": baseline_ms,
        },
        "peakHeapBytes": {"beforeBake": peak_before, "afterBake": peak_after, "run": PEAK.load(Ordering::Relaxed)},
        "artifactBytes": {"body": body.len(), "header": header_text.len()},
        "localStageTiles": local_tiles,
        "exportTiles": export_tiles,
        "sensitivity": sensitivity,
        "failureCases": failures,
        "findings": terrain.findings(),
        "riverBedAboveSurface": {
            "count": terrain.findings().len(),
            "maxMetres": terrain
                .findings()
                .iter()
                .map(|finding| (finding.ground - finding.surface) as f64 / 100.0)
                .fold(0.0, f64::max),
            "note": "source data, preserved: protected river samples are never edited",
        },
    });

    if let Some(out) = out {
        fs::create_dir_all(&out)?;
        fs::write(out.join("eroded.json"), &header_text)?;
        fs::write(out.join("eroded.bin"), &body)?;
        fs::write(
            out.join("baseline-eroded.json"),
            serde_json::to_string_pretty(&baseline_header)?,
        )?;
        fs::write(out.join("baseline-eroded.bin"), baseline.body_bytes())?;
        fs::write(
            out.join("report.json"),
            serde_json::to_string_pretty(&report)?,
        )?;
        if images {
            write_images(&out, &terrain, &workbench, &eroded, &baseline)?;
        }
    }
    Ok(report)
}

fn parse_seed(text: &str) -> Result<u64, std::num::ParseIntError> {
    match text.strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(hex, 16),
        None => text.parse(),
    }
}

fn elapsed_ms(start: Instant) -> f64 {
    (start.elapsed().as_secs_f64() * 1e4).round() / 10.0
}

/// The local stage on halo tiles, in reverse order, against the whole
/// window; and with one sample less halo than it needs.
fn compare_local_tiles(
    workbench: &ErosionWorkbench,
    stage: &worldgen_core::CatchmentStage,
    whole: &[f64],
    tile: u32,
) -> Value {
    let lattice = workbench.lattice();
    let needed = workbench.settings().thermal_iterations;
    let rects = tiles(lattice.columns, lattice.rows, tile);
    let run = |halo: u32| {
        let mut differing = 0u64;
        for rect in rects.iter().rev() {
            let values = workbench.relax(stage, *rect, halo);
            for (k, value) in values.iter().enumerate() {
                let column = rect.column as usize + k % rect.columns as usize;
                let row = rect.row as usize + k / rect.columns as usize;
                let index = row * lattice.columns as usize + column;
                differing += u64::from(value.to_bits() != whole[index].to_bits());
            }
        }
        differing
    };
    json!({
        "tiles": rects.len(),
        "tileSamples": tile,
        "haloNeeded": needed,
        "differingWithHalo": run(needed),
        "differingWithOneLess": if needed > 0 { json!(run(needed - 1)) } else { Value::Null },
    })
}

fn tiles(columns: u32, rows: u32, tile: u32) -> Vec<SampleRect> {
    let mut rects = Vec::new();
    let mut row = 0;
    while row < rows {
        let mut column = 0;
        while column < columns {
            rects.push(SampleRect {
                column: i64::from(column),
                row: i64::from(row),
                columns: tile.min(columns - column),
                rows: tile.min(rows - row),
            });
            column += tile;
        }
        row += tile;
    }
    rects
}

/// Export tiles overlapping by one sample: every shared edge must match.
fn compare_export_tiles(eroded: &ErodedTerrain, tile: u32) -> Value {
    let lattice = eroded.lattice;
    let step = tile.max(2) - 1;
    let (mut edges, mut mismatched) = (0u64, 0u64);
    let mut row = 0;
    while row + 1 < lattice.rows {
        let mut column = 0;
        while column + 1 < lattice.columns {
            let rect = |c: u32, r: u32| SampleRect {
                column: i64::from(c),
                row: i64::from(r),
                columns: tile.min(lattice.columns - c),
                rows: tile.min(lattice.rows - r),
            };
            let here = eroded.tile(rect(column, row));
            if column + step < lattice.columns - 1 {
                let east = eroded.tile(rect(column + step, row));
                for r in 0..here.lattice.rows.min(east.lattice.rows) as usize {
                    edges += 1;
                    let a = r * here.lattice.columns as usize + here.lattice.columns as usize - 1;
                    let b = r * east.lattice.columns as usize;
                    mismatched += u64::from(
                        here.heights[a] != east.heights[b]
                            || here.direction[a] != east.direction[b]
                            || here.area[a] != east.area[b],
                    );
                }
            }
            column += step;
        }
        row += step;
    }
    json!({"edgeSamples": edges, "mismatched": mismatched})
}

/// Before/after differences across the three surfaces for #1394.
fn compare_surfaces(
    workbench: &ErosionWorkbench,
    eroded: &ErodedTerrain,
    baseline: &ErodedTerrain,
) -> Value {
    let unamplified = workbench.input(InputSurface::Unamplified);
    let amplified = workbench.input(InputSurface::Amplified);
    let stats = |a: &[i32], b: &[i32]| {
        let (mut sum, mut square, mut max) = (0.0, 0.0, 0i64);
        for (x, y) in a.iter().zip(b) {
            let d = i64::from(*x) - i64::from(*y);
            sum += d.abs() as f64;
            square += (d * d) as f64;
            max = max.max(d.abs());
        }
        let n = a.len() as f64;
        json!({"meanAbsMm": sum / n, "rmsMm": (square / n).sqrt(), "maxAbsMm": max})
    };
    let roughness = |h: &[i32]| {
        let columns = workbench.lattice().columns as usize;
        let mut sum = 0.0;
        let mut n = 0.0;
        for index in 0..h.len() {
            if index % columns + 1 < columns {
                let d = f64::from(h[index + 1] - h[index]);
                sum += d * d;
                n += 1.0;
            }
        }
        (sum / n).sqrt()
    };
    json!({
        "amplifiedVsUnamplified": stats(amplified, unamplified),
        "erodedVsAmplified": stats(&eroded.heights, amplified),
        "erodedVsUnamplified": stats(&eroded.heights, unamplified),
        "baselineVsUnamplified": stats(&baseline.heights, unamplified),
        "rmsNeighbourStepMm": {
            "unamplified": roughness(unamplified),
            "amplified": roughness(amplified),
            "eroded": roughness(&eroded.heights),
            "baseline": roughness(&baseline.heights),
        },
        "channelSamples": {
            "amplified": eroded.checks.channel_samples_input,
            "eroded": eroded.checks.channel_samples_output,
            "unamplified": baseline.checks.channel_samples_input,
            "baseline": baseline.checks.channel_samples_output,
        },
        "sinks": {
            "amplified": eroded.checks.sinks_input,
            "eroded": eroded.checks.sinks_output,
            "unamplified": baseline.checks.sinks_input,
            "baseline": baseline.checks.sinks_output,
        },
    })
}

fn summary(eroded: &ErodedTerrain, reference: &ErodedTerrain, ms: f64) -> Value {
    let differing = eroded
        .heights
        .iter()
        .zip(&reference.heights)
        .filter(|(a, b)| a != b)
        .count();
    let c = &eroded.checks;
    json!({
        "digest": format!("{:016x}", eroded.digest()),
        "holds": c.holds(),
        "rmsChangeMm": c.rms_change_mm,
        "maxIncisionMm": c.max_incision_mm,
        "maxDepositionMm": c.max_deposition_mm,
        "changedOver10mm": c.changed_over_10mm,
        "erodedM3": c.eroded_volume_m3,
        "depositedM3": c.deposited_volume_m3,
        "channelOverlap": c.channel_overlap,
        "directionChanged": c.direction_changed,
        "sinksOutput": c.sinks_output,
        "correctedSamples": c.corrected_samples,
        "samplesDifferingFromDefault": differing,
        "ms": ms,
    })
}

fn sensitivity(
    terrain: &AmplifiedTerrain,
    grid: &worldgen_core::AmplifiedGrid,
    settings: &ErosionSettings,
    reference: &ErodedTerrain,
) -> Result<Value, Box<dyn std::error::Error>> {
    let variants: Vec<(&str, ErosionSettings)> = vec![
        ("default", settings.clone()),
        (
            "erodibility×0.5",
            ErosionSettings {
                erodibility: settings.erodibility * 0.5,
                ..settings.clone()
            },
        ),
        (
            "erodibility×2",
            ErosionSettings {
                erodibility: settings.erodibility * 2.0,
                ..settings.clone()
            },
        ),
        (
            "noDeposition",
            ErosionSettings {
                deposition: 0.0,
                ..settings.clone()
            },
        ),
        (
            "deposition×2",
            ErosionSettings {
                deposition: settings.deposition * 2.0,
                ..settings.clone()
            },
        ),
        (
            "noThermal",
            ErosionSettings {
                thermal_iterations: 0,
                ..settings.clone()
            },
        ),
        (
            "thermal×2",
            ErosionSettings {
                thermal_iterations: settings.thermal_iterations * 2,
                ..settings.clone()
            },
        ),
        (
            "singleScale",
            ErosionSettings {
                coarse_stride: 1,
                ..settings.clone()
            },
        ),
        (
            "softRock",
            ErosionSettings {
                profile: worldgen_core::ErosionProfile {
                    hardness: 0.5,
                    ..settings.profile
                },
                ..settings.clone()
            },
        ),
        (
            "otherSeed",
            ErosionSettings {
                seed: Some(0x5eed_0091),
                ..settings.clone()
            },
        ),
    ];
    let mut out = serde_json::Map::new();
    for (name, variant) in variants {
        let start = Instant::now();
        let result = ErosionWorkbench::new(terrain, grid, variant)
            .and_then(|workbench| workbench.bake(InputSurface::Amplified));
        let ms = elapsed_ms(start);
        out.insert(
            name.to_string(),
            match result {
                Ok(eroded) => summary(&eroded, reference, ms),
                Err(error) => json!({"error": error.to_string()}),
            },
        );
    }
    Ok(Value::Object(out))
}

/// What the workbench refuses or cannot do, demonstrated.
fn failure_cases(
    terrain: &AmplifiedTerrain,
    grid: &worldgen_core::AmplifiedGrid,
    settings: &ErosionSettings,
    geography: &ImportedGeography,
) -> Value {
    let partial = terrain.generate(SampleRect {
        column: 0,
        row: 0,
        columns: 8,
        rows: 8,
    });
    let message = |result: Result<ErosionWorkbench, worldgen_core::ErosionError>| match result {
        Ok(_) => "accepted".to_string(),
        Err(error) => error.to_string(),
    };
    json!({
        "partialWindow": message(ErosionWorkbench::new(terrain, &partial, settings.clone())),
        "unstableThermalRate": message(ErosionWorkbench::new(
            terrain,
            grid,
            ErosionSettings { thermal_rate: 0.9, ..settings.clone() },
        )),
        "zeroHardness": message(ErosionWorkbench::new(
            terrain,
            grid,
            ErosionSettings {
                profile: worldgen_core::ErosionProfile { hardness: 0.0, ..settings.profile },
                ..settings.clone()
            },
        )),
        "sourceFindingsCarriedNotRepaired": terrain.findings().len(),
        "riversInWindow": geography.rivers().iter().map(|river| river.name.clone()).collect::<Vec<_>>(),
    })
}

fn write_images(
    out: &Path,
    terrain: &AmplifiedTerrain,
    workbench: &ErosionWorkbench,
    eroded: &ErodedTerrain,
    baseline: &ErodedTerrain,
) -> Result<(), Box<dyn std::error::Error>> {
    let lattice = eroded.lattice;
    let (width, height) = (lattice.columns as usize, lattice.rows as usize);
    let step = lattice.step as f64 / 100.0;
    let unamplified = workbench.input(InputSurface::Unamplified);
    let amplified = workbench.input(InputSurface::Amplified);
    let (low, high) = amplified
        .iter()
        .fold((i32::MAX, i32::MIN), |(lo, hi), &h| (lo.min(h), hi.max(h)));
    let shade = |heights: &[i32], column: usize, row: usize| -> [u8; 3] {
        let at = |c: usize, r: usize| f64::from(heights[r * width + c]) / 1000.0;
        let (l, r) = (column.saturating_sub(1), (column + 1).min(width - 1));
        let (u, d) = (row.saturating_sub(1), (row + 1).min(height - 1));
        let gx = (at(r, row) - at(l, row)) / ((r - l) as f64 * step);
        let gz = (at(column, d) - at(column, u)) / ((d - u) as f64 * step);
        let length = (gx * gx + 1.0 + gz * gz).sqrt();
        let normal = [-gx / length, 1.0 / length, -gz / length];
        let light = [-0.7f64, 0.45, -0.55];
        let norm = (light[0] * light[0] + light[1] * light[1] + light[2] * light[2]).sqrt();
        let lit = ((normal[0] * light[0] + normal[1] * light[1] + normal[2] * light[2]) / norm)
            .clamp(0.0, 1.0);
        let t = f64::from(heights[row * width + column] - low) / f64::from((high - low).max(1));
        let tint = [0.35 + 0.5 * t, 0.5 + 0.3 * t, 0.3 + 0.55 * t];
        tint.map(|c| (255.0 * (0.25 + 0.75 * lit) * c).clamp(0.0, 255.0) as u8)
    };
    let diverging = |delta: f64, scale: f64| -> [u8; 3] {
        let t = (delta / scale).clamp(-1.0, 1.0);
        if t >= 0.0 {
            [255, (255.0 * (1.0 - t)) as u8, (255.0 * (1.0 - t)) as u8]
        } else {
            [(255.0 * (1.0 + t)) as u8, (255.0 * (1.0 + t)) as u8, 255]
        }
    };
    let ramp = |t: f64| -> [u8; 3] {
        let t = t.clamp(0.0, 1.0);
        [
            (255.0 * t.sqrt()) as u8,
            (255.0 * t) as u8,
            (255.0 * (0.4 + 0.6 * (1.0 - t)) * (1.0 - t * 0.5)) as u8,
        ]
    };
    let log_area = |area: f64| {
        // log10 of the area in units of one sample, over 6 decades (no `ln`).
        let mut value = area / (step * step);
        let mut decades = 0.0;
        while value >= 10.0 {
            value /= 10.0;
            decades += 1.0;
        }
        ((decades + (value - 1.0) / 9.0) / 6.0).clamp(0.0, 1.0)
    };
    // Full-window maps at one pixel per sample; matched extents throughout.
    let render = |name: &str, pixel: &dyn Fn(usize, usize) -> [u8; 3]| {
        let mut rgb = Vec::with_capacity(width * height * 3);
        for row in 0..height {
            for column in 0..width {
                rgb.extend_from_slice(&pixel(column, row));
            }
        }
        write_png(&out.join(name), width, height, &rgb)
    };
    render("hillshade-unamplified.png", &|c, r| {
        shade(unamplified, c, r)
    })?;
    render("hillshade-amplified.png", &|c, r| shade(amplified, c, r))?;
    render("hillshade-eroded.png", &|c, r| shade(&eroded.heights, c, r))?;
    render("hillshade-baseline-eroded.png", &|c, r| {
        shade(&baseline.heights, c, r)
    })?;
    let index = |c: usize, r: usize| r * width + c;
    render("delta-eroded-vs-amplified.png", &|c, r| {
        let i = index(c, r);
        diverging(f64::from(eroded.heights[i] - amplified[i]), 1000.0)
    })?;
    render("delta-eroded-vs-unamplified.png", &|c, r| {
        let i = index(c, r);
        diverging(f64::from(eroded.heights[i] - unamplified[i]), 1500.0)
    })?;
    render("delta-baseline-vs-unamplified.png", &|c, r| {
        let i = index(c, r);
        diverging(f64::from(baseline.heights[i] - unamplified[i]), 1000.0)
    })?;
    render("slope-eroded.png", &|c, r| {
        ramp(eroded.slope[index(c, r)] / 1.5)
    })?;
    render("flow-amplified.png", &|c, r| {
        ramp(log_area(eroded.input_area[index(c, r)]))
    })?;
    render("flow-eroded.png", &|c, r| {
        ramp(log_area(eroded.area[index(c, r)]))
    })?;
    render("sediment.png", &|c, r| {
        ramp(log_area(eroded.sediment[index(c, r)].max(0.0) * 10.0))
    })?;
    render("changed-mask.png", &|c, r| {
        let i = index(c, r);
        let class = eroded.class[i];
        if class & EROSION_CORRECTED != 0 {
            [250, 200, 0]
        } else if class & 3 == EROSION_PROTECTED {
            [70, 70, 70]
        } else if eroded.heights[i] != amplified[i] {
            [240, 240, 240]
        } else {
            [20, 20, 20]
        }
    })?;
    render("protection.png", &|c, r| {
        let i = index(c, r);
        let class = eroded.class[i];
        let lit = shade(amplified, c, r);
        let base = if class & EROSION_WATER != 0 {
            [40, 90, 220]
        } else if class & EROSION_BOUNDARY != 0 {
            [120, 120, 120]
        } else if class & 3 == EROSION_PROTECTED {
            [200, 40, 40]
        } else if class & 3 == EROSION_WEIGHTED {
            let p = workbench.permission()[i];
            [
                (215.0 - 145.0 * p) as u8,
                (170.0 - 60.0 * p) as u8,
                (40.0 + 20.0 * p) as u8,
            ]
        } else {
            [70, 110, 60]
        };
        [0, 1, 2].map(|k| ((u16::from(base[k]) * 2 + u16::from(lit[k])) / 3) as u8)
    })?;
    let border = |c: usize, r: usize| {
        let area =
            |c: usize, r: usize| terrain.nearest_area(lattice.x(c as i64), lattice.z(r as i64));
        let here = area(c, r);
        (c + 1 < width && area(c + 1, r) != here) || (r + 1 < height && area(c, r + 1) != here)
    };
    let borders: Vec<bool> = (0..width * height)
        .map(|i| border(i % width, i / width))
        .collect();
    render("overlay-eroded.png", &|c, r| {
        let i = index(c, r);
        let class = eroded.class[i];
        if borders[i] {
            [255, 255, 255]
        } else if class & EROSION_WATER != 0 {
            [40, 90, 220]
        } else if eroded.area[i] >= workbench.settings().channel_area {
            [60, 170, 255]
        } else {
            let lit = shade(&eroded.heights, c, r);
            let d = f64::from(eroded.heights[i] - amplified[i]);
            let tint = diverging(d, 1000.0);
            [0, 1, 2].map(|k| ((u16::from(lit[k]) + u16::from(tint[k])) / 2) as u8)
        }
    })?;

    // Game-scale crops: 120 m at 4 pixels per sample, unamplified |
    // amplified | eroded | delta side by side.
    let crop = |name: &str, centre: (usize, usize)| {
        let size = 120usize.min(width).min(height);
        let zoom = 4usize;
        let (c0, r0) = (
            centre.0.saturating_sub(size / 2).min(width - size),
            centre.1.saturating_sub(size / 2).min(height - size),
        );
        let panels: [&dyn Fn(usize, usize) -> [u8; 3]; 4] = [
            &|c, r| shade(unamplified, c, r),
            &|c, r| shade(amplified, c, r),
            &|c, r| shade(&eroded.heights, c, r),
            &|c, r| {
                let i = index(c, r);
                if eroded.class[i] & 3 == EROSION_PROTECTED {
                    [90, 90, 90]
                } else {
                    diverging(f64::from(eroded.heights[i] - amplified[i]), 500.0)
                }
            },
        ];
        let panel_width = size * zoom;
        let total_width = panels.len() * panel_width + (panels.len() - 1) * 4;
        let mut rgb = Vec::with_capacity(total_width * panel_width * 3);
        for row in r0..r0 + size {
            let mut line = Vec::with_capacity(total_width * 3);
            for (k, panel) in panels.iter().enumerate() {
                if k > 0 {
                    line.extend_from_slice(&[255; 12]);
                }
                for column in c0..c0 + size {
                    let pixel = panel(column, row);
                    for _ in 0..zoom {
                        line.extend_from_slice(&pixel);
                    }
                }
            }
            for _ in 0..zoom {
                rgb.extend_from_slice(&line);
            }
        }
        write_png(&out.join(name), total_width, panel_width, &rgb)
    };
    let incised = (0..eroded.heights.len())
        .max_by_key(|&i| (amplified[i] - eroded.heights[i], std::cmp::Reverse(i)))
        .map(|i| (i % width, i / width));
    if let Some(centre) = incised {
        crop("crop-most-incised.png", centre)?;
    }
    let deposited = (0..eroded.heights.len())
        .max_by_key(|&i| (eroded.heights[i] - amplified[i], std::cmp::Reverse(i)))
        .map(|i| (i % width, i / width));
    if let Some(centre) = deposited {
        crop("crop-most-deposited.png", centre)?;
    }
    let to_lattice = |x: i64, z: i64| {
        (
            ((x - lattice.origin[0]) / lattice.step).clamp(0, width as i64 - 1) as usize,
            ((z - lattice.origin[1]) / lattice.step).clamp(0, height as i64 - 1) as usize,
        )
    };
    let geography = terrain.geography();
    for (k, river) in geography.rivers().iter().enumerate() {
        let inside: Vec<_> = river
            .profile
            .iter()
            .filter(|p| geography.contains(p[1], p[2]))
            .collect();
        if inside.is_empty() {
            continue;
        }
        let middle = inside[inside.len() / 2];
        crop(
            &format!("crop-river-{k}-middle.png"),
            to_lattice(middle[1], middle[2]),
        )?;
        let last = inside[inside.len() - 1];
        crop(
            &format!("crop-river-{k}-end.png"),
            to_lattice(last[1], last[2]),
        )?;
    }
    let border_samples: Vec<usize> = (0..borders.len()).filter(|&i| borders[i]).collect();
    if let Some(&i) = border_samples.get(border_samples.len() / 2) {
        crop("crop-area-border.png", (i % width, i / width))?;
    }
    Ok(())
}

/// An uncompressed (stored-deflate) RGB PNG: no image dependency for a diagnostic.
fn write_png(path: &Path, width: usize, height: usize, rgb: &[u8]) -> std::io::Result<()> {
    let mut raw = Vec::with_capacity((width * 3 + 1) * height);
    for row in rgb.chunks(width * 3) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut zlib = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65_535).collect();
    for (index, block) in blocks.iter().enumerate() {
        zlib.push(u8::from(index + 1 == blocks.len()));
        let length = block.len() as u16;
        zlib.extend_from_slice(&length.to_le_bytes());
        zlib.extend_from_slice(&(!length).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for byte in &raw {
        a = (a + u32::from(*byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    zlib.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut header = Vec::new();
    header.extend_from_slice(&(width as u32).to_be_bytes());
    header.extend_from_slice(&(height as u32).to_be_bytes());
    header.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    for (kind, data) in [
        (b"IHDR", header.as_slice()),
        (b"IDAT", zlib.as_slice()),
        (b"IEND", &[][..]),
    ] {
        png.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = png.len();
        png.extend_from_slice(kind);
        png.extend_from_slice(data);
        let crc = crc32(&png[start..]);
        png.extend_from_slice(&crc.to_be_bytes());
    }
    fs::write(path, png)
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}
