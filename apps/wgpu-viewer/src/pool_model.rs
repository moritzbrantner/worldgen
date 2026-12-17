//! Deterministic model of the generation pool on the valley route (#37).
//!
//! It plays the route's 1 800 camera poses through the same
//! `worldgen-runtime` profile and the same [`JobQueue`] as the viewer, but
//! the workers are virtual: a job takes a fixed cost proportional to the
//! vertices it evaluates ([`MODEL_US_PER_VERTEX`]), time advances 1/60 s
//! per frame, and nothing is measured on the machine. The model therefore
//! gives the same queue depth, in-flight count, stale work and chunk
//! readiness on every run and every machine, so worker counts and queue
//! policies can be compared without the noise of a shared CPU. The timed
//! route runs (`--route`) check its conclusions on real threads.
//!
//! Simplifications: generation cost scales only with the grid size (not with
//! the terrain under it), workers do not slow each other down, an aborted
//! job stops at once, and a completed chunk is resident at once (upload
//! costs nothing).

use std::collections::BTreeSet;

use serde::Serialize;
use worldgen_core::{ValleyDensityTier, WorldConfig};
use worldgen_runtime::{ChunkKey, PlannedChunk, WorldRuntime};

use crate::{
    route::{self, VALLEY_RING},
    scheduler::{Assignment, JobQueue, PoolCounters, PoolPolicy},
    streaming::{in_valley_scene, valley_lod_profile},
};

/// Generation cost per evaluated detail vertex, the padded grid included:
/// single-thread `valley_bench` median before #29 made generation about 2.2×
/// cheaper, kept so the documented tables reproduce (`docs/worker-pool.md`).
pub const MODEL_US_PER_VERTEX: f64 = 2.6;
const FRAME_MS: f64 = 1000.0 / 60.0;
/// Initial load gives up after this many frames (it never needs them).
const MAX_LOAD_FRAMES: u32 = 60 * 600;

/// Modelled worker time of one chunk, in milliseconds. Chunks outside the
/// bounded scene are empty and free.
pub fn model_cost_ms(planned: &PlannedChunk) -> f64 {
    if !in_valley_scene(planned.coord) {
        return 0.0;
    }
    let side = f64::from(planned.config.resolution + 3);
    side * side * MODEL_US_PER_VERTEX / 1000.0
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Spread {
    pub median: f64,
    pub p95: f64,
    pub max: f64,
}

impl Spread {
    fn of(mut values: Vec<f64>) -> Self {
        if values.is_empty() {
            return Self {
                median: 0.0,
                p95: 0.0,
                max: 0.0,
            };
        }
        values.sort_by(f64::total_cmp);
        let at = |q: f64| values[((values.len() - 1) as f64 * q).round() as usize];
        Self {
            median: at(0.5),
            p95: at(0.95),
            max: values[values.len() - 1],
        }
    }
}

/// One model run's structural metrics. Times are model time.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelReport {
    pub tier: &'static str,
    pub workers: usize,
    pub policy: PoolPolicy,
    /// Frames (1/60 s) until the first pose had every chunk.
    pub initial_load_frames: u32,
    /// Frames until every desired in-scene chunk of the first pose showed
    /// some LOD (#38).
    pub initial_coverage_frames: u32,
    /// Route frames where a desired in-scene chunk had no resident LOD, or
    /// showed a fallback LOD.
    pub frames_with_missing_chunks: usize,
    pub frames_with_fallback_chunks: usize,
    pub max_missing_chunks: usize,
    /// Jobs waiting for a worker and running, per route frame.
    pub pending_jobs: Spread,
    pub running_jobs: Spread,
    /// Requested chunks the runtime still waits for, per route frame.
    pub in_flight_chunks: Spread,
    pub pending_at_end: usize,
    /// Request to resident of accepted in-scene chunks, in frames.
    pub request_to_resident_frames: Spread,
    pub counters: PoolCounters,
    /// Share of worker time that was busy, and of that the share spent on
    /// work that was thrown away (stale or aborted).
    pub busy_share: f64,
    pub wasted_share: f64,
}

struct Busy {
    assignment: Assignment<u32>,
    remaining_ms: f64,
    spent_ms: f64,
}

struct Model {
    runtime: WorldRuntime,
    queue: JobQueue<u32>,
    workers: Vec<Option<Busy>>,
    resident: BTreeSet<ChunkKey>,
    desired: Vec<PlannedChunk>,
    latency_frames: Vec<f64>,
    busy_ms: f64,
    /// Chunks the runtime still waits for, after its last plan or completion.
    in_flight: usize,
}

