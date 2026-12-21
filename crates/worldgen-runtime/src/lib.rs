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
/// How far the world's streaming ring reaches from the camera: its active
/// radius and one and a half chunks.
pub const WORLD_FAR: f32 = (ACTIVE_RADIUS as f32 + 1.5) * CHUNK_SIZE;

/// The simplified far terrain beyond the streamed chunks (#150,
/// `worldgen_core::FarTerrain`): six levels from 32 m to 1 km steps, the
/// finest reaching 320 m from the centre chunk (past the ring's corners), the
/// coarsest [`WORLD_HORIZON`]. About 4 500 triangles.
pub const FAR_RING: worldgen_core::FarRing = worldgen_core::FarRing {
    base_step: 32,
    base_half: 320,
    levels: 6,
};

/// How far the world is drawn: the far ring's reach (10.24 km). The outdoor
/// light's edge fade (#128, `worldgen-light`) in every viewer ends here.
pub const WORLD_HORIZON: f32 = (FAR_RING.base_half << (FAR_RING.levels - 1)) as f32;

/// One distance band of a [`StreamingProfile`]: chunks at most `max_distance`
/// chunks (Chebyshev) from the centre are planned at `resolution`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LodBand {
    pub max_distance: u32,
    pub resolution: u32,
    pub collision: bool,
}

/// The ring, LOD bands and cache budget the runtime plans with. The default
/// is the world's streaming budget ([`CHUNK_SIZE`], [`ACTIVE_RADIUS`],
/// [`CACHE_LIMIT`]); other consumers (the geological valley's detail
/// meshes, #76) choose their own chunk size and resolutions but keep this
/// runtime as their one LOD authority. Bands are ordered by distance; a chunk
/// beyond the last band's `max_distance` takes the last band.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamingProfile {
    pub chunk_size: f32,
    pub active_radius: i32,
    pub cache_limit: usize,
    pub bands: [LodBand; 3],
    /// Visual-continuity stage (#38): a desired chunk with nothing cached to
    /// show first gets a preview at the last band's (coarsest) resolution,
    /// ahead of every full request, which then serves as its fallback.
    pub previews: bool,
}

impl StreamingProfile {
    pub const WORLD: Self = Self {
        chunk_size: CHUNK_SIZE,
        active_radius: ACTIVE_RADIUS,
        cache_limit: CACHE_LIMIT,
        bands: [
            LodBand {
                max_distance: 1,
                resolution: 32,
                collision: true,
            },
            LodBand {
                max_distance: 2,
                resolution: 16,
                collision: false,
            },
            LodBand {
                max_distance: u32::MAX,
                resolution: 8,
                collision: false,
            },
        ],
        previews: false,
    };

    /// The texel, metres, of the object-space normal map a chunk planned at
    /// `resolution` bakes (#158): every band coarser than the finest keeps the
    /// shading of the source heights at [`worldgen_core::CHUNK_NORMAL_TEXEL`];
    /// the finest draws its own vertices' normals.
    pub fn normal_texel(&self, resolution: u32) -> Option<f32> {
        (resolution < self.bands[0].resolution).then_some(worldgen_core::CHUNK_NORMAL_TEXEL)
    }

    /// The same ring with every band at the finest band's resolution: the image reference
    /// the coarser levels are measured against (#158).
    pub fn finest(mut self) -> Self {
        let resolution = self.bands[0].resolution;
        for band in &mut self.bands {
            band.resolution = resolution;
        }
        self
    }

    fn band(&self, distance: u32) -> (u8, LodBand) {
        self.bands
            .iter()
            .enumerate()
            .find(|(_, band)| distance <= band.max_distance)
            .map_or((2, self.bands[2]), |(lod, band)| (lod as u8, *band))
    }
}

