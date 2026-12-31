//! The ways (#259, #263, #266): roads, main streets and back lanes as
//! polylines with a kind, and the ground they make.
//!
//! - **Kinds as rule data.** Each way carries its [`WayStyle`] (width,
//!   surfaces, profile, edge), chosen by its level in the hierarchy, the
//!   settlement's size and the era ([`super::SettlementRules::way_style`]).
//!   Its surface follows from how far out it runs: a village street cobbled
//!   through the core gives way to gravel towards the edge ([`Way::surfaces`]).
//! - **Levelled ground.** Each way is levelled across its width to the
//!   ground's height along its middle, smoothed along it, easing back into
//!   the land over a shoulder: the road profile Galin et al. level the
//!   terrain under (*Procedural Generation of Roads*, 2010). The chunks' and
//!   the far terrain's vertices take the levelled height
//!   ([`super::SettlementPlan::levelled`]), so the drawn ground, the collision
//!   heightfield built from it and the road agree.
//! - **A surface of its own.** Each way is drawn as a ribbon along its centre
//!   line, as Unreal's landscape splines, EasyRoads3D and Cities: Skylines'
//!   road segments draw roads: UVs along it in metres, its edge fading into
//!   the ground and its surfaces cross-fading along it ([`ribbons`]). The
//!   ribbon is cut along the chunk's own drawn triangles, so it lies on the
//!   ground at every level of detail, a little above it, and is cut at the
//!   chunk's border, so neighbours never draw it twice.

use serde::Serialize;

use super::geometry::{Bounds, Rect, polyline_distance};
use super::rules::{WayStyle, WaySurface};
use crate::math::StableMath;
use crate::{TerrainSurface, noise::smoothstep};

/// What a way is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum WayKind {
    /// A road between two settlements.
    Road,
    /// A main street, from the green out to a gate.
    Street,
    /// The lane round the green.
    Ring,
    /// A back lane into the land between two main streets.
    Lane,
    /// A path within a plot (#268): from a door to the street, down a
    /// kitchen garden.
    Path,
    /// A patch of a plot's ground (#268): a bed's soil, a yard's earth.
    Patch,
}

impl WayKind {
    /// Whether it is a plot's ground (#268), not a way between plots: drawn
    /// as a way is, never levelled, and nothing keeps clear of it.
    pub fn is_ground(self) -> bool {
        matches!(self, Self::Path | Self::Patch)
    }
}

/// Every how many metres along a way its levelled height is kept.
pub const STATION: f32 = 1.0;

/// How far (m) either side along a way its height is averaged, twice: the
/// ripples of the ground go, its rises stay.
const SMOOTHING: f32 = 5.0;

/// Over how many metres beyond a way's edge its levelled ground eases back
/// into the land: inside the verge before the plots (`layout::VERGE`), so a
/// plot's ground and its house's footing are the land's.
pub const SHOULDER: f32 = 1.0;

/// How far (m) a way's levelled height may differ from the land under its
/// middle: more, and it follows the land the rest of the way.
const MOST_CUT: f32 = 0.8;

/// The steepest fall across a way (rise per metre) it keeps from the land: a
/// track on a gentle side slope leans with it, without banks.
const MOST_FALL: f32 = 0.1;

/// Over how many metres one surface gives way to the next along a way.
pub const TRANSITION: f32 = 5.0;

/// Over how many metres a way's surface fades in at its ends.
const END_FADE: f32 = 1.2;

/// A road, street or lane: a polyline with a kind.
#[derive(Clone, Debug, PartialEq)]
pub struct Way {
    pub points: Vec<[f32; 2]>,
    pub width: f32,
    pub kind: WayKind,
    /// What kind of way it is (#266).
    pub style: WayStyle,
    /// The spans of its length (m from its start) where it fords water.
    pub fords: Vec<[f32; 2]>,
    /// Its surfaces along it (#266): each from and to (m from its start),
    /// in order, touching.
    pub surfaces: Vec<([f32; 2], WaySurface)>,
    /// Its levelled height every [`STATION`] metres from its start (#266);
    /// empty for a way not levelled.
    pub heights: Vec<f32>,
    /// Its fall across it at each station (rise per metre towards [`side`]).
    pub falls: Vec<f32>,
    /// Its length up to each point.
    lengths: Vec<f32>,
    /// Its bounds, the width and shoulder included.
    pub bounds: Bounds,
}

