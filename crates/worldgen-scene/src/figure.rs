//! The people walking the world: asset-tooling's generic humanoid body, dressed from its garment
//! library through render-engine's kit reader, posed each frame from how its body moves.
//!
//! A consumer hands its walkers over once a frame ([`Walker`]: where the feet are, how fast the
//! body goes, whether it stands on something), from wherever it keeps them; the page's is the
//! Rapier player. Another person is one more walker in the list. The animation only follows:
//! nothing here moves a body, so a walker that is stuck stands still, and one that floats or
//! sinks shows it.
//!
//! [`Gait`] is the usual locomotion graph: standing and the walk, run and sprint cycles blended by
//! ground speed with one shared stride phase (Unity's 1D blend tree, Unreal's blend space with
//! sync markers; Rune Skovbo Johansen, *Automated Semi-Procedural Animation for Character
//! Locomotion*, 2009), the stride rate following the speed so that planted feet stay planted, and a
//! fall and a landing over it.

use std::f32::consts::{PI, TAU};

use glam::{Mat4, Quat, Vec3};
use render_engine::world::{Instance, InstanceId, SkinId, World};
use render_engine_animation::{BlendWorkspace, ClipSample, Transform};
use render_engine_kits::{
    Clip, Files, Kit, Loader, Model,
    dress::{Garment, ZoneLook},
};

/// asset-tooling's generic man: the body, its rig and its clips.
pub const BODY: &str = "humanoid-body-male";
/// asset-tooling's garment library for that rig.
pub const CLOTHING: &str = "humanoid-clothing";
/// The body's entry in [`BODY`], and its clips' ([`GAITS`], [`FALL`] and [`LAND`] are in `base`).
const FIGURE: (&str, &str) = ("humanoid.body.male", "default");
const CLIPS: (&str, &str) = ("humanoid.body.male.clips", "base");

const fn look(
    zone: &'static str,
    texture: &'static str,
    colour: &'static str,
) -> ZoneLook<'static> {
    ZoneLook {
        zone,
        texture,
        colour,
    }
}