impl Model {
    fn new(tier: ValleyDensityTier, workers: usize, policy: PoolPolicy) -> Self {
        Self {
            runtime: policy.runtime(valley_lod_profile(tier, VALLEY_RING)),
            queue: JobQueue::new(policy.stop_obsolete),
            workers: (0..workers.max(1)).map(|_| None).collect(),
            resident: BTreeSet::new(),
            desired: Vec::new(),
            latency_frames: Vec::new(),
            busy_ms: 0.0,
            in_flight: 0,
        }
    }

    fn view(&mut self, x: f32, z: f32, frame: u32) {
        let plan = self.runtime.plan_view(x, z).expect("finite route pose");
        self.in_flight = plan.diagnostics.in_flight_chunks;
        if plan.changed {
            self.queue.apply(&plan, frame);
            self.desired = plan.desired;
        }
    }

    /// Advances every worker by one frame; jobs finishing inside it are
    /// reported to the runtime in finishing order.
    fn advance(&mut self, frame: u32) {
        // Workers in index order, each until its frame budget is used up.
        for index in 0..self.workers.len() {
            let mut budget = FRAME_MS;
            loop {
                if self.workers[index].is_none() {
                    let Some(assignment) = self.queue.take_next() else {
                        break;
                    };
                    let cost = model_cost_ms(&assignment.job.planned);
                    self.workers[index] = Some(Busy {
                        assignment,
                        remaining_ms: cost,
                        spent_ms: 0.0,
                    });
                }
                let busy = self.workers[index].as_mut().expect("worker is busy");
                if busy
                    .assignment
                    .cancelled
                    .load(std::sync::atomic::Ordering::Relaxed)
                {
                    let busy = self.workers[index].take().expect("worker is busy");
                    self.queue.finish(busy.assignment.id, false, busy.spent_ms);
                    continue;
                }
                let work = busy.remaining_ms.min(budget);
                busy.remaining_ms -= work;
                busy.spent_ms += work;
                budget -= work;
                self.busy_ms += work;
                if busy.remaining_ms > 0.0 {
                    break;
                }
                let busy = self.workers[index].take().expect("worker is busy");
                self.complete(busy, frame);
                if budget <= 0.0 {
                    break;
                }
            }
        }
    }

    fn complete(&mut self, busy: Busy, frame: u32) {
        let job = &busy.assignment.job;
        self.queue.finish(busy.assignment.id, true, busy.spent_ms);
        let completion = self.runtime.complete_chunk(job.planned.key, job.revision);
        self.in_flight = completion.diagnostics.in_flight_chunks;
        self.queue
            .record_completion(completion.accepted, busy.spent_ms);
        if completion.accepted && in_valley_scene(job.planned.coord) {
            self.resident.insert(job.planned.key);
            self.latency_frames
                .push(f64::from(frame.saturating_sub(job.requested) + 1));
        }
        for key in completion.evict {
            self.resident.remove(&key);
        }
    }

    /// Missing and fallback chunks among the desired in-scene chunks.
    fn readiness(&self) -> (usize, usize) {
        let mut missing = 0;
        let mut fallback = 0;
        for planned in self
            .desired
            .iter()
            .filter(|planned| in_valley_scene(planned.coord))
        {
            if self.resident.contains(&planned.key) {
                continue;
            }
            let any = self
                .resident
                .range(
                    ChunkKey::new(planned.key.x, planned.key.z, 0)
                        ..=ChunkKey::new(planned.key.x, planned.key.z, u32::MAX),
                )
                .next()
                .is_some();
            if any {
                fallback += 1;
            } else {
                missing += 1;
            }
        }
        (missing, fallback)
    }
}

