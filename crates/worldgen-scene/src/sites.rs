//! Where the ivy and moss fit on the trees and rocks the kits draw (`docs/ivy-and-moss.md`),
//! measured on the kits' meshes through render-engine's kit reader. The page's generation worker
//! places the ivy and moss without any kit, so `worldgen_forest::overgrowth` carries what it
//! needs of them as tables ([`worldgen_forest::overgrowth::TRUNKS`],
//! [`worldgen_forest::overgrowth::ROCK_TOPS`]); `cargo run -p worldgen-scene --example
//! overgrowth_sites` prints them from the fetched kits, and the kit tests hold them to the kits.
//!
//! A bridge until the tree and rock kits declare a trunk's radius and the sites moss lies on
//! (asset-tooling, `docs/ivy-and-moss.md`): worldgen measures nothing here once they do.

use glam::{Quat, Vec2, Vec3};
use render_engine::material::AlphaMode;
use render_engine_kits::{Files, Kit};

/// One primitive's triangles in the piece's frame.
type Triangles = Vec<[Vec3; 3]>;

/// The opaque triangles of `key`'s finest level: a tree's bark (not its twig cores), a rock's
/// stone.
fn opaque<F: Files>(kit: &Kit<F>, key: &str) -> Result<Triangles, String> {
    let scene = kit.scene(key, "default").map_err(|e| e.to_string())?;
    let mut triangles = Vec::new();
    for part in &scene.parts {
        if part.material.material.alpha_mode != AlphaMode::Opaque
            || part.material.name.contains("Twigs")
        {
            continue;
        }
        let mesh = &part.mesh;
        for tri in mesh.indices.as_chunks::<3>().0 {
            triangles.push(tri.map(|i| mesh.positions[i as usize]));
        }
    }
    Ok(triangles)
}

/// Every triangle's crossing with the plane at height `y`, as (x, z) points.
fn section(triangles: &[[Vec3; 3]], y: f32) -> Vec<Vec2> {
    let mut points = Vec::new();
    for tri in triangles {
        for (a, b) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            if (a.y - y) * (b.y - y) < 0.0 {
                let p = a + (b - a) * ((y - a.y) / (b.y - a.y));
                points.push(Vec2::new(p.x, p.z));
            }
        }
    }
    points
}

fn percentile(values: &mut [f32], share: f32) -> f32 {
    values.sort_by(f32::total_cmp);
    let at = ((values.len() - 1) as f32 * share).round() as usize;
    values[at]
}

fn centre(points: &[Vec2]) -> Vec2 {
    let (min, max) = points.iter().fold(
        (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN)),
        |(lo, hi), p| (lo.min(*p), hi.max(*p)),
    );
    (min + max) * 0.5
}

/// The trunk's loop at `heights`: the section's points within 1.2 m of the axis (roots and
/// limbs reach further), centred on their box, its outer tenth dropped and centred again; the
/// mean of the median distances from the centre and the mean centre.
fn ring(triangles: &[[Vec3; 3]], heights: &[f32]) -> Option<(f32, Vec2)> {
    let (mut radii, mut centres) = (Vec::new(), Vec::new());
    for &y in heights {
        let points: Vec<Vec2> = section(triangles, y)
            .into_iter()
            .filter(|p| p.length() < 1.2)
            .collect();
        if points.len() < 6 {
            return None;
        }
        let first = centre(&points);
        let mut d: Vec<f32> = points.iter().map(|p| (*p - first).length()).collect();
        let cut = percentile(&mut d, 0.9);
        let kept: Vec<Vec2> = points
            .iter()
            .copied()
            .filter(|p| (*p - first).length() <= cut)
            .collect();
        let c = centre(&kept);
        let mut d: Vec<f32> = kept.iter().map(|p| (*p - c).length()).collect();
        radii.push(percentile(&mut d, 0.5));
        centres.push(c);
    }
    let n = heights.len() as f32;
    Some((
        radii.iter().sum::<f32>() / n,
        centres.iter().sum::<Vec2>() / n,
    ))
}