const fn garment(key: &'static str, looks: &'static [ZoneLook<'static>]) -> Garment<'static> {
    Garment {
        key,
        variant: "male",
        looks,
    }
}

/// What the player wears: the library's ranger pieces, cut to be worn over one another (its
/// commoner tunic comes through the shoulders of its hood).
pub const OUTFIT: &[Garment<'static>] = &[
    garment("humanoid-clothing.ranger.tunic", RANGER),
    garment("humanoid-clothing.ranger.trousers", TROUSERS),
    garment("humanoid-clothing.ranger.boots", RANGER),
    garment("humanoid-clothing.ranger.belts", RANGER),
    garment("humanoid-clothing.ranger.bracers", RANGER),
    garment("humanoid-clothing.ranger.hood", HOOD),
];
const RANGER: &[ZoneLook<'static>] = &[
    look("cloth", "wool", "woad"),
    look("leather", "leather", "saddle"),
    look("metal", "brass", "brass"),
];
const TROUSERS: &[ZoneLook<'static>] = &[look("cloth", "wool", "walnut")];
const HOOD: &[ZoneLook<'static>] = &[look("cloth", "wool", "madder")];

/// The entries (key, variant) the figures read of `kit`, which is release `release`.
pub(crate) fn reads<F: Files>(release: &str, kit: &Kit<F>) -> Vec<(String, String)> {
    let entry = |(key, variant): (&str, &str)| (key.to_owned(), variant.to_owned());
    match release {
        BODY => vec![entry(FIGURE), entry(CLIPS)],
        CLOTHING => render_engine_kits::dress::reads(kit, OUTFIT),
        _ => Vec::new(),
    }
}

/// Floats per packed walker ([`unpack_walkers`]): the feet's x, y and z, the velocity's x, y and
/// z, and 1 where it stands on something.
pub const WALKER_FLOATS: usize = 7;

/// A body as the figure that stands for it needs it this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Walker {
    /// Where it stands (m).
    pub feet: Vec3,
    /// How it really moves (m/s): against a wall, not at all.
    pub velocity: Vec3,
    pub grounded: bool,
}

/// Walkers packed [`WALKER_FLOATS`] floats each. A trailing partial one and one not finite are
/// left out.
pub fn unpack_walkers(packed: &[f32]) -> Vec<Walker> {
    packed
        .chunks_exact(WALKER_FLOATS)
        .filter(|walker| walker.iter().all(|value| value.is_finite()))
        .map(|w| Walker {
            feet: Vec3::new(w[0], w[1], w[2]),
            velocity: Vec3::new(w[3], w[4], w[5]),
            grounded: w[6] > 0.5,
        })
        .collect()
}

/// The clip of standing still.
const IDLE: &str = "Idle_Loop";
/// The moving cycles, slowest first: the clip and the ground speed its feet are planted at (m/s),
/// as measured on its planted foot (a test holds them to the kit). The kit's own
/// `groundSpeedMetersPerSecond` is not that for the sprint (2.1). Each plants its left foot at
/// phase 0, so one phase serves all.
const GAITS: [(&str, f32); 3] = [
    ("Walk_Loop", 1.1),
    ("Run_Fwd_Loop", 6.3),
    ("Sprint_Loop", 9.3),
];
/// In the air, and coming down.
const FALL: &str = "Jump_Loop";
const LAND: &str = "Jump_Land";

/// How long a body is off the ground before it counts as falling (s): a step down a stair or a
/// bump at a run is not a jump.
const ALOFT: f32 = 0.12;
/// How fast it takes a jump to show at once (m/s, upwards).
const LEAP: f32 = 3.0;
/// The fall's fade in and out (s).
const FALL_FADE: f32 = 0.15;
/// How long a landing shows over standing and over moving on (s).
const LANDING: [f32; 2] = [0.8, 0.3];
/// How quickly the shown speed and the facing follow the body's (1/s).
const SPEED_RATE: f32 = 12.0;
const TURN_RATE: f32 = 14.0;
/// Below this ground speed the facing stays (m/s).
const TURN_SPEED: f32 = 0.4;

/// One walker's animation state.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Gait {
    /// Where the figure faces: the turn about +Y from +z towards +x (radians).
    pub facing: f32,
    /// The ground speed shown (m/s).
    pub speed: f32,
    /// The stride, 0 to 1 from one plant of the left foot to the next.
    pub stride: f32,
    /// Seconds stood: the standing and the falling clips' clock.
    pub clock: f32,
    /// How much it falls, 0 to 1.
    pub fall: f32,
    /// Seconds off the ground.
    aloft: f32,
    /// Seconds since it landed, while the landing shows.
    landed: Option<f32>,
}

/// A clip of the gait's blend: its name, its time in seconds and its weight.
pub type Played = (&'static str, f32, f32);

impl Gait {
    /// The two moving cycles round `speed` (indices into [`GAITS`]) and the faster one's share.
    fn cycles(speed: f32) -> (usize, usize, f32) {
        let last = GAITS.len() - 1;
        let above = GAITS.iter().position(|(_, at)| speed < *at);
        match above {
            Some(0) => (0, 0, 0.0),
            None => (last, last, 0.0),
            Some(i) => {
                let (slow, fast) = (GAITS[i - 1].1, GAITS[i].1);
                (i - 1, i, (speed - slow) / (fast - slow))
            }
        }
    }

    /// The gait `dt` seconds on, as `walker` moves. `seconds` is each clip's length.
    pub fn advance(&mut self, walker: &Walker, dt: f32, seconds: impl Fn(&str) -> f32) {
        let ease = |rate: f32| 1.0 - (-rate * dt).exp();
        let ground = glam::Vec2::new(walker.velocity.x, walker.velocity.z);
        self.speed += (ground.length() - self.speed) * ease(SPEED_RATE);
        if ground.length() > TURN_SPEED {
            let heading = ground.x.atan2(ground.y);
            let turn = (heading - self.facing + PI).rem_euclid(TAU) - PI;
            self.facing = (self.facing + turn * ease(TURN_RATE) + PI).rem_euclid(TAU) - PI;
        }

        // Each cycle covers its planted speed times its length a stride; at the walker's speed the
        // blended stride goes round once in that distance.
        let (slow, fast, share) = Self::cycles(self.speed);
        let stride = |i: usize| GAITS[i].1 * seconds(GAITS[i].0);
        let metres = stride(slow) + (stride(fast) - stride(slow)) * share;
        self.stride = (self.stride + self.speed * dt / metres).fract();
        self.clock += dt;

        self.landed = self
            .landed
            .map(|since| since + dt)
            .filter(|since| *since < LANDING[0]);
        if walker.grounded {
            if self.fall > 0.5 {
                self.landed = Some(0.0);
            }
            self.aloft = 0.0;
        } else {
            self.aloft += dt;
        }
        let falls = self.aloft > ALOFT || (self.aloft > 0.0 && walker.velocity.y > LEAP);
        let step = dt / FALL_FADE;
        self.fall = (self.fall + if falls { step } else { -step }).clamp(0.0, 1.0);
    }

    /// What the gait plays now, weights summing to one; clips of no weight are left out.
    pub fn plays(&self, seconds: impl Fn(&str) -> f32) -> Vec<Played> {
        let looped = |clip: &'static str| self.clock % seconds(clip);
        let moving = (self.speed / GAITS[0].1).min(1.0);
        let landing = self.landed.map_or(0.0, |since| {
            let lasts = LANDING[0] + (LANDING[1] - LANDING[0]) * moving;
            (1.0 - since / lasts).max(0.0)
        });
        let ground = (1.0 - self.fall) * (1.0 - landing);
        let (slow, fast, share) = Self::cycles(self.speed);
        let cycle = |i: usize, weight: f32| {
            let clip = GAITS[i].0;
            (clip, self.stride * seconds(clip), ground * moving * weight)
        };
        let land = self.landed.unwrap_or_default().min(seconds(LAND));
        [
            (IDLE, looped(IDLE), ground * (1.0 - moving)),
            cycle(slow, 1.0 - share),
            cycle(fast, share),
            (LAND, land, (1.0 - self.fall) * landing),
            (FALL, looped(FALL), self.fall),
        ]
        .into_iter()
        .filter(|(_, _, weight)| *weight > 0.0)
        .collect()
    }
}

/// The figure in a [`World`]: its meshes and materials, uploaded once, and its clips.
pub struct FigureLayer {
    model: Model,
    clips: Vec<Clip>,
    rest: Vec<Transform>,
    shown: Vec<Shown>,
    // Kept from frame to frame.
    blend: BlendWorkspace,
    pose: Vec<Transform>,
    palette: Vec<Mat4>,
}

/// One walker's figure.
struct Shown {
    gait: Gait,
    skins: Vec<SkinId>,
    instances: Vec<InstanceId>,
}

impl FigureLayer {
    /// The dressed body and the clips [`Gait`] plays, read from [`BODY`] and [`CLOTHING`].
    pub fn load<B: Files, F: Files>(
        world: &mut World,
        loader: &mut Loader,
        body: &Kit<B>,
        clothing: &Kit<F>,
    ) -> Result<Self, String> {
        let model = loader
            .dressed(world, (body, FIGURE.0, FIGURE.1), clothing, OUTFIT)
            .map_err(|e| e.to_string())?;
        let skeleton = &model.skins.first().ok_or("the body has no skin")?.skeleton;
        let played = [IDLE, FALL, LAND]
            .into_iter()
            .chain(GAITS.map(|(clip, _)| clip));
        let mut read = body
            .clips(CLIPS.0, CLIPS.1, skeleton)
            .map_err(|e| e.to_string())?;
        read.retain(|clip| played.clone().any(|name| name == clip.name()));
        for name in played {
            if !read.iter().any(|clip| clip.name() == name) {
                return Err(format!("{} {}: no clip {name}", CLIPS.0, CLIPS.1));
            }
        }
        let rest = skeleton.rest_pose();
        Ok(Self {
            model,
            clips: read,
            pose: rest.clone(),
            rest,
            shown: Vec::new(),
            blend: BlendWorkspace::default(),
            palette: Vec::new(),
        })
    }

    /// Shows one figure per walker, `dt` seconds after the last call; the walkers keep their
    /// places in the list from call to call.
    pub fn update(&mut self, world: &mut World, walkers: &[Walker], dt: f32) {
        for gone in self.shown.drain(walkers.len().min(self.shown.len())..) {
            gone.remove(world);
        }
        let clips = &self.clips;
        let clip = |name: &str| clips.iter().find(|clip| clip.name() == name);
        let seconds = |name: &str| clip(name).map_or(1.0, Clip::duration);
        for (i, walker) in walkers.iter().enumerate() {
            if self.shown.len() == i {
                let skins = self.model.add_skins(world);
                let instances = self
                    .model
                    .skinned_instances(Mat4::from_translation(walker.feet), &skins)
                    .map(|instance| world.add_instance(instance))
                    .collect();
                self.shown.push(Shown {
                    gait: Gait::default(),
                    skins,
                    instances,
                });
            }
            let shown = &mut self.shown[i];
            shown.gait.advance(walker, dt, seconds);
            let samples: Vec<ClipSample> = shown
                .gait
                .plays(seconds)
                .into_iter()
                .filter_map(|(name, time, weight)| {
                    let clip = clip(name)?;
                    Some(ClipSample { clip, time, weight })
                })
                .collect();
            // Its own clips at finite times and weights: a refusal would keep the last pose.
            let blended = self.blend.sample(&samples, &self.rest, &mut self.pose);
            debug_assert!(blended.is_ok(), "{blended:?}");
            for (skin, id) in self.model.skins.iter().zip(&shown.skins) {
                skin.skeleton.palette_into(&self.pose, &mut self.palette);
                world.set_skin(*id, &self.palette);
            }
            let placed = Mat4::from_rotation_translation(
                Quat::from_rotation_y(shown.gait.facing),
                walker.feet,
            );
            for id in &shown.instances {
                let instance = world.instance(*id);
                if instance.world_from_local != placed {
                    world.set_instance(
                        *id,
                        Instance {
                            world_from_local: placed,
                            ..instance
                        },
                    );
                }
            }
        }
    }

    /// The shown walkers' gaits.
    pub fn gaits(&self) -> impl Iterator<Item = &Gait> {
        self.shown.iter().map(|shown| &shown.gait)
    }

    /// What walker `i` plays now.
    pub fn plays(&self, i: usize) -> Vec<Played> {
        let seconds = |name: &str| {
            let clip = self.clips.iter().find(|clip| clip.name() == name);
            clip.map_or(1.0, Clip::duration)
        };
        self.shown
            .get(i)
            .map(|shown| shown.gait.plays(seconds))
            .unwrap_or_default()
    }

    /// Removes the figures and their meshes from `world` (materials and textures stay, as
    /// render-engine keeps them).
    pub fn remove(self, world: &mut World) {
        for shown in self.shown {
            shown.remove(world);
        }
        for part in self.model.parts {
            world.remove_mesh(part.mesh);
        }
        for skin in self.model.skins {
            world.remove_skin(skin.rest);
        }
    }
}

impl Shown {
    fn remove(self, world: &mut World) {
        for id in self.instances {
            world.remove_instance(id);
        }
        for id in self.skins {
            world.remove_skin(id);
        }
    }
}

#[cfg(test)]
#[path = "figure_tests.rs"]
mod tests;