impl Default for StreamingProfile {
    fn default() -> Self {
        Self::WORLD
    }
}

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
    /// Cached key of another LOD for the same chunk that applications should
    /// keep displaying until `key` completes. The runtime does not evict it
    /// while it is needed. `None` when `key` itself is cached or no other LOD
    /// is available.
    pub fallback: Option<ChunkKey>,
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
    /// Desired chunks currently shown through a different cached LOD while the
    /// requested LOD is pending.
    pub fallback_chunks: usize,
    /// Desired chunks with no cached LOD at all.
    pub missing_chunks: usize,
    /// Preview requests (#38) the runtime still waits for.
    pub preview_chunks: usize,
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
    /// Accepted outside the active ring. Store the snapshot without drawing or integrating it.
    pub cache_only: bool,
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
    /// Coarse previews (#38) of desired chunks that have nothing to show.
    previews: BTreeMap<ChunkKey, PlannedChunk>,
    prefetch: bool,
    /// Next boundary's snapshots. Membership changes even while a request is running.
    warming: BTreeSet<ChunkKey>,
    in_flight: BTreeMap<ChunkKey, f32>,
    cached: BTreeSet<ChunkKey>,
    cache_order: VecDeque<ChunkKey>,
    profile: StreamingProfile,
    /// Orders requests by distance alone, as before #37.
    distance_only: bool,
}

impl WorldRuntime {
    pub fn new() -> Self {
        Self::default()
    }

    /// A runtime planning with `profile` instead of the world's default budget.
    pub fn with_profile(profile: StreamingProfile) -> Self {
        Self {
            profile,
            ..Self::default()
        }
    }

    /// Warm one outer ring at the active edge's LOD. Opt in only when the consumer
    /// honors cache-only completions. A smaller cache keeps the normal active plan.
    pub fn with_boundary_prefetch(mut self) -> Self {
        let side = (self.profile.active_radius as usize)
            .saturating_mul(2)
            .saturating_add(3);
        let (_, edge) = self.profile.band(self.profile.active_radius as u32);
        self.prefetch = !edge.collision && side.saturating_mul(side) <= self.profile.cache_limit;
        self
    }

    /// Orders requests by distance and heading alone, without putting chunks
    /// that have nothing to show first: the ordering before #37, kept for
    /// comparisons.
    pub fn with_distance_only_priority(mut self) -> Self {
        self.distance_only = true;
        self
    }

    pub fn profile(&self) -> StreamingProfile {
        self.profile
    }

