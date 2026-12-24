//! What a route measured: a record per frame, `frames.csv`, the summaries `report.json` is made of
//! and the process's memory.

use std::{
    fs,
    io::{BufWriter, Write},
    path::Path,
    process::Command,
};

use render_engine::renderer::GrassCounts;
use serde_json::{Value, json};
use worldgen_meadow::Quality as MeadowQuality;

use super::{RouteOptions, VIEW_FRAMES};
use crate::{
    quality::{self, FrameQuality},
    scene::GrassSource,
    scheduler::PoolPolicy,
    streaming::ChunkStreamer,
};

pub(super) struct FrameRecord {
    pub(super) frame: u32,
    pub(super) cpu_ms: f64,
    pub(super) gpu_ms: Option<f64>,
    pub(super) gpu_geometry_ms: Option<f64>,
    /// GPU ms per pass label (#155).
    pub(super) gpu_passes: Vec<(String, f64)>,
    /// Main-view triangles after render-engine's culling.
    pub(super) triangles: u64,
    pub(super) shadow_triangles: u64,
    pub(super) skirt_triangles: u64,
    pub(super) shown_chunks: u32,
    pub(super) visible_instances: u32,
    pub(super) draws: u32,
    pub(super) instance_edits: u32,
    /// Meadow patches shown (before culling) and their instance edits.
    pub(super) meadow_patches: u32,
    pub(super) meadow_edits: u32,
    /// Main-thread milliseconds of the meadow update and of render-engine's
    /// `prepare`.
    pub(super) meadow_ms: f64,
    /// Grass field tiles in view and the candidate blades its placement
    /// tested (#142).
    pub(super) grass_tiles: u32,
    pub(super) grass_candidates: u64,
    pub(super) prepare_ms: f64,
    pub(super) resident_triangles: u64,
    pub(super) resident_bytes: u64,
    pub(super) missing_chunks: u32,
    pub(super) fallback_chunks: u32,
    pub(super) absent_chunks: usize,
    pub(super) uncovered_chunks: u32,
    pub(super) resident_chunks: usize,
    pub(super) in_flight: usize,
    /// Generation jobs waiting for a worker and running.
    pub(super) pending: usize,
    pub(super) running: usize,
}

/// The median GPU ms of each pass label over `frames` (#155): where the
/// frame goes. A label a frame lacks counts as 0 there.
pub(super) fn pass_medians(frames: &[FrameRecord]) -> Value {
    let timed: Vec<&FrameRecord> = frames.iter().filter(|r| r.gpu_ms.is_some()).collect();
    let mut labels: Vec<&str> = timed
        .iter()
        .flat_map(|r| r.gpu_passes.iter().map(|(label, _)| label.as_str()))
        .collect();
    labels.sort_unstable();
    labels.dedup();
    labels
        .into_iter()
        .map(|label| {
            let values: Vec<f64> = timed
                .iter()
                .map(|r| {
                    r.gpu_passes
                        .iter()
                        .find(|(l, _)| l == label)
                        .map_or(0.0, |(_, ms)| *ms)
                })
                .collect();
            (label.to_owned(), summary(&values)["median"].clone())
        })
        .collect::<serde_json::Map<_, _>>()
        .into()
}

/// The acceptance views' timing and what each showed (#129).
pub(super) fn views_report(
    views: &[worldgen_core::AcceptanceView],
    records: &[Vec<FrameRecord>],
    levels: &[[u32; worldgen_outpost::LEVELS.len()]],
    blades: &[Option<GrassCounts>],
) -> Value {
    let shown = views
        .iter()
        .zip(records)
        .zip(levels)
        .zip(blades)
        .map(|(((view, frames), levels), blades)| {
            let median = |pick: fn(&FrameRecord) -> u64| summary_u64(frames.iter().map(pick))["median"].clone();
            json!({
                "name": view.name,
                "pose": view.pose,
                "subject": view.subject,
                "nearby": { "trees": view.nearby[0], "shrubs": view.nearby[1], "rocks": view.nearby[2] },
                "settleMs": frames.first().map(|r| round(r.prepare_ms)),
                "frames": frames.len(),
                "cpuMs": summary(&frames.iter().map(|r| r.cpu_ms).collect::<Vec<_>>()),
                "gpuMs": summary(&frames.iter().filter_map(|r| r.gpu_ms).collect::<Vec<_>>()),
                "gpuGeometryMs": summary(&frames.iter().filter_map(|r| r.gpu_geometry_ms).collect::<Vec<_>>()),
                "gpuPassMs": pass_medians(frames),
                "draws": median(|r| u64::from(r.draws)),
                "visibleInstances": median(|r| u64::from(r.visible_instances)),
                "triangles": median(|r| r.triangles),
                "shadowTriangles": median(|r| r.shadow_triangles),
                "shownChunks": median(|r| u64::from(r.shown_chunks)),
                "meadowPatches": median(|r| u64::from(r.meadow_patches)),
                "maxMissingChunks": frames.iter().map(|r| r.missing_chunks).max(),
                "buildingLevels": worldgen_outpost::LEVELS.iter().zip(levels).map(|(name, n)| (name.to_string(), json!(n))).collect::<serde_json::Map<_, _>>(),
                "grassBlades": blades.map(|b| json!({
                    "near": b.near,
                    "far": b.far,
                    "nearShare": round(f64::from(b.near_share)),
                    "farShare": round(f64::from(b.far_share)),
                })),
            })
        })
        .collect::<Vec<_>>();
    json!({
        "framesPerView": VIEW_FRAMES,
        "views": shown,
    })
}

