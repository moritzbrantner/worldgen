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
//! fall and a landing over it. On a cliff it plays the kit's climbing cycles instead, by the way it
//! goes along the face, turned and leant to lie against it.

use std::f32::consts::{PI, TAU};

use glam::{Mat4, Quat, Vec2, Vec3};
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
/// The body's entry in [`BODY`], and its clips': the gaits, the fall and the landing, climbing, and
/// swimming.
const FIGURE: (&str, &str) = ("humanoid.body.male", "default");
const CLIPS: [(&str, &str); 3] = [
    ("humanoid.body.male.clips", "swim"),
    ("humanoid.body.male.clips", "base"),
    ("humanoid.body.male.clips", "traversal"),
];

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
        BODY => [FIGURE].into_iter().chain(CLIPS).map(entry).collect(),
        CLOTHING => render_engine_kits::dress::reads(kit, OUTFIT),
        _ => Vec::new(),
    }
}

/// Floats per packed walker ([`unpack_walkers`]): the feet's x, y and z, the velocity's x, y and
/// z, 1 where it stands on something, the normal of the face it climbs, or zeros, and 1 where it
/// swims at the surface, 2 under it.
pub const WALKER_FLOATS: usize = 11;

/// Where a body swims.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Swims {
    /// Afloat, its head out.
    Surface,
    Under,
}

/// A body as the figure that stands for it needs it this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Walker {
    /// Where it stands (m); climbing, the foot of its length on the face.
    pub feet: Vec3,
    /// How it really moves (m/s): against a wall, not at all.
    pub velocity: Vec3,
    pub grounded: bool,
    /// The face it climbs, by its normal.
    pub climbing: Option<Vec3>,
    pub swims: Option<Swims>,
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
            climbing: Vec3::new(w[7], w[8], w[9]).try_normalize(),
            swims: match w[10] {
                under if under > 1.5 => Some(Swims::Under),
                surface if surface > 0.5 => Some(Swims::Surface),
                _ => None,
            },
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

/// Hanging on a face.
const HANG: &str = "Climb_Idle_Loop";
/// The climbing cycles, up, down, and to its left and right: the clip and the speed along the face
/// its holds stay put at (m/s; a test holds them to the kit).
const CLIMBS: [(&str, f32); 4] = [
    ("Climb_Up_Loop", 0.9),
    ("Climb_Down_Loop", 0.9),
    ("Climb_Left_Loop", 0.75),
    ("Climb_Right_Loop", 0.75),
];
/// How far before the figure's middle those clips have the face (m).
const FACE: f32 = 0.36;
/// The fade between walking and climbing (s), and the speed along the face from which it no longer
/// hangs (m/s).
const CLIMB_FADE: f32 = 0.2;
const CLIMB_MOVES: f32 = 0.4;
/// How quickly the figure makes up for the jump of its place where it takes hold or lets go (1/s),
/// and beyond what jump it was put somewhere else (m).
const CATCH_UP: f32 = 10.0;
const ELSEWHERE: f32 = 2.0;

