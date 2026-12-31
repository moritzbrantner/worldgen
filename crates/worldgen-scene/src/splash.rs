//! The water people throw up: a plunge, every stride of a wader and every stroke of a swimmer.
//!
//! The usual two layers of a game's splash, as render-engine's `waterfall` showcase has them:
//! drops that fly up and fall back, and foam that spreads on the surface and fades. Each is one of
//! render-engine's particle emitters, and every splash a burst of it, thrown the harder the faster
//! the body goes. Rendering only: the bodies are the frame's [`Walker`]s, nothing feeds back.

use glam::{Mat4, Quat, Vec2, Vec3, Vec4};
use render_engine::{
    particles::{
        ColorBlend, ColorOverLife, Emitter, Gradient, InitModifier, Orient, ParticleBlend,
        ParticleLighting, ShapeDimension, Spawner, Value,
    },
    world::{EmitterId, World},
};

use crate::figure::{Swims, Walker};

/// Deeper than this a foot is in the water (m).
const WET: f32 = 0.05;
/// A body that falls in faster than this makes a splash of it (m/s), and the full one at the other.
const PLUNGES: f32 = 2.5;
const PLUNGE: f32 = 9.0;
/// Slower than this one moves in water without a splash (m/s).
const QUIET: f32 = 0.7;
/// A wader's way from splash to splash and a swimmer's (m): a stride, and an arm's stroke.
const STRIDE: f32 = 0.8;
const STROKE: f32 = 1.1;
/// A speed that throws up the full splash of a stride (m/s): a run.
const RUN: f32 = 8.0;
/// How far before a swimmer's middle its hands go in (m).
const HANDS: f32 = 0.55;
/// Farther than this between two frames a body was put somewhere else (m).
const APART: f32 = 3.0;
/// No drop or bubble lasts longer (s).
const LASTS: f32 = 1.1;

/// One splash: where, which way it goes, how hard, and of how many drops and bubbles of foam.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Splash {
    at: Vec3,
    /// Along the ground, no longer than 1: how far the drops lean that way.
    lean: Vec2,
    /// 1 throws the drops about 1.3 m up.
    strength: f32,
    drops: u32,
    foam: u32,
}

/// What of a body's last frame tells whether it makes a splash in this one.
#[derive(Clone, Copy, Debug)]
struct Wet {
    feet: Vec3,
    depth: f32,
    swims: Option<Swims>,
    /// How far it went since its last splash (m).
    way: f32,
}

impl Wet {
    fn new(walker: &Walker, depth: f32) -> Self {
        Self {
            feet: walker.feet,
            depth,
            swims: walker.swims,
            way: 0.0,
        }
    }

    /// The splash `walker` makes `dt` seconds on, its feet `depth` metres under the water.
    fn splash(&mut self, walker: &Walker, depth: f32, dt: f32) -> Option<Splash> {
        let was = *self;
        *self = Self {
            way: was.way,
            ..Self::new(walker, depth)
        };
        if walker.feet.distance(was.feet) > APART || depth <= WET {
            self.way = 0.0;
            return None;
        }
        let surface = walker.feet.with_y(walker.feet.y + depth);
        let fall = -walker.velocity.y;
        if was.depth <= WET && fall > PLUNGES {
            let strength = (fall / PLUNGE).min(1.3);
            return Some(Splash {
                at: surface,
                lean: Vec2::ZERO,
                strength,
                drops: (150.0 * strength) as u32,
                foam: 320,
            });
        }
        if walker.swims == Some(Swims::Under) {
            self.way = 0.0;
            return None;
        }
        if was.swims == Some(Swims::Under) {
            // Its head comes through the surface.
            return Some(Splash {
                at: surface,
                lean: Vec2::ZERO,
                strength: 0.4,
                drops: 34,
                foam: 70,
            });
        }
        let pace = Vec2::new(walker.velocity.x, walker.velocity.z);
        let speed = pace.length();
        if speed < QUIET {
            return None;
        }
        let ahead = pace / speed;
        let swims = walker.swims.is_some();
        self.way += speed * dt;
        if self.way < if swims { STROKE } else { STRIDE } {
            return None;
        }
        self.way = 0.0;
        let hard = (speed / RUN).min(1.2);
        Some(if swims {
            Splash {
                at: surface + Vec3::new(ahead.x, 0.0, ahead.y) * HANDS,
                lean: ahead * 0.3,
                strength: 0.3 + 0.2 * hard,
                drops: 20,
                foam: 60,
            }
        } else {
            Splash {
                at: surface,
                lean: ahead * 0.6,
                strength: 0.3 + 0.5 * hard,
                drops: 8 + (34.0 * hard) as u32,
                foam: 15 + (50.0 * hard) as u32,
            }
        })
    }
}

