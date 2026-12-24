//! Simplified far terrain beyond the streamed chunks, out to the horizon (#150).
//!
//! The streamed ring of chunks ends about 288 m from the camera. Beyond it,
//! [`FarTerrain`] draws the same [`TerrainSurface`] as one coarse mesh: nested
//! square levels of a world-aligned lattice whose step doubles per level (a
//! geometry clipmap), out to [`FarRing::reach`]. It carries no scenery, water
//! surface or collision: heights, normals and a coarse biome tint only, with
//! lakes and rivers as a flat water-coloured tint at their level.
//!
//! - **World-aligned.** Every level's vertices lie on multiples of its step in
//!   world space and each level's square snaps to the next level's step, so a
//!   moving camera never makes vertices swim. Only a band of cells changes
//!   level now and then, as in any clipmap.
//! - **No seam.** The finest level leaves a hole exactly where chunks are shown
//!   and fills every other cell, so a chunk not yet generated shows coarse
//!   ground instead of a gap. Its cells' edges along a shown chunk carry that
//!   chunk's own edge vertices (its resolution), sampled exactly as
//!   [`crate::generate_chunk`] samples them: the same heights, normals and
//!   colours, so the two meshes share their border watertight. Between levels,
//!   a coarse cell's edge carries the finer level's midpoints. Cells with such
//!   edges are fans around their centre.
//! - **Deterministic.** The mesh is a pure function of the surface, the layout,
//!   the centre chunk and the shown chunks. The sample cache only saves work.

use std::{
    collections::{BTreeMap, HashMap},
    hash::{Hash, Hasher},
};

use hash_kernels::stream_key;
use serde::Serialize;

use std::sync::Arc;

use crate::{
    Biome, ChunkCoord, FAR_NORMAL_TEXELS_PER_STEP, NormalMap, SettlementPlan, TerrainSurface,
    chunk_plan,
    ground::{ground_vertex, terrain_color},
    noise::{fbm, smoothstep},
    scenery::tree_threshold,
    settlements::Bounds,
    surface::WaterMemo,
};

/// How far (m) from the centre chunk the far terrain draws the ways (#266):
/// over its finest levels, past the streamed ring. Beyond, a road is under a
/// tenth of the lattice's step wide, and laying out the settlements there
/// would cost the first build more than it shows.
pub const FAR_WAYS: f32 = 480.0;

/// The most a way tints a far vertex: it covers less than the vertex's
/// ground, which the tint stands for.
const FAR_WAY_TINT: f32 = 0.55;

/// The middle of chunk `center`, world x and z (chunks are centred on
/// their address times their size).
fn middle_of(center: ChunkCoord, size: f32) -> [f32; 2] {
    [center.x as f32 * size, center.z as f32 * size]
}

/// The way colour and share a far vertex at `key` takes (#266): its nearest
/// way's surface by how much of the ground round it (the level's step) the
/// way covers, within [`FAR_WAYS`] of `middle`, fading out towards there.
fn far_way(
    plan: &SettlementPlan,
    middle: [f32; 2],
    key: (i32, i32),
    ring: FarRing,
) -> Option<([f32; 3], f32)> {
    let point = [key.0 as f32, key.1 as f32];
    let from = (point[0] - middle[0])
        .abs()
        .max((point[1] - middle[1]).abs());
    if from > FAR_WAYS {
        return None;
    }
    // The vertex's level: its step stands for the ground round it.
    let mut step = ring.base_step as f32;
    let mut half = ring.base_half as f32;
    while from > half {
        step *= 2.0;
        half *= 2.0;
    }
    let mut best: Option<([f32; 3], f32)> = None;
    for way in plan.ways() {
        if !way.bounds.grow(step).contains(point) {
            continue;
        }
        let p = way.project(point);
        let width = way.width.min(
            way.style
                .strips()
                .iter()
                .map(|s| s[1] * 2.0)
                .sum::<f32>()
                .max(1.0),
        );
        let near = 1.0
            - smoothstep(
                way.width * 0.5,
                way.width * 0.5 + step,
                p.distance + p.beyond,
            );
        let share = (width / step * 4.0).min(1.0) * near * FAR_WAY_TINT;
        if share > best.map_or(0.0, |(_, s)| s) {
            best = Some((way.surface_along(p.along).color(), share));
        }
    }
    let fade = 1.0 - smoothstep(FAR_WAYS * 0.7, FAR_WAYS, from);
    best.map(|(color, share)| (color, share * fade))
}