/// A tree model's bark ([`worldgen_forest::overgrowth::Trunk`]): its radius about the trunk's
/// axis at the foot (0.15 and 0.25 m up) and at 0.8, 1.2 and 1.6 m, and the axis' offset (x, z)
/// there, on its finest level. `None` where the model has no trunk there.
pub fn trunk<F: Files>(kit: &Kit<F>, key: &str) -> Result<Option<(f32, f32, Vec2)>, String> {
    let bark = opaque(kit, key)?;
    let Some((foot, _)) = ring(&bark, &[0.15, 0.25]) else {
        return Ok(None);
    };
    Ok(ring(&bark, &[0.8, 1.2, 1.6]).map(|(middle, axis)| (foot, middle, axis)))
}

/// The upward-facing triangles of a piece, binned on an (x, z) grid, to cast rays straight down.
pub struct Surface {
    triangles: Triangles,
    min: Vec2,
    cell: f32,
    columns: usize,
    rows: usize,
    bins: Vec<Vec<u32>>,
}

impl Surface {
    /// `key`'s finest level's opaque surface, facing up.
    pub fn of<F: Files>(kit: &Kit<F>, key: &str) -> Result<Self, String> {
        let triangles: Triangles = opaque(kit, key)?
            .into_iter()
            .filter(|[a, b, c]| (*b - *a).cross(*c - *a).y > 1e-9)
            .collect();
        Ok(Self::new(triangles))
    }

    fn new(triangles: Triangles) -> Self {
        let xz = |p: Vec3| Vec2::new(p.x, p.z);
        let (min, max) = triangles.iter().flatten().fold(
            (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN)),
            |(lo, hi), p| (lo.min(xz(*p)), hi.max(xz(*p))),
        );
        let cell = 0.25;
        let size = (max - min).max(Vec2::splat(cell));
        let columns = (size.x / cell).ceil() as usize + 1;
        let rows = (size.y / cell).ceil() as usize + 1;
        let mut bins = vec![Vec::new(); columns * rows];
        for (index, tri) in triangles.iter().enumerate() {
            let lo = tri.iter().fold(Vec2::splat(f32::MAX), |m, p| m.min(xz(*p)));
            let hi = tri.iter().fold(Vec2::splat(f32::MIN), |m, p| m.max(xz(*p)));
            let (c0, r0) = (((lo - min) / cell).floor().max(Vec2::ZERO)).into();
            let (c1, r1) = (((hi - min) / cell).floor()).into();
            for r in (r0 as usize)..=(r1 as usize).min(rows - 1) {
                for c in (c0 as usize)..=(c1 as usize).min(columns - 1) {
                    bins[r * columns + c].push(index as u32);
                }
            }
        }
        Self {
            triangles,
            min,
            cell,
            columns,
            rows,
            bins,
        }
    }

    /// The bounds of the surface in (x, z).
    pub fn extent(&self) -> (Vec2, Vec2) {
        let size = Vec2::new(self.columns as f32, self.rows as f32) * self.cell;
        (self.min, self.min + size)
    }

    /// The highest surface straight down at `(x, z)` and its normal, `None` where no ray hits.
    pub fn top(&self, x: f32, z: f32) -> Option<(f32, Vec3)> {
        let at = (Vec2::new(x, z) - self.min) / self.cell;
        if at.x < 0.0 || at.y < 0.0 {
            return None;
        }
        let (c, r) = (at.x as usize, at.y as usize);
        if c >= self.columns || r >= self.rows {
            return None;
        }
        let mut best: Option<(f32, Vec3)> = None;
        for &index in &self.bins[r * self.columns + c] {
            let [a, b, c] = self.triangles[index as usize];
            let (v0, v1) = (
                Vec2::new(c.x - a.x, c.z - a.z),
                Vec2::new(b.x - a.x, b.z - a.z),
            );
            let v2 = Vec2::new(x - a.x, z - a.z);
            let (d00, d01, d11) = (v0.dot(v0), v0.dot(v1), v1.dot(v1));
            let (d20, d21) = (v2.dot(v0), v2.dot(v1));
            let den = d00 * d11 - d01 * d01;
            if den.abs() < 1e-12 {
                continue;
            }
            let u = (d11 * d20 - d01 * d21) / den;
            let v = (d00 * d21 - d01 * d20) / den;
            if u < 0.0 || v < 0.0 || u + v > 1.0 {
                continue;
            }
            let y = a.y + u * (c.y - a.y) + v * (b.y - a.y);
            if best.is_none_or(|(top, _)| y > top) {
                best = Some((y, (b - a).cross(c - a).normalize()));
            }
        }
        best
    }
}