/// The drops: beads that fly up in a wide cone and fall back into the water.
fn drops() -> Emitter {
    Emitter {
        capacity: 2048,
        spawner: Spawner::once(0.0),
        seed: 0x5b1a_54ed,
        init: vec![
            InitModifier::PositionSphere {
                center: Vec3::ZERO,
                radius: 0.22,
                dimension: ShapeDimension::Volume,
            },
            InitModifier::VelocityCone {
                direction: Vec3::Y,
                spread: 0.75,
                speed: Value::Uniform { min: 1.8, max: 5.0 },
            },
            InitModifier::Lifetime(Value::Uniform { min: 0.4, max: 0.9 }),
        ],
        accel: Vec3::NEG_Y * 9.81,
        // As long as the eye blurs a drop along its way.
        size_over_life: Some(Gradient::new(vec![
            (0.0, Vec2::new(0.036, 0.013)),
            (1.0, Vec2::new(0.03, 0.01)),
        ])),
        color_over_life: Some(ColorOverLife {
            gradient: Gradient::new(vec![
                (0.0, Vec4::new(0.85, 0.92, 0.95, 0.75)),
                (0.6, Vec4::new(0.85, 0.92, 0.95, 0.55)),
                (1.0, Vec4::new(0.85, 0.92, 0.95, 0.0)),
            ]),
            blend: ColorBlend::Overwrite,
        }),
        orient: Orient::AlongVelocity,
        texture: None,
        roundness: 1.0,
        depth_fade: 0.0,
        lighting: Some(ParticleLighting::diffuse()),
        fog: true,
        blend: ParticleBlend::Alpha,
        active: false,
        cosmetic: true,
    }
}

/// The foam: froth that spreads on the water and fades, bubble by bubble. Specks rather than
/// soft patches: a particle faces the camera, and a wide one stands on the water as a cloud.
fn foam() -> Emitter {
    Emitter {
        seed: 0x0f0a_3001,
        init: vec![
            InitModifier::PositionSphere {
                center: Vec3::ZERO,
                radius: 0.35,
                dimension: ShapeDimension::Volume,
            },
            InitModifier::VelocitySphere {
                center: Vec3::ZERO,
                speed: Value::Uniform { min: 0.1, max: 0.6 },
            },
            InitModifier::Lifetime(Value::Uniform {
                min: 0.5,
                max: LASTS,
            }),
        ],
        accel: Vec3::ZERO,
        size_over_life: Some(Gradient::new(vec![
            (0.0, Vec2::new(0.022, 0.012)),
            (1.0, Vec2::new(0.03, 0.01)),
        ])),
        color_over_life: Some(ColorOverLife {
            gradient: Gradient::new(vec![
                (0.0, Vec4::new(0.9, 0.94, 0.95, 0.6)),
                (0.4, Vec4::new(0.9, 0.94, 0.95, 0.4)),
                (1.0, Vec4::new(0.9, 0.94, 0.95, 0.0)),
            ]),
            blend: ColorBlend::Overwrite,
        }),
        orient: Orient::CameraPlane,
        ..drops()
    }
}

/// The emitters in the scene's world, and how each walker was in the water a frame ago.
pub struct SplashLayer {
    drops: EmitterId,
    foam: EmitterId,
    walkers: Vec<Option<Wet>>,
    /// Splashes made so far, for the diagnostics.
    made: u64,
    /// How long the last splash may still be seen (s).
    seen: f32,
}

impl SplashLayer {
    pub fn new(world: &mut World) -> Self {
        Self {
            drops: world.add_emitter(&drops()),
            foam: world.add_emitter(&foam()),
            walkers: Vec::new(),
            made: 0,
            seen: 0.0,
        }
    }

    /// Throws up the water of `walkers`, `dt` seconds on; `level` is the water's at `x`, `z`.
    /// Whether any of it is still to be seen, so that the particles need the step.
    pub fn update(
        &mut self,
        world: &mut World,
        walkers: &[Walker],
        level: impl Fn(f32, f32) -> Option<f32>,
        dt: f32,
    ) -> bool {
        self.seen = (self.seen - dt).max(0.0);
        self.walkers.resize(walkers.len(), None);
        for (walker, wet) in walkers.iter().zip(&mut self.walkers) {
            let feet = walker.feet;
            let depth = level(feet.x, feet.z).map_or(0.0, |level| level - feet.y);
            let Some(wet) = wet else {
                *wet = Some(Wet::new(walker, depth));
                continue;
            };
            let Some(splash) = wet.splash(walker, depth, dt) else {
                continue;
            };
            let lean = Vec3::new(splash.lean.x, 1.0, splash.lean.y).normalize();
            let thrown = Mat4::from_scale_rotation_translation(
                Vec3::splat(splash.strength),
                Quat::from_rotation_arc(Vec3::Y, lean),
                splash.at,
            );
            world.burst(self.drops, splash.drops, thrown);
            // Flat on the water: the froth starts and spreads in its plane.
            let spread = Vec3::new(1.0, 0.02, 1.0);
            let level = Mat4::from_translation(splash.at) * Mat4::from_scale(spread);
            world.burst(self.foam, splash.foam, level);
            self.made += 1;
            self.seen = LASTS + dt;
        }
        self.seen > 0.0
    }