/// The layout of the far ring: `levels` nested squares around the centre
/// chunk. Level `k`'s lattice step is `base_step · 2^k` metres and its square
/// reaches at least `base_half · 2^k` metres from the centre chunk's centre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FarRing {
    /// The finest level's step, metres. Half a chunk must be a multiple of it,
    /// and it a multiple of every shown chunk's vertex step.
    pub base_step: u32,
    /// The finest level's half-size, metres: beyond every shown chunk.
    pub base_half: u32,
    pub levels: u32,
}

impl FarRing {
    /// How far the ring reaches at least, in every direction (metres).
    pub fn reach(self) -> f32 {
        (self.base_half << (self.levels - 1)) as f32
    }

    fn step(self, level: u32) -> i64 {
        i64::from(self.base_step) << level
    }

    fn half(self, level: u32) -> i64 {
        i64::from(self.base_half) << level
    }
}

/// The far terrain's mesh in world space, triangles counter-clockwise seen from
/// above, as [`crate::ChunkSnapshot`]'s terrain arrays.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FarTerrainMesh {
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    pub colors: Vec<f32>,
    pub indices: Vec<u32>,
    /// Surface samples this build took; the rest came from earlier builds.
    pub sampled: u32,
    /// The same mesh in parts, each with its own vertices: the finest level in
    /// four quadrants, then each coarser level whole. A consumer uploads only
    /// the parts whose [`FarPart::hash`] changed (#152), so a chunk arriving
    /// re-uploads a quadrant or two.
    pub parts: Vec<FarPart>,
}

/// One part of a [`FarTerrainMesh`] with its own vertices (a vertex on a
/// part boundary is in both parts, with the same values).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FarPart {
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    pub colors: Vec<f32>,
    pub indices: Vec<u32>,
    /// A hash of the arrays: equal hashes, equal level.
    pub hash: u64,
    /// The ground's object-space normal map over the part's extent (#158), at
    /// [`FAR_NORMAL_TEXELS_PER_STEP`] texels a step of its level, when the
    /// terrain bakes them ([`FarTerrain::with_normal_maps`]). Shared with the
    /// builds that keep the part's extent: a chunk arriving changes a
    /// quadrant's mesh, not its map.
    #[serde(skip)]
    pub normal_map: Option<Arc<NormalMap>>,
}

/// The finest grid compact vertices (16 bits per axis) may take; also the
/// shown chunks' (`POSITION_QUANTUM` in the viewers).
const FINEST_QUANTUM: f32 = 1.0 / 128.0;

impl FarPart {
    fn of(positions: &[f32], normals: &[f32], colors: &[f32], indices: &[u32]) -> Self {
        let mut remap = HashMap::new();
        let mut level = Self::default();
        for &index in indices {
            let next = remap.len() as u32;
            let local = *remap.entry(index).or_insert_with(|| {
                let at = index as usize * 3..index as usize * 3 + 3;
                level.positions.extend_from_slice(&positions[at.clone()]);
                level.normals.extend_from_slice(&normals[at.clone()]);
                level.colors.extend_from_slice(&colors[at]);
                next
            });
            level.indices.push(local);
        }
        let mut hasher = std::hash::DefaultHasher::new();
        for values in [&level.positions, &level.normals, &level.colors] {
            for value in values {
                value.to_bits().hash(&mut hasher);
            }
        }
        level.indices.hash(&mut hasher);
        level.hash = hasher.finish();
        level
    }