/// A moss cap's footprint as its kit declares it (`moss.kit.top-cap`'s bounds): half its width
/// (x) and depth (z), and its centre along z.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cap {
    pub half: Vec2,
    pub centre_z: f32,
}

/// The moss kit's `top-cap` footprint, from its declared bounds.
pub fn moss_cap<F: Files>(kit: &Kit<F>) -> Option<Cap> {
    let (min, max) = kit.piece("moss.kit.top-cap")?.bounds()?;
    Some(Cap {
        half: Vec2::new(max.x - min.x, max.z - min.z) * 0.5,
        centre_z: (max.z + min.z) * 0.5,
    })
}

/// How far a cap may hang over the stone anywhere under its footprint (m, at the cap's scale
/// 1 of the site): 3 cm, 3.5 cm on the rounded river boulders, under the moss's 4 cm tufts; lower, the
/// mat sinks into rough stone and does not show.
pub fn float_tolerance(release: &str) -> f32 {
    if release == "river-stones" {
        0.035
    } else {
        0.03
    }
}

/// How far the stone may reach into a cap at most: half the moss's 4 cm tufts, so they show
/// everywhere over it.
const POKE: f32 = 0.02;

/// A site measured for a moss cap: its centre and normal in the piece's frame and its scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Site {
    pub centre: Vec3,
    pub normal: Vec3,
    pub scale: f32,
    /// Its turn about +y (radians) before it is tipped onto the plane.
    pub turn: f32,
}

/// The turns a cap is tried at on a site: along and across a narrow top, and both diagonals.
pub const TURNS: [f32; 4] = [
    0.0,
    std::f32::consts::FRAC_PI_2,
    std::f32::consts::FRAC_PI_4,
    -std::f32::consts::FRAC_PI_4,
];

/// The cap's samples at `scale`, turned by `turn`, round `(x, z)`: 7 across, 9 along.
fn cap_samples(cap: Cap, x: f32, z: f32, scale: f32, turn: f32) -> impl Iterator<Item = Vec2> {
    let turn = Quat::from_rotation_y(turn);
    (0..9).flat_map(move |j| {
        (0..7).map(move |i| {
            let u = (-1.0 + 2.0 * i as f32 / 6.0) * cap.half.x * scale;
            let w = ((-1.0 + 2.0 * j as f32 / 8.0) * cap.half.y + cap.centre_z) * scale;
            let d = turn * Vec3::new(u, 0.0, w);
            Vec2::new(x + d.x, z + d.z)
        })
    })
}

/// The plane a cap of `scale`, turned by `turn`, at `(x, z)` lies on: the least-squares plane
/// through the surface under its footprint, moved to [`POKE`] under the stone's highest point
/// there. `None` where the footprint runs off the stone, the plane is steeper than 0.85 or the
/// cap would hang more than `tolerance` over the stone's lowest point (the stone is not flat
/// enough under it).
pub fn cap_plane(
    surface: &Surface,
    cap: Cap,
    x: f32,
    z: f32,
    scale: f32,
    turn: f32,
    tolerance: f32,
) -> Option<Site> {
    let samples: Vec<(Vec2, f32)> = cap_samples(cap, x, z, scale, turn)
        .map(|p| Some((p, surface.top(p.x, p.y)?.0)))
        .collect::<Option<_>>()?;
    // Least squares: h = a x + b z + c, about the centre.
    let n = samples.len() as f64;
    let (mut sx, mut sz, mut sh) = (0.0f64, 0.0f64, 0.0f64);
    for (p, h) in &samples {
        sx += f64::from(p.x - x);
        sz += f64::from(p.y - z);
        sh += f64::from(*h);
    }
    let (mx, mz, mh) = (sx / n, sz / n, sh / n);
    let (mut xx, mut xz, mut zz, mut xh, mut zh) = (0.0f64, 0.0, 0.0, 0.0, 0.0);
    for (p, h) in &samples {
        let (dx, dz, dh) = (
            f64::from(p.x - x) - mx,
            f64::from(p.y - z) - mz,
            f64::from(*h) - mh,
        );
        xx += dx * dx;
        xz += dx * dz;
        zz += dz * dz;
        xh += dx * dh;
        zh += dz * dh;
    }
    let det = xx * zz - xz * xz;
    if det.abs() < 1e-12 {
        return None;
    }
    let a = (xh * zz - zh * xz) / det;
    let b = (zh * xx - xh * xz) / det;
    let c = mh - a * mx - b * mz;
    let plane = |p: Vec2| (a * f64::from(p.x - x) + b * f64::from(p.y - z) + c) as f32;
    // The stone above and below the plane: the cap lies [`POKE`] under its highest point, so
    // its tufts show everywhere, and may hang `tolerance` over its lowest.
    let (low, high) = samples
        .iter()
        .map(|(p, h)| h - plane(*p))
        .fold((f32::MAX, f32::MIN), |(lo, hi), d| (lo.min(d), hi.max(d)));
    if high - low > POKE + tolerance {
        return None;
    }
    let lift = high - POKE;
    let normal = Vec3::new(-a as f32, 1.0, -b as f32).normalize();
    (normal.y >= 0.85).then(|| Site {
        centre: Vec3::new(x, c as f32 + lift, z),
        normal,
        scale,
        turn,
    })
}

