//! Amplify an imported geography fixture and report on it (#88).
//!
//! ```sh
//! cargo run --release -p worldgen-core --example amplify_fixture -- \
//!     path/to/fixture.json [--subdivision 4] [--tile 256] [--out DIR] [--no-images]
//! ```
//!
//! Reads the MMORPG's geography fixture (`docs/amplification.md`), refines it
//! twice (the repeat build must hash the same), compares the whole-window pass
//! with halo tiles generated in reverse order, two adjacent areas generated in
//! either order, and a run with the subject area's seed pinned to another
//! value. Prints a JSON report: resolutions, timings, peak heap, artifact bytes,
//! input and output hashes, and the protection, corridor, water, edge and
//! continuity checks. With `--out` it writes the artifact (`amplified.json`
//! header, `amplified.bin` body) and PNG diagnostics there. Timings are a
//! development diagnostic, not a budget.

use std::{
    alloc::{GlobalAlloc, Layout, System},
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::atomic::{AtomicUsize, Ordering},
    time::Instant,
};

use serde_json::{Value, json};
use worldgen_core::{
    AmplifiedGrid, AmplifiedTerrain, AmplifySettings, AuthoredConstraints, CONSTRAINT_FREE,
    CONSTRAINT_OVERRIDDEN, CONSTRAINT_PRESERVED, CONSTRAINT_WEIGHTED, GeographyFixture,
    ImportedGeography, SampleRect,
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
            eprintln!("amplify_fixture: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<Value, Box<dyn std::error::Error>> {
    let mut args = env::args().skip(1);
    let mut fixture_path = None;
    let mut settings = AmplifySettings::default();
    let mut tile = 256u32;
    let mut out: Option<PathBuf> = None;
    let mut images = true;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--subdivision" => {
                settings.subdivision = args.next().ok_or("--subdivision N")?.parse()?
            }
            "--tile" => tile = args.next().ok_or("--tile N")?.parse()?,
            "--out" => out = Some(args.next().ok_or("--out DIR")?.into()),
            "--no-images" => images = false,
            _ => fixture_path = Some(arg),
        }
    }
    let fixture_path = fixture_path.ok_or(
        "usage: amplify_fixture fixture.json [--subdivision N] [--tile N] [--out DIR] [--no-images]",
    )?;

    let start = Instant::now();
    let text = fs::read_to_string(&fixture_path)?;
    let source_bytes = text.len();
    let fixture: GeographyFixture = serde_json::from_str(&text)?;
    drop(text);
    let geography = ImportedGeography::from_fixture(fixture)?;
    let parse_ms = elapsed_ms(start);

    let start = Instant::now();
    let terrain = AmplifiedTerrain::new(
        geography.clone(),
        settings.clone(),
        AuthoredConstraints::default(),
    )?;
    let context_ms = elapsed_ms(start);

    let start = Instant::now();
    let whole = terrain.generate(terrain.full_rect());
    let whole_ms = elapsed_ms(start);
    let peak_after_whole = PEAK.load(Ordering::Relaxed);

    // Repeat build from scratch.
    let repeat = AmplifiedTerrain::new(
        geography.clone(),
        settings.clone(),
        AuthoredConstraints::default(),
    )?
    .generate(terrain.full_rect());
    let repeat_equal = repeat == whole;
    drop(repeat);

    let start = Instant::now();
    let tiled = compare_tiles(&terrain, &whole, tile);
    let tiled_ms = elapsed_ms(start);

    let subject = geography.subject_area();
    let neighbour = geography
        .edges()
        .iter()
        .map(|edge| edge.neighbour)
        .find(|area| terrain.area_rect(*area).is_some())
        .unwrap_or(subject);
    let order = compare_area_order(&terrain, subject, neighbour);

    // Mixed seeds: pin the subject area to an unrelated seed.
    let mut pinned_settings = settings.clone();
    let pinned_seed = 0x5eed_0088;
    pinned_settings.area_seeds.insert(subject, pinned_seed);
    let pinned = AmplifiedTerrain::new(
        geography.clone(),
        pinned_settings,
        AuthoredConstraints::default(),
    )?;
    let pinned_grid = pinned.generate(pinned.full_rect());
    let mixed = compare_mixed(&terrain, &whole, &pinned_grid, subject);
    let mixed_continuity = pinned.continuity(&pinned_grid);

    let header = terrain.header(&whole);
    let header_text = serde_json::to_string_pretty(&header)?;
    let body = whole.body_bytes();

    let lattice = whole.lattice;
    let window = geography.window();
    let report = json!({
        "source": {
            "path": fixture_path,
            "bytes": source_bytes,
            "fingerprint": geography.source_fingerprint(),
            "contentRevision": geography.content_revision(),
            "inputDigest": format!("{:016x}", geography.input_digest()),
            "resolutionMetres": f64::from(window.step) / 100.0,
            "samples": [window.columns, window.rows],
            "subjectArea": subject,
        },
        "target": {
            "resolutionMetres": lattice.step as f64 / 100.0,
            "samples": [lattice.columns, lattice.rows],
            "count": lattice.len(),
        },
        "fingerprint": header.fingerprint,
        "outputDigest": header.digest,
        "repeatBuildIdentical": repeat_equal,
        "timingsMs": {
            "parse": parse_ms,
            "context": context_ms,
            "wholeWindow": whole_ms,
            "tiledPlusComparison": tiled_ms,
        },
        "peakHeapBytes": {
            "afterWholeWindow": peak_after_whole,
            "run": PEAK.load(Ordering::Relaxed),
        },
        "artifactBytes": {"body": body.len(), "header": header_text.len()},
        "seeds": terrain.seeds(),
        "checks": checks(&terrain, &whole),
        "tiledVsWhole": tiled,
        "areaOrder": order,
        "mixedSeeds": {
            "area": subject,
            "pinnedSeed": pinned_seed,
            "locality": mixed,
            "continuity": mixed_continuity,
        },
        "continuity": terrain.continuity(&whole),
    });

    if let Some(out) = out {
        fs::create_dir_all(&out)?;
        fs::write(out.join("amplified.json"), &header_text)?;
        fs::write(out.join("amplified.bin"), &body)?;
        fs::write(
            out.join("report.json"),
            serde_json::to_string_pretty(&report)?,
        )?;
        if images {
            write_images(&out, &terrain, &whole, &pinned_grid)?;
        }
    }
    Ok(report)
}