    pub fn reset_world(&mut self) -> WorldReset {
        self.revision = self.revision.wrapping_add(1).max(1);
        let evict = self.cached.iter().copied().collect();
        self.last_position = None;
        self.center = None;
        self.desired.clear();
        self.previews.clear();
        self.warming.clear();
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
            .filter(|key| {
                areas
                    .iter()
                    .any(|area| chunk_touches(*key, *area, self.profile.chunk_size))
            })
            .collect();
        for key in &evict {
            self.cached.remove(key);
        }
        self.cache_order.retain(|key| self.cached.contains(key));
        self.in_flight.clear();
        self.previews.clear();
        self.warming.clear();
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
        // The difference between two finite f32 positions can exceed f32::MAX.
        let movement_x = f64::from(x) - f64::from(previous[0]);
        let movement_z = f64::from(z) - f64::from(previous[1]);
        let movement_length = movement_x.hypot(movement_z);
        let direction = if movement_length > 0.0 {
            [
                (movement_x / movement_length) as f32,
                (movement_z / movement_length) as f32,
            ]
        } else {
            [0.0, 0.0]
        };

        let center = chunk_coord_for_position(x, z, self.profile.chunk_size);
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

        let radius = self.profile.active_radius;
        let mut next_desired = planned_chunks(
            center,
            direction,
            &self.profile,
            radius + i32::from(self.prefetch),
        );
        let next_warming: BTreeMap<_, _> = next_desired
            .extract_if(.., |_, chunk| chunk.distance > radius as u32)
            .collect();
        // Urgent first (#37): a chunk with no cached LOD to show, or one whose
        // LOD carries collision, outranks every visual promotion that already
        // has a fallback on screen; distance and heading order each group.
        let urgent_offset = 2.0 * (self.profile.active_radius as f32 + 1.0);
        for planned in next_desired.values_mut() {
            planned.fallback = self.fallback_for(planned.key);
            let urgent = !self.cached.contains(&planned.key)
                && (planned.fallback.is_none() || planned.collision);
            if urgent && !self.distance_only {
                planned.priority -= urgent_offset;
            }
        }
        let next_previews = self.previews_for(&mut next_desired, urgent_offset);
        let mut cancel = Vec::new();
        let mut reprioritize = Vec::new();

        let in_flight_keys: Vec<_> = self.in_flight.keys().copied().collect();
        for key in in_flight_keys {
            match next_desired
                .get(&key)
                .or_else(|| next_previews.get(&key))
                .or_else(|| next_warming.get(&key))
            {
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
        for desired in next_desired
            .values()
            .chain(next_previews.values())
            .chain(next_warming.values())
        {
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
        reprioritize.sort_by_key(|update| update.key);
        cancel.sort();

        self.center = Some(center);
        self.desired = next_desired;
        self.previews = next_previews;
        self.warming = next_warming.into_keys().collect();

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
                cache_only: false,
                evict: Vec::new(),
                diagnostics: self.diagnostics(),
            };
        }

        self.in_flight.remove(&key);
        let cache_only = self.warming.contains(&key);
        if !cache_only && !self.desired.contains_key(&key) && !self.previews.contains_key(&key) {
            return ChunkCompletion {
                accepted: false,
                cache_only: false,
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
            cache_only,
            evict,
            diagnostics: self.diagnostics(),
        }
    }

    pub fn fail_chunk(&mut self, key: ChunkKey, revision: u32) -> bool {
        revision == self.revision && self.in_flight.remove(&key).is_some()
    }

    fn diagnostics(&self) -> RuntimeDiagnostics {
        let mut fallback_chunks = 0;
        let mut missing_chunks = 0;
        for key in self.desired.keys() {
            if self.cached.contains(key) {
                continue;
            }
            if self.fallback_for(*key).is_some() {
                fallback_chunks += 1;
            } else {
                missing_chunks += 1;
            }
        }
        RuntimeDiagnostics {
            desired_chunks: self.desired.len(),
            cached_chunks: self.cached.len(),
            in_flight_chunks: self.in_flight.len(),
            fallback_chunks,
            missing_chunks,
            preview_chunks: self
                .previews
                .keys()
                .filter(|key| self.in_flight.contains_key(key))
                .count(),
        }
    }

    /// Coarse previews (#38) for the desired chunks that have nothing to show:
    /// the last band's resolution, ahead of every full request. None when the
    /// profile has no previews or the chunk already is at that resolution. A
    /// chunk with a preview gives up its own urgency (unless it carries
    /// collision): the preview will be on screen first.
    fn previews_for(
        &self,
        desired: &mut BTreeMap<ChunkKey, PlannedChunk>,
        urgent_offset: f32,
    ) -> BTreeMap<ChunkKey, PlannedChunk> {
        let mut previews = BTreeMap::new();
        if !self.profile.previews {
            return previews;
        }
        let coarsest = self.profile.bands.len() - 1;
        let resolution = self.profile.bands[coarsest].resolution;
        for planned in desired.values_mut() {
            if planned.fallback.is_some()
                || planned.key.resolution == resolution
                || self.cached.contains(&planned.key)
            {
                continue;
            }
            let key = ChunkKey::new(planned.key.x, planned.key.z, resolution);
            previews.insert(
                key,
                PlannedChunk {
                    key,
                    config: ChunkConfig {
                        size: self.profile.chunk_size,
                        resolution,
                    },
                    lod: coarsest as u8,
                    collision: false,
                    priority: planned.priority - urgent_offset,
                    ..planned.clone()
                },
            );
            if !planned.collision && !self.distance_only {
                planned.priority += urgent_offset;
            }
        }
        previews
    }

    /// The highest-resolution cached LOD of `key`'s chunk, if `key` itself is
    /// not cached.
    fn fallback_for(&self, key: ChunkKey) -> Option<ChunkKey> {
        if self.cached.contains(&key) {
            return None;
        }
        self.cached
            .range(ChunkKey::new(key.x, key.z, 0)..=ChunkKey::new(key.x, key.z, u32::MAX))
            .next_back()
            .copied()
    }

    /// Whether `candidate` is the fallback currently shown for a pending
    /// desired chunk.
    fn is_needed_fallback(&self, candidate: ChunkKey) -> bool {
        self.desired
            .range(
                ChunkKey::new(candidate.x, candidate.z, 0)
                    ..=ChunkKey::new(candidate.x, candidate.z, u32::MAX),
            )
            .any(|(key, _)| self.fallback_for(*key) == Some(candidate))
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
        while self.cached.len() > self.profile.cache_limit {
            let attempts = self.cache_order.len();
            let mut removed = false;
            for _ in 0..attempts {
                let Some(candidate) = self.cache_order.pop_front() else {
                    break;
                };
                if self.desired.contains_key(&candidate)
                    || self.warming.contains(&candidate)
                    || self.is_needed_fallback(candidate)
                {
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
fn chunk_touches(key: ChunkKey, area: Bounds, chunk_size: f32) -> bool {
    let half = f64::from(chunk_size) / 2.0;
    let [x, z] = [key.x, key.z].map(|coord| f64::from(coord) * f64::from(chunk_size));
    f64::from(area.min[0]) <= x + half
        && x - half <= f64::from(area.max[0])
        && f64::from(area.min[1]) <= z + half
        && z - half <= f64::from(area.max[1])
}

fn chunk_coord_for_position(x: f32, z: f32, chunk_size: f32) -> ChunkCoord {
    ChunkCoord::new(
        ChunkCoord::axis_index(x, chunk_size),
        ChunkCoord::axis_index(z, chunk_size),
    )
}

fn planned_chunks(
    center: ChunkCoord,
    direction: [f32; 2],
    profile: &StreamingProfile,
    radius: i32,
) -> BTreeMap<ChunkKey, PlannedChunk> {
    let mut desired = BTreeMap::new();
    let min_x = center.x.saturating_sub(radius);
    let max_x = center.x.saturating_add(radius);
    let min_z = center.z.saturating_sub(radius);
    let max_z = center.z.saturating_add(radius);

    for z in min_z..=max_z {
        for x in min_x..=max_x {
            let distance = x.abs_diff(center.x).max(z.abs_diff(center.z));
            let edge = profile.active_radius as u32;
            let (lod, band) = profile.band(distance.min(edge));
            // Even the front of the warm ring waits behind every active request.
            let delay = if distance > edge {
                2.0 * distance as f32
            } else {
                0.0
            };
            let key = ChunkKey::new(x, z, band.resolution);
            let projection =
                (x - center.x) as f32 * direction[0] + (z - center.z) as f32 * direction[1];
            desired.insert(
                key,
                PlannedChunk {
                    key,
                    coord: ChunkCoord::new(x, z),
                    config: ChunkConfig {
                        size: profile.chunk_size,
                        resolution: band.resolution,
                    },
                    lod,
                    collision: band.collision,
                    distance,
                    priority: distance as f32 - projection * 0.25 + delay,
                    fallback: None,
                },
            );
        }
    }

    desired
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefetch_changes_role_in_flight_and_never_activates_outside_the_ring() {
        let mut runtime = WorldRuntime::new().with_boundary_prefetch();
        let start = runtime.plan_view(0.0, 0.0).unwrap();
        assert_eq!(start.requests.len(), 81);
        assert!(start.requests[..49].iter().all(|c| c.distance <= 3));
        assert!(
            start.requests[49..]
                .iter()
                .all(|c| c.distance == 4 && !c.collision && c.key.resolution == 8)
        );
        let incoming = ChunkKey::new(4, 0, 8);
        let outgoing = ChunkKey::new(-3, 0, 8);
        let obsolete = ChunkKey::new(-4, 0, 8);
        let step = runtime.plan_view(CHUNK_SIZE, 0.0).unwrap();
        for key in [incoming, outgoing] {
            assert!(step.reprioritize.iter().any(|change| change.key == key));
            assert!(!step.requests.iter().any(|request| request.key == key));
        }
        assert!(step.cancel.contains(&obsolete));
        assert!(!runtime.complete_chunk(obsolete, start.revision).accepted);
        let active = runtime.complete_chunk(incoming, start.revision);
        assert!(active.accepted && !active.cache_only);
        let warm = runtime.complete_chunk(outgoing, start.revision);
        assert!(warm.accepted && warm.cache_only);
        assert_eq!(warm.diagnostics.missing_chunks, 48);
        let reset = runtime.invalidate(&[Bounds::new([-200, -1], [-190, 1])]);
        assert_eq!(reset.evict, vec![outgoing]);
        assert!(!runtime.complete_chunk(outgoing, start.revision).accepted);
        let far = runtime.plan_view(40.0 * CHUNK_SIZE, 0.0).unwrap();
        assert_eq!(far.diagnostics.missing_chunks, 49);
        assert!(!runtime.complete_chunk(outgoing, reset.revision).accepted);
    }

    #[test]
    fn prefetch_uses_the_profiles_edge_band_and_requires_space_for_the_ring() {
        let profile = StreamingProfile {
            active_radius: 2,
            chunk_size: 120.0,
            cache_limit: 49,
            ..StreamingProfile::WORLD
        };
        let mut runtime = WorldRuntime::with_profile(profile).with_boundary_prefetch();
        let start = runtime.plan_view(0.0, 0.0).unwrap();
        assert_eq!(start.desired.len(), 25);
        assert_eq!(start.requests.len(), 49);
        assert!(
            start.requests[25..]
                .iter()
                .all(|c| c.key.resolution == 16 && c.lod == 1)
        );
        complete_all(&mut runtime, &start);
        let step = runtime.plan_view(-120.0, 120.0).unwrap();
        assert_eq!(step.diagnostics.missing_chunks, 0);
        for request in &step.requests {
            let completion = runtime.complete_chunk(request.key, step.revision);
            assert!(completion.diagnostics.cached_chunks <= 49);
            assert_eq!(completion.diagnostics.missing_chunks, 0);
        }
        let mut small = WorldRuntime::with_profile(StreamingProfile {
            cache_limit: 48,
            ..profile
        })
        .with_boundary_prefetch();
        assert_eq!(small.plan_view(0.0, 0.0).unwrap().requests.len(), 25);
    }

    #[test]
    fn warm_ring_covers_steps_diagonals_and_reversals_within_the_cache() {
        let mut runtime = WorldRuntime::new().with_boundary_prefetch();
        let initial = runtime.plan_view(0.0, 0.0).unwrap();
        complete_all(&mut runtime, &initial);
        for (x, z) in (1..=16).map(|x| (x, x / 2)).chain([(15, 7), (15, 6)]) {
            let plan = runtime
                .plan_view(x as f32 * CHUNK_SIZE, z as f32 * CHUNK_SIZE)
                .unwrap();
            assert_eq!(plan.diagnostics.missing_chunks, 0, "at {x},{z}");
            assert_eq!(plan.desired.len(), 49);
            assert_eq!(plan.desired.iter().filter(|c| c.collision).count(), 9);
            assert!(complete_all(&mut runtime, &plan).diagnostics.cached_chunks <= CACHE_LIMIT);
        }
    }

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
    fn streaming_changes_at_the_boundary() {
        for chunk_size in [CHUNK_SIZE, 120.0, 0.1] {
            let mut runtime = WorldRuntime::with_profile(StreamingProfile {
                chunk_size,
                ..StreamingProfile::WORLD
            })
            .with_boundary_prefetch();
            let edge = chunk_size * 0.5;
            let start = runtime.plan_view(0.0, 0.0).unwrap();
            let inside = runtime.plan_view(edge.next_down(), -edge).unwrap();
            assert_eq!(inside.center, start.center);
            assert!(!inside.changed);
            let across = runtime.plan_view(edge, (-edge).next_down()).unwrap();
            assert_eq!(across.center, ChunkCoord::new(1, -1));
            assert!(across.changed);
        }
    }

    #[test]
    fn opposite_finite_positions_keep_priorities_finite() {
        let mut runtime = previewing();
        runtime.plan_view(f32::MIN, 0.0).unwrap();
        let plan = runtime.plan_view(f32::MAX, CHUNK_SIZE).unwrap();
        assert!(
            plan.requests
                .iter()
                .all(|request| request.priority.is_finite())
        );
        assert!(plan.desired.iter().all(|chunk| chunk.priority.is_finite()));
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

    fn complete_all(runtime: &mut WorldRuntime, plan: &StreamingPlan) -> ChunkCompletion {
        let mut last = None;
        for request in &plan.requests {
            last = Some(runtime.complete_chunk(request.key, plan.revision));
        }
        last.expect("plan had requests")
    }

    fn planned(plan: &StreamingPlan, x: i32, z: i32) -> &PlannedChunk {
        plan.desired
            .iter()
            .find(|chunk| chunk.coord == ChunkCoord::new(x, z))
            .unwrap()
    }

    #[test]
    fn approaching_lod_boundary_keeps_coarse_fallback_until_promotion() {
        let mut runtime = WorldRuntime::new();
        runtime.reset_world();
        let first = runtime.plan_view(0.0, 0.0).unwrap();
        complete_all(&mut runtime, &first);

        let approach = runtime.plan_view(CHUNK_SIZE, 0.0).unwrap();
        let chunk = planned(&approach, 2, 0);
        assert_eq!(chunk.key, ChunkKey::new(2, 0, 32));
        assert_eq!(chunk.fallback, Some(ChunkKey::new(2, 0, 16)));
        assert!(approach.requests.iter().any(|r| r.key == chunk.key));
        assert!(approach.diagnostics.fallback_chunks > 0);
        assert_eq!(approach.diagnostics.missing_chunks, 7);

        let completion = runtime.complete_chunk(chunk.key, approach.revision);
        assert!(completion.accepted);
        assert_eq!(runtime.fallback_for(chunk.key), None);
    }

    #[test]
    fn chunks_with_nothing_to_show_and_collision_go_before_visual_promotions() {
        for distance_only in [false, true] {
            let mut runtime = WorldRuntime::new();
            if distance_only {
                runtime = runtime.with_distance_only_priority();
            }
            runtime.reset_world();
            let first = runtime.plan_view(0.0, 0.0).unwrap();
            complete_all(&mut runtime, &first);

            let approach = runtime.plan_view(CHUNK_SIZE, 0.0).unwrap();
            let priority = |x: i32| planned(&approach, x, 0).priority;
            // (4, 0) enters the ring with nothing cached; (3, 0) is promoted
            // with its coarse LOD on screen; (2, 0) is promoted to collision.
            assert_eq!(planned(&approach, 4, 0).fallback, None);
            assert!(planned(&approach, 3, 0).fallback.is_some());
            assert!(planned(&approach, 2, 0).collision);
            if distance_only {
                assert!(priority(2) < priority(3) && priority(3) < priority(4));
            } else {
                assert!(priority(2) < priority(3) && priority(4) < priority(3));
            }
            let first_promotion = approach
                .requests
                .iter()
                .position(|request| request.fallback.is_some() && !request.collision)
                .unwrap();
            let last_urgent = approach
                .requests
                .iter()
                .rposition(|request| request.fallback.is_none() || request.collision)
                .unwrap();
            assert_eq!(last_urgent < first_promotion, !distance_only);
        }
    }

    #[test]
    fn leaving_lod_boundary_keeps_detailed_fallback_until_coarse_ready() {
        let mut runtime = WorldRuntime::new();
        runtime.reset_world();
        let first = runtime.plan_view(0.0, 0.0).unwrap();
        complete_all(&mut runtime, &first);

        let leave = runtime.plan_view(-CHUNK_SIZE, 0.0).unwrap();
        let chunk = planned(&leave, 1, 0);
        assert_eq!(chunk.key, ChunkKey::new(1, 0, 16));
        assert_eq!(chunk.fallback, Some(ChunkKey::new(1, 0, 32)));
    }

    #[test]
    fn reversing_before_promotion_reuses_cached_lod_without_regenerating() {
        let mut runtime = WorldRuntime::new();
        runtime.reset_world();
        let first = runtime.plan_view(0.0, 0.0).unwrap();
        complete_all(&mut runtime, &first);

        let approach = runtime.plan_view(CHUNK_SIZE, 0.0).unwrap();
        assert!(
            approach
                .requests
                .iter()
                .any(|r| r.key == ChunkKey::new(2, 0, 32))
        );

        let back = runtime.plan_view(0.0, 0.0).unwrap();
        let chunk = planned(&back, 2, 0);
        assert_eq!(chunk.key, ChunkKey::new(2, 0, 16));
        assert_eq!(chunk.fallback, None);
        assert!(back.cancel.contains(&ChunkKey::new(2, 0, 32)));
        assert!(back.requests.is_empty());
        assert_eq!(back.diagnostics.fallback_chunks, 0);
        assert_eq!(back.diagnostics.missing_chunks, 0);
    }

    #[test]
    fn needed_fallbacks_survive_eviction_during_traversal() {
        let mut runtime = WorldRuntime::new();
        let revision = runtime.reset_world().revision;
        let first = runtime.plan_view(0.0, 0.0).unwrap();
        complete_all(&mut runtime, &first);

        for step in 1..16 {
            let plan = runtime.plan_view(step as f32 * CHUNK_SIZE, 0.0).unwrap();
            assert_eq!(plan.diagnostics.missing_chunks, 7);
            for request in &plan.requests {
                let completion = runtime.complete_chunk(request.key, revision);
                assert!(completion.diagnostics.missing_chunks <= 7);
                for evicted in &completion.evict {
                    assert!(plan.desired.iter().all(|chunk| {
                        chunk.key != *evicted
                            && (chunk.fallback != Some(*evicted)
                                || runtime.cached.contains(&chunk.key))
                    }));
                }
            }
            assert_eq!(runtime.diagnostics().fallback_chunks, 0);
            assert_eq!(runtime.diagnostics().missing_chunks, 0);
        }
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

    /// Every band coarser than the finest bakes a normal map at 1 m (#158), the finest none.
    #[test]
    fn coarse_bands_bake_normal_maps() {
        let world = StreamingProfile::WORLD;
        assert_eq!(world.normal_texel(32), None);
        assert_eq!(world.normal_texel(16), Some(1.0));
        assert_eq!(world.normal_texel(8), Some(1.0));
    }

    #[test]
    fn a_custom_profile_plans_its_own_ring_chunk_size_and_bands() {
        let profile = StreamingProfile {
            chunk_size: 240.0,
            active_radius: 2,
            cache_limit: 64,
            bands: [
                LodBand {
                    max_distance: 0,
                    resolution: 88,
                    collision: true,
                },
                LodBand {
                    max_distance: 1,
                    resolution: 44,
                    collision: false,
                },
                LodBand {
                    max_distance: u32::MAX,
                    resolution: 22,
                    collision: false,
                },
            ],
            previews: false,
        };
        let mut runtime = WorldRuntime::with_profile(profile);
        runtime.reset_world();
        // 130 m is inside chunk 1 at 240 m chunks (centred on 240 m).
        let plan = runtime.plan_view(130.0, -100.0).unwrap();

        assert_eq!(plan.center, ChunkCoord::new(1, 0));
        assert_eq!(plan.desired.len(), 25);
        let center = planned(&plan, 1, 0);
        assert_eq!((center.lod, center.key.resolution), (0, 88));
        assert!(center.collision);
        assert_eq!(center.config.size, 240.0);
        assert_eq!(planned(&plan, 2, 1).key.resolution, 44);
        assert_eq!(planned(&plan, 3, -2).key.resolution, 22);
        assert_eq!(planned(&plan, 3, -2).lod, 2);
        assert_eq!(StreamingProfile::default(), WorldRuntime::new().profile());
    }

    fn previewing() -> WorldRuntime {
        let mut runtime = WorldRuntime::with_profile(StreamingProfile {
            previews: true,
            ..StreamingProfile::WORLD
        });
        runtime.reset_world();
        runtime
    }

    #[test]
    fn previews_come_first_and_become_the_fallback() {
        let mut runtime = previewing();
        let plan = runtime.plan_view(0.0, 0.0).unwrap();
        // Every chunk finer than the last band has nothing to show: 9 at 32
        // and 16 at 16 get a preview at 8, all ahead of the full requests.
        let previews: Vec<_> = plan
            .requests
            .iter()
            .take_while(|request| request.key.resolution == 8 && request.distance <= 2)
            .collect();
        assert_eq!(previews.len(), 25);
        assert_eq!(plan.requests.len(), 49 + 25);
        assert_eq!(plan.diagnostics.preview_chunks, 25);
        assert!(previews.iter().all(|preview| !preview.collision));

        let origin_preview = ChunkKey::new(0, 0, 8);
        assert!(
            runtime
                .complete_chunk(origin_preview, plan.revision)
                .accepted
        );
        assert_eq!(runtime.fallback_for(origin_key()), Some(origin_preview));
        assert_eq!(runtime.diagnostics().missing_chunks, 48);
        // The full LOD replaces it; the preview is then an ordinary cache entry.
        assert!(runtime.complete_chunk(origin_key(), plan.revision).accepted);
        assert_eq!(runtime.fallback_for(origin_key()), None);
    }

    #[test]
    fn previews_are_cancelled_with_their_chunk_and_stay_bounded() {
        let mut runtime = previewing();
        let first = runtime.plan_view(0.0, 0.0).unwrap();
        // Far away nothing overlaps: every old request, previews included, is
        // cancelled, and only the new ring's previews are pending.
        let far = runtime.plan_view(20.0 * CHUNK_SIZE, 0.0).unwrap();
        assert_eq!(far.cancel.len(), first.requests.len());
        assert_eq!(far.diagnostics.preview_chunks, 25);
        assert!(far.diagnostics.in_flight_chunks <= 49 + 25);
        assert!(
            !runtime
                .complete_chunk(ChunkKey::new(0, 0, 8), first.revision)
                .accepted
        );

        // Profiles without previews never request one.
        let mut plain = WorldRuntime::new();
        plain.reset_world();
        let plan = plain.plan_view(0.0, 0.0).unwrap();
        assert_eq!(plan.requests.len(), 49);
        assert_eq!(plan.diagnostics.preview_chunks, 0);
    }
}