/// The meadow's quality, source and kit, the patches it showed and edited
/// per frame, the grass field's tiles and candidate blades (#142), and the
/// frame cost at each still (#125).
pub(super) fn meadow_report(
    options: &RouteOptions,
    kit: Option<&worldgen_scene::meadow::Kit>,
    load_ms: f64,
    records: &[FrameRecord],
    stills: &[(&str, u32)],
) -> Value {
    let field = options.grass_source == GrassSource::Field;
    if options.grass.is_none() || (kit.is_none() && !field) {
        return json!({ "grass": "off" });
    }
    let stills: serde_json::Map<String, Value> = stills
        .iter()
        .filter_map(|&(name, frame)| {
            let record = records.get(frame as usize)?;
            Some((
                name.to_owned(),
                json!({
                    "gpuMs": record.gpu_ms.map(round),
                    "cpuMs": round(record.cpu_ms),
                    "meadowPatches": record.meadow_patches,
                    "grassTiles": record.grass_tiles,
                    "grassCandidates": record.grass_candidates,
                    "triangles": record.triangles,
                    "shadowTriangles": record.shadow_triangles,
                }),
            ))
        })
        .collect();
    json!({
        "loadMs": round(load_ms),
        "atlasBytes": kit.map(|k| k.atlas.levels.iter().map(Vec::len).sum::<usize>()),
        "grass": options.grass.map(MeadowQuality::name),
        "source": options.grass_source.name(),
        "ladder": format!("{:?}", options.grass.map(MeadowQuality::ladder)),
        "fieldView": field.then(|| format!("{:?}", options.grass.map(worldgen_scene::meadow::field_view))),
        "kitTriangles": kit.map(|kit| worldgen_meadow::Species::ALL
            .iter()
            .zip(kit.triangles())
            .map(|(species, triangles)| (species.key().to_owned(), json!(triangles)))
            .collect::<serde_json::Map<_, _>>()),
        "grassTiles": summary_u64(records.iter().map(|r| u64::from(r.grass_tiles))),
        "grassCandidates": summary_u64(records.iter().map(|r| r.grass_candidates)),
        "patches": summary_u64(records.iter().map(|r| u64::from(r.meadow_patches))),
        "edits": summary_u64(records.iter().map(|r| u64::from(r.meadow_edits))),
        "updateMs": summary(&records.iter().map(|r| r.meadow_ms).collect::<Vec<_>>()),
        "prepareMs": summary(&records.iter().map(|r| r.prepare_ms).collect::<Vec<_>>()),
        "stills": stills,
    })
}

/// The generation pool after the route: queue depth per frame and where the
/// worker time went (#37).
pub(super) fn pool_report(
    streamer: &ChunkStreamer,
    records: &[FrameRecord],
    policy: PoolPolicy,
) -> Value {
    let counters = streamer.pool().counters;
    let worker_ms = counters.accepted_ms + counters.stale_ms + counters.aborted_ms;
    json!({
        "policy": policy,
        "pendingJobs": summary_u64(records.iter().map(|r| r.pending as u64)),
        "runningJobs": summary_u64(records.iter().map(|r| r.running as u64)),
        "counters": counters,
        "wastedWorkerShare": if worker_ms > 0.0 {
            round((counters.stale_ms + counters.aborted_ms) / worker_ms)
        } else {
            0.0
        },
    })
}