fn elapsed_ms(start: Instant) -> f64 {
    (start.elapsed().as_secs_f64() * 1e4).round() / 10.0
}

/// Halo tiles in reverse order against the whole-window pass.
fn compare_tiles(terrain: &AmplifiedTerrain, whole: &AmplifiedGrid, tile: u32) -> Value {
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
    rects.reverse();
    let (mut compared, mut height_mismatch, mut constraint_mismatch) = (0u64, 0u64, 0u64);
    let (mut normals, mut normal_mismatch) = (0u64, 0u64);
    for rect in &rects {
        let grid = terrain.generate_tile(*rect, 1);
        for row in 1..grid.lattice.rows - 1 {
            for column in 1..grid.lattice.columns - 1 {
                let (x, z) = (
                    grid.lattice.x(i64::from(column)),
                    grid.lattice.z(i64::from(row)),
                );
                let Some([wc, wr]) = whole.address(x, z) else {
                    continue;
                };
                compared += 1;
                let (t, w) = (grid.index(column, row), whole.index(wc, wr));
                height_mismatch += u64::from(grid.heights[t] != whole.heights[w]);
                constraint_mismatch += u64::from(grid.constraint[t] != whole.constraint[w]);
                if let Some(expected) = whole.normal(wc, wr) {
                    normals += 1;
                    normal_mismatch += u64::from(grid.normal(column, row) != Some(expected));
                }
            }
        }
    }
    json!({
        "tileSamples": tile,
        "halo": 1,
        "tiles": rects.len(),
        "order": "reverse",
        "comparedSamples": compared,
        "heightMismatches": height_mismatch,
        "constraintMismatches": constraint_mismatch,
        "comparedNormals": normals,
        "normalMismatches": normal_mismatch,
    })
}

/// Two areas' blocks generated in either order agree wherever they overlap.
fn compare_area_order(terrain: &AmplifiedTerrain, first: u16, second: u16) -> Value {
    let (Some(a), Some(b)) = (terrain.area_rect(first), terrain.area_rect(second)) else {
        return json!(null);
    };
    let paint = |order: [SampleRect; 2]| {
        let mut canvas: BTreeMap<(i64, i64), i32> = BTreeMap::new();
        let mut clashes = 0u64;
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
                        clashes += u64::from(previous != height);
                    }
                }
            }
        }
        (canvas, clashes)
    };
    let (ab, clashes_ab) = paint([a, b]);
    let (ba, clashes_ba) = paint([b, a]);
    let overlap =
        a.columns as u64 * a.rows as u64 + b.columns as u64 * b.rows as u64 - ab.len() as u64;
    json!({
        "areas": [first, second],
        "sharedSamples": overlap,
        "clashes": clashes_ab + clashes_ba,
        "identicalEitherOrder": ab == ba,
    })
}

