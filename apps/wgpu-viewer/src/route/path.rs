//! Where a route's camera is at every frame: the valley's fixed keys, a Studio kit's pull-back and
//! return, and the orbit round a landform. Pure functions of the seed and the subject.

use glam::Vec3;
use worldgen_core::{TerrainSurface, WorldConfig};

use super::FPS;

const ROUTE_SECONDS: f32 = 30.0;

#[derive(Debug, Clone, Copy)]
pub struct Pose {
    pub position: Vec3,
    pub yaw: f32,
    pub pitch: f32,
}

impl Pose {
    pub fn forward(&self) -> Vec3 {
        Vec3::new(
            self.yaw.cos() * self.pitch.cos(),
            self.pitch.sin(),
            self.yaw.sin() * self.pitch.cos(),
        )
    }
}

/// Route key: time, distance along the valley (world z), offset across it
/// from the valley axis, height above the ground, yaw and pitch.
struct Key {
    t: f32,
    z: f32,
    across: f32,
    above: f32,
    yaw: f32,
    pitch: f32,
}

const KEYS: [Key; 6] = [
    // Close-up: slowly along the foot of the east cliff, looking at it.
    Key {
        t: 0.0,
        z: -1720.0,
        across: 22.0,
        above: 3.0,
        yaw: 0.35,
        pitch: 0.12,
    },
    Key {
        t: 6.0,
        z: -1660.0,
        across: 22.0,
        above: 3.0,
        yaw: 0.35,
        pitch: 0.12,
    },
    // Turn down the valley and fly fast over the floor across chunk borders.
    Key {
        t: 7.5,
        z: -1630.0,
        across: 0.0,
        above: 12.0,
        yaw: std::f32::consts::FRAC_PI_2,
        pitch: -0.05,
    },
    Key {
        t: 18.0,
        z: -220.0,
        across: 0.0,
        above: 14.0,
        yaw: std::f32::consts::FRAC_PI_2,
        pitch: -0.05,
    },
    // Rise above the rims and look down the valley at the mountains.
    Key {
        t: 26.0,
        z: 80.0,
        across: -30.0,
        above: 320.0,
        yaw: std::f32::consts::FRAC_PI_2 + 0.15,
        pitch: -0.22,
    },
    Key {
        t: 30.0,
        z: 140.0,
        across: -40.0,
        above: 360.0,
        yaw: std::f32::consts::FRAC_PI_2 - 0.25,
        pitch: -0.25,
    },
];

/// The route's camera pose at every frame. A pure function of the seed.
pub fn valley_route(world: WorldConfig) -> Vec<Pose> {
    let surface = TerrainSurface::new(world).geological_valley();
    let frames = (ROUTE_SECONDS * FPS as f32) as usize;

    // Valley axis: the lowest point across the valley, every 20 m, smoothed.
    let axis_z: Vec<f32> = (0..=120).map(|i| -1900.0 + i as f32 * 20.0).collect();
    let raw: Vec<f32> = axis_z
        .iter()
        .map(|&z| {
            (0..=80)
                .map(|i| -200.0 + i as f32 * 2.0)
                .min_by(|a, b| surface.height(*a, z).total_cmp(&surface.height(*b, z)))
                .expect("samples")
        })
        .collect();
    let axis: Vec<f32> = (0..raw.len())
        .map(|i| {
            let window = &raw[i.saturating_sub(4)..(i + 5).min(raw.len())];
            window.iter().sum::<f32>() / window.len() as f32
        })
        .collect();
    let axis_at = |z: f32| {
        let position = ((z - axis_z[0]) / 20.0).clamp(0.0, (axis.len() - 1) as f32);
        let index = (position.floor() as usize).min(axis.len() - 2);
        let fraction = position - index as f32;
        axis[index] + (axis[index + 1] - axis[index]) * fraction
    };
    // Highest ground around a point: the detail mesh rises up to 2.2 m above
    // the surface and leans up to 4.4 m out of it.
    let ground_max = |x: f32, z: f32| {
        [(0.0, 0.0), (6.0, 0.0), (-6.0, 0.0), (0.0, 6.0), (0.0, -6.0)]
            .iter()
            .map(|(dx, dz)| surface.height(x + dx, z + dz))
            .fold(f32::MIN, f32::max)
            + 2.2
    };

    let mut poses: Vec<Pose> = (0..frames)
        .map(|frame| {
            let t = frame as f32 / FPS as f32;
            let segment = KEYS
                .windows(2)
                .find(|pair| t <= pair[1].t)
                .unwrap_or(&KEYS[KEYS.len() - 2..]);
            let (a, b) = (&segment[0], &segment[1]);
            let s = ((t - a.t) / (b.t - a.t)).clamp(0.0, 1.0);
            let lerp = |p: f32, q: f32| p + (q - p) * s;
            let z = lerp(a.z, b.z);
            let x = axis_at(z) + lerp(a.across, b.across);
            Pose {
                position: Vec3::new(x, ground_max(x, z) + lerp(a.above, b.above), z),
                yaw: lerp(a.yaw, b.yaw),
                pitch: lerp(a.pitch, b.pitch),
            }
        })
        .collect();
    // Smooth the height so the camera does not bob over rubble, then keep
    // it clear of the ground.
    let heights: Vec<f32> = poses.iter().map(|pose| pose.position.y).collect();
    for (index, pose) in poses.iter_mut().enumerate() {
        let window = &heights[index.saturating_sub(15)..(index + 16).min(heights.len())];
        let smoothed = window.iter().sum::<f32>() / window.len() as f32;
        let floor = ground_max(pose.position.x, pose.position.z) + 1.0;
        pose.position.y = smoothed.max(floor);
    }
    poses
}