pub(crate) fn quality_summary(
    qualities: &[(u32, FrameQuality)],
    reference: Option<&Path>,
) -> Value {
    let Some(reference) = reference else {
        return Value::Null;
    };
    let off: Vec<f64> = qualities.iter().map(|(_, q)| q.off * 100.0).collect();
    json!({
        "reference": reference.display().to_string(),
        "comparedFrames": qualities.len(),
        "offPercent": summary(&off),
        "offThreshold": quality::OFF_THRESHOLD,
        "holePixels": qualities.iter().map(|(_, q)| q.holes).sum::<u64>(),
        "framesWithHoles": qualities.iter().filter(|(_, q)| q.holes > 0).count(),
        "perFrame": qualities
            .iter()
            .map(|(frame, q)| json!({"frame": frame, "offPercent": round(q.off * 100.0), "holes": q.holes}))
            .collect::<Vec<_>>(),
    })
}

pub(crate) fn summary(values: &[f64]) -> Value {
    if values.is_empty() {
        return Value::Null;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let percentile = |p: f64| sorted[((sorted.len() - 1) as f64 * p).round() as usize];
    json!({
        "count": sorted.len(),
        "median": round(percentile(0.5)),
        "p95": round(percentile(0.95)),
        "max": round(percentile(1.0)),
        "total": round(sorted.iter().sum::<f64>()),
    })
}

pub(crate) fn summary_u64(values: impl Iterator<Item = u64>) -> Value {
    let mut sorted: Vec<u64> = values.collect();
    if sorted.is_empty() {
        return Value::Null;
    }
    sorted.sort_unstable();
    let percentile = |p: f64| sorted[((sorted.len() - 1) as f64 * p).round() as usize];
    json!({
        "median": percentile(0.5),
        "p95": percentile(0.95),
        "max": percentile(1.0),
    })
}

pub(crate) fn round(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

/// This process's device memory in MiB as `nvidia-smi` reports it; `None`
/// without an NVIDIA driver.
pub(crate) fn gpu_memory_mib() -> Option<u64> {
    let output = Command::new("nvidia-smi")
        .args([
            "--query-compute-apps=pid,used_memory",
            "--format=csv,noheader,nounits",
        ])
        .output()
        .ok()?;
    let pid = std::process::id().to_string();
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.split_once(','))
        .find(|(process, _)| process.trim() == pid)
        .and_then(|(_, used)| used.trim().parse().ok())
}

/// Resident set size and its high-water mark in KiB (Linux; zero elsewhere).
pub(crate) fn rss_kib() -> (u64, u64) {
    let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
    let field = |name: &str| {
        status
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .and_then(|rest| rest.split_whitespace().next())
            .and_then(|value| value.parse().ok())
            .unwrap_or(0)
    };
    (field("VmRSS:"), field("VmHWM:"))
}

pub(super) fn write_frames_csv(path: &Path, records: &[FrameRecord]) {
    let mut out = BufWriter::new(fs::File::create(path).expect("create frames.csv"));
    writeln!(
        out,
        "frame,cpu_ms,gpu_ms,gpu_geometry_ms,triangles,shadow_triangles,skirt_triangles,shown_chunks,visible_instances,draws,instance_edits,meadow_patches,meadow_edits,meadow_ms,grass_tiles,grass_candidates,prepare_ms,resident_triangles,resident_bytes,missing_chunks,fallback_chunks,in_flight,pending,running,absent_chunks,uncovered_chunks,resident_chunks"
    )
    .expect("write frames.csv");
    let ms = |value: Option<f64>| value.map_or(String::new(), |ms| format!("{ms:.3}"));
    for r in records {
        writeln!(
            out,
            "{},{:.3},{},{},{},{},{},{},{},{},{},{},{},{:.3},{},{},{:.3},{},{},{},{},{},{},{},{},{},{}",
            r.frame,
            r.cpu_ms,
            ms(r.gpu_ms),
            ms(r.gpu_geometry_ms),
            r.triangles,
            r.shadow_triangles,
            r.skirt_triangles,
            r.shown_chunks,
            r.visible_instances,
            r.draws,
            r.instance_edits,
            r.meadow_patches,
            r.meadow_edits,
            r.meadow_ms,
            r.grass_tiles,
            r.grass_candidates,
            r.prepare_ms,
            r.resident_triangles,
            r.resident_bytes,
            r.missing_chunks,
            r.fallback_chunks,
            r.in_flight,
            r.pending,
            r.running,
            r.absent_chunks,
            r.uncovered_chunks,
            r.resident_chunks,
        )
        .expect("write frames.csv");
    }
}