/// Treading water, the crawl at the surface, and under it the long glide of a breaststroke and the
/// quicker one that goes up. The clips are upright: the figure is leaned into them, as mmorpg does
/// with the same ones (`units/swim.rs`).
const TREAD: &str = "Swim_Idle_Loop";
const CRAWL: &str = "Swim_Fwd_Loop";
const GLIDE: &str = "Swim_Down_Loop";
const ASCEND: &str = "Swim_Up_Loop";
/// The speed the strokes are made for (m/s), and how much slower and faster they are played.
const STROKE: f32 = 1.8;
const STROKE_RATES: [f32; 2] = [0.6, 1.5];
/// How far a swimmer leans at the surface, chest down and head up, and under it, level; and how
/// much more, head down, and less, head up, where it dives and comes up (radians).
const LEANS: [f32; 2] = [70.0 * PI / 180.0, PI / 2.0];
const DIVE: [f32; 2] = [80.0 * PI / 180.0, 50.0 * PI / 180.0];
/// The speed from which it leans fully into its stroke (m/s).
const FULL_LEAN: f32 = 1.2;
/// How quickly it takes a new lean (1/s), and the fade between the water's clips and the land's (s).
const LEAN_RATE: f32 = 4.0;
const SWIM_FADE: f32 = 0.3;
/// What it leans about: its chest, above its feet (m).
const CHEST: f32 = 1.17;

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
    /// How much it climbs, 0 to 1.
    pub climb: f32,
    /// How far it leans forward to lie along the face (radians).
    pub lean: f32,
    /// How fast it goes up the face and to its left on it (m/s).
    along: Vec2,
    /// The climbing cycles' phase, 0 to 1.
    reach: f32,
    /// How much it swims, 0 to 1.
    pub swim: f32,
    /// How far it is leaned into its stroke about its chest (radians).
    pub stretch: f32,
    /// How fast it goes ahead and up in the water (m/s), how much of that is under the surface, 0
    /// to 1, and the strokes' phase, 0 to 1.
    through: Vec2,
    under: f32,
    stroke: f32,
    /// Where the figure is, and how far that still is from where its walker has it (m).
    root: Vec3,
    drift: Vec3,
    /// Whether it climbed when last advanced; none before that.
    held: Option<bool>,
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
        // On a face it faces that, and none of its way is a walk.
        let ground = match walker.climbing {
            Some(_) => Vec2::ZERO,
            None => Vec2::new(walker.velocity.x, walker.velocity.z),
        };
        self.speed += (ground.length() - self.speed) * ease(SPEED_RATE);
        let ahead = match walker.climbing {
            Some(normal) => Vec2::new(-normal.x, -normal.z),
            None if ground.length() > TURN_SPEED => ground,
            None => Vec2::ZERO,
        };
        if ahead != Vec2::ZERO {
            let heading = ahead.x.atan2(ahead.y);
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
        self.climb(walker, dt, &seconds);
        self.swim(walker, dt, &seconds);

        self.landed = self
            .landed
            .map(|since| since + dt)
            .filter(|since| *since < LANDING[0]);
        if walker.grounded || walker.climbing.is_some() || walker.swims.is_some() {
            if self.fall > 0.5 && walker.grounded {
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

    /// Follows the face `walker` climbs, if it does, and the figure's place along with it.
    fn climb(&mut self, walker: &Walker, dt: f32, seconds: impl Fn(&str) -> f32) {
        let ease = |rate: f32| 1.0 - (-rate * dt).exp();
        let step = dt / CLIMB_FADE;
        let (lean, target) = match walker.climbing {
            Some(normal) => {
                // Its left is +x where it faces +z, as the kit's figure does.
                let left = Vec3::Y.cross(-normal).normalize_or_zero();
                let up = (-normal).cross(left);
                let along = Vec2::new(walker.velocity.dot(up), walker.velocity.dot(left));
                self.along += (along - self.along) * ease(SPEED_RATE);
                let cycle: f32 = self
                    .climbs()
                    .map(|(i, weight)| weight * CLIMBS[i].1 * seconds(CLIMBS[i].0))
                    .iter()
                    .sum();
                if cycle > 0.0 {
                    self.reach = (self.reach + self.along.length() * dt / cycle).fract();
                }
                self.climb = (self.climb + step).min(1.0);
                (
                    normal.y.clamp(-1.0, 1.0).asin(),
                    walker.feet + normal * FACE,
                )
            }
            None => {
                self.climb = (self.climb - step).max(0.0);
                (0.0, walker.feet)
            }
        };
        self.lean += (lean - self.lean) * ease(TURN_RATE);
        let holds = walker.climbing.is_some();
        if self.held.is_some_and(|held| held != holds) {
            self.drift = self.root - target;
            if self.drift.length() > ELSEWHERE {
                self.drift = Vec3::ZERO;
            }
        }
        self.held = Some(holds);
        self.drift *= 1.0 - ease(CATCH_UP);
        self.root = target + self.drift;
    }

    /// Swims as `walker` does, if it does: the stroke's phase and the lean into it.
    fn swim(&mut self, walker: &Walker, dt: f32, seconds: impl Fn(&str) -> f32) {
        let ease = |rate: f32| 1.0 - (-rate * dt).exp();
        let step = dt / SWIM_FADE;
        let Some(swims) = walker.swims else {
            self.swim = (self.swim - step).max(0.0);
            self.stretch -= self.stretch * ease(LEAN_RATE);
            return;
        };
        self.swim = (self.swim + step).min(1.0);
        let velocity = walker.velocity;
        let through = Vec2::new(Vec2::new(velocity.x, velocity.z).length(), velocity.y);
        self.through += (through - self.through) * ease(SPEED_RATE);
        let under = if swims == Swims::Under { 1.0 } else { 0.0 };
        self.under += (under - self.under) * ease(LEAN_RATE);
        // Afloat, its bobbing is no dive.
        let [ahead, up] = [self.through.x, self.through.y * self.under];
        let travel = ahead.hypot(up);
        let level = LEANS[0] + (LEANS[1] - LEANS[0]) * self.under;
        let dive = (-up).atan2(ahead).clamp(-DIVE[0], DIVE[1]);
        let stretch = (travel / FULL_LEAN).min(1.0) * (level + dive);
        self.stretch += (stretch - self.stretch) * ease(LEAN_RATE);
        let length: f32 = self
            .strokes()
            .map(|(clip, share)| share * seconds(clip))
            .iter()
            .sum();
        let rate = (travel / STROKE).clamp(STROKE_RATES[0], STROKE_RATES[1]);
        self.stroke = (self.stroke + rate * dt / length).fract();
    }

    /// The strokes for the way it goes through the water, and their shares, summing to one.
    fn strokes(&self) -> [(&'static str, f32); 3] {
        let [ahead, up] = [self.through.x, self.through.y];
        // From 20 degrees up it goes over into the ascending stroke, at 45 it is there.
        let steep = up.atan2(ahead).to_degrees();
        let rises = self.under * ((steep - 20.0) / 25.0).clamp(0.0, 1.0);
        [
            (CRAWL, 1.0 - self.under),
            (GLIDE, self.under - rises),
            (ASCEND, rises),
        ]
    }

    /// The climbing cycles for the way it goes along the face (indices into [`CLIMBS`]) and their
    /// shares: up or down, and left or right.
    fn climbs(&self) -> [(usize, f32); 2] {
        let square = self.along.length_squared();
        let upright = if square > 0.0 {
            self.along.x * self.along.x / square
        } else {
            0.0
        };
        [
            (usize::from(self.along.x < 0.0), upright),
            (2 + usize::from(self.along.y < 0.0), 1.0 - upright),
        ]
    }

    /// Where the figure is and how it is turned.
    pub fn placed(&self) -> Mat4 {
        let turned = Quat::from_rotation_y(self.facing) * Quat::from_rotation_x(self.lean);
        let stretched = turned * Quat::from_rotation_x(self.stretch);
        let chest = Vec3::Y * CHEST;
        Mat4::from_rotation_translation(stretched, self.root + turned * chest - stretched * chest)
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
        let off = 1.0 - self.climb;
        let walks = [
            (IDLE, looped(IDLE), ground * (1.0 - moving)),
            cycle(slow, 1.0 - share),
            cycle(fast, share),
            (LAND, land, (1.0 - self.fall) * landing),
            (FALL, looped(FALL), self.fall),
        ]
        .map(|(clip, time, weight)| (clip, time, weight * off));
        let climbing = (self.along.length() / CLIMB_MOVES).min(1.0);
        let [upright, sideways] = self.climbs().map(|(i, weight)| {
            let clip = CLIMBS[i].0;
            let time = self.reach * seconds(clip);
            (clip, time, self.climb * climbing * weight)
        });
        let hangs = (HANG, looped(HANG), self.climb * (1.0 - climbing));
        let ahead = (self.through.length() / FULL_LEAN).min(1.0);
        let strokes = self.strokes().map(|(clip, share)| {
            let time = self.stroke * seconds(clip);
            (clip, time, self.swim * ahead * share)
        });
        let treads = (TREAD, looped(TREAD), self.swim * (1.0 - ahead));
        walks
            .into_iter()
            .chain([hangs, upright, sideways])
            .map(|(clip, time, weight)| (clip, time, weight * (1.0 - self.swim)))
            .chain(strokes)
            .chain([treads])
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
        let played = [IDLE, FALL, LAND, HANG, TREAD, CRAWL, GLIDE, ASCEND]
            .into_iter()
            .chain(GAITS.map(|(clip, _)| clip))
            .chain(CLIMBS.map(|(clip, _)| clip));
        let mut read = Vec::new();
        for (key, family) in CLIPS {
            let clips = body.clips(key, family, skeleton);
            read.extend(clips.map_err(|e| e.to_string())?);
        }
        read.retain(|clip| played.clone().any(|name| name == clip.name()));
        for name in played {
            if !read.iter().any(|clip| clip.name() == name) {
                return Err(format!("{BODY}: no clip {name}"));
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
            let placed = shown.gait.placed();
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