/// Pull back and return at constant relative speed. Climb above the focus
/// rather than flying outside the streamed ring and unloading its ground.
pub(super) fn studio_flight(route: &mut [Pose], center: Vec3, first: f32, last: f32) {
    let near = first * 0.21;
    let far = last * 1.1;
    let end = (route.len() - 1) as f32;
    for (i, pose) in route.iter_mut().enumerate() {
        let progress = i as f32 / end;
        let t = 1.0 - (2.0 * progress - 1.0).abs();
        let distance = near * (far / near).powf(t);
        let azimuth = (progress - 0.5) * 1.5;
        let horizontal = 1.5 * worldgen_runtime::CHUNK_SIZE;
        let slope = (0.65_f32.powi(2) + (distance / horizontal).powi(2)).sqrt();
        let direction = -Vec3::new(azimuth.sin(), slope, azimuth.cos()).normalize();
        *pose = Pose {
            position: center - direction * distance,
            yaw: direction.z.atan2(direction.x),
            pitch: direction.y.asin(),
        };
    }
}

pub fn landform_pose(
    surface: &TerrainSurface,
    placement: &crate::landform::Placement,
    t: f32,
) -> Pose {
    let [x, z] = placement.center;
    let target = Vec3::new(x, surface.height(x, z), z);
    let angle = -0.8 + 3.2 * t;
    let radius = placement.scale * (24. + 15. * (t * std::f32::consts::PI).sin());
    let position = target + Vec3::new(angle.sin() * radius, radius * 0.56, angle.cos() * radius);
    let forward = (target - position).normalize();
    Pose {
        position,
        yaw: forward.z.atan2(forward.x),
        pitch: forward.y.asin(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::route::DEFAULT_SEED;

    #[test]
    fn studio_sweep_crosses_every_band_in_both_directions() {
        let center = Vec3::new(32., 12., -51.);
        let mut route = vec![
            Pose {
                position: center,
                yaw: 0.,
                pitch: 0.
            };
            1800
        ];
        studio_flight(&mut route, center, 160., 960.);
        for leg in route.chunks(900) {
            for threshold in [160., 320., 960.] {
                let samples = leg
                    .iter()
                    .filter(|pose| {
                        let distance = pose.position.distance(center);
                        (threshold * 0.92..threshold).contains(&distance)
                    })
                    .count();
                assert!(samples >= 16);
                assert!(leg.iter().all(|p| {
                    let offset = p.position - center;
                    offset.x.hypot(offset.z) < 1.5 * worldgen_runtime::CHUNK_SIZE
                }));
            }
            assert!(
                leg.iter()
                    .all(|p| p.forward().dot((center - p.position).normalize()) > 0.99999)
            );
        }
    }

    #[test]
    fn route_is_deterministic_and_stays_above_the_ground() {
        let world = WorldConfig::from_seed_text(DEFAULT_SEED);
        let route = valley_route(world);
        assert_eq!(route.len(), (ROUTE_SECONDS * FPS as f32) as usize);
        let again = valley_route(world);
        let surface = TerrainSurface::new(world).geological_valley();
        for (pose, repeat) in route.iter().zip(&again).step_by(37) {
            assert_eq!(pose.position, repeat.position);
            assert!(pose.position.y > surface.height(pose.position.x, pose.position.z) + 2.0);
        }
        // The route stays in the scene and crosses several chunk rows.
        let rows: std::collections::BTreeSet<i32> = route
            .iter()
            .map(|pose| ((pose.position.z + 120.0) / 240.0).floor() as i32)
            .collect();
        assert!(rows.len() >= 7, "{rows:?}");
        assert!(rows.iter().all(|z| (-8..8).contains(z)));
    }
}