/// Where a point lies from a way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Projection {
    /// How far along the way its nearest point lies, metres.
    pub along: f32,
    /// How far to its side (positive towards [`side`] of its direction).
    pub across: f32,
    /// How far beyond its nearer end, metres; 0 alongside it.
    pub beyond: f32,
    /// How far from its middle line, metres.
    pub distance: f32,
}

/// The side a way's `across` is measured towards, for direction `t`: `t`
/// turned a quarter clockwise seen from above (+y), so the ribbon's tangent
/// frame is right-handed with its UVs ([`ribbons`]).
pub fn side(t: [f32; 2]) -> [f32; 2] {
    [t[1], -t[0]]
}

impl Way {
    /// A way of `style` along `points`, one surface (`style`'s last) along
    /// all of it and not levelled.
    pub fn new(
        points: Vec<[f32; 2]>,
        style: WayStyle,
        kind: WayKind,
        fords: Vec<[f32; 2]>,
    ) -> Self {
        let mut lengths = Vec::with_capacity(points.len());
        let mut total = 0.0;
        for (k, point) in points.iter().enumerate() {
            if k > 0 {
                let before = points[k - 1];
                total += (point[0] - before[0]).stable_hypot(point[1] - before[1]);
            }
            lengths.push(total);
        }
        let surface = style.surface_at(f32::INFINITY);
        Self {
            bounds: Bounds::around(points.iter().copied()).grow(style.width * 0.5 + SHOULDER),
            points,
            width: style.width,
            kind,
            style,
            fords,
            surfaces: vec![([0.0, total], surface)],
            heights: Vec::new(),
            falls: Vec::new(),
            lengths,
        }
    }

    /// The way with its surfaces by how far out along it each lies from
    /// `centre`, a share of `radius` ([`WayStyle::surface_at`]), sampled every
    /// metre.
    pub(crate) fn surfaced(mut self, centre: [f32; 2], radius: f32) -> Self {
        let length = self.length();
        let steps = length.ceil().max(1.0) as usize;
        let mut surfaces: Vec<([f32; 2], WaySurface)> = Vec::new();
        for k in 0..=steps {
            let s = (k as f32).min(length);
            let p = self.at(s);
            let out = (p[0] - centre[0]).stable_hypot(p[1] - centre[1]) / radius.max(1.0);
            let surface = self.style.surface_at(out);
            match surfaces.last_mut() {
                Some((span, last)) if *last == surface => span[1] = s,
                Some((span, _)) => {
                    span[1] = s;
                    surfaces.push(([s, s], surface));
                }
                None => surfaces.push(([0.0, s], surface)),
            }
        }
        if let Some((span, _)) = surfaces.last_mut() {
            span[1] = length;
        }
        self.surfaces = surfaces;
        self
    }