    pub fn made(&self) -> u64 {
        self.made
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;

    fn walker(feet: Vec3, velocity: Vec3, swims: Option<Swims>) -> Walker {
        Walker {
            feet,
            velocity,
            grounded: swims.is_none(),
            climbing: None,
            swims,
        }
    }

    /// The splashes of a body that goes `velocity` for `seconds` from `feet`, in water up to y = 0.
    fn along(feet: Vec3, velocity: Vec3, swims: Option<Swims>, seconds: f32) -> Vec<Splash> {
        let mut at = walker(feet, velocity, swims);
        let mut wet = Wet::new(&at, -feet.y);
        let mut made = Vec::new();
        for _ in 0..(seconds / DT) as u32 {
            at.feet += velocity * DT;
            made.extend(wet.splash(&at, -at.feet.y, DT));
        }
        made
    }

    #[test]
    fn a_fall_into_water_makes_one_splash_the_harder_the_faster() {
        let fall = |speed: f32| along(Vec3::Y * 0.5, Vec3::NEG_Y * speed, None, 0.3);
        let [slow, fast] = [4.0, 9.0].map(|speed| {
            let made = fall(speed);
            assert_eq!(made.len(), 1, "{made:?}");
            assert!(made[0].at.y.abs() < 1e-4, "at the surface: {made:?}");
            made[0]
        });
        assert!(fast.strength > slow.strength && fast.drops > slow.drops);
        assert!(fall(1.0).is_empty(), "one that steps in gently");
    }

    #[test]
    fn a_wader_splashes_every_stride_and_a_swimmer_every_stroke() {
        let run = Vec3::X * 8.0;
        let strides = along(Vec3::NEG_Y * 0.4, run, None, 1.0);
        assert!((8..=11).contains(&strides.len()), "{}", strides.len());
        assert!(
            strides
                .iter()
                .all(|s| s.at.y.abs() < 1e-4 && s.lean.x > 0.0)
        );
        let strokes = along(Vec3::NEG_Y * 1.3, Vec3::X * 2.8, Some(Swims::Surface), 2.0);
        assert!((4..=6).contains(&strokes.len()), "{}", strokes.len());
        assert!(strokes[0].strength < strides[0].strength);
    }

    #[test]
    fn dry_ground_still_bodies_divers_and_jumps_elsewhere_make_none() {
        let run = Vec3::X * 8.0;
        assert!(along(Vec3::Y * 0.1, run, None, 1.0).is_empty());
        assert!(along(Vec3::NEG_Y * 0.4, Vec3::ZERO, None, 1.0).is_empty());
        assert!(along(Vec3::NEG_Y * 3.0, run, Some(Swims::Under), 1.0).is_empty());
        let mut wet = Wet::new(&walker(Vec3::Y, Vec3::ZERO, None), -1.0);
        let elsewhere = walker(Vec3::new(50.0, -0.5, 0.0), Vec3::NEG_Y * 9.0, None);
        assert_eq!(wet.splash(&elsewhere, 0.5, DT), None);
    }

    #[test]
    fn a_diver_who_comes_up_breaks_the_surface_once() {
        let mut wet = Wet::new(&walker(Vec3::NEG_Y * 1.8, Vec3::Y, Some(Swims::Under)), 1.8);
        let up = walker(Vec3::NEG_Y * 1.6, Vec3::ZERO, Some(Swims::Surface));
        assert!(wet.splash(&up, 1.6, DT).is_some());
        assert!(wet.splash(&up, 1.6, DT).is_none());
    }

    /// Both lanes' worlds take the splashes; here the mirrored one, without a device.
    #[test]
    fn a_splash_bursts_both_emitters() {
        let mut world = World::mirrored();
        let mut layer = SplashLayer::new(&mut world);
        world.mirror_changes(&[]);
        let level = |x: f32, _: f32| (x < 10.0).then_some(0.0);
        let falls = |y: f32| [walker(Vec3::Y * y, Vec3::NEG_Y * 6.0, None)];
        for y in [0.1, -0.1, -0.2] {
            layer.update(&mut world, &falls(y), level, DT);
        }
        assert_eq!(layer.made(), 1);
        let commands = world.mirror_changes(&[]).commands;
        assert_eq!(commands.matches("\"burst\"").count(), 2, "{commands}");
    }
}