    /// The finest power-of-two grid, at most 1/128 m, on which the level fits
    /// compact vertices (at most 65 535 quanta across on every axis): 1/128 m
    /// for the finest level's quadrants, as the chunks they meet, coarser further out.
    pub fn compact_quantum(&self) -> f32 {
        let extent = (0..3)
            .map(|axis| {
                let values = self.positions.iter().skip(axis).step_by(3);
                let (lo, hi) = values.fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &v| {
                    (lo.min(v), hi.max(v))
                });
                hi - lo
            })
            .fold(0.0f32, f32::max);
        let mut quantum = FINEST_QUANTUM;
        // Rounding to the grid can add a quantum at either end.
        while extent / quantum + 2.0 > 65_535.0 {
            quantum *= 2.0;
        }
        quantum
    }

    pub fn vertices(&self) -> usize {
        self.positions.len() / 3
    }
}

impl FarTerrainMesh {
    pub fn triangles(&self) -> usize {
        self.indices.len() / 3
    }

    pub fn vertices(&self) -> usize {
        self.positions.len() / 3
    }
}

/// A shown chunk the far ring leaves a hole for: its address and resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ShownChunk {
    pub coord: ChunkCoord,
    pub resolution: u32,
}

/// Everything a far terrain build depends on besides the world (#152): the
/// centre chunk and the shown chunks in address order, each with its
/// resolution only where it borders the far terrain (a chunk with all four
/// neighbours shown meets it at most in a corner, the same at any
/// resolution). Equal keys build equal meshes, so a consumer rebuilds only
/// when the key changes, not when an inner chunk changes its level of detail.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FarKey {
    pub center: ChunkCoord,
    pub shown: Vec<ShownChunk>,
}

impl FarKey {
    pub fn new(center: ChunkCoord, shown: &[ShownChunk]) -> Self {
        let resolutions: BTreeMap<(i32, i32), u32> = shown
            .iter()
            .map(|chunk| ((chunk.coord.x, chunk.coord.z), chunk.resolution))
            .collect();
        let shown = resolutions
            .iter()
            .map(|(&(x, z), &resolution)| {
                let inner = [(x - 1, z), (x + 1, z), (x, z - 1), (x, z + 1)]
                    .iter()
                    .all(|neighbour| resolutions.contains_key(neighbour));
                ShownChunk {
                    coord: ChunkCoord::new(x, z),
                    resolution: if inner { 0 } else { resolution },
                }
            })
            .collect();
        Self { center, shown }
    }
}

/// The lake and river tint of the far ring: open water seen from afar, a dark
/// blue-green that reflects some sky (linear).
pub const FAR_WATER_COLOR: [f32; 3] = [0.05, 0.10, 0.12];

/// The forest impression's colour (#152): tree crowns seen from afar, their
/// shade included (linear; the crowns' material is sRGB `#245b2c`).
pub const CANOPY_COLOR: [f32; 3] = [0.02, 0.09, 0.03];

/// The height of a tree's crown tip per unit of its scale (m): the crown cone
/// of 2.9 m centred 2.5 m up.
const CROWN_TIP: f32 = 3.95;

/// The forest impression at a dry far vertex (#152): how much of the ground
/// is under crowns, and the canopy's height above the ground. Trees gather in
/// woods and copses about 200 m across, a slow noise of the world's ecology
/// seed, which cover as much of the land as `generate_instances` grows trees
/// in `biome` (most of a forest, a few copses in drylands). A field, not a
/// per-vertex value, so every level of the far terrain draws the same woods.
fn canopy(surface: &TerrainSurface, x: i32, z: i32, biome: Biome) -> (f32, f32) {
    let share = 1.0 - tree_threshold(biome);
    let (fx, fz) = (x as f32, z as f32);
    let ecology = surface.field.local_layer(fx, fz, crate::Layer::Ecology);
    let stands = stand_density(fx, fz, ecology);
    // The noise is roughly symmetric about 0 with most values within ±0.5:
    // woods where it exceeds the threshold that leaves `share` of the land.
    let threshold = (0.5 - share) * 0.8;
    let cover = smoothstep(threshold - 0.1, threshold + 0.1, stands) * WOOD_COVER;
    // generate_instances' mean tree scale: 0.58 + size · 1.2 in forests, · 0.72 elsewhere.
    let scale = 0.58 + 0.5 * if biome == Biome::Forest { 1.2 } else { 0.72 };
    (cover, cover / WOOD_COVER * CROWN_TIP * scale)
}

