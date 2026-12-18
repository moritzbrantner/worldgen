//! What moves through the grass field (#254): the bodies that push its blades aside and leave a
//! trail, as render-engine's grass interactors (render-engine#590, Jahrmann and Wimmer 2017 on a
//! trample map). Rendering only: the bodies are read from wherever their consumer keeps them (the
//! page's Rapier player, the native viewer's test ball) and nothing here feeds back into physics,
//! generation or collision.
//!
//! Every consumer hands its frame's bodies to [`ChunkScene::set_grass_interactors`] once a frame,
//! which forwards them to the `World` for the native viewer and both browser lanes alike; the
//! browser packs them as [`BODY_FLOATS`] floats each ([`unpack_bodies`]), so a ball or another
//! character is one more body in the same list, not another entry point.
//!
//! [`ChunkScene::set_grass_interactors`]: crate::chunks::ChunkScene::set_grass_interactors

use glam::Vec3;
use render_engine::grass::GrassInteractor;

/// Floats per packed body ([`unpack_bodies`]): its centre's x, y and z, the half height of its
/// straight part and its radius (metres), the parameters of Rapier's capsule.
pub const BODY_FLOATS: usize = 5;

/// An upright body as Rapier's capsule: its `centre`, the half height of its straight part
/// (`0` for a sphere: a ball, a foot) and its `radius`.
pub fn upright_body(centre: Vec3, half_height: f32, radius: f32) -> GrassInteractor {
    let half = Vec3::Y * half_height.max(0.0);
    GrassInteractor::capsule(centre - half, centre + half, radius)
}

/// A ball of `radius` lying on the ground at `ground` (its point of contact).
pub fn ball_on_ground(ground: Vec3, radius: f32) -> GrassInteractor {
    GrassInteractor::sphere(ground + Vec3::Y * radius, radius)
}

/// Bodies packed [`BODY_FLOATS`] floats each ([`upright_body`]'s centre, half height and
/// radius). A trailing partial body, one not finite and one without a radius are left out.
pub fn unpack_bodies(packed: &[f32]) -> Vec<GrassInteractor> {
    packed
        .chunks_exact(BODY_FLOATS)
        .filter(|body| body.iter().all(|value| value.is_finite()) && body[4] > 0.0)
        .map(|body| upright_body(Vec3::new(body[0], body[1], body[2]), body[3], body[4]))
        .collect()
}

/// A test ball rolling straight across the grass at a steady speed (#254), for a consumer with no
/// walker of its own: the native viewer's captures, as render-engine's `grass_field --trample`
/// rolls one. It is gone once it arrives, so its trail is left to recover.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RollingBall {
    /// Where it starts and arrives on the ground (world x, z; m).
    pub from: glam::Vec2,
    pub to: glam::Vec2,
    /// Metres a second.
    pub speed: f32,
    /// Its radius (m).
    pub radius: f32,
}

impl RollingBall {
    /// A ball crossing a view from left to right, `ahead` metres in front of `eye` along
    /// `forward` on the ground and `half_width` metres to either side.
    pub fn across(
        eye: Vec3,
        forward: Vec3,
        ahead: f32,
        half_width: f32,
        speed: f32,
        radius: f32,
    ) -> Self {
        let flat = glam::Vec2::new(forward.x, forward.z).normalize_or(glam::Vec2::X);
        // Right of the view, looking along +x with +z to the right (yaw from +x towards +z).
        let right = glam::Vec2::new(-flat.y, flat.x);
        let centre = glam::Vec2::new(eye.x, eye.z) + flat * ahead;
        Self {
            from: centre - right * half_width,
            to: centre + right * half_width,
            speed,
            radius,
        }
    }

    /// Seconds from its start until it arrives.
    pub fn duration(&self) -> f32 {
        self.from.distance(self.to) / self.speed.max(f32::EPSILON)
    }

    /// Where it touches the ground `seconds` after its start (world x, z), `None` before its
    /// start and once it arrived.
    pub fn at(&self, seconds: f32) -> Option<glam::Vec2> {
        let duration = self.duration();
        (0.0..duration)
            .contains(&seconds)
            .then(|| self.from.lerp(self.to, seconds / duration))
    }

    /// The ball `seconds` after its start on the ground `ground_at` gives (world x, z to height,
    /// `ChunkScene::grass_ground_at`): none where it is not rolling or there is no grass.
    pub fn interactor(
        &self,
        seconds: f32,
        ground_at: impl Fn(f32, f32) -> Option<f32>,
    ) -> Option<GrassInteractor> {
        let at = self.at(seconds)?;
        let height = ground_at(at.x, at.y)?;
        Some(ball_on_ground(Vec3::new(at.x, height, at.y), self.radius))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ball_rolls_across_the_view_and_is_gone() {
        // Looking along +x: the ball crosses from -z (left) to +z (right), 6 m ahead.
        let ball = RollingBall::across(Vec3::new(0.0, 3.0, 0.0), Vec3::X, 6.0, 4.0, 4.0, 0.6);
        assert_eq!(ball.from, glam::Vec2::new(6.0, -4.0));
        assert_eq!(ball.to, glam::Vec2::new(6.0, 4.0));
        assert_eq!(ball.duration(), 2.0);
        assert_eq!(ball.at(1.0), Some(glam::Vec2::new(6.0, 0.0)));
        assert_eq!((ball.at(-0.1), ball.at(2.0)), (None, None));
        let flat = |_: f32, _: f32| Some(1.0);
        assert_eq!(
            ball.interactor(1.0, flat),
            Some(GrassInteractor::sphere(Vec3::new(6.0, 1.6, 0.0), 0.6))
        );
        assert_eq!(ball.interactor(1.0, |_, _| None), None);
    }

    #[test]
    fn a_packed_capsule_is_rapiers() {
        // The page's player: centre 1.45 m above its feet, straight part 1.1 m, radius 0.35 m.
        let bodies = unpack_bodies(&[2.0, 11.45, -3.0, 0.55, 0.35]);
        assert_eq!(
            bodies,
            [GrassInteractor::capsule(
                Vec3::new(2.0, 10.9, -3.0),
                Vec3::new(2.0, 12.0, -3.0),
                0.35
            )]
        );
        // Its underside rests on the feet.
        assert!((bodies[0].start.y - bodies[0].radius - 10.55).abs() < 1e-5);
    }

    #[test]
    fn spheres_partial_and_broken_bodies() {
        let packed = [
            1.0,
            0.5,
            1.0,
            0.0,
            0.5, // a ball
            0.0,
            f32::NAN,
            0.0,
            0.5,
            0.3, // not finite
            0.0,
            0.0,
            0.0,
            0.5,
            0.0, // no radius
            9.0,
            9.0, // partial
        ];
        assert_eq!(
            unpack_bodies(&packed),
            [GrassInteractor::sphere(Vec3::new(1.0, 0.5, 1.0), 0.5)]
        );
        assert_eq!(
            ball_on_ground(Vec3::new(1.0, 0.0, 1.0), 0.5),
            GrassInteractor::sphere(Vec3::new(1.0, 0.5, 1.0), 0.5)
        );
        assert!(unpack_bodies(&[]).is_empty());
    }
}
