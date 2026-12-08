//! The ordinary world's river route (#123): a fixed camera flight along the
//! river, a pure function of the seed, so a renderer change can be measured
//! on the same views natively and in the browser.
//!
//! The river's centre line runs along world z, so the route follows it
//! downstream from z = -320: low over the water for 6 s, fast across chunk
//! borders until 20 s, then up to the side to look back down on the valley.
//! It is the native viewer's `--route --river` flight (`apps/wgpu-viewer`,
//! #123 PR A), kept here so the browser flies the same poses.

use serde::Serialize;

use crate::{TerrainSurface, WorldConfig};

/// Frames per second of the route's clock.
pub const RIVER_ROUTE_FPS: u32 = 60;
pub const RIVER_ROUTE_SECONDS: f32 = 30.0;
/// Stills of a capture run: route frame indices.
pub const RIVER_ROUTE_STILLS: [(&str, u32); 4] = [
    ("low", 180),
    ("downstream", 720),
    ("rise", 1440),
    ("overview", 1740),
];
/// Widest wet run taken for the river; lakes are wider.
const RIVER_WIDTH: f32 = 16.0;

/// One frame's camera: where it is, and where it looks. Yaw turns from +x
/// towards +z; pitch is up from the horizon.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct RoutePose {
    pub position: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
}

impl RoutePose {
    /// The unit view direction.
    pub fn forward(&self) -> [f32; 3] {
        [
            self.yaw.cos() * self.pitch.cos(),
            self.pitch.sin(),
            self.yaw.sin() * self.pitch.cos(),
        ]
    }
}

/// Route key: time, distance downstream (world z), offset across the river,
/// height above the water, yaw offset from downstream, and pitch.
struct Key {
    t: f32,
    z: f32,
    across: f32,
    above: f32,
    turn: f32,
    pitch: f32,
}

const KEYS: [Key; 6] = [
    // Low over the water, slowly downstream.
    Key {
        t: 0.0,
        z: -320.0,
        across: 0.0,
        above: 5.0,
        turn: 0.0,
        pitch: -0.12,
    },
    Key {
        t: 6.0,
        z: -200.0,
        across: 0.0,
        above: 6.0,
        turn: 0.0,
        pitch: -0.1,
    },
    // Fast along the river across chunk borders.
    Key {
        t: 20.0,
        z: 420.0,
        across: 0.0,
        above: 10.0,
        turn: 0.0,
        pitch: -0.08,
    },
    // Rise to the side and look back down on the river.
    Key {
        t: 25.0,
        z: 520.0,
        across: -40.0,
        above: 60.0,
        turn: 0.45,
        pitch: -0.35,
    },
    Key {
        t: 28.0,
        z: 560.0,
        across: -50.0,
        above: 70.0,
        turn: 0.7,
        pitch: -0.4,
    },
    Key {
        t: 30.0,
        z: 575.0,
        across: -50.0,
        above: 72.0,
        turn: 0.8,
        pitch: -0.42,
    },
];

/// The river's centre line every 8 m of z from `from` to `to`: the middle of
/// the wet run no wider than [`RIVER_WIDTH`] nearest the previous centre,
/// with the water level there.
pub(crate) fn river_axis(surface: &TerrainSurface, from: f32, to: f32) -> Vec<(f32, f32, f32)> {
    let mut previous = 0.0_f32;
    let mut axis = Vec::new();
    let mut z = from;
    while z <= to {
        let mut runs = Vec::new();
        let mut start = None;
        for i in 0..=280 {
            let x = -140.0 + i as f32;
            let wet = surface.water(x, z).is_wet();
            match (wet, start) {
                (true, None) => start = Some(x),
                (false, Some(s)) => {
                    runs.push((s, x - 1.0));
                    start = None;
                }
                _ => {}
            }
        }
        if let Some(s) = start {
            runs.push((s, 140.0));
        }
        let centre = runs
            .iter()
            .filter(|(a, b)| b - a <= RIVER_WIDTH)
            .map(|(a, b)| (a + b) * 0.5)
            .min_by(|a, b| (a - previous).abs().total_cmp(&(b - previous).abs()))
            .unwrap_or(previous);
        previous = centre;
        axis.push((z, centre, surface.water(centre, z).surface));
        z += 8.0;
    }
    // Smooth the centre and the water level over ±32 m.
    let raw = axis.clone();
    for (index, point) in axis.iter_mut().enumerate() {
        let window = &raw[index.saturating_sub(4)..(index + 5).min(raw.len())];
        let n = window.len() as f32;
        point.1 = window.iter().map(|p| p.1).sum::<f32>() / n;
        point.2 = window.iter().map(|p| p.2).sum::<f32>() / n;
    }
    axis
}

