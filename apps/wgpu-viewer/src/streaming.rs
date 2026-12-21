//! Native execution adapter for `worldgen-runtime`.
//!
//! The runtime decides which chunks are desired, cached, and evicted. This
//! module only runs the requested `worldgen-core` generation jobs on a small
//! pool of background threads, through the shared [`JobQueue`], and reports
//! results back to the runtime. Obsolete valley detail jobs stop at their
//! next row (#37). The full-source reference mode of the valley route (#76)
//! has no LOD decisions to make: it requests a fixed set of chunks once and
//! keeps them.

use std::{
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::Instant,
};

use worldgen_core::{
    ChunkCoord, TerrainSurface, ValleyDensityTier, WorldConfig, generate_valley_detail_unless,
    valley_scene_coords,
};
use worldgen_forest::PlantFit;
use worldgen_runtime::{
    ChunkKey, LodBand, PlannedChunk, RuntimeDiagnostics, StreamingProfile, WorldRuntime,
};

use crate::{
    mesh::ChunkPayload,
    scheduler::{JobQueue, PoolCounters, PoolPolicy},
};

/// Depth of the LOD skirts hung under valley detail chunks, in metres.
const VALLEY_SKIRT_DEPTH: f32 = 6.0;

/// What a chunk job generates.
#[derive(Debug, Clone)]
pub enum ChunkSource {
    /// The default world's chunk snapshots, their forests planted by the fit the forests' kits
    /// declare (#205), read once; without one (`--no-forest`), none.
    World(TerrainSurface, Option<&'static PlantFit>),
    /// The geological valley's visual detail meshes, limited to the bounded
    /// benchmark scene (other chunks are empty). `skirts` hangs LOD skirts.
    Valley { world: WorldConfig, skirts: bool },
}

/// How a chunk job ended.
enum Generated {
    Payload(Box<ChunkPayload>),
    /// Stopped early because the runtime cancelled it.
    Aborted,
    Failed,
}

impl ChunkSource {
    fn generate(&self, planned: &PlannedChunk, cancelled: &AtomicBool) -> Generated {
        match self {
            // The coarse levels over the source heights' normal map (#158).
            Self::World(world, fit) => match world.generate_chunk_mapped(
                planned.coord,
                planned.config,
                StreamingProfile::WORLD.normal_texel(planned.config.resolution),
            ) {
                Ok(chunk) => Generated::Payload(Box::new(crate::mesh::from_chunk(chunk, *fit))),
                Err(_) => Generated::Failed,
            },
            Self::Valley { world, skirts } => {
                if !in_valley_scene(planned.coord) {
                    return Generated::Payload(Box::default());
                }
                let detail = match generate_valley_detail_unless(
                    *world,
                    planned.coord,
                    planned.config,
                    || cancelled.load(Ordering::Relaxed),
                ) {
                    Ok(Some(detail)) => detail,
                    Ok(None) => return Generated::Aborted,
                    Err(_) => return Generated::Failed,
                };
                Generated::Payload(Box::new(crate::mesh::from_valley(
                    detail,
                    skirts.then_some(VALLEY_SKIRT_DEPTH),
                )))
            }
        }
    }
}

pub fn in_valley_scene(coord: ChunkCoord) -> bool {
    valley_scene_coords().contains(&coord)
}

/// The runtime profile of the valley's conventional LOD: 240 m scene chunks,
/// the tier's detail resolution within one chunk, half of it within three and
/// a quarter beyond, out to `active_radius` chunks.
pub fn valley_lod_profile(tier: ValleyDensityTier, active_radius: i32) -> StreamingProfile {
    let full = tier.detail_resolution();
    let ring = (2 * active_radius + 1) as usize;
    StreamingProfile {
        chunk_size: worldgen_core::ChunkConfig::DEMO.size,
        active_radius,
        cache_limit: 2 * ring * ring,
        bands: [
            LodBand {
                max_distance: 1,
                resolution: full,
                collision: false,
            },
            LodBand {
                max_distance: 3,
                resolution: full / 2,
                collision: false,
            },
            LodBand {
                max_distance: u32::MAX,
                resolution: full / 4,
                collision: false,
            },
        ],
        previews: true,
    }
}

/// Every chunk of the valley scene at the tier's full detail resolution.
pub fn valley_reference_plan(tier: ValleyDensityTier) -> Vec<PlannedChunk> {
    let config = worldgen_core::ChunkConfig::new(
        worldgen_core::ChunkConfig::DEMO.size,
        tier.detail_resolution(),
    )
    .expect("tier detail config is valid");
    valley_scene_coords()
        .into_iter()
        .map(|coord| {
            let key = ChunkKey::new(coord.x, coord.z, config.resolution);
            PlannedChunk {
                key,
                coord,
                config,
                lod: 0,
                collision: false,
                distance: 0,
                priority: 0.0,
                fallback: None,
            }
        })
        .collect()
}

/// Changes the scene must apply to its render-engine resources.
pub enum StreamEvent {
    Loaded {
        key: ChunkKey,
        payload: Box<ChunkPayload>,
        /// Worker CPU time of generation and mesh assembly.
        generate_ms: f64,
        /// When the job was requested.
        requested: Instant,
    },
    Evicted(ChunkKey),
}

struct JobResult {
    key: ChunkKey,
    revision: u32,
    payload: Option<Box<ChunkPayload>>,
    generate_ms: f64,
    requested: Instant,
}

struct Queue {
    jobs: JobQueue<Instant>,
    shutdown: bool,
}

struct Shared {
    queue: Mutex<Queue>,
    ready: Condvar,
}

enum Policy {
    Runtime(Box<WorldRuntime>),
    /// A fixed set requested once: `outstanding` jobs not yet returned.
    Fixed {
        outstanding: usize,
    },
}

pub struct ChunkStreamer {
    policy: Policy,
    desired: Vec<PlannedChunk>,
    center: ChunkCoord,
    diagnostics: RuntimeDiagnostics,
    shared: Arc<Shared>,
    results: Receiver<JobResult>,
    workers: Vec<thread::JoinHandle<()>>,
}

pub fn default_worker_count() -> usize {
    thread::available_parallelism()
        .map(|count| count.get().saturating_sub(1).clamp(1, 4))
        .unwrap_or(1)
}

/// The generation pool's state at one moment.
#[derive(Debug, Clone, Copy)]
pub struct PoolState {
    /// Jobs waiting for a worker.
    pub pending: usize,
    /// Jobs a worker is executing.
    pub running: usize,
    pub counters: PoolCounters,
}

impl ChunkStreamer {
    /// Streams `source` around the viewer as the runtime plans it.
    pub fn new(
        source: ChunkSource,
        profile: StreamingProfile,
        workers: usize,
        policy: PoolPolicy,
    ) -> Self {
        // A warm cache entry owns meshes but has no active instances until
        // selected by the viewer. The pool model uses the same runtime policy.
        Self::spawn(
            source,
            Policy::Runtime(Box::new(policy.runtime(profile))),
            workers,
            policy.stop_obsolete,
        )
    }