/// How far a cap at `site` hangs over the stone at most, and the share of its footprint the
/// stone pokes through it by more than [`POKE`], along `site`'s plane.
pub fn cap_gap(surface: &Surface, cap: Cap, site: Site) -> Option<(f32, f32)> {
    let n = site.normal;
    let mut gap = f32::MIN;
    let mut poking = 0;
    let mut count = 0;
    for p in cap_samples(cap, site.centre.x, site.centre.z, site.scale, site.turn) {
        let (h, _) = surface.top(p.x, p.y)?;
        // The plane's height at p.
        let y = site.centre.y - (n.x * (p.x - site.centre.x) + n.z * (p.y - site.centre.z)) / n.y;
        gap = gap.max(y - h);
        poking += usize::from(h - y > POKE + 1e-3);
        count += 1;
    }
    Some((gap, poking as f32 / count as f32))
}

/// The lowest and highest a site may lie above a piece's origin: above its buried foot, low
/// enough to be seen from the ground.
const SITE_LOW: f32 = 0.2;
const SITE_HIGH: f32 = 6.0;

/// The scales tried at each site, largest first.
const SCALES: [f32; 9] = [2.2, 1.9, 1.6, 1.3, 1.0, 0.8, 0.6, 0.45, 0.35];

/// Up to three sites on `surface` where a moss `cap` lies ([`cap_plane`]): on a grid over the
/// piece, flattest first, each at the largest scale that fits, apart from each other.
pub fn rock_tops(surface: &Surface, cap: Cap, tolerance: f32) -> Vec<Site> {
    let (lo, hi) = surface.extent();
    let step = ((hi - lo).min_element() / 24.0).max(0.08);
    let mut candidates = Vec::new();
    let mut z = lo.y;
    while z < hi.y {
        let mut x = lo.x;
        while x < hi.x {
            if let Some((h, normal)) = surface.top(x, z)
                && normal.y > 0.85
                && (SITE_LOW..=SITE_HIGH).contains(&h)
            {
                candidates.push((x, z, normal.y));
            }
            x += step;
        }
        z += step;
    }
    candidates.sort_by(|a, b| b.2.total_cmp(&a.2));
    let mut sites: Vec<Site> = Vec::new();
    let mut tried = 0;
    for (x, z, _) in candidates {
        if sites.len() == 3 || tried > 160 {
            break;
        }
        let apart = |s: &Site| (Vec2::new(x, z) - Vec2::new(s.centre.x, s.centre.z)).length();
        if sites.iter().any(|s| apart(s) < 1.4 * s.scale) {
            continue;
        }
        tried += 1;
        if let Some(site) = SCALES.iter().find_map(|&scale| {
            TURNS
                .iter()
                .find_map(|&turn| cap_plane(surface, cap, x, z, scale, turn, tolerance))
        }) {
            sites.push(site);
        }
    }
    sites
}