pub(super) fn stand_density(fx: f32, fz: f32, ecology: u64) -> f32 {
    fbm(
        fx / WOOD_SCALE,
        fz / WOOD_SCALE,
        stream_key(ecology, 0x7c3a_91e5),
        3,
    )
}

/// The size of the woods' noise (m).
const WOOD_SCALE: f32 = 220.0;
/// How much of a wood's ground its crowns hide, seen from afar.
const WOOD_COVER: f32 = 0.85;

#[derive(Debug, Clone, Copy)]
struct Sample {
    height: f32,
    biome: Biome,
    /// The water level where the point is wet.
    water: Option<f32>,
    /// The forest impression: crown cover and canopy height ([`canopy`]).
    cover: f32,
    canopy: f32,
}

/// A vertex on a shown chunk's border: exactly the chunk's own.
#[derive(Debug, Clone, Copy)]
struct Seam {
    height: f32,
    normal: [f32; 3],
    color: [f32; 3],
}

/// Builds [`FarTerrainMesh`]es of one surface, keeping the samples of the last
/// build for the next.
#[derive(Debug, Clone)]
pub struct FarTerrain {
    surface: TerrainSurface,
    ring: FarRing,
    chunk_size: i64,
    samples: HashMap<(i32, i32), Sample>,
    seams: HashMap<(i32, i32), Seam>,
    /// The settlement plan of each chunk a seam lies on (#266): the seams
    /// take the chunks' levelled ground and worn colours.
    plans: HashMap<(i32, i32), Arc<SettlementPlan>>,
    /// Whether builds bake each part's normal map (#158), and the maps of the
    /// last build by the part's extent (min x, min z, max x, max z, step).
    normal_maps: bool,
    maps: HashMap<[i64; 5], Arc<NormalMap>>,
}