    /// The way levelled (#266): its height every [`STATION`] metres, the
    /// land's along its middle on `surface`, averaged twice over
    /// [`SMOOTHING`] metres either side and kept within [`MOST_CUT`] of the
    /// land. Under water it is the bed's: a ford is not levelled.
    pub(crate) fn levelled(mut self, surface: &TerrainSurface) -> Self {
        let length = self.length();
        let count = (length / STATION).ceil() as usize + 1;
        let land: Vec<f32> = (0..count)
            .map(|k| {
                let [x, z] = self.at(k as f32 * STATION);
                surface.height(x, z)
            })
            .collect();
        let reach = (SMOOTHING / STATION).round() as isize;
        let average = |values: &[f32]| -> Vec<f32> {
            (0..values.len() as isize)
                .map(|k| {
                    let (first, last) = (
                        (k - reach).max(0),
                        (k + reach).min(values.len() as isize - 1),
                    );
                    let sum: f32 = values[first as usize..=last as usize].iter().sum();
                    sum / (last - first + 1) as f32
                })
                .collect()
        };
        let smooth = average(&average(&land));
        self.heights = smooth
            .iter()
            .zip(&land)
            .map(|(&smooth, &land)| land + (smooth - land).clamp(-MOST_CUT, MOST_CUT))
            .collect();
        // The fall across it: the land's, between its edges, smoothed the
        // same way and no steeper than a road's crossfall may be; a road on
        // a hillside is cut in level beyond that.
        let half = self.width * 0.5;
        let across: Vec<f32> = (0..count)
            .map(|k| {
                let s = k as f32 * STATION;
                let ([x, z], n) = (self.at(s), side(self.direction_at(s)));
                let edge =
                    |sign: f32| surface.height(x + n[0] * half * sign, z + n[1] * half * sign);
                (edge(1.0) - edge(-1.0)) / (2.0 * half).max(0.5)
            })
            .collect();
        self.falls = average(&average(&across))
            .into_iter()
            .map(|fall| fall.clamp(-MOST_FALL, MOST_FALL))
            .collect();
        self
    }

    /// How far outside the way's edge `point` lies, metres; negative on it.
    pub fn outside(&self, point: [f32; 2]) -> f32 {
        polyline_distance(point, &self.points) - self.width * 0.5
    }

    /// Where `point` lies from the way.
    pub fn project(&self, point: [f32; 2]) -> Projection {
        let mut best = Projection {
            along: 0.0,
            across: 0.0,
            beyond: 0.0,
            distance: f32::INFINITY,
        };
        let last = self.points.len().saturating_sub(2);
        for (k, pair) in self.points.windows(2).enumerate() {
            let [a, b] = [pair[0], pair[1]];
            let d = [b[0] - a[0], b[1] - a[1]];
            let length = d[0].stable_hypot(d[1]);
            if length <= 0.0 {
                continue;
            }
            let t = [d[0] / length, d[1] / length];
            let raw = (point[0] - a[0]) * t[0] + (point[1] - a[1]) * t[1];
            let along = raw.clamp(0.0, length);
            let foot = [a[0] + t[0] * along, a[1] + t[1] * along];
            let distance = (point[0] - foot[0]).stable_hypot(point[1] - foot[1]);
            if distance < best.distance {
                let s = side(t);
                let beyond = if k == 0 && raw < 0.0 {
                    -raw
                } else if k == last && raw > length {
                    raw - length
                } else {
                    0.0
                };
                best = Projection {
                    along: self.lengths[k] + along,
                    across: (point[0] - a[0]) * s[0] + (point[1] - a[1]) * s[1],
                    beyond,
                    distance,
                };
            }
        }
        best
    }

    /// The way's surface at `s` metres along it.
    pub fn surface_along(&self, s: f32) -> WaySurface {
        self.surfaces
            .iter()
            .find(|(span, _)| s <= span[1])
            .or(self.surfaces.last())
            .map_or(self.style.surface_at(f32::INFINITY), |(_, surface)| {
                *surface
            })
    }

    /// How far outside the way's surface `point` lies, metres (negative on
    /// it), and that surface: on a grass track, its ruts.
    pub fn off_surface(&self, point: [f32; 2]) -> (f32, WaySurface) {
        let p = self.project(point);
        let off = self.style.off_surface(p.across);
        // Beyond an end: as far off as across it, and on past the end.
        let off = if p.beyond > 0.0 {
            p.beyond.stable_hypot(off.max(0.0))
        } else {
            off
        };
        (off, self.surface_along(p.along))
    }

