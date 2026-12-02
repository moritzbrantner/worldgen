use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    error::Error,
    fmt,
};

use serde::Serialize;
use worldgen_core::{Bounds, ChunkConfig, ChunkCoord};

pub const CHUNK_SIZE: f32 = 64.0;
pub const ACTIVE_RADIUS: i32 = 3;
pub const CACHE_LIMIT: usize = 96;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChunkKey {
    pub x: i32,
    pub z: i32,
    pub resolution: u32,
}

impl ChunkKey {
    pub const fn new(x: i32, z: i32, resolution: u32) -> Self {
        Self { x, z, resolution }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannedChunk {
    pub key: ChunkKey,
    pub coord: ChunkCoord,
    pub config: ChunkConfig,
    pub lod: u8,
    pub collision: bool,
    pub distance: u32,
    pub priority: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PriorityUpdate {
    pub key: ChunkKey,
    pub priority: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeDiagnostics {
    pub desired_chunks: usize,
    pub cached_chunks: usize,
    pub in_flight_chunks: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamingPlan {
    pub changed: bool,
    pub revision: u32,
    pub center: ChunkCoord,
    pub desired: Vec<PlannedChunk>,
    pub requests: Vec<PlannedChunk>,
    pub reprioritize: Vec<PriorityUpdate>,
    pub cancel: Vec<ChunkKey>,
    pub diagnostics: RuntimeDiagnostics,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorldReset {
    pub revision: u32,
    pub evict: Vec<ChunkKey>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChunkCompletion {
    pub accepted: bool,
    pub evict: Vec<ChunkKey>,
    pub diagnostics: RuntimeDiagnostics,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeError {
    InvalidPosition,
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPosition => formatter.write_str("streaming position must be finite"),
        }
    }
}

impl Error for RuntimeError {}

#[derive(Debug, Default)]
pub struct WorldRuntime {
    revision: u32,
    last_position: Option<[f32; 2]>,
    center: Option<ChunkCoord>,
    desired: BTreeMap<ChunkKey, PlannedChunk>,
    in_flight: BTreeMap<ChunkKey, f32>,
    cached: BTreeSet<ChunkKey>,
    cache_order: VecDeque<ChunkKey>,
}

impl WorldRuntime {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset_world(&mut self) -> WorldReset {
        self.revision = self.revision.wrapping_add(1).max(1);
        let evict = self.cached.iter().copied().collect();
        self.last_position = None;
        self.center = None;
        self.desired.clear();
        self.in_flight.clear();
        self.cached.clear();
        self.cache_order.clear();
        WorldReset {
            revision: self.revision,
            evict,
        }
    }

    /// Scoped regeneration: drops every cached chunk touching one of `areas`
    /// (half-open world-space bounds, edges included) and starts a new
    /// revision, so work generated before the change is never accepted. Every
    /// other cached chunk is kept; the next [`Self::plan_view`] requests the
    /// dropped and the interrupted chunks again.
    pub fn invalidate(&mut self, areas: &[Bounds]) -> WorldReset {
        self.revision = self.revision.wrapping_add(1).max(1);
        let evict: Vec<ChunkKey> = self
            .cached
            .iter()
            .copied()
            .filter(|key| areas.iter().any(|area| chunk_touches(*key, *area)))
            .collect();
        for key in &evict {
            self.cached.remove(key);
        }
        self.cache_order.retain(|key| self.cached.contains(key));
        self.in_flight.clear();
        self.center = None;
        WorldReset {
            revision: self.revision,
            evict,
        }
    }

    pub fn plan_view(&mut self, x: f32, z: f32) -> Result<StreamingPlan, RuntimeError> {
        if !x.is_finite() || !z.is_finite() {
            return Err(RuntimeError::InvalidPosition);
        }

        let previous = self.last_position.replace([x, z]).unwrap_or([x, z]);
        let movement_x = x - previous[0];
        let movement_z = z - previous[1];
        let movement_length = movement_x.hypot(movement_z);
        let direction = if movement_length > 0.0 {
            [movement_x / movement_length, movement_z / movement_length]
        } else {
            [0.0, 0.0]
        };

        let center = chunk_coord_for_position(x, z);
        if self.center == Some(center) {
            return Ok(StreamingPlan {
                changed: false,
                revision: self.revision,
                center,
                desired: Vec::new(),
                requests: Vec::new(),
                reprioritize: Vec::new(),
                cancel: Vec::new(),
                diagnostics: self.diagnostics(),
            });
        }

        let next_desired = desired_chunks(center, direction);
        let mut cancel = Vec::new();
        let mut reprioritize = Vec::new();

        let in_flight_keys: Vec<_> = self.in_flight.keys().copied().collect();
        for key in in_flight_keys {
            match next_desired.get(&key) {
                Some(next) => {
                    let previous_priority = self.in_flight[&key];
                    if previous_priority.to_bits() != next.priority.to_bits() {
                        self.in_flight.insert(key, next.priority);
                        reprioritize.push(PriorityUpdate {
                            key,
                            priority: next.priority,
                        });
                    }
                }
                None => {
                    self.in_flight.remove(&key);
                    cancel.push(key);
                }
            }
        }

        for key in next_desired.keys().copied() {
            if self.cached.contains(&key) {
                self.touch_cached(key);
            }
        }

        let mut requests = Vec::new();
        for desired in next_desired.values() {
            if !self.cached.contains(&desired.key) && !self.in_flight.contains_key(&desired.key) {
                self.in_flight.insert(desired.key, desired.priority);
                requests.push(desired.clone());
            }
        }
        requests.sort_by(|left, right| {
            left.priority
                .total_cmp(&right.priority)
                .then_with(|| left.key.cmp(&right.key))
        });
        reprioritize.sort_by(|left, right| left.key.cmp(&right.key));
        cancel.sort();

        self.center = Some(center);
        self.desired = next_desired;

        Ok(StreamingPlan {
            changed: true,
            revision: self.revision,
            center,
            desired: self.desired.values().cloned().collect(),
            requests,
            reprioritize,
            cancel,
            diagnostics: self.diagnostics(),
        })
    }

    pub fn complete_chunk(&mut self, key: ChunkKey, revision: u32) -> ChunkCompletion {
        if revision != self.revision {
            return ChunkCompletion {
                accepted: false,
                evict: Vec::new(),
                diagnostics: self.diagnostics(),
            };
        }

        self.in_flight.remove(&key);
        if !self.desired.contains_key(&key) {
            return ChunkCompletion {
                accepted: false,
                evict: Vec::new(),
                diagnostics: self.diagnostics(),
            };
        }

        if self.cached.insert(key) {
            self.cache_order.push_back(key);
        } else {
            self.touch_cached(key);
        }
        let evict = self.evict_over_budget();

        ChunkCompletion {
            accepted: true,
            evict,
            diagnostics: self.diagnostics(),
        }
    }

    pub fn fail_chunk(&mut self, key: ChunkKey, revision: u32) -> bool {
        revision == self.revision && self.in_flight.remove(&key).is_some()
    }

    fn diagnostics(&self) -> RuntimeDiagnostics {
        RuntimeDiagnostics {
            desired_chunks: self.desired.len(),
            cached_chunks: self.cached.len(),
            in_flight_chunks: self.in_flight.len(),
        }
    }

    fn touch_cached(&mut self, key: ChunkKey) {
        if let Some(index) = self
            .cache_order
            .iter()
            .position(|candidate| *candidate == key)
        {
            self.cache_order.remove(index);
        }
        self.cache_order.push_back(key);
    }

    fn evict_over_budget(&mut self) -> Vec<ChunkKey> {
        let mut evicted = Vec::new();
        while self.cached.len() > CACHE_LIMIT {
            let attempts = self.cache_order.len();
            let mut removed = false;
            for _ in 0..attempts {
                let Some(candidate) = self.cache_order.pop_front() else {
                    break;
                };
                if self.desired.contains_key(&candidate) {
                    self.cache_order.push_back(candidate);
                    continue;
                }
                if self.cached.remove(&candidate) {
                    evicted.push(candidate);
                    removed = true;
                    break;
                }
            }
            if !removed {
                break;
            }
        }
        evicted
    }
}

/// Whether the chunk's closed square (vertices on its edges included) meets `area`.
fn chunk_touches(key: ChunkKey, area: Bounds) -> bool {
    let half = f64::from(CHUNK_SIZE) / 2.0;
    let [x, z] = [key.x, key.z].map(|coord| f64::from(coord) * f64::from(CHUNK_SIZE));
    f64::from(area.min[0]) <= x + half
        && x - half <= f64::from(area.max[0])
        && f64::from(area.min[1]) <= z + half
        && z - half <= f64::from(area.max[1])
}

fn chunk_coord_for_position(x: f32, z: f32) -> ChunkCoord {
    ChunkCoord::new(
        ((x + CHUNK_SIZE / 2.0) / CHUNK_SIZE).floor() as i32,
        ((z + CHUNK_SIZE / 2.0) / CHUNK_SIZE).floor() as i32,
    )
}

fn desired_chunks(center: ChunkCoord, direction: [f32; 2]) -> BTreeMap<ChunkKey, PlannedChunk> {
    let mut desired = BTreeMap::new();
    let min_x = center.x.saturating_sub(ACTIVE_RADIUS);
    let max_x = center.x.saturating_add(ACTIVE_RADIUS);
    let min_z = center.z.saturating_sub(ACTIVE_RADIUS);
    let max_z = center.z.saturating_add(ACTIVE_RADIUS);

    for z in min_z..=max_z {
        for x in min_x..=max_x {
            let distance = x.abs_diff(center.x).max(z.abs_diff(center.z));
            let (lod, resolution, collision) = lod_for_distance(distance);
            let key = ChunkKey::new(x, z, resolution);
            let projection =
                (x - center.x) as f32 * direction[0] + (z - center.z) as f32 * direction[1];
            desired.insert(
                key,
                PlannedChunk {
                    key,
                    coord: ChunkCoord::new(x, z),
                    config: ChunkConfig {
                        size: CHUNK_SIZE,
                        resolution,
                    },
                    lod,
                    collision,
                    distance,
                    priority: distance as f32 - projection * 0.25,
                },
            );
        }
    }

    desired
}

fn lod_for_distance(distance: u32) -> (u8, u32, bool) {
    match distance {
        0 | 1 => (0, 32, true),
        2 => (1, 16, false),
        _ => (2, 8, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn origin_key() -> ChunkKey {
        ChunkKey::new(0, 0, 32)
    }

    #[test]
    fn initial_plan_matches_the_existing_streaming_budget() {
        let mut runtime = WorldRuntime::new();
        runtime.reset_world();
        let plan = runtime.plan_view(0.0, 0.0).unwrap();

        assert!(plan.changed);
        assert_eq!(plan.desired.len(), 49);
        assert_eq!(plan.requests.len(), 49);
        assert_eq!(
            plan.desired.iter().filter(|chunk| chunk.collision).count(),
            9
        );
        assert_eq!(plan.diagnostics.in_flight_chunks, 49);
    }

    #[test]
    fn moving_one_chunk_retains_and_reprioritizes_shared_in_flight_work() {
        let mut runtime = WorldRuntime::new();
        runtime.reset_world();
        let first = runtime.plan_view(0.0, 0.0).unwrap();
        assert!(
            first
                .requests
                .iter()
                .any(|request| request.key == origin_key())
        );

        let second = runtime.plan_view(64.0, 0.0).unwrap();

        assert!(second.changed);
        assert!(!second.cancel.contains(&origin_key()));
        assert!(
            !second
                .requests
                .iter()
                .any(|request| request.key == origin_key())
        );
        assert!(
            second
                .reprioritize
                .iter()
                .any(|update| update.key == origin_key())
        );
        assert!(
            second
                .requests
                .iter()
                .any(|request| request.coord == ChunkCoord::new(4, 0))
        );
    }

    #[test]
    fn same_player_chunk_does_not_restart_the_plan() {
        let mut runtime = WorldRuntime::new();
        runtime.reset_world();
        runtime.plan_view(0.0, 0.0).unwrap();

        let unchanged = runtime.plan_view(10.0, 4.0).unwrap();

        assert!(!unchanged.changed);
        assert!(unchanged.requests.is_empty());
        assert!(unchanged.cancel.is_empty());
    }

    #[test]
    fn obsolete_same_world_completion_is_rejected() {
        let mut runtime = WorldRuntime::new();
        let revision = runtime.reset_world().revision;
        let first = runtime.plan_view(0.0, 0.0).unwrap();
        let obsolete = first
            .requests
            .iter()
            .find(|request| request.coord.x == -3)
            .unwrap()
            .key;

        let moved = runtime.plan_view(64.0, 0.0).unwrap();
        assert!(moved.cancel.contains(&obsolete));

        let completion = runtime.complete_chunk(obsolete, revision);
        assert!(!completion.accepted);
    }

    #[test]
    fn world_revision_rejects_old_world_work() {
        let mut runtime = WorldRuntime::new();
        let old_revision = runtime.reset_world().revision;
        let first = runtime.plan_view(0.0, 0.0).unwrap();
        let key = first.requests[0].key;

        let new_revision = runtime.reset_world().revision;
        assert!(new_revision > old_revision);

        let completion = runtime.complete_chunk(key, old_revision);
        assert!(!completion.accepted);
        assert_eq!(completion.diagnostics.cached_chunks, 0);
        assert_eq!(completion.diagnostics.in_flight_chunks, 0);
    }

    #[test]
    fn invalidation_drops_only_chunks_touching_the_areas() {
        let mut runtime = WorldRuntime::new();
        let revision = runtime.reset_world().revision;
        let first = runtime.plan_view(0.0, 0.0).unwrap();
        for request in &first.requests {
            assert!(runtime.complete_chunk(request.key, revision).accepted);
        }
        // Chunk 2 spans x 96..160; an area ending exactly at its edge touches it.
        let reset = runtime.invalidate(&[Bounds::new([150, -1000], [160, 1000])]);
        assert!(reset.revision > revision);
        assert_eq!(reset.evict.len(), 14);
        assert!(reset.evict.iter().all(|key| key.x == 2 || key.x == 3));

        let replanned = runtime.plan_view(0.0, 0.0).unwrap();
        assert!(replanned.changed);
        let mut requested: Vec<_> = replanned.requests.iter().map(|plan| plan.key).collect();
        requested.sort();
        let mut evicted = reset.evict.clone();
        evicted.sort();
        assert_eq!(requested, evicted);
        // Work of the previous revision is never accepted.
        assert!(!runtime.complete_chunk(evicted[0], revision).accepted);
        assert!(runtime.complete_chunk(evicted[0], reset.revision).accepted);
    }

    #[test]
    fn cache_remains_bounded_during_long_traversal() {
        let mut runtime = WorldRuntime::new();
        let revision = runtime.reset_world().revision;
        let mut saw_eviction = false;

        for step in 0..12 {
            let plan = runtime.plan_view(step as f32 * CHUNK_SIZE, 0.0).unwrap();
            for request in plan.requests {
                let completion = runtime.complete_chunk(request.key, revision);
                saw_eviction |= !completion.evict.is_empty();
                assert!(completion.diagnostics.cached_chunks <= CACHE_LIMIT);
            }
        }

        assert!(saw_eviction);
        assert!(runtime.cached.len() <= CACHE_LIMIT);
    }
}
