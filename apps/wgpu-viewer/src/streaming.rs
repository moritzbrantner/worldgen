//! Native execution adapter for `worldgen-runtime`.
//!
//! The runtime decides which chunks are desired, cached, and evicted. This
//! module only runs the requested `worldgen-core` generation jobs on background
//! threads and reports results back to the runtime.

use std::{
    collections::BTreeMap,
    sync::{
        Arc, Condvar, Mutex,
        mpsc::{self, Receiver, Sender},
    },
    thread,
};

use worldgen_core::{ChunkCoord, ChunkSnapshot, WorldConfig, generate_chunk};
use worldgen_runtime::{ChunkKey, PlannedChunk, RuntimeDiagnostics, WorldRuntime};

/// Changes the renderer must apply to its GPU resources.
pub enum StreamEvent {
    Loaded(ChunkKey, Box<ChunkSnapshot>),
    Evicted(ChunkKey),
}

struct Job {
    planned: PlannedChunk,
    revision: u32,
}

struct JobResult {
    key: ChunkKey,
    revision: u32,
    chunk: Option<ChunkSnapshot>,
}

#[derive(Default)]
struct Queue {
    pending: BTreeMap<ChunkKey, Job>,
    shutdown: bool,
}

struct Shared {
    queue: Mutex<Queue>,
    ready: Condvar,
}

pub struct ChunkStreamer {
    runtime: WorldRuntime,
    desired: Vec<PlannedChunk>,
    center: ChunkCoord,
    diagnostics: RuntimeDiagnostics,
    shared: Arc<Shared>,
    results: Receiver<JobResult>,
    workers: Vec<thread::JoinHandle<()>>,
}

impl ChunkStreamer {
    pub fn new(seed: &str) -> Self {
        let world = WorldConfig::from_seed_text(seed);
        let shared = Arc::new(Shared {
            queue: Mutex::new(Queue::default()),
            ready: Condvar::new(),
        });
        let (sender, results) = mpsc::channel();
        let worker_count = thread::available_parallelism()
            .map(|count| count.get().saturating_sub(1).clamp(1, 4))
            .unwrap_or(1);
        let workers = (0..worker_count)
            .map(|_| {
                let shared = Arc::clone(&shared);
                let sender = sender.clone();
                thread::spawn(move || worker(world, &shared, &sender))
            })
            .collect();

        Self {
            runtime: WorldRuntime::new(),
            desired: Vec::new(),
            center: ChunkCoord::ORIGIN,
            diagnostics: RuntimeDiagnostics {
                desired_chunks: 0,
                cached_chunks: 0,
                in_flight_chunks: 0,
                fallback_chunks: 0,
                missing_chunks: 0,
            },
            shared,
            results,
            workers,
        }
    }

    /// Feeds the viewer position to the runtime and schedules its requests.
    pub fn update_view(&mut self, x: f32, z: f32) {
        let Ok(plan) = self.runtime.plan_view(x, z) else {
            return;
        };
        self.diagnostics = plan.diagnostics;
        if !plan.changed {
            return;
        }
        self.center = plan.center;
        self.desired = plan.desired;

        let mut queue = self.shared.queue.lock().expect("streaming queue poisoned");
        for key in &plan.cancel {
            queue.pending.remove(key);
        }
        for update in &plan.reprioritize {
            if let Some(job) = queue.pending.get_mut(&update.key) {
                job.planned.priority = update.priority;
            }
        }
        for planned in plan.requests {
            queue.pending.insert(
                planned.key,
                Job {
                    planned,
                    revision: plan.revision,
                },
            );
        }
        drop(queue);
        self.shared.ready.notify_all();
    }

    /// Reports finished generation jobs to the runtime and returns the
    /// resulting resource changes.
    pub fn poll(&mut self) -> Vec<StreamEvent> {
        let mut events = Vec::new();
        while let Ok(result) = self.results.try_recv() {
            let Some(chunk) = result.chunk else {
                self.runtime.fail_chunk(result.key, result.revision);
                continue;
            };
            let completion = self.runtime.complete_chunk(result.key, result.revision);
            self.diagnostics = completion.diagnostics;
            if completion.accepted {
                events.push(StreamEvent::Loaded(result.key, Box::new(chunk)));
            }
            events.extend(completion.evict.into_iter().map(StreamEvent::Evicted));
        }
        events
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
}

impl Drop for ChunkStreamer {
    fn drop(&mut self) {
        if let Ok(mut queue) = self.shared.queue.lock() {
            queue.shutdown = true;
            queue.pending.clear();
        }
        self.shared.ready.notify_all();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

fn worker(world: WorldConfig, shared: &Shared, sender: &Sender<JobResult>) {
    loop {
        let job = {
            let mut queue = shared.queue.lock().expect("streaming queue poisoned");
            loop {
                if queue.shutdown {
                    return;
                }
                let next = queue
                    .pending
                    .values()
                    .min_by(|left, right| {
                        left.planned
                            .priority
                            .total_cmp(&right.planned.priority)
                            .then_with(|| left.planned.key.cmp(&right.planned.key))
                    })
                    .map(|job| job.planned.key);
                if let Some(key) = next {
                    break queue.pending.remove(&key).expect("job exists");
                }
                queue = shared.ready.wait(queue).expect("streaming queue poisoned");
            }
        };
        let chunk = generate_chunk(world, job.planned.coord, job.planned.config).ok();
        let result = JobResult {
            key: job.planned.key,
            revision: job.revision,
            chunk,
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
        let mut streamer = ChunkStreamer::new("green hills");
        let mut resident = BTreeSet::new();
        let mut max_resident = 0;

        for step in 0..24 {
            let x = step as f32 * CHUNK_SIZE;
            streamer.update_view(x, 0.0);
            let deadline = Instant::now() + Duration::from_secs(30);
            loop {
                for event in streamer.poll() {
                    match event {
                        StreamEvent::Loaded(key, _) => {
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
}
