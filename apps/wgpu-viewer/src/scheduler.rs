//! The generation job queue between `worldgen-runtime` and the workers that
//! execute its requests (#37).
//!
//! The runtime decides what is wanted, at which priority, and what is
//! obsolete. This queue only holds that decision for the workers: it hands
//! the highest-priority pending job to the next idle worker, drops pending
//! jobs the runtime cancels, and flags running ones so a cancellable job
//! (the valley's detail meshes) stops at its next row. The threaded
//! [`crate::streaming::ChunkStreamer`] and the deterministic
//! [`crate::pool_model`] share it, so the model schedules exactly as the
//! viewer does.

use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use serde::Serialize;
use worldgen_runtime::{ChunkKey, PlannedChunk, StreamingPlan, StreamingProfile, WorldRuntime};

/// How the pool treats work (#37).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PoolPolicy {
    /// Running jobs the runtime cancels stop at their next row instead of
    /// running to the end.
    pub stop_obsolete: bool,
    /// The runtime puts chunks with nothing to show (or that need collision)
    /// before visual promotions.
    pub urgent_first: bool,
    /// Profiles that ask for coarse previews (#38) get them; off disables
    /// them for comparisons.
    pub previews: bool,
    /// Fill the next ring without activating its instances (#246).
    pub prefetch: bool,
}

impl PoolPolicy {
    pub const CURRENT: Self = Self {
        stop_obsolete: true,
        urgent_first: true,
        previews: true,
        prefetch: true,
    };
    /// The pool before #37, for comparisons.
    pub const BEFORE: Self = Self {
        stop_obsolete: false,
        urgent_first: false,
        previews: false,
        prefetch: false,
    };

    pub fn name(self) -> String {
        let parts: Vec<_> = [
            (self.stop_obsolete, "stop obsolete"),
            (self.urgent_first, "urgent first"),
            (self.previews, "previews"),
            (self.prefetch, "boundary prefetch"),
        ]
        .into_iter()
        .filter_map(|(on, name)| on.then_some(name))
        .collect();
        if parts.is_empty() {
            "before".to_owned()
        } else {
            parts.join(" + ")
        }
    }

    /// The runtime that plans for this policy.
    pub fn runtime(self, mut profile: StreamingProfile) -> WorldRuntime {
        profile.previews &= self.previews;
        let runtime = WorldRuntime::with_profile(profile);
        let runtime = if self.prefetch {
            runtime.with_boundary_prefetch()
        } else {
            runtime
        };
        if self.urgent_first {
            runtime
        } else {
            runtime.with_distance_only_priority()
        }
    }
}

/// A requested chunk, stamped with the runtime revision and the time `T` it
/// was requested (an `Instant` in the viewer, a frame in the model).
#[derive(Debug, Clone)]
pub struct Job<T> {
    pub planned: PlannedChunk,
    pub revision: u32,
    pub requested: T,
}

/// A job handed to a worker, with the flag the queue raises when the runtime
/// no longer wants it.
#[derive(Debug)]
pub struct Assignment<T> {
    pub id: u64,
    pub job: Job<T>,
    pub cancelled: Arc<AtomicBool>,
}

/// Lifetime counters of the queue and of the results it fed back.
#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PoolCounters {
    /// Jobs the runtime requested.
    pub requested: u64,
    /// Pending jobs dropped before any worker started them.
    pub cancelled_pending: u64,
    /// Running jobs flagged as obsolete.
    pub cancelled_running: u64,
    /// Flagged jobs that stopped early, and the worker time they had used.
    pub aborted: u64,
    pub aborted_ms: f64,
    /// Jobs that ran to the end.
    pub completed: u64,
    /// Completed jobs the runtime rejected as obsolete, and their worker
    /// time: work that was wasted.
    pub stale: u64,
    pub stale_ms: f64,
    /// Completed jobs the runtime accepted, and their worker time.
    pub accepted: u64,
    pub accepted_ms: f64,
}

#[derive(Debug)]
struct Running {
    key: ChunkKey,
    cancelled: Arc<AtomicBool>,
}

#[derive(Debug)]
pub struct JobQueue<T> {
    pending: BTreeMap<ChunkKey, Job<T>>,
    running: BTreeMap<u64, Running>,
    next_id: u64,
    /// Whether running jobs are flagged when cancelled. Off reproduces the
    /// queue before #37, which let obsolete work run to the end.
    cancel_running: bool,
    pub counters: PoolCounters,
}

impl<T: Copy> JobQueue<T> {
    pub fn new(cancel_running: bool) -> Self {
        Self {
            pending: BTreeMap::new(),
            running: BTreeMap::new(),
            next_id: 0,
            cancel_running,
            counters: PoolCounters::default(),
        }
    }

    /// Applies a runtime plan: cancels obsolete work, updates priorities and
    /// queues the new requests.
    pub fn apply(&mut self, plan: &StreamingPlan, now: T) {
        for key in &plan.cancel {
            self.cancel(*key);
        }
        for update in &plan.reprioritize {
            if let Some(job) = self.pending.get_mut(&update.key) {
                job.planned.priority = update.priority;
            }
        }
        self.enqueue(&plan.requests, plan.revision, now);
    }