/// Where pinning one area's seed changed the output.
fn compare_mixed(
    terrain: &AmplifiedTerrain,
    whole: &AmplifiedGrid,
    pinned: &AmplifiedGrid,
    area: u16,
) -> Value {
    let geography = terrain.geography();
    let window = geography.window();
    let (columns, rows) = (window.columns as usize, window.rows as usize);
    // Chebyshev distance of every source sample to the area, in samples.
    let mut distance = vec![u32::MAX; columns * rows];
    let mut frontier: Vec<usize> = (0..columns * rows)
        .filter(|&i| geography.areas()[i] == area)
        .collect();
    for &index in &frontier {
        distance[index] = 0;
    }
    let mut level = 0;
    while !frontier.is_empty() {
        level += 1;
        let mut next = Vec::new();
        for index in frontier {
            let (c, r) = (index % columns, index / columns);
            for rr in r.saturating_sub(1)..=(r + 1).min(rows - 1) {
                for cc in c.saturating_sub(1)..=(c + 1).min(columns - 1) {
                    let n = rr * columns + cc;
                    if distance[n] > level {
                        distance[n] = level;
                        next.push(n);
                    }
                }
            }
        }
        frontier = next;
    }
    let lattice = whole.lattice;
    let sub = terrain.settings().subdivision as usize;
    let (mut changed, mut farthest, mut preserved_changed) = (0u64, 0u32, 0u64);
    for row in 0..lattice.rows {
        for column in 0..lattice.columns {
            let index = whole.index(column, row);
            if whole.heights[index] == pinned.heights[index] {
                continue;
            }
            changed += 1;
            let node =
                ((row as usize + sub / 2) / sub) * columns + (column as usize + sub / 2) / sub;
            farthest = farthest.max(distance[node]);
            preserved_changed += u64::from(whole.constraint[index] & 3 >= CONSTRAINT_PRESERVED);
        }
    }
    json!({
        "changedSamples": changed,
        "farthestChangeSourceSamples": farthest,
        "allowedSourceSamples": terrain.settings().region_blend_cells + 1,
        "preservedSamplesChanged": preserved_changed,
    })
}

