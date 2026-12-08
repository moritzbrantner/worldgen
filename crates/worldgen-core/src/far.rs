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

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;

use crate::{Biome, ChunkCoord, TerrainSurface, shore_color, surface::WaterMemo, terrain_color};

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

/// The lake and river tint of the far ring: open water seen from afar, a dark
/// blue-green that reflects some sky (linear).
pub const FAR_WATER_COLOR: [f32; 3] = [0.05, 0.10, 0.12];

#[derive(Debug, Clone, Copy)]
struct Sample {
    height: f32,
    biome: Biome,
    /// The water level where the point is wet.
    water: Option<f32>,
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
        }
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
            self.level(&mut builder, *square, self.ring.step(level as u32), inner);
        }
        self.finish(builder)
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

    fn finish(&mut self, builder: Builder) -> FarTerrainMesh {
        let Builder {
            keys,
            seam,
            indices,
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
                        let sample = self.surface.sample_with(fx, fz, &mut memo);
                        let gradient = self.surface.gradient_with(fx, fz, &mut memo);
                        let shore = self.surface.shore_with(fx, fz, &mut memo);
                        Seam {
                            height: sample.height,
                            normal: gradient.normal,
                            color: shore_color(
                                terrain_color(sample.height, gradient.slope, sample.biome),
                                sample.height,
                                sample.water_depth(),
                                &shore,
                            ),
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
                        Sample {
                            height: sample.height,
                            biome: sample.biome,
                            water: sample.water.is_wet().then_some(sample.water.surface),
                        }
                    }
                };
                samples.insert((x, z), value);
                value.water.unwrap_or(value.height).max(value.height)
            };
            positions.extend_from_slice(&[fx, height, fz]);
            heights.push(height);
        }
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
                terrain_color(heights[index], slope, value.biome)
            };
            normals.extend_from_slice(&normal);
            colors.extend_from_slice(&color);
        }
        self.samples = samples;
        self.seams = seams;
        FarTerrainMesh {
            positions,
            normals,
            colors,
            indices,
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