    pub fn enqueue(&mut self, requests: &[PlannedChunk], revision: u32, now: T) {
        for planned in requests {
            self.counters.requested += 1;
            self.pending.insert(
                planned.key,
                Job {
                    planned: planned.clone(),
                    revision,
                    requested: now,
                },
            );
        }
    }

    fn cancel(&mut self, key: ChunkKey) {
        if self.pending.remove(&key).is_some() {
            self.counters.cancelled_pending += 1;
            return;
        }
        if !self.cancel_running {
            return;
        }
        for running in self.running.values() {
            if running.key == key && !running.cancelled.swap(true, Ordering::Relaxed) {
                self.counters.cancelled_running += 1;
            }
        }
    }

    /// The most urgent pending job (lowest priority value, then key), now
    /// running.
    pub fn take_next(&mut self) -> Option<Assignment<T>> {
        let key = self
            .pending
            .values()
            .min_by(|left, right| {
                left.planned
                    .priority
                    .total_cmp(&right.planned.priority)
                    .then_with(|| left.planned.key.cmp(&right.planned.key))
            })?
            .planned
            .key;
        let job = self.pending.remove(&key).expect("job exists");
        let id = self.next_id;
        self.next_id += 1;
        let cancelled = Arc::new(AtomicBool::new(false));
        self.running.insert(
            id,
            Running {
                key,
                cancelled: Arc::clone(&cancelled),
            },
        );
        Some(Assignment { id, job, cancelled })
    }

    /// Records that assignment `id` stopped after `ms` of worker time,
    /// complete or aborted.
    pub fn finish(&mut self, id: u64, completed: bool, ms: f64) {
        self.running.remove(&id);
        if completed {
            self.counters.completed += 1;
        } else {
            self.counters.aborted += 1;
            self.counters.aborted_ms += ms;
        }
    }

    /// Records the runtime's verdict on a completed job.
    pub fn record_completion(&mut self, accepted: bool, ms: f64) {
        if accepted {
            self.counters.accepted += 1;
            self.counters.accepted_ms += ms;
        } else {
            self.counters.stale += 1;
            self.counters.stale_ms += ms;
        }
    }

    pub fn pending(&self) -> usize {
        self.pending.len()
    }

    pub fn running(&self) -> usize {
        self.running.len()
    }

    pub fn clear(&mut self) {
        self.pending.clear();
        for running in self.running.values() {
            running.cancelled.store(true, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use worldgen_core::{ChunkConfig, ChunkCoord};
    use worldgen_runtime::{PriorityUpdate, RuntimeDiagnostics};

    use super::*;

    fn planned(x: i32, priority: f32) -> PlannedChunk {
        PlannedChunk {
            key: ChunkKey::new(x, 0, 8),
            coord: ChunkCoord::new(x, 0),
            config: ChunkConfig::new(64.0, 8).unwrap(),
            lod: 0,
            collision: false,
            distance: x.unsigned_abs(),
            priority,
            fallback: None,
        }
    }

    fn plan(
        requests: Vec<PlannedChunk>,
        reprioritize: Vec<PriorityUpdate>,
        cancel: Vec<ChunkKey>,
    ) -> StreamingPlan {
        StreamingPlan {
            changed: true,
            revision: 0,
            center: ChunkCoord::ORIGIN,
            desired: Vec::new(),
            requests,
            reprioritize,
            cancel,
            diagnostics: RuntimeDiagnostics {
                desired_chunks: 0,
                cached_chunks: 0,
                in_flight_chunks: 0,
                fallback_chunks: 0,
                missing_chunks: 0,
                preview_chunks: 0,
            },
        }
    }

    #[test]
    fn workers_take_the_most_urgent_job_and_reprioritized_jobs_move() {
        let mut queue = JobQueue::new(true);
        queue.apply(
            &plan(
                vec![planned(1, 1.0), planned(2, 2.0), planned(3, 3.0)],
                vec![],
                vec![],
            ),
            0u32,
        );
        assert_eq!(queue.take_next().unwrap().job.planned.key.x, 1);
        queue.apply(
            &plan(
                vec![],
                vec![PriorityUpdate {
                    key: ChunkKey::new(3, 0, 8),
                    priority: 0.5,
                }],
                vec![],
            ),
            1,
        );
        assert_eq!(queue.take_next().unwrap().job.planned.key.x, 3);
        assert_eq!((queue.pending(), queue.running()), (1, 2));
    }

    #[test]
    fn cancelling_drops_pending_jobs_and_flags_running_ones() {
        for cancel_running in [true, false] {
            let mut queue = JobQueue::new(cancel_running);
            queue.enqueue(&[planned(1, 1.0), planned(2, 2.0)], 0, 0u32);
            let running = queue.take_next().unwrap();
            queue.apply(
                &plan(
                    vec![],
                    vec![],
                    vec![ChunkKey::new(1, 0, 8), ChunkKey::new(2, 0, 8)],
                ),
                1,
            );
            assert_eq!(queue.pending(), 0);
            assert_eq!(queue.counters.cancelled_pending, 1);
            assert_eq!(
                running.cancelled.load(Ordering::Relaxed),
                cancel_running,
                "cancel running: {cancel_running}"
            );
            assert_eq!(queue.counters.cancelled_running, u64::from(cancel_running));
            queue.finish(running.id, !cancel_running, 5.0);
            assert_eq!(queue.running(), 0);
        }
    }
}