    /// The levelled ground at `point`: its height and how much of the
    /// ground there takes it, `0` to `1` (whole across the way, easing out
    /// over the [`SHOULDER`]); `None` off it or where it is not levelled.
    pub fn level(&self, point: [f32; 2]) -> Option<(f32, f32)> {
        if self.heights.is_empty() || !self.bounds.contains(point) {
            return None;
        }
        let p = self.project(point);
        let half = self.width * 0.5;
        let weight = 1.0 - smoothstep(half, half + SHOULDER, p.distance);
        if weight <= 0.0 {
            return None;
        }
        let at = (p.along / STATION).clamp(0.0, (self.heights.len() - 1) as f32);
        let k = (at.floor() as usize).min(self.heights.len().saturating_sub(2));
        let t = at - k as f32;
        let along = |values: &[f32]| match (values.get(k), values.get(k + 1)) {
            (Some(&here), Some(&next)) => here + (next - here) * t,
            (Some(&here), None) => here,
            _ => 0.0,
        };
        // Across, to its edge: the shoulder beyond keeps the edge's height.
        let across = p.across.clamp(-half, half);
        Some((along(&self.heights) + along(&self.falls) * across, weight))
    }

    /// Whether the way, `margin` metres wider each side, crosses `rect`.
    pub fn crosses(&self, rect: &Rect, margin: f32) -> bool {
        let grown = rect.grow(self.width * 0.5 + margin);
        self.points
            .windows(2)
            .any(|pair| grown.crosses(pair[0], pair[1]))
    }

    /// Its length along its points, metres.
    pub fn length(&self) -> f32 {
        self.lengths.last().copied().unwrap_or(0.0)
    }