fn checks(terrain: &AmplifiedTerrain, grid: &AmplifiedGrid) -> Value {
    let geography = terrain.geography();
    let window = geography.window();
    let lattice = grid.lattice;
    let sub = terrain.settings().subdivision;

    // Coarse elevations: every source sample is kept.
    let mut node_mismatch = 0u64;
    for row in 0..window.rows {
        for column in 0..window.columns {
            let height = grid.heights[grid.index(column * sub, row * sub)];
            let source = geography.heights()[(row * window.columns + column) as usize];
            node_mismatch += u64::from(height != source * 10);
        }
    }

    // Per constraint class: how far the output departs from the authored ground.
    let mut classes = [(0u64, 0i64, 0f64); 4];
    for row in 0..lattice.rows {
        for column in 0..lattice.columns {
            let index = grid.index(column, row);
            let (x, z) = (lattice.x(i64::from(column)), lattice.z(i64::from(row)));
            let delta = i64::from(grid.heights[index] - terrain.ground_mm(x, z));
            let entry = &mut classes[(grid.constraint[index] & 3) as usize];
            entry.0 += 1;
            entry.1 = entry.1.max(delta.abs());
            entry.2 += (delta * delta) as f64;
        }
    }
    let class = |slot: u8| {
        let (count, max, squares) = classes[slot as usize];
        json!({
            "samples": count,
            "maxDeltaMm": max,
            "rmsDeltaMm": if count > 0 { (squares / count as f64).sqrt() } else { 0.0 },
        })
    };

    // Corridors and water: profile samples inside the window.
    let corridor = |name: &str, points: Vec<(i64, i64, i64, Option<i64>)>| {
        let (mut inside, mut preserved, mut max_preserved, mut max_any) = (0u64, 0u64, 0i64, 0i64);
        let (mut bed_above_surface, mut monotone) = (0u64, true);
        let mut previous_surface: Option<i64> = None;
        for (x, z, ground, surface) in points {
            if let Some(surface) = surface {
                if previous_surface.is_some_and(|previous| surface > previous) {
                    monotone = false;
                }
                previous_surface = Some(surface);
            }
            if !geography.contains(x, z) {
                continue;
            }
            inside += 1;
            let height = i64::from(terrain.height_mm(x, z));
            let delta = (height - ground * 10).abs();
            max_any = max_any.max(delta);
            if terrain.is_preserved(x, z) {
                preserved += 1;
                max_preserved = max_preserved.max(delta);
            }
            if surface.is_some_and(|surface| height > surface * 10) {
                bed_above_surface += 1;
            }
        }
        json!({
            "name": name,
            "samplesInWindow": inside,
            "preserved": preserved,
            "maxDeltaPreservedMm": max_preserved,
            "maxDeltaAnyMm": max_any,
            "bedAboveSurface": bed_above_surface,
            "surfaceDescendsDownstream": monotone,
        })
    };
    let roads: Vec<Value> = geography
        .roads()
        .iter()
        .map(|road| {
            corridor(
                &road.name,
                road.profile
                    .iter()
                    .map(|&[_, x, z, ground]| (x, z, ground, None))
                    .collect(),
            )
        })
        .collect();
    let rivers: Vec<Value> = geography
        .rivers()
        .iter()
        .map(|river| {
            corridor(
                &river.name,
                river
                    .profile
                    .iter()
                    .map(|&[_, x, z, ground, surface]| (x, z, ground, Some(surface)))
                    .collect(),
            )
        })
        .collect();
    let edges: Vec<Value> = geography
        .edges()
        .iter()
        .map(|edge| {
            corridor(
                &format!("edge with area {}", edge.neighbour),
                edge.points
                    .iter()
                    .map(|&[x, z, ground]| (i64::from(x), i64::from(z), i64::from(ground), None))
                    .collect(),
            )
        })
        .collect();
    let header = terrain.header(grid);
    json!({
        "sourceSamplesChanged": node_mismatch,
        "byConstraint": {
            "free": class(CONSTRAINT_FREE),
            "weighted": class(CONSTRAINT_WEIGHTED),
            "preserved": class(CONSTRAINT_PRESERVED),
            "overridden": class(CONSTRAINT_OVERRIDDEN),
        },
        "roads": roads,
        "rivers": rivers,
        "lakes": geography.lakes().len(),
        "edges": edges,
        "waterCarriedUnchanged": header.water.rivers == geography.rivers()
            && header.water.lakes == geography.lakes(),
    })
}