/// Plays the valley route through the pool model.
pub fn run_model(
    world: WorldConfig,
    tier: ValleyDensityTier,
    workers: usize,
    policy: PoolPolicy,
) -> ModelReport {
    let route = route::valley_route(world);
    let mut model = Model::new(tier, workers, policy);

    // Initial load, as in the timed run: the first pose until settled.
    let start = route[0].position;
    model.view(start.x, start.z, 0);
    let mut initial_load_frames = 0;
    let mut initial_coverage_frames = None;
    while model.in_flight > 0 && initial_load_frames < MAX_LOAD_FRAMES {
        model.advance(0);
        initial_load_frames += 1;
        if initial_coverage_frames.is_none() && model.readiness().0 == 0 {
            initial_coverage_frames = Some(initial_load_frames);
        }
    }
    // Readiness counts from the route on.
    model.latency_frames.clear();

    let mut missing_frames = 0;
    let mut fallback_frames = 0;
    let mut max_missing = 0;
    let mut pending = Vec::with_capacity(route.len());
    let mut running = Vec::with_capacity(route.len());
    let mut in_flight = Vec::with_capacity(route.len());
    let busy_before = model.busy_ms;
    for (index, pose) in route.iter().enumerate() {
        let frame = index as u32;
        model.view(pose.position.x, pose.position.z, frame);
        model.advance(frame);
        let (missing, fallback) = model.readiness();
        missing_frames += usize::from(missing > 0);
        fallback_frames += usize::from(fallback > 0);
        max_missing = max_missing.max(missing);
        pending.push(model.queue.pending() as f64);
        running.push(model.queue.running() as f64);
        in_flight.push(model.in_flight as f64);
    }
    let counters = model.queue.counters;
    let worker_ms = counters.accepted_ms + counters.stale_ms + counters.aborted_ms;
    let route_capacity_ms = route.len() as f64 * FRAME_MS * model.workers.len() as f64;
    ModelReport {
        tier: tier.name(),
        workers: model.workers.len(),
        policy,
        initial_load_frames,
        initial_coverage_frames: initial_coverage_frames.unwrap_or(initial_load_frames),
        frames_with_missing_chunks: missing_frames,
        frames_with_fallback_chunks: fallback_frames,
        max_missing_chunks: max_missing,
        pending_jobs: Spread::of(pending),
        running_jobs: Spread::of(running),
        in_flight_chunks: Spread::of(in_flight),
        pending_at_end: model.queue.pending(),
        request_to_resident_frames: Spread::of(model.latency_frames),
        counters,
        busy_share: round((model.busy_ms - busy_before) / route_capacity_ms),
        wasted_share: if worker_ms > 0.0 {
            round((counters.stale_ms + counters.aborted_ms) / worker_ms)
        } else {
            0.0
        },
    }
}