    /// The point `s` metres along it, clamped to its ends.
    pub fn at(&self, s: f32) -> [f32; 2] {
        let s = s.max(0.0);
        let k = self.lengths.partition_point(|&l| l <= s);
        if k == 0 {
            return self.points.first().copied().unwrap_or([0.0, 0.0]);
        }
        if k >= self.points.len() {
            return *self.points.last().unwrap();
        }
        let (a, b) = (self.points[k - 1], self.points[k]);
        let length = self.lengths[k] - self.lengths[k - 1];
        let t = if length > 0.0 {
            (s - self.lengths[k - 1]) / length
        } else {
            0.0
        };
        [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
    }

    /// Its direction at `s` metres along it, a unit vector: across a metre
    /// round `s`, so a bend's corner turns smoothly.
    pub fn direction_at(&self, s: f32) -> [f32; 2] {
        let length = self.length();
        let (a, b) = (
            self.at((s - 0.75).max(0.0)),
            self.at((s + 0.75).min(length)),
        );
        let d = [b[0] - a[0], b[1] - a[1]];
        let n = d[0].stable_hypot(d[1]);
        if n > 1e-6 {
            [d[0] / n, d[1] / n]
        } else {
            [1.0, 0.0]
        }
    }

    /// The first point along it `radius` from `centre`, if it reaches that
    /// far out.
    pub(crate) fn reaching(&self, centre: [f32; 2], radius: f32) -> Option<[f32; 2]> {
        let distance = |p: [f32; 2]| (p[0] - centre[0]).stable_hypot(p[1] - centre[1]);
        for pair in self.points.windows(2) {
            let [a, b] = [pair[0], pair[1]];
            let (da, db) = (distance(a), distance(b));
            if da <= radius && db >= radius {
                let t = if db > da {
                    (radius - da) / (db - da)
                } else {
                    0.0
                };
                return Some([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
            }
        }
        None
    }
}

/// One surface of the ways crossing a chunk, drawn as one mesh (#266):
/// world-space positions on the chunk's drawn ground, a little above it,
/// its normals, UVs in metres (across, along), tangents along the UVs' u
/// (xyz and glTF's bitangent sign) and each vertex's coverage, `0` at the
/// edges and ends to `1`.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WayMesh {
    pub surface: WaySurface,
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    pub uvs: Vec<f32>,
    pub tangents: Vec<f32>,
    pub coverage: Vec<f32>,
    pub indices: Vec<u32>,
}

impl WayMesh {
    pub fn vertices(&self) -> usize {
        self.positions.len() / 3
    }
}

/// Floats a way vertex packs into ([`pack_ways`]): position, normal, UV,
/// tangent and its sign, coverage and surface index.
pub const WAY_FLOATS: usize = 14;

/// The ways' meshes packed for the browser lanes (#266): [`WAY_FLOATS`]
/// floats a vertex, and the indices, into the packed vertices.
pub fn pack_ways(meshes: &[WayMesh]) -> (Vec<f32>, Vec<u32>) {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for mesh in meshes {
        let first = (vertices.len() / WAY_FLOATS) as u32;
        for k in 0..mesh.vertices() {
            vertices.extend_from_slice(&mesh.positions[k * 3..k * 3 + 3]);
            vertices.extend_from_slice(&mesh.normals[k * 3..k * 3 + 3]);
            vertices.extend_from_slice(&mesh.uvs[k * 2..k * 2 + 2]);
            vertices.extend_from_slice(&mesh.tangents[k * 4..k * 4 + 4]);
            vertices.push(mesh.coverage[k]);
            vertices.push(f32::from(mesh.surface.index()));
        }
        indices.extend(mesh.indices.iter().map(|&i| i + first));
    }
    (vertices, indices)
}

/// The meshes [`pack_ways`] packed, by surface; malformed data gives none.
pub fn unpack_ways(vertices: &[f32], indices: &[u32]) -> Vec<WayMesh> {
    let count = vertices.len() / WAY_FLOATS;
    if vertices.len() % WAY_FLOATS != 0 || indices.len() % 3 != 0 {
        return Vec::new();
    }
    let mut meshes: Vec<WayMesh> = Vec::new();
    let mut remap: Vec<(usize, u32)> = vec![(usize::MAX, 0); count];
    for triangle in indices.chunks_exact(3) {
        if triangle.iter().any(|&i| i as usize >= count) {
            return Vec::new();
        }
        let surface = vertices[triangle[0] as usize * WAY_FLOATS + 13];
        let Some(surface) = WaySurface::of_index(surface as u8) else {
            continue;
        };
        let mesh = match meshes.iter().position(|m| m.surface == surface) {
            Some(index) => index,
            None => {
                meshes.push(WayMesh {
                    surface,
                    ..WayMesh::default()
                });
                meshes.len() - 1
            }
        };
        for &index in triangle {
            let index = index as usize;
            if remap[index].0 != mesh {
                let m = &mut meshes[mesh];
                let v = &vertices[index * WAY_FLOATS..(index + 1) * WAY_FLOATS];
                remap[index] = (mesh, m.vertices() as u32);
                m.positions.extend_from_slice(&v[0..3]);
                m.normals.extend_from_slice(&v[3..6]);
                m.uvs.extend_from_slice(&v[6..8]);
                m.tangents.extend_from_slice(&v[8..12]);
                m.coverage.push(v[12]);
            }
            meshes[mesh].indices.push(remap[index].1);
        }
    }
    meshes
}

/// How far (m) a way's ribbon floats above the drawn ground on a lattice of
/// `step` metres: more on coarser lattices, which lie farther from the eye.
/// A bridge until render-engine draws decals with a depth bias
/// (render-engine#598).
pub fn ribbon_lift(step: f32) -> f32 {
    0.02 + 0.012 * step
}

/// The drawn ground of a chunk: its lattice's vertices, which the ribbons
/// lie on.
pub struct Ground<'a> {
    /// The lattice's first vertex, world x and z.
    pub origin: [f32; 2],
    pub step: f32,
    pub resolution: u32,
    /// `(resolution + 1)²` vertices, row by row (z), 3 floats each.
    pub positions: &'a [f32],
    pub normals: &'a [f32],
    /// How wet each vertex is (`ChunkSnapshot::wetness`): a way's surface
    /// fades out onto wet banks and is not drawn under water, where its
    /// ford is the bed's gravel.
    pub wetness: &'a [f32],
}

/// A ribbon vertex before it is laid on the ground: world x and z, UV in
/// metres and coverage.
#[derive(Clone, Copy, Debug)]
struct Flat {
    x: f32,
    z: f32,
    u: f32,
    v: f32,
    coverage: f32,
    tangent: [f32; 2],
}

impl Flat {
    fn lerp(self, other: Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Self {
            x: mix(self.x, other.x),
            z: mix(self.z, other.z),
            u: mix(self.u, other.u),
            v: mix(self.v, other.v),
            coverage: mix(self.coverage, other.coverage),
            tangent: [
                mix(self.tangent[0], other.tangent[0]),
                mix(self.tangent[1], other.tangent[1]),
            ],
        }
    }
}

/// Clips `polygon` to the half-plane where `inside` is not negative.
fn clip(polygon: &[Flat], inside: impl Fn(&Flat) -> f32) -> Vec<Flat> {
    let mut out = Vec::with_capacity(polygon.len() + 2);
    for (k, &a) in polygon.iter().enumerate() {
        let b = polygon[(k + 1) % polygon.len()];
        let (da, db) = (inside(&a), inside(&b));
        if da >= 0.0 {
            out.push(a);
        }
        if (da >= 0.0) != (db >= 0.0) {
            out.push(a.lerp(b, da / (da - db)));
        }
    }
    out
}

/// One surface's mesh being built, its vertices shared by position.
#[derive(Default)]
struct Builder {
    mesh: WayMesh,
    shared: std::collections::HashMap<(i64, i64), u32>,
}

impl Builder {
    fn vertex(
        &mut self,
        ground: &Ground,
        flat: Flat,
        cell: [usize; 3],
        weights: [f32; 3],
        lift: f32,
    ) -> u32 {
        // A strip's vertex at one place is the same wherever it is cut: its
        // attributes are continuous along and across it.
        let key = (
            (flat.x * 1024.0).round() as i64,
            (flat.z * 1024.0).round() as i64,
        );
        if let Some(&index) = self.shared.get(&key) {
            return index;
        }
        let corner = |k: usize, axis: usize| ground.positions[cell[k] * 3 + axis];
        let normal = |k: usize, axis: usize| ground.normals[cell[k] * 3 + axis];
        let blend = |f: &dyn Fn(usize, usize) -> f32, axis: usize| {
            (0..3).map(|k| f(k, axis) * weights[k]).sum::<f32>()
        };
        let y = blend(&corner, 1) + lift;
        let wet = (0..3)
            .map(|k| ground.wetness.get(cell[k]).copied().unwrap_or(0.0) * weights[k])
            .sum::<f32>();
        let coverage = flat.coverage * (1.0 - smoothstep(0.1, 0.6, wet));
        let mut n = [blend(&normal, 0), blend(&normal, 1), blend(&normal, 2)];
        let length = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-6);
        n = n.map(|c| c / length);
        // The tangent: the ribbon's u direction, in the ground's plane.
        let t = [flat.tangent[0], 0.0, flat.tangent[1]];
        let dot = t[0] * n[0] + t[1] * n[1] + t[2] * n[2];
        let mut t = [t[0] - n[0] * dot, t[1] - n[1] * dot, t[2] - n[2] * dot];
        let tl = (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt().max(1e-6);
        t = t.map(|c| c / tl);
        let mesh = &mut self.mesh;
        let index = mesh.vertices() as u32;
        mesh.positions.extend_from_slice(&[flat.x, y, flat.z]);
        mesh.normals.extend_from_slice(&n);
        mesh.uvs.extend_from_slice(&[flat.u, flat.v]);
        mesh.tangents.extend_from_slice(&[t[0], t[1], t[2], 1.0]);
        mesh.coverage.push(coverage.clamp(0.0, 1.0));
        self.shared.insert(key, index);
        index
    }
}

/// The ribbons of `ways` on `ground` (#266), one mesh per surface: each way's
/// strips (its whole width, or a grass track's two ruts), every
/// [`ribbon_station`] metres along it, their edges and ends fading and one
/// surface cross-fading into the next over [`TRANSITION`] metres; cut along
/// the ground's drawn triangles (cell by cell, each split on its `b`–`c`
/// diagonal as the chunk's indices are), so every piece lies in one
/// triangle's plane, [`ribbon_lift`] above it, and none leaves the chunk.
pub fn ribbons<'a>(ways: impl IntoIterator<Item = &'a Way>, ground: &Ground) -> Vec<WayMesh> {
    let mut builders: Vec<Builder> = Vec::new();
    let size = ground.step * ground.resolution as f32;
    let area = Bounds {
        min: ground.origin,
        max: [ground.origin[0] + size, ground.origin[1] + size],
    };
    let lift = ribbon_lift(ground.step);
    let along_step = ribbon_station(ground.step);
    for way in ways {
        let reach = way.width * 0.5 + way.style.edge;
        if !way.bounds.grow(way.style.edge).intersects(&area) || way.points.len() < 2 {
            continue;
        }
        let length = way.length();
        for (index, &(span, surface)) in way.surfaces.iter().enumerate() {
            // Each surface reaches half a transition into its neighbours,
            // fading there; a way's own ends fade in.
            let first = index == 0;
            let last = index + 1 == way.surfaces.len();
            // A plot's patch of ground ends as crisply as its edges (#268).
            let end = match way.kind {
                WayKind::Patch => way.style.edge.max(0.05),
                _ => END_FADE,
            };
            let fade_in = if first { end } else { TRANSITION };
            let fade_out = if last { end } else { TRANSITION };
            let from = if first {
                0.0
            } else {
                span[0] - TRANSITION * 0.5
            };
            let to = if last {
                length
            } else {
                span[1] + TRANSITION * 0.5
            };
            if to <= from {
                continue;
            }
            let builder = match builders.iter().position(|b| b.mesh.surface == surface) {
                Some(k) => k,
                None => {
                    builders.push(Builder {
                        mesh: WayMesh {
                            surface,
                            ..WayMesh::default()
                        },
                        ..Builder::default()
                    });
                    builders.len() - 1
                }
            };
            let stations = ((to - from) / along_step).ceil().max(1.0) as usize;
            let station = |k: usize| from + (to - from) * k as f32 / stations as f32;
            for [offset, half] in way.style.strips() {
                // Vertices are shared within one strip, whose attributes
                // are continuous, never between ways or strips.
                builders[builder].shared.clear();
                let edge = way.style.edge.min(half);
                let columns = [
                    -half - way.style.edge,
                    -half + edge,
                    half - edge,
                    half + way.style.edge,
                ]
                .map(|c| c + offset);
                let alphas = [0.0, 1.0, 1.0, 0.0];
                let row = |s: f32| -> [Flat; 4] {
                    let c = way.at(s);
                    let t = way.direction_at(s);
                    let n = side(t);
                    let ramp =
                        smoothstep(0.0, fade_in, s - from) * smoothstep(0.0, fade_out, to - s);
                    std::array::from_fn(|k| Flat {
                        x: c[0] + n[0] * columns[k],
                        z: c[1] + n[1] * columns[k],
                        u: columns[k],
                        v: s,
                        coverage: alphas[k] * ramp,
                        tangent: n,
                    })
                };
                let mut before = row(station(0));
                for k in 1..=stations {
                    let after = row(station(k));
                    let near = |p: &Flat| area.grow(reach).contains([p.x, p.z]);
                    if before.iter().chain(&after).any(near) {
                        for j in 0..3 {
                            // Counter-clockwise seen from above: the
                            // ground's own winding, facing up.
                            let quad = [before[j], after[j], after[j + 1], before[j + 1]];
                            for triangle in
                                [[quad[0], quad[1], quad[2]], [quad[0], quad[2], quad[3]]]
                            {
                                if triangle.iter().all(|p| p.coverage <= 0.0) {
                                    continue;
                                }
                                // Folded over on the inside of a bend tighter than
                                // the strip is wide: facing down, its neighbours
                                // cover it.
                                let [a, b, c] = triangle;
                                if (b.x - a.x) * (c.z - a.z) - (c.x - a.x) * (b.z - a.z) >= 0.0 {
                                    continue;
                                }
                                lay(&mut builders[builder], ground, &triangle, lift);
                            }
                        }
                    }
                    before = after;
                }
            }
        }
    }
    builders
        .into_iter()
        .map(|b| b.mesh)
        .filter(|mesh| !mesh.indices.is_empty())
        .collect()
}

