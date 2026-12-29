//! Which water the camera is in, for the view from inside it.
//!
//! render-engine draws that view once it is told the body of water ([`WaterVolume`], its
//! `docs/water.md`): a box with a flat top. A river has none, its level follows the valley. Under
//! water one sees a few metres, though, over which a river is as good as level: the box takes the
//! level straight above or below the eye, and moves with it.

use glam::{Vec2, Vec3, Vec3Swizzles};
use render_engine::{
    material::WaterVolume,
    mesh::MeshData,
    scene::{Fog, FogFalloff, Scene},
};

use crate::layers::water_material;

/// How far the eye may be over the water and still have its near plane reach in (m).
const OVER: f32 = 0.3;
/// How far the box reaches to the sides and down (m): beyond all one sees through water.
const REACH: f32 = 200.0;
/// How much of the light the water takes seen from above it takes from inside. At the full share
/// one sees 3 m, less than the camera is behind its player.
const MURK: f32 = 0.4;

/// A chunk's water surface, to look up its level.
#[derive(Clone, Debug)]
pub struct WaterSurface {
    min: Vec2,
    max: Vec2,
    triangles: Vec<[Vec3; 3]>,
}

impl WaterSurface {
    pub fn new(water: &MeshData) -> Self {
        let triangles: Vec<[Vec3; 3]> = water
            .indices
            .chunks_exact(3)
            .map(|t| [0, 1, 2].map(|i| water.positions[t[i] as usize]))
            .collect();
        let corners = || triangles.iter().flatten().map(|p| p.xz());
        Self {
            min: corners().fold(Vec2::MAX, Vec2::min),
            max: corners().fold(Vec2::MIN, Vec2::max),
            triangles,
        }
    }

    /// The water's level at `x`, `z`, where it has any.
    pub fn level(&self, x: f32, z: f32) -> Option<f32> {
        let at = Vec2::new(x, z);
        if at.cmplt(self.min).any() || at.cmpgt(self.max).any() {
            return None;
        }
        self.triangles.iter().find_map(|&[a, b, c]| {
            let (ab, ac, ap) = (b.xz() - a.xz(), c.xz() - a.xz(), at - a.xz());
            let area = ab.perp_dot(ac);
            let (v, w) = (ap.perp_dot(ac) / area, ab.perp_dot(ap) / area);
            // Neighbours share their edges; a triangle on edge has no area and is none.
            (v >= -1e-4 && w >= -1e-4 && v + w <= 1.0001)
                .then(|| a.y + v * (b.y - a.y) + w * (c.y - a.y))
        })
    }
}

/// The water an eye at `eye` is in or just over, whose surface there is at `level`.
pub fn water_volume(eye: Vec3, level: f32) -> Option<WaterVolume> {
    (eye.y < level + OVER).then(|| {
        let reach = Vec3::splat(REACH);
        let mut volume =
            WaterVolume::new(eye - reach, (eye + reach).with_y(level), &water_material());
        volume.absorption *= MURK;
        volume
    })
}

/// The view from inside `volume` where render-engine's is not drawn (WebGL 2): once the eye is
/// under its surface, `scene`'s fog is the water, in the colour deep water has with
/// `illuminance` lux on it, and hides the sky.
pub fn murk(scene: &mut Scene, volume: &WaterVolume, illuminance: f32) {
    if scene.camera.eye.y >= volume.max.y {
        return;
    }
    let exposure = 1.0 / (1.2 * scene.camera.ev100.exp2());
    // Lit from above through the metre or so of water the light has crossed.
    let color = volume.scattering * (-volume.absorption).exp() * illuminance * exposure
        / std::f32::consts::PI;
    scene.sky = None;
    scene.clear_color = color;
    scene.fog = Some(Fog {
        color: color.extend(1.0),
        falloff: FogFalloff::Atmospheric {
            extinction: volume.absorption,
            inscattering: volume.absorption,
        },
        ..Fog::default()
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reach 4 m wide that falls 1 m over its 10 m.
    fn reach() -> WaterSurface {
        WaterSurface::new(&MeshData {
            positions: vec![
                Vec3::new(0.0, 5.0, 0.0),
                Vec3::new(4.0, 5.0, 0.0),
                Vec3::new(0.0, 4.0, 10.0),
                Vec3::new(4.0, 4.0, 10.0),
            ],
            indices: vec![0, 2, 1, 1, 2, 3],
            ..MeshData::default()
        })
    }

    #[test]
    fn the_level_follows_the_river_down() {
        let water = reach();
        for (z, level) in [(0.0, 5.0), (5.0, 4.5), (10.0, 4.0)] {
            for x in [0.0, 1.0, 2.0, 4.0] {
                let found = water.level(x, z).expect("water");
                assert!((found - level).abs() < 1e-4, "{x} {z}: {found}");
            }
        }
        assert_eq!(water.level(-0.1, 5.0), None);
        assert_eq!(water.level(2.0, 10.1), None);
    }

    #[test]
    fn only_an_eye_in_or_just_over_the_water_has_its_volume() {
        let eye = Vec3::new(2.0, 3.0, 5.0);
        let volume = water_volume(eye, 4.5).expect("under water");
        assert!(volume.contains(eye) && volume.max.y == 4.5);
        assert!(water_volume(eye.with_y(4.6), 4.5).is_some());
        assert!(water_volume(eye.with_y(5.0), 4.5).is_none());
    }
}