fn round(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

/// One markdown table row of a report.
pub fn table_row(report: &ModelReport) -> String {
    let c = &report.counters;
    format!(
        "| {} | {} | {} | {:.1} / {:.1} | {} | {} | {:.0} / {:.0} / {:.0} | {:.0} / {:.0} | {} / {} / {} | {:.0} / {:.0} | {:.0} % | {:.0} % |",
        report.tier,
        report.workers,
        report.policy.name(),
        f64::from(report.initial_coverage_frames) / 60.0,
        f64::from(report.initial_load_frames) / 60.0,
        report.frames_with_missing_chunks,
        report.frames_with_fallback_chunks,
        report.pending_jobs.median,
        report.pending_jobs.p95,
        report.pending_jobs.max,
        report.in_flight_chunks.median,
        report.in_flight_chunks.max,
        c.stale,
        c.aborted,
        c.cancelled_pending,
        report.request_to_resident_frames.median,
        report.request_to_resident_frames.p95,
        report.busy_share * 100.0,
        report.wasted_share * 100.0,
    )
}

pub const TABLE_HEADER: &str = "| Tier | Workers | Policy | Coverage / load s | Frames missing a chunk | Frames on a fallback | Pending jobs (median / p95 / max) | In flight (median / max) | Stale / aborted / dropped jobs | Request to resident frames (median / p95) | Workers busy | Worker time wasted |\n| --- | ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |";

/// Worker counts the comparison models.
pub const MODEL_WORKERS: [usize; 5] = [1, 2, 4, 6, 8];
/// Policies the comparison models: before #37, each of its changes alone,
/// both, then previews (#38) and boundary prefetch (#246).
pub const MODEL_POLICIES: [PoolPolicy; 6] = [
    PoolPolicy::BEFORE,
    PoolPolicy {
        stop_obsolete: true,
        urgent_first: false,
        ..PoolPolicy::BEFORE
    },
    PoolPolicy {
        stop_obsolete: false,
        urgent_first: true,
        ..PoolPolicy::BEFORE
    },
    AFTER_37,
    AFTER_38,
    PoolPolicy::CURRENT,
];

/// The pool as #37 left it: both its changes, no previews (#38).
pub const AFTER_37: PoolPolicy = PoolPolicy {
    stop_obsolete: true,
    urgent_first: true,
    ..PoolPolicy::BEFORE
};

const AFTER_38: PoolPolicy = PoolPolicy {
    prefetch: false,
    ..PoolPolicy::CURRENT
};

/// Models every worker count with and without stopping obsolete jobs for
/// each tier, writes `pool-model.json` and `pool-model.md` into `out` and
/// prints the table.
pub fn write_comparison(out: &std::path::Path, world: WorldConfig, tiers: &[ValleyDensityTier]) {
    std::fs::create_dir_all(out).expect("create pool model output directory");
    let mut reports = Vec::new();
    for &tier in tiers {
        for workers in MODEL_WORKERS {
            for policy in MODEL_POLICIES {
                reports.push(run_model(world, tier, workers, policy));
            }
        }
    }
    let mut table = format!("{TABLE_HEADER}\n");
    for report in &reports {
        table.push_str(&table_row(report));
        table.push('\n');
    }
    let json = serde_json::json!({
        "modelUsPerVertex": MODEL_US_PER_VERTEX,
        "frameMs": FRAME_MS,
        "reports": reports,
    });
    std::fs::write(
        out.join("pool-model.json"),
        serde_json::to_string_pretty(&json).expect("serialize pool model"),
    )
    .expect("write pool-model.json");
    std::fs::write(out.join("pool-model.md"), &table).expect("write pool-model.md");
    print!("{table}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_model_is_deterministic() {
        let world = WorldConfig::from_seed_text(route::DEFAULT_SEED);
        let first = run_model(world, ValleyDensityTier::OneMillion, 2, PoolPolicy::CURRENT);
        let second = run_model(world, ValleyDensityTier::OneMillion, 2, PoolPolicy::CURRENT);
        assert_eq!(first, second);
        assert!(first.counters.accepted > 0);
    }

    #[test]
    fn the_queue_stays_bounded_and_stopping_obsolete_jobs_wastes_less() {
        let world = WorldConfig::from_seed_text(route::DEFAULT_SEED);
        let ring = (2 * VALLEY_RING + 1).pow(2) as f64;
        let run_on = run_model(world, ValleyDensityTier::TenMillion, 2, PoolPolicy::BEFORE);
        let stop = run_model(world, ValleyDensityTier::TenMillion, 2, MODEL_POLICIES[1]);
        for report in [&run_on, &stop] {
            // Never more queued than one ring of keys plus what a plan change
            // re-requests.
            assert!(report.pending_jobs.max <= 2.0 * ring, "{report:?}");
            assert!(report.in_flight_chunks.max <= 2.0 * ring, "{report:?}");
        }
        assert_eq!(run_on.counters.aborted, 0);
        assert!(stop.counters.stale_ms + stop.counters.aborted_ms <= run_on.counters.stale_ms);
    }

    #[test]
    fn previews_cover_the_first_pose_sooner_for_little_extra_work() {
        let world = WorldConfig::from_seed_text(route::DEFAULT_SEED);
        let without = run_model(world, ValleyDensityTier::TenMillion, 2, AFTER_37);
        let with = run_model(world, ValleyDensityTier::TenMillion, 2, AFTER_38);
        assert!(
            with.initial_coverage_frames * 2 < without.initial_coverage_frames,
            "{} vs {}",
            with.initial_coverage_frames,
            without.initial_coverage_frames
        );
        assert!(with.counters.requested < without.counters.requested * 11 / 10);
    }

    #[test]
    fn urgent_first_leaves_fewer_frames_missing_a_chunk() {
        let world = WorldConfig::from_seed_text(route::DEFAULT_SEED);
        let before = run_model(world, ValleyDensityTier::TenMillion, 2, PoolPolicy::BEFORE);
        let current = run_model(world, ValleyDensityTier::TenMillion, 2, AFTER_38);
        assert!(
            current.frames_with_missing_chunks * 4 < before.frames_with_missing_chunks,
            "{} vs {}",
            current.frames_with_missing_chunks,
            before.frames_with_missing_chunks
        );
        assert!(current.pending_jobs.max < before.pending_jobs.max);
    }

    #[test]
    fn prefetch_covers_the_valley_crossings() {
        let world = WorldConfig::from_seed_text(route::DEFAULT_SEED);
        let cold = run_model(world, ValleyDensityTier::TenMillion, 2, AFTER_38);
        let warm = run_model(world, ValleyDensityTier::TenMillion, 2, PoolPolicy::CURRENT);
        assert!(cold.frames_with_missing_chunks > 0);
        assert_eq!(warm.frames_with_missing_chunks, 0);
    }
}