/// Which hole a level's cell may border.
#[derive(Clone, Copy)]
enum Inner<'a> {
    /// The finest level: shown chunks, by address, with their resolution.
    Chunks(&'a BTreeMap<(i32, i32), u32>),
    /// A coarser level: the previous level's square.
    Square(Square),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Square {
    min: [i64; 2],
    max: [i64; 2],
}

impl Square {
    fn contains_cell(self, x: i64, z: i64, step: i64) -> bool {
        x >= self.min[0] && x + step <= self.max[0] && z >= self.min[1] && z + step <= self.max[1]
    }
}

impl FarTerrain {
    /// A far ring of `surface` around chunks of `chunk_size` metres.
    ///
    /// # Panics
    ///
    /// When `chunk_size` is not a whole number of metres, or half of it is not
    /// a multiple of `ring.base_step`, or `ring.levels` is zero.
    pub fn new(surface: TerrainSurface, ring: FarRing, chunk_size: f32) -> Self {
        assert!(ring.levels > 0 && ring.base_step > 0, "an empty far ring");
        assert!(
            chunk_size.fract() == 0.0 && (chunk_size as i64 / 2) % i64::from(ring.base_step) == 0,
            "half a chunk must be a multiple of the far ring's step"
        );
        Self {
            surface,
            ring,
            chunk_size: chunk_size as i64,
            samples: HashMap::new(),
            seams: HashMap::new(),
            plans: HashMap::new(),
            normal_maps: false,
            maps: HashMap::new(),
        }
    }

    /// The same terrain, its builds baking each part's object-space normal map
    /// ([`FarPart::normal_map`], #158) from the ground's heights,
    /// [`FAR_NORMAL_TEXELS_PER_STEP`] texels a step of the part's level.
    pub fn with_normal_maps(mut self) -> Self {
        self.normal_maps = true;
        self
    }

    /// The normal maps of `parts` (the finest level's four quadrants, then the
    /// coarser levels), each kept from the last build when its extent is the
    /// same, else baked.
    fn bake_maps(&mut self, parts: &mut [FarPart]) {
        let mut maps = HashMap::with_capacity(parts.len());
        let mut memo = WaterMemo::default();
        for (index, part) in parts.iter_mut().enumerate() {
            if part.positions.is_empty() {
                continue;
            }
            let level = index.saturating_sub(3) as u32;
            let step = self.ring.step(level);
            let (mut min, mut max) = ([i64::MAX; 2], [i64::MIN; 2]);
            for p in part.positions.as_chunks::<3>().0 {
                for (axis, value) in [p[0], p[2]].into_iter().enumerate() {
                    min[axis] = min[axis].min(value.floor() as i64);
                    max[axis] = max[axis].max(value.ceil() as i64);
                }
            }
            let key = [min[0], min[1], max[0], max[1], step];
            let map = match self.maps.get(&key) {
                Some(map) => map.clone(),
                None => {
                    let surface = &self.surface;
                    let texel = step as f32 / FAR_NORMAL_TEXELS_PER_STEP as f32;
                    Arc::new(NormalMap::bake(
                        min.map(|v| v as f32),
                        [(max[0] - min[0]) as f32, (max[1] - min[1]) as f32],
                        texel,
                        // The ground's heights, as the far mesh's vertices (its
                        // water is a tint, not a surface).
                        |x, z| surface.height_with(x, z, &mut memo),
                    ))
                }
            };
            part.normal_map = Some(map.clone());
            maps.insert(key, map);
        }
        self.maps = maps;
    }

    pub fn ring(&self) -> FarRing {
        self.ring
    }

    /// The level squares around `center`, finest first.
    fn squares(&self, center: ChunkCoord) -> Vec<Square> {
        let middle = [
            i64::from(center.x) * self.chunk_size,
            i64::from(center.z) * self.chunk_size,
        ];
        (0..self.ring.levels)
            .map(|level| {
                let align = self.ring.step((level + 1).min(self.ring.levels - 1));
                let half = self.ring.half(level);
                Square {
                    min: middle.map(|m| (m - half).div_euclid(align) * align),
                    max: middle.map(|m| -(-(m + half)).div_euclid(align) * align),
                }
            })
            .collect()
    }

    /// The far ring around chunk `center`, with a hole exactly where `shown`
    /// chunks are drawn. Shown chunks outside the finest level's square are
    /// ignored.
    ///
    /// # Panics
    ///
    /// When a shown chunk's vertex step does not divide the finest step.
    pub fn build(&mut self, center: ChunkCoord, shown: &[ShownChunk]) -> FarTerrainMesh {
        let squares = self.squares(center);
        let shown: BTreeMap<(i32, i32), u32> = shown
            .iter()
            .map(|chunk| ((chunk.coord.x, chunk.coord.z), chunk.resolution))
            .collect();
        let mut builder = Builder::default();
        for (level, square) in squares.iter().enumerate() {
            let inner = if level == 0 {
                Inner::Chunks(&shown)
            } else {
                Inner::Square(squares[level - 1])
            };
            builder.level_starts.push(builder.indices.len());
            self.level(&mut builder, *square, self.ring.step(level as u32), inner);
        }
        self.finish(builder, center)
    }

    /// The chunk a finest-level cell at `(x, z)` lies in.
    fn chunk_of(&self, x: i64, z: i64) -> (i32, i32) {
        let size = self.chunk_size;
        let of = |v: i64| (v + size / 2).div_euclid(size) as i32;
        (of(x), of(z))
    }

    /// The subdivisions of a cell edge whose far side starts at `(x, z)`, and
    /// whether it borders a shown chunk.
    fn edge(&self, inner: Inner<'_>, x: i64, z: i64, step: i64) -> (i64, bool) {
        match inner {
            Inner::Chunks(shown) => match shown.get(&self.chunk_of(x, z)) {
                Some(&resolution) => {
                    let vertex_step = self.chunk_size / i64::from(resolution);
                    assert!(
                        vertex_step > 0 && step % vertex_step == 0,
                        "a shown chunk's vertex step must divide the far ring's step"
                    );
                    (step / vertex_step, true)
                }
                None => (1, false),
            },
            Inner::Square(square) => {
                if square.contains_cell(x, z, step) {
                    (2, false)
                } else {
                    (1, false)
                }
            }
        }
    }

    fn in_hole(&self, inner: Inner<'_>, x: i64, z: i64, step: i64) -> bool {
        match inner {
            Inner::Chunks(shown) => shown.contains_key(&self.chunk_of(x, z)),
            Inner::Square(square) => square.contains_cell(x, z, step),
        }
    }

    fn level(&self, builder: &mut Builder, square: Square, step: i64, inner: Inner<'_>) {
        let mut z = square.min[1];
        while z < square.max[1] {
            let mut x = square.min[0];
            while x < square.max[0] {
                if !self.in_hole(inner, x, z, step) {
                    self.cell(builder, x, z, step, inner);
                }
                x += step;
            }
            z += step;
        }
    }

    /// One cell `[x, x + step] × [z, z + step]`, its perimeter counter-clockwise
    /// seen from above: down its west edge (+z), along its south edge (+x), up
    /// its east edge (−z) and back along its north edge (−x).
    fn cell(&self, builder: &mut Builder, x: i64, z: i64, step: i64, inner: Inner<'_>) {
        let edges = [
            // West: the neighbour at x − step.
            ([x, z], [0, 1], self.edge(inner, x - step, z, step)),
            // South: the neighbour at z + step.
            ([x, z + step], [1, 0], self.edge(inner, x, z + step, step)),
            // East: the neighbour at x + step.
            (
                [x + step, z + step],
                [0, -1],
                self.edge(inner, x + step, z, step),
            ),
            // North: the neighbour at z − step.
            ([x + step, z], [-1, 0], self.edge(inner, x, z - step, step)),
        ];
        if edges
            .iter()
            .all(|(_, _, (pieces, seam))| *pieces == 1 && !seam)
        {
            // The chunks' own diagonal: (a, c, b), (b, c, d).
            let a = builder.vertex(x, z, false);
            let b = builder.vertex(x + step, z, false);
            let c = builder.vertex(x, z + step, false);
            let d = builder.vertex(x + step, z + step, false);
            builder.indices.extend_from_slice(&[a, c, b, b, c, d]);
            return;
        }
        let mut perimeter = Vec::new();
        for ([sx, sz], [dx, dz], (pieces, seam)) in edges {
            let piece = step / pieces;
            for i in 0..pieces {
                let at = [sx + dx * piece * i, sz + dz * piece * i];
                // A corner is on a seam if either edge through it is.
                perimeter.push((at, seam));
            }
        }
        let count = perimeter.len();
        let ids: Vec<u32> = (0..count)
            .map(|i| {
                let (at, seam) = perimeter[i];
                // A corner also belongs to the edge before it.
                let before = perimeter[(i + count - 1) % count].1;
                let corner = (at[0] - x) % step == 0 && (at[1] - z) % step == 0;
                builder.vertex(at[0], at[1], seam || (corner && before))
            })
            .collect();
        let middle = builder.vertex(x + step / 2, z + step / 2, false);
        for i in 0..count {
            builder
                .indices
                .extend_from_slice(&[middle, ids[i], ids[(i + 1) % count]]);
        }
    }

    fn finish(&mut self, builder: Builder, center: ChunkCoord) -> FarTerrainMesh {
        let Builder {
            keys,
            seam,
            indices,
            level_starts,
            ..
        } = builder;
        let mut memo = WaterMemo::default();
        let mut sampled = 0;
        let mut positions = Vec::with_capacity(keys.len() * 3);
        let mut heights = Vec::with_capacity(keys.len());
        let mut samples = HashMap::with_capacity(keys.len());
        let mut seams = HashMap::new();
        for (index, &(x, z)) in keys.iter().enumerate() {
            let (fx, fz) = (x as f32, z as f32);
            let height = if seam[index] {
                let value = match self.seams.get(&(x, z)) {
                    Some(value) => *value,
                    None => {
                        sampled += 1;
                        // The chunk's own vertex: levelled under its ways and
                        // worn where they and its houses keep it bare (#266).
                        let chunk = self.chunk_of(i64::from(x), i64::from(z));
                        let surface = &self.surface;
                        let size = self.chunk_size as f32;
                        let plan = self
                            .plans
                            .entry(chunk)
                            .or_insert_with(|| {
                                Arc::new(chunk_plan(
                                    surface,
                                    ChunkCoord::new(chunk.0, chunk.1),
                                    size,
                                ))
                            })
                            .clone();
                        let settled = !plan.settlements.is_empty() || !plan.roads.is_empty();
                        let vertex = ground_vertex(
                            &self.surface,
                            settled.then_some(&*plan),
                            [fx, fz],
                            &mut memo,
                        );
                        Seam {
                            height: vertex.height,
                            normal: vertex.normal,
                            color: vertex.color,
                        }
                    }
                };
                seams.insert((x, z), value);
                value.height
            } else {
                let value = match self.samples.get(&(x, z)) {
                    Some(value) => *value,
                    None => {
                        sampled += 1;
                        let sample = self.surface.sample_with(fx, fz, &mut memo);
                        let water = sample.water;
                        // No trees in or beside the water, as generate_instances places them.
                        let near_water = water.is_wet()
                            || self
                                .surface
                                .shore_with(fx, fz, &mut memo)
                                .bank_height(sample.height)
                                .abs()
                                < 1.2;
                        let (cover, canopy) = if near_water {
                            (0.0, 0.0)
                        } else {
                            canopy(&self.surface, x, z, sample.biome)
                        };
                        Sample {
                            height: sample.height,
                            biome: sample.biome,
                            water: water.is_wet().then_some(water.surface),
                            cover,
                            canopy,
                        }
                    }
                };
                samples.insert((x, z), value);
                let ground = value.water.unwrap_or(value.height).max(value.height);
                heights.push(ground);
                positions.extend_from_slice(&[fx, ground + value.canopy, fz]);
                continue;
            };
            positions.extend_from_slice(&[fx, height, fz]);
            heights.push(height);
        }
        // The settlements' ways within [`FAR_WAYS`] of the centre (#266).
        let ways = {
            let middle = middle_of(center, self.chunk_size as f32);
            let reach =
                FAR_WAYS + f32::from(u16::try_from(self.ring.base_step).unwrap_or(64)) * 4.0;
            SettlementPlan::of_area(
                &self.surface,
                &crate::SettlementRules::MEDIEVAL,
                Bounds {
                    min: [middle[0] - reach, middle[1] - reach],
                    max: [middle[0] + reach, middle[1] + reach],
                },
            )
        };
        // Area-weighted face normals: the coarse mesh's own shading.
        let mut accumulated = vec![[0.0f32; 3]; keys.len()];
        for triangle in indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|i| i as usize);
            let p = |i: usize| [positions[i * 3], positions[i * 3 + 1], positions[i * 3 + 2]];
            let (pa, pb, pc) = (p(a), p(b), p(c));
            let u = [pb[0] - pa[0], pb[1] - pa[1], pb[2] - pa[2]];
            let v = [pc[0] - pa[0], pc[1] - pa[1], pc[2] - pa[2]];
            let n = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ];
            for i in [a, b, c] {
                for (axis, value) in n.iter().enumerate() {
                    accumulated[i][axis] += value;
                }
            }
        }
        let mut normals = Vec::with_capacity(keys.len() * 3);
        let mut colors = Vec::with_capacity(keys.len() * 3);
        for (index, key) in keys.iter().enumerate() {
            if seam[index] {
                let value = seams[key];
                normals.extend_from_slice(&value.normal);
                colors.extend_from_slice(&value.color);
                continue;
            }
            let [nx, ny, nz] = accumulated[index];
            let length = (nx * nx + ny * ny + nz * nz).sqrt();
            let normal = if length > 0.0 && ny > 0.0 {
                [nx / length, ny / length, nz / length]
            } else {
                [0.0, 1.0, 0.0]
            };
            let value = samples[key];
            let color = if value.water.is_some_and(|level| level > value.height) {
                FAR_WATER_COLOR
            } else {
                let slope = (1.0 - normal[1] * normal[1]).max(0.0).sqrt() / normal[1];
                let ground = terrain_color(heights[index], slope, value.biome);
                // Crowns over the ground where trees stand (#152).
                let ground: [f32; 3] = std::array::from_fn(|i| {
                    ground[i] + (CANOPY_COLOR[i] - ground[i]) * value.cover
                });
                // The ways near the eye (#266), as much as they cover round
                // the vertex.
                match far_way(
                    &ways,
                    middle_of(center, self.chunk_size as f32),
                    *key,
                    self.ring,
                ) {
                    Some((color, share)) => crate::ground::mix(ground, color, share),
                    None => ground,
                }
            };
            normals.extend_from_slice(&normal);
            colors.extend_from_slice(&color);
        }
        self.samples = samples;
        self.seams = seams;
        // The finest level in four quadrants around the centre chunk's centre,
        // each narrow enough for the shown chunks' grid; every coarser level
        // whole.
        let middle = [
            (i64::from(center.x) * self.chunk_size) as f32,
            (i64::from(center.z) * self.chunk_size) as f32,
        ];
        let mut parts: Vec<Vec<u32>> = Vec::new();
        for (level, &start) in level_starts.iter().enumerate() {
            let end = level_starts
                .get(level + 1)
                .copied()
                .unwrap_or(indices.len());
            let triangles = indices[start..end].as_chunks::<3>().0;
            if level > 0 {
                parts.push(indices[start..end].to_vec());
                continue;
            }
            let mut quadrants = vec![Vec::new(); 4];
            for triangle in triangles {
                let centroid = |axis: usize| {
                    triangle
                        .iter()
                        .map(|&i| positions[i as usize * 3 + axis])
                        .sum::<f32>()
                        / 3.0
                };
                let quadrant = usize::from(centroid(0) >= middle[0])
                    + 2 * usize::from(centroid(2) >= middle[1]);
                quadrants[quadrant].extend_from_slice(triangle);
            }
            parts.extend(quadrants);
        }
        let mut parts: Vec<FarPart> = parts
            .iter()
            .map(|part| FarPart::of(&positions, &normals, &colors, part))
            .collect();
        if self.normal_maps {
            self.bake_maps(&mut parts);
        }
        FarTerrainMesh {
            positions,
            normals,
            colors,
            indices,
            parts,
            sampled,
        }
    }
}

/// The mesh's vertices by world position, in the order cells first use them.
#[derive(Default)]
struct Builder {
    ids: HashMap<(i32, i32), u32>,
    keys: Vec<(i32, i32)>,
    seam: Vec<bool>,
    indices: Vec<u32>,
    /// Where each level's triangles start in `indices`.
    level_starts: Vec<usize>,
}

impl Builder {
    fn vertex(&mut self, x: i64, z: i64, seam: bool) -> u32 {
        let key = (x as i32, z as i32);
        let next = self.keys.len() as u32;
        let id = *self.ids.entry(key).or_insert(next);
        if id == next {
            self.keys.push(key);
            self.seam.push(seam);
        } else if seam {
            self.seam[id as usize] = true;
        }
        id
    }
}

#[cfg(test)]
mod tests;