/// Every how many metres along a way a ribbon on a lattice of `step` metres
/// keeps a row: as fine as the lattice, at most 2 m.
pub fn ribbon_station(step: f32) -> f32 {
    step.clamp(1.0, 2.0)
}

/// Lays one flat ribbon triangle on `ground`: cut along the cells and
/// triangles of the lattice it crosses.
fn lay(builder: &mut Builder, ground: &Ground, triangle: &[Flat; 3], lift: f32) {
    let side = ground.resolution as usize + 1;
    let cell_of = |value: f32, origin: f32| (value - origin) / ground.step;
    let (mut min, mut max) = ([f32::MAX; 2], [f32::MIN; 2]);
    for p in triangle {
        min = [min[0].min(p.x), min[1].min(p.z)];
        max = [max[0].max(p.x), max[1].max(p.z)];
    }
    let last = ground.resolution as i64 - 1;
    let range = |lo: f32, hi: f32, origin: f32| {
        let a = (cell_of(lo, origin).floor() as i64).clamp(0, last);
        let b = (cell_of(hi, origin).floor() as i64).clamp(0, last);
        (a, b)
    };
    let (c0, c1) = range(min[0], max[0], ground.origin[0]);
    let (r0, r1) = range(min[1], max[1], ground.origin[1]);
    // Off the chunk on a side: nothing to lay.
    let size = ground.step * ground.resolution as f32;
    if max[0] < ground.origin[0]
        || max[1] < ground.origin[1]
        || min[0] > ground.origin[0] + size
        || min[1] > ground.origin[1] + size
    {
        return;
    }
    for row in r0..=r1 {
        for column in c0..=c1 {
            let x0 = ground.origin[0] + column as f32 * ground.step;
            let z0 = ground.origin[1] + row as f32 * ground.step;
            let (x1, z1) = (x0 + ground.step, z0 + ground.step);
            let mut cell = clip(triangle, |p| p.x - x0);
            cell = clip(&cell, |p| x1 - p.x);
            cell = clip(&cell, |p| p.z - z0);
            cell = clip(&cell, |p| z1 - p.z);
            if cell.len() < 3 {
                continue;
            }
            let a = row as usize * side + column as usize;
            let (b, c, d) = (a + 1, a + side, a + side + 1);
            // The cell's two triangles, split on its b–c diagonal: [a, c, b]
            // where its local u + v ≤ 1, [b, c, d] beyond.
            let local = |p: &Flat| ((p.x - x0) / ground.step, (p.z - z0) / ground.step);
            for upper in [false, true] {
                let piece = clip(&cell, |p| {
                    let (u, v) = local(p);
                    if upper { u + v - 1.0 } else { 1.0 - u - v }
                });
                if piece.len() < 3 || area(&piece) < 1e-5 {
                    continue;
                }
                let indices: Vec<u32> = piece
                    .iter()
                    .map(|p| {
                        let (u, v) = local(p);
                        let (corners, weights) = if upper {
                            // b (1,0), c (0,1), d (1,1).
                            ([b, c, d], [1.0 - v, 1.0 - u, u + v - 1.0])
                        } else {
                            // a (0,0), c (0,1), b (1,0).
                            ([a, c, b], [1.0 - u - v, v, u])
                        };
                        builder.vertex(ground, *p, corners, weights, lift)
                    })
                    .collect();
                for k in 1..indices.len() - 1 {
                    let tri = [indices[0], indices[k], indices[k + 1]];
                    if tri[0] == tri[1]
                        || tri[1] == tri[2]
                        || tri[0] == tri[2]
                        || tri
                            .iter()
                            .all(|&i| builder.mesh.coverage[i as usize] <= 0.0)
                    {
                        continue;
                    }
                    builder.mesh.indices.extend_from_slice(&tri);
                }
            }
        }
    }
}

/// The area of a flat polygon, square metres.
fn area(polygon: &[Flat]) -> f32 {
    let mut twice = 0.0;
    for (k, a) in polygon.iter().enumerate() {
        let b = polygon[(k + 1) % polygon.len()];
        twice += a.x * b.z - b.x * a.z;
    }
    twice.abs() * 0.5
}