fn write_images(
    out: &Path,
    terrain: &AmplifiedTerrain,
    grid: &AmplifiedGrid,
    pinned: &AmplifiedGrid,
) -> Result<(), Box<dyn std::error::Error>> {
    let lattice = grid.lattice;
    let (width, height) = (lattice.columns as usize, lattice.rows as usize);
    let at = |column: usize, row: usize| (lattice.x(column as i64), lattice.z(row as i64));
    let ground = AmplifiedGrid {
        lattice,
        heights: (0..height)
            .flat_map(|row| (0..width).map(move |column| (column, row)))
            .map(|(column, row)| {
                let (x, z) = at(column, row);
                terrain.ground_mm(x, z)
            })
            .collect(),
        constraint: grid.constraint.clone(),
    };
    let (low, high) = grid
        .heights
        .iter()
        .fold((i32::MAX, i32::MIN), |(lo, hi), &h| (lo.min(h), hi.max(h)));
    let shade = |source: &AmplifiedGrid, column: usize, row: usize| -> [u8; 3] {
        let normal = source
            .normal(column as u32, row as u32)
            .unwrap_or([0.0, 1.0, 0.0]);
        let light = [-0.7, 0.45, -0.55];
        let length: f64 = light[0] * light[0] + light[1] * light[1] + light[2] * light[2];
        let lit = ((normal[0] * light[0] + normal[1] * light[1] + normal[2] * light[2])
            / length.sqrt())
        .clamp(0.0, 1.0);
        let t = f64::from(source.heights[source.index(column as u32, row as u32)] - low)
            / f64::from((high - low).max(1));
        let tint = [0.35 + 0.5 * t, 0.5 + 0.3 * t, 0.3 + 0.55 * t];
        tint.map(|c| (255.0 * (0.25 + 0.75 * lit) * c).clamp(0.0, 255.0) as u8)
    };
    let render = |name: &str, pixel: &dyn Fn(usize, usize) -> [u8; 3]| {
        let mut rgb = Vec::with_capacity(width * height * 3);
        for row in 0..height {
            for column in 0..width {
                rgb.extend_from_slice(&pixel(column, row));
            }
        }
        write_png(&out.join(name), width, height, &rgb)
    };
    render("ground-hillshade.png", &|c, r| shade(&ground, c, r))?;
    render("amplified-hillshade.png", &|c, r| shade(grid, c, r))?;
    let diverging = |delta: f64, scale: f64| -> [u8; 3] {
        let t = (delta / scale).clamp(-1.0, 1.0);
        if t >= 0.0 {
            [255, (255.0 * (1.0 - t)) as u8, (255.0 * (1.0 - t)) as u8]
        } else {
            [(255.0 * (1.0 + t)) as u8, (255.0 * (1.0 + t)) as u8, 255]
        }
    };
    render("detail.png", &|c, r| {
        let index = grid.index(c as u32, r as u32);
        diverging(
            f64::from(grid.heights[index] - ground.heights[index]),
            500.0,
        )
    })?;
    render(
        "constraint.png",
        &|c, r| match grid.constraint[grid.index(c as u32, r as u32)] & 3 {
            CONSTRAINT_FREE => [70, 110, 60],
            CONSTRAINT_WEIGHTED => [215, 170, 40],
            CONSTRAINT_PRESERVED => [200, 40, 40],
            _ => [160, 40, 200],
        },
    )?;
    render("areas.png", &|c, r| {
        let (x, z) = at(c, r);
        let area = u32::from(terrain.nearest_area(x, z));
        let hash = area.wrapping_mul(0x9e37_79b1).rotate_left(7);
        let base = [hash as u8, (hash >> 8) as u8, (hash >> 16) as u8];
        let lit = shade(grid, c, r);
        [0, 1, 2].map(|k| ((u16::from(base[k]) / 2 + u16::from(lit[k]) / 2) as u8).max(20))
    })?;
    render("mixed-seed-difference.png", &|c, r| {
        let index = grid.index(c as u32, r as u32);
        diverging(
            f64::from(pinned.heights[index] - grid.heights[index]),
            300.0,
        )
    })?;
    // 160 m crops, drawn at 3 pixels per sample, of a river, an area border and
    // the most rugged free ground, before and after.
    let crop = |name: &str, centre: (usize, usize), source: &AmplifiedGrid| {
        let (size, zoom) = (160usize, 3usize);
        let (c0, r0) = (
            centre.0.saturating_sub(size / 2).min(width - size),
            centre.1.saturating_sub(size / 2).min(height - size),
        );
        let mut rgb = Vec::with_capacity(size * size * zoom * zoom * 3);
        for row in r0..r0 + size {
            let mut line = Vec::with_capacity(size * zoom * 3);
            for column in c0..c0 + size {
                let pixel = shade(source, column, row);
                for _ in 0..zoom {
                    line.extend_from_slice(&pixel);
                }
            }
            for _ in 0..zoom {
                rgb.extend_from_slice(&line);
            }
        }
        write_png(&out.join(name), size * zoom, size * zoom, &rgb)
    };
    let rugged = (0..grid.heights.len())
        .filter(|&index| grid.constraint[index] & 3 == CONSTRAINT_FREE)
        .max_by_key(|&index| (grid.heights[index] - ground.heights[index]).abs())
        .map(|index| (index % width, index / width));
    if let Some(centre) = rugged {
        crop("crop-rugged-ground.png", centre, &ground)?;
        crop("crop-rugged-amplified.png", centre, grid)?;
    }
    let geography = terrain.geography();
    let to_lattice = |x: i64, z: i64| {
        (
            ((x - lattice.origin[0]) / lattice.step).clamp(0, width as i64 - 1) as usize,
            ((z - lattice.origin[1]) / lattice.step).clamp(0, height as i64 - 1) as usize,
        )
    };
    if let Some(river) = geography
        .rivers()
        .iter()
        .find(|river| river.profile.iter().any(|p| geography.contains(p[1], p[2])))
    {
        let inside: Vec<_> = river
            .profile
            .iter()
            .filter(|p| geography.contains(p[1], p[2]))
            .collect();
        let middle = inside[inside.len() / 2];
        let centre = to_lattice(middle[1], middle[2]);
        crop("crop-river-ground.png", centre, &ground)?;
        crop("crop-river-amplified.png", centre, grid)?;
    }
    if let Some(edge) = geography
        .edges()
        .iter()
        .find(|edge| !edge.points.is_empty())
    {
        let middle = edge.points[edge.points.len() / 2];
        let centre = to_lattice(i64::from(middle[0]), i64::from(middle[1]));
        crop("crop-border-ground.png", centre, &ground)?;
        crop("crop-border-amplified.png", centre, grid)?;
        crop("crop-border-pinned.png", centre, pinned)?;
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