    /// Generates `plan` once and keeps every chunk.
    pub fn fixed(source: ChunkSource, plan: Vec<PlannedChunk>, workers: usize) -> Self {
        let mut streamer = Self::spawn(
            source,
            Policy::Fixed {
                outstanding: plan.len(),
            },
            workers,
            false,
        );
        streamer.lock().jobs.enqueue(&plan, 0, Instant::now());
        streamer.shared.ready.notify_all();
        streamer.desired = plan;
        streamer.refresh_fixed_diagnostics();
        streamer
    }

    fn spawn(source: ChunkSource, policy: Policy, workers: usize, cancel_running: bool) -> Self {
        let shared = Arc::new(Shared {
            queue: Mutex::new(Queue {
                jobs: JobQueue::new(cancel_running),
                shutdown: false,
            }),
            ready: Condvar::new(),
        });
        let (sender, results) = mpsc::channel();
        let workers = (0..workers.max(1))
            .map(|_| {
                let shared = Arc::clone(&shared);
                let sender = sender.clone();
                let source = source.clone();
                thread::spawn(move || worker(source, &shared, &sender))
            })
            .collect();

        Self {
            policy,
            desired: Vec::new(),
            center: ChunkCoord::ORIGIN,
            diagnostics: RuntimeDiagnostics {
                desired_chunks: 0,
                cached_chunks: 0,
                in_flight_chunks: 0,
                fallback_chunks: 0,
                missing_chunks: 0,
                preview_chunks: 0,
            },
            shared,
            results,
            workers,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Queue> {
        self.shared.queue.lock().expect("streaming queue poisoned")
    }

    /// Feeds the viewer position to the runtime and schedules its requests.
    pub fn update_view(&mut self, x: f32, z: f32) {
        let Policy::Runtime(runtime) = &mut self.policy else {
            return;
        };
        let Ok(plan) = runtime.plan_view(x, z) else {
            return;
        };
        self.diagnostics = plan.diagnostics;
        if !plan.changed {
            return;
        }
        self.center = plan.center;
        self.lock().jobs.apply(&plan, Instant::now());
        self.desired = plan.desired;
        self.shared.ready.notify_all();
    }

    /// Reports finished generation jobs to the runtime and returns the
    /// resulting resource changes.
    pub fn poll(&mut self) -> Vec<StreamEvent> {
        let mut events = Vec::new();
        let mut verdicts = Vec::new();
        while let Ok(result) = self.results.try_recv() {
            match &mut self.policy {
                Policy::Runtime(runtime) => {
                    let Some(payload) = result.payload else {
                        runtime.fail_chunk(result.key, result.revision);
                        continue;
                    };
                    let completion = runtime.complete_chunk(result.key, result.revision);
                    self.diagnostics = completion.diagnostics;
                    verdicts.push((completion.accepted, result.generate_ms));
                    if completion.accepted {
                        events.push(StreamEvent::Loaded {
                            key: result.key,
                            payload,
                            generate_ms: result.generate_ms,
                            requested: result.requested,
                        });
                    }
                    events.extend(completion.evict.into_iter().map(StreamEvent::Evicted));
                }
                Policy::Fixed { outstanding } => {
                    *outstanding = outstanding.saturating_sub(1);
                    if let Some(payload) = result.payload {
                        verdicts.push((true, result.generate_ms));
                        events.push(StreamEvent::Loaded {
                            key: result.key,
                            payload,
                            generate_ms: result.generate_ms,
                            requested: result.requested,
                        });
                    }
                }
            }
        }
        if !verdicts.is_empty() {
            let mut queue = self.lock();
            for (accepted, ms) in verdicts {
                queue.jobs.record_completion(accepted, ms);
            }
        }
        self.refresh_fixed_diagnostics();
        events
    }

    fn refresh_fixed_diagnostics(&mut self) {
        if let Policy::Fixed { outstanding } = self.policy {
            let desired = self.desired.len();
            self.diagnostics = RuntimeDiagnostics {
                desired_chunks: desired,
                cached_chunks: desired - outstanding,
                in_flight_chunks: outstanding,
                fallback_chunks: 0,
                missing_chunks: outstanding,
                preview_chunks: 0,
            };
        }
    }

    pub fn desired(&self) -> &[PlannedChunk] {
        &self.desired
    }

    pub fn center(&self) -> ChunkCoord {
        self.center
    }

    pub fn diagnostics(&self) -> RuntimeDiagnostics {
        self.diagnostics
    }

    pub fn pool(&self) -> PoolState {
        let queue = self.lock();
        PoolState {
            pending: queue.jobs.pending(),
            running: queue.jobs.running(),
            counters: queue.jobs.counters,
        }
    }
}

impl Drop for ChunkStreamer {
    fn drop(&mut self) {
        if let Ok(mut queue) = self.shared.queue.lock() {
            queue.shutdown = true;
            queue.jobs.clear();
        }
        self.shared.ready.notify_all();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

fn worker(source: ChunkSource, shared: &Shared, sender: &Sender<JobResult>) {
    loop {
        let assignment = {
            let mut queue = shared.queue.lock().expect("streaming queue poisoned");
            loop {
                if queue.shutdown {
                    return;
                }
                if let Some(assignment) = queue.jobs.take_next() {
                    break assignment;
                }
                queue = shared.ready.wait(queue).expect("streaming queue poisoned");
            }
        };
        let started = Instant::now();
        let generated = source.generate(&assignment.job.planned, &assignment.cancelled);
        let generate_ms = started.elapsed().as_secs_f64() * 1000.0;
        let aborted = matches!(generated, Generated::Aborted);
        shared
            .queue
            .lock()
            .expect("streaming queue poisoned")
            .jobs
            .finish(assignment.id, !aborted, generate_ms);
        let payload = match generated {
            Generated::Payload(payload) => Some(payload),
            // The runtime already forgot an aborted job; nothing to report.
            Generated::Aborted => continue,
            Generated::Failed => None,
        };
        let result = JobResult {
            key: assignment.job.planned.key,
            revision: assignment.job.revision,
            payload,
            generate_ms,
            requested: assignment.job.requested,
        };
        if sender.send(result).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        collections::BTreeSet,
        time::{Duration, Instant},
    };

    use worldgen_runtime::{CACHE_LIMIT, CHUNK_SIZE};

    use super::*;

    #[test]
    fn long_traversal_keeps_resident_chunks_bounded() {
        let mut streamer = ChunkStreamer::new(
            ChunkSource::World(
                worldgen_core::TerrainSurface::new(WorldConfig::from_seed_text("green hills")),
                Some(Box::leak(Box::new(crate::mesh::test_fit()))),
            ),
            StreamingProfile::WORLD,
            default_worker_count(),
            PoolPolicy::CURRENT,
        );
        let mut resident = BTreeSet::new();
        let mut max_resident = 0;

        for step in 0..24 {
            let x = step as f32 * CHUNK_SIZE;
            streamer.update_view(x, 0.0);
            let deadline = Instant::now() + Duration::from_secs(30);
            loop {
                for event in streamer.poll() {
                    match event {
                        StreamEvent::Loaded { key, .. } => {
                            resident.insert(key);
                        }
                        StreamEvent::Evicted(key) => {
                            resident.remove(&key);
                        }
                    }
                }
                max_resident = max_resident.max(resident.len());
                if streamer.diagnostics().in_flight_chunks == 0 || Instant::now() > deadline {
                    break;
                }
                thread::sleep(Duration::from_millis(2));
            }
        }

        assert_eq!(streamer.center(), ChunkCoord::new(23, 0));
        assert!(max_resident <= CACHE_LIMIT, "resident {max_resident}");
        assert_eq!(resident.len(), streamer.diagnostics().cached_chunks);
        for planned in streamer.desired() {
            assert!(resident.contains(&planned.key), "{:?} missing", planned.key);
        }
    }

    #[test]
    fn valley_lod_profile_halves_the_tier_resolution_with_distance() {
        for tier in ValleyDensityTier::ALL {
            let profile = valley_lod_profile(tier, 12);
            let resolutions = profile.bands.map(|band| band.resolution);
            let full = tier.detail_resolution();
            assert_eq!(resolutions, [full, full / 2, full / 4]);
            // Each coarser level shares every border vertex with the finer one.
            assert_eq!(full % 4, 0, "{}", tier.name());
        }
    }

    #[test]
    fn fixed_plan_loads_every_chunk_once() {
        let world = WorldConfig::from_seed_text("geological valley");
        let config = worldgen_core::ChunkConfig::new(worldgen_core::ChunkConfig::DEMO.size, 4)
            .expect("valid config");
        let plan: Vec<_> = valley_reference_plan(ValleyDensityTier::OneMillion)
            .into_iter()
            .take(6)
            .map(|mut planned| {
                planned.config = config;
                planned.key.resolution = 4;
                planned
            })
            .collect();
        let mut streamer = ChunkStreamer::fixed(
            ChunkSource::Valley {
                world,
                skirts: false,
            },
            plan,
            2,
        );
        let mut loaded = BTreeSet::new();
        let deadline = Instant::now() + Duration::from_secs(30);
        while streamer.diagnostics().in_flight_chunks > 0 && Instant::now() < deadline {
            for event in streamer.poll() {
                if let StreamEvent::Loaded { key, payload, .. } = event {
                    assert_eq!(payload.triangles(), 2 * 4 * 4);
                    assert!(loaded.insert(key));
                }
            }
            thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(loaded.len(), 6);
        assert_eq!(streamer.diagnostics().cached_chunks, 6);
    }
}