/// The route's camera pose at each of its [`RIVER_ROUTE_SECONDS`] ×
/// [`RIVER_ROUTE_FPS`] frames.
pub fn river_route(world: WorldConfig) -> Vec<RoutePose> {
    let surface = TerrainSurface::new(world);
    let first = KEYS[0].z - 64.0;
    let axis = river_axis(&surface, first, KEYS[KEYS.len() - 1].z + 64.0);
    let along = |z: f32| {
        let position = ((z - first) / 8.0).clamp(0.0, (axis.len() - 1) as f32);
        let index = (position.floor() as usize).min(axis.len() - 2);
        let s = position - index as f32;
        let (a, b) = (axis[index], axis[index + 1]);
        (a.1 + (b.1 - a.1) * s, a.2 + (b.2 - a.2) * s)
    };
    // Highest ground around a point, so the camera never dips into a bank.
    let ground_max = |x: f32, z: f32| {
        [(0.0, 0.0), (4.0, 0.0), (-4.0, 0.0), (0.0, 4.0), (0.0, -4.0)]
            .iter()
            .map(|(dx, dz)| surface.height(x + dx, z + dz))
            .fold(f32::MIN, f32::max)
    };
    let frames = (RIVER_ROUTE_SECONDS * RIVER_ROUTE_FPS as f32) as usize;
    let mut poses: Vec<RoutePose> = (0..frames)
        .map(|frame| {
            let t = frame as f32 / RIVER_ROUTE_FPS as f32;
            let segment = KEYS
                .windows(2)
                .find(|pair| t <= pair[1].t)
                .unwrap_or(&KEYS[KEYS.len() - 2..]);
            let (a, b) = (&segment[0], &segment[1]);
            let s = ((t - a.t) / (b.t - a.t)).clamp(0.0, 1.0);
            let lerp = |p: f32, q: f32| p + (q - p) * s;
            let z = lerp(a.z, b.z);
            let (centre, water) = along(z);
            // Downstream along the axis: the tangent of the centre line.
            let (ahead, _) = along(z + 24.0);
            let (behind, _) = along(z - 24.0);
            let yaw = (48.0_f32).atan2(ahead - behind) + lerp(a.turn, b.turn);
            let x = centre + lerp(a.across, b.across);
            RoutePose {
                position: [x, water + lerp(a.above, b.above), z],
                yaw,
                pitch: lerp(a.pitch, b.pitch),
            }
        })
        .collect();
    // Smooth the height, then keep the camera clear of the ground.
    let heights: Vec<f32> = poses.iter().map(|pose| pose.position[1]).collect();
    for (index, pose) in poses.iter_mut().enumerate() {
        let window = &heights[index.saturating_sub(15)..(index + 16).min(heights.len())];
        let smoothed = window.iter().sum::<f32>() / window.len() as f32;
        let floor = ground_max(pose.position[0], pose.position[2]) + 2.0;
        pose.position[1] = smoothed.max(floor);
    }
    poses
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_route_is_a_pure_function_of_the_seed_and_clears_the_ground() {
        let world = WorldConfig::from_seed_text("green hills");
        let route = river_route(world);
        assert_eq!(route.len(), 1800);
        assert_eq!(route, river_route(world));
        let surface = TerrainSurface::new(world);
        for pose in &route {
            let [x, y, z] = pose.position;
            assert!(y > surface.height(x, z), "{pose:?} under the ground");
            let [fx, fy, fz] = pose.forward();
            assert!(((fx * fx + fy * fy + fz * fz).sqrt() - 1.0).abs() < 1e-5);
        }
        // Downstream along z, low over the water first.
        assert!(route[0].position[2] < route[1799].position[2]);
        let low = route[RIVER_ROUTE_STILLS[0].1 as usize];
        assert!(low.position[1] - surface.water(low.position[0], low.position[2]).surface < 12.0);
    }
}
