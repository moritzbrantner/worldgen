use super::*;
use crate::kits::{KitLayer, Kits, fetched_dir};

const FRAME: f32 = 1.0 / 60.0;

/// Lengths near the kit's.
fn seconds(clip: &str) -> f32 {
    match clip {
        "Walk_Loop" => 1.3333,
        "Sprint_Loop" => 0.6667,
        "Run_Fwd_Loop" => 0.6,
        "Jump_Land" => 1.2667,
        "Climb_Up_Loop" | "Climb_Down_Loop" => 0.6,
        "Climb_Left_Loop" | "Climb_Right_Loop" => 1.0,
        CRAWL => 1.3,
        GLIDE => 1.6,
        ASCEND => 1.15,
        _ => 2.5,
    }
}

fn walker(velocity: Vec3, grounded: bool) -> Walker {
    Walker {
        feet: Vec3::ZERO,
        velocity,
        grounded,
        climbing: None,
        swims: None,
    }
}

fn run(gait: &mut Gait, walker: &Walker, time: f32) {
    for _ in 0..(time / FRAME).round() as u32 {
        gait.advance(walker, FRAME, seconds);
    }
}

fn names(gait: &Gait) -> Vec<&'static str> {
    gait.plays(seconds).into_iter().map(|(n, ..)| n).collect()
}

#[test]
fn walkers_unpack_and_broken_ones_are_left_out() {
    let packed = [
        [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 1.0, 0.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, 0.0, f32::NAN, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 2.0],
        [9.0; WALKER_FLOATS],
    ]
    .concat();
    let walks = Walker {
        feet: Vec3::new(1.0, 2.0, 3.0),
        velocity: Vec3::new(4.0, 5.0, 6.0),
        grounded: true,
        climbing: None,
        swims: None,
    };
    let climbs = Walker {
        climbing: Some(Vec3::X),
        ..walker(Vec3::ZERO, false)
    };
    let swims = Walker {
        swims: Some(Swims::Under),
        ..walker(Vec3::ZERO, false)
    };
    assert_eq!(
        unpack_walkers(&packed[..packed.len() - 1]),
        [walks, climbs, swims]
    );
    assert!(unpack_walkers(&[]).is_empty());
}

#[test]
fn the_cycle_follows_the_speed() {
    let mut gait = Gait::default();
    run(&mut gait, &walker(Vec3::ZERO, true), 1.0);
    assert_eq!(names(&gait), [IDLE]);
    for (speed, clips) in [
        (0.5, vec![IDLE, "Walk_Loop"]),
        (3.0, vec!["Walk_Loop", "Run_Fwd_Loop"]),
        (8.0, vec!["Run_Fwd_Loop", "Sprint_Loop"]),
        (13.0, vec!["Sprint_Loop"]),
    ] {
        run(&mut gait, &walker(Vec3::X * speed, true), 1.5);
        assert_eq!(names(&gait), clips, "at {speed} m/s");
        let weights: f32 = gait.plays(seconds).iter().map(|(.., w)| w).sum();
        assert!((weights - 1.0).abs() < 1e-5);
    }
}

/// A stride covers the clip's own distance, however fast the walker goes.
#[test]
fn strides_cover_the_ground() {
    for (speed, metres) in [(6.3, 6.3 * 0.6), (13.0, 9.3 * 0.6667), (0.6, 1.1 * 1.3333)] {
        let mut gait = Gait::default();
        let walker = walker(Vec3::Z * speed, true);
        run(&mut gait, &walker, 2.0);
        let (mut strides, mut last) = (0.0, gait.stride);
        for _ in 0..600 {
            gait.advance(&walker, FRAME, seconds);
            strides += (gait.stride - last).rem_euclid(1.0);
            last = gait.stride;
        }
        let covered = speed * 600.0 * FRAME / strides;
        assert!((covered - metres).abs() < 0.02, "{speed} m/s: {covered} m");
    }
}

#[test]
fn it_faces_where_it_goes_the_short_way_round() {
    let mut gait = Gait::default();
    run(&mut gait, &walker(Vec3::X * 3.0, true), 1.0);
    assert!((gait.facing - PI / 2.0).abs() < 1e-3);
    // From just left of -z to just right of it: through -z, not through +z.
    let heading = |angle: f32| Vec3::new(angle.sin(), 0.0, angle.cos()) * 3.0;
    run(&mut gait, &walker(heading(PI - 0.2), true), 1.0);
    let mut furthest = PI;
    for _ in 0..60 {
        gait.advance(&walker(heading(PI + 0.2), true), FRAME, seconds);
        furthest = furthest.min(gait.facing.abs());
    }
    assert!(furthest > PI - 0.25, "{furthest}");
    // Standing, it keeps looking there.
    let facing = gait.facing;
    run(&mut gait, &walker(Vec3::ZERO, true), 1.0);
    assert_eq!(gait.facing, facing);
}

#[test]
fn a_step_is_no_fall_and_a_jump_is() {
    let ahead = Vec3::Z * 6.0;
    let mut gait = Gait::default();
    run(&mut gait, &walker(ahead, true), 1.0);
    run(&mut gait, &walker(ahead, false), 0.08);
    assert_eq!(gait.fall, 0.0);
    run(&mut gait, &walker(ahead, true), 0.1);
    run(&mut gait, &walker(ahead + Vec3::Y * 8.0, false), 0.2);
    assert_eq!(names(&gait), [FALL]);
    run(&mut gait, &walker(ahead, true), 0.15);
    assert!(names(&gait).contains(&LAND));
    run(&mut gait, &walker(ahead, true), 1.0);
    assert!(!names(&gait).contains(&LAND) && gait.fall == 0.0);
}

/// On a face of 75 degrees that rises towards +x.
fn climber(up: f32, left: f32) -> (Walker, Vec3) {
    let (sin, cos) = 75_f32.to_radians().sin_cos();
    let rise = Vec3::new(cos, sin, 0.0);
    // Facing +x, its left is -z.
    let walker = Walker {
        climbing: Some(Vec3::new(-sin, cos, 0.0)),
        ..walker(rise * up - Vec3::Z * left, false)
    };
    (walker, rise)
}

#[test]
fn a_climber_lies_along_the_face_and_plays_its_way() {
    for (up, left, clips) in [
        (0.0, 0.0, vec![HANG]),
        (1.5, 0.0, vec!["Climb_Up_Loop"]),
        (-1.5, 0.0, vec!["Climb_Down_Loop"]),
        (0.0, 1.5, vec!["Climb_Left_Loop"]),
        (0.0, -1.5, vec!["Climb_Right_Loop"]),
        (1.0, 1.0, vec!["Climb_Up_Loop", "Climb_Left_Loop"]),
    ] {
        let mut gait = Gait::default();
        run(&mut gait, &walker(Vec3::X * 8.0, true), 1.0);
        let (walker, rise) = climber(up, left);
        run(&mut gait, &walker, 2.0);
        let played = gait.plays(seconds);
        let heavy: Vec<_> = played.iter().filter(|(.., w)| *w > 0.01).collect();
        let names: Vec<_> = heavy.iter().map(|(name, ..)| *name).collect();
        assert_eq!(names, clips, "{up} up, {left} left");
        let weights: f32 = played.iter().map(|(.., w)| w).sum();
        assert!((weights - 1.0).abs() < 1e-5);
        // Upright along the face, looking into it, and as far off as the clips are made for.
        let placed = gait.placed();
        assert!(placed.transform_vector3(Vec3::Y).distance(rise) < 1e-3);
        let normal = walker.climbing.unwrap();
        assert!(placed.transform_vector3(Vec3::Z).distance(-normal) < 1e-3);
        assert!(placed.transform_point3(Vec3::Z * FACE).length() < 1e-3);
    }
}

/// It treads water upright, lies in it at a stroke, and plays the stroke of where it goes.
#[test]
fn a_swimmer_lies_in_the_water_and_plays_its_way() {
    let (surface, under) = (Swims::Surface, Swims::Under);
    for (swims, velocity, clips, degrees) in [
        (surface, Vec3::ZERO, vec![TREAD], 0.0),
        (under, Vec3::ZERO, vec![TREAD], 0.0),
        (surface, Vec3::X * 2.8, vec![CRAWL], 70.0),
        // Bobbing afloat is no dive.
        (surface, Vec3::new(2.8, 1.0, 0.0), vec![CRAWL], 70.0),
        (under, Vec3::X * 2.8, vec![GLIDE], 90.0),
        (under, Vec3::new(2.0, -2.0, 0.0), vec![GLIDE], 135.0),
        (under, Vec3::new(1.5, 1.5, 0.0), vec![ASCEND], 45.0),
        (under, Vec3::Y * 2.0, vec![ASCEND], 10.0),
    ] {
        let mut gait = Gait::default();
        run(&mut gait, &walker(Vec3::X * 8.0, true), 1.0);
        let swimmer = Walker {
            swims: Some(swims),
            ..walker(velocity, false)
        };
        run(&mut gait, &swimmer, 5.0);
        let played = gait.plays(seconds);
        let heavy = played.iter().filter(|(.., w)| *w > 0.01);
        let names: Vec<_> = heavy.map(|(name, ..)| *name).collect();
        assert_eq!(names, clips, "{swims:?} {velocity}");
        let weights: f32 = played.iter().map(|(.., w)| w).sum();
        assert!((weights - 1.0).abs() < 1e-5);
        // Head first its way, about the chest.
        let placed = gait.placed();
        let lean = placed.transform_vector3(Vec3::Y).angle_between(Vec3::Y);
        assert!(
            (lean.to_degrees() - degrees).abs() < 1.0,
            "{swims:?} {velocity}: {} degrees",
            lean.to_degrees()
        );
        let chest = placed.transform_point3(Vec3::Y * CHEST);
        assert!(chest.distance(Vec3::Y * CHEST) < 1e-3);
        // Out of the water it stands up again, and lands from no fall.
        run(&mut gait, &walker(Vec3::ZERO, true), 3.0);
        assert_eq!(names_heavy(&gait), [IDLE]);
        assert!(gait.placed().transform_vector3(Vec3::Y).distance(Vec3::Y) < 1e-2);
    }
}

fn names_heavy(gait: &Gait) -> Vec<&'static str> {
    let played = gait.plays(seconds).into_iter();
    played
        .filter(|(.., w)| *w > 0.01)
        .map(|(n, ..)| n)
        .collect()
}

/// A round of the hands covers the clip's own distance, however fast it climbs.
#[test]
fn holds_stay_put() {
    for (up, left, metres) in [(1.6, 0.0, 0.54), (-0.9, 0.0, 0.54), (0.0, 1.6, 0.75)] {
        let mut gait = Gait::default();
        let (walker, _) = climber(up, left);
        run(&mut gait, &walker, 2.0);
        let (mut rounds, mut last) = (0.0, gait.reach);
        for _ in 0..600 {
            gait.advance(&walker, FRAME, seconds);
            rounds += (gait.reach - last).rem_euclid(1.0);
            last = gait.reach;
        }
        let covered = up.abs().max(left) * 600.0 * FRAME / rounds;
        assert!((covered - metres).abs() < 0.01, "{covered} m, not {metres}");
    }
}

/// Taking hold and letting go move the figure over, they do not throw it there.
#[test]
fn it_takes_hold_and_walks_on_smoothly() {
    let mut gait = Gait::default();
    let ahead = walker(Vec3::X * 8.0, true);
    let (climbs, _) = climber(1.5, 0.0);
    run(&mut gait, &ahead, 1.0);
    for walker in [climbs, ahead] {
        for _ in 0..120 {
            let before = gait.root;
            gait.advance(&walker, FRAME, seconds);
            assert!(gait.root.distance(before) < 0.08);
        }
        assert!(gait.drift.length() < 1e-3);
    }
    assert!(gait.climb == 0.0 && gait.lean.abs() < 1e-3);
    // From a face into the air it falls, and lands no landing on a face.
    run(&mut gait, &walker(-Vec3::Y * 8.0, false), 0.6);
    run(&mut gait, &climbs, 1.0);
    assert!(!names(&gait).contains(&LAND) && gait.fall == 0.0);
}

fn layer(world: &mut World) -> Option<FigureLayer> {
    let (kits, missing) = Kits::dir(&fetched_dir(), [KitLayer::Figures]);
    if !missing.is_empty() {
        eprintln!("figures: skipped ({missing:?})");
        return None;
    }
    let kit = |release| kits.get(release).unwrap();
    let loader = &mut Loader::default();
    Some(FigureLayer::load(world, loader, kit(BODY), kit(CLOTHING)).unwrap())
}

/// The fetched figure stands on its feet, as tall as the player's capsule, and comes and goes
/// with its walkers.
#[test]
fn the_fetched_figure_walks() {
    let world = &mut World::mirrored();
    let Some(mut layer) = layer(world) else {
        return;
    };
    let (min, max) = (layer.model.min, layer.model.max);
    assert!(
        min.y.abs() < 0.03 && (1.75..1.95).contains(&max.y),
        "{min} {max}"
    );
    let walkers = [walker(Vec3::Z * 3.0, true), walker(Vec3::ZERO, true)];
    layer.update(world, &walkers, FRAME);
    layer.update(world, &walkers, FRAME);
    assert_eq!(layer.gaits().count(), 2);
    layer.update(world, &walkers[..1], FRAME);
    assert_eq!(layer.gaits().count(), 1);
    layer.update(world, &[], FRAME);
    assert_eq!(layer.gaits().count(), 0);
    layer.remove(world);
}

/// The kit's cycles do plant their feet at the speeds [`GAITS`] names: while a foot is down, its
/// ball goes back under the body that fast. A republished clip with another stride fails here.
#[test]
fn planted_feet_go_at_the_clips_speeds() {
    let Some(layer) = layer(&mut World::mirrored()) else {
        return;
    };
    let skeleton = &layer.model.skins[0].skeleton;
    let foot = skeleton.joint("ball_l").expect("the left ball");
    let bind = skeleton.joints()[foot].inverse_bind.inverse();
    let at = |clip: &Clip, time: f32| {
        let mut pose = layer.rest.clone();
        clip.sample(time, &mut pose).unwrap();
        (skeleton.palette(&pose)[foot] * bind).transform_point3(Vec3::ZERO)
    };
    for (name, speed) in GAITS {
        let clip = layer.clips.iter().find(|c| c.name() == name).unwrap();
        let steps = 200;
        let dt = clip.duration() / steps as f32;
        let path: Vec<Vec3> = (0..=steps).map(|i| at(clip, i as f32 * dt)).collect();
        let lowest = path.iter().map(|p| p.y).fold(f32::MAX, f32::min);
        // The middle of what it does while within a centimetre of its lowest.
        let mut speeds: Vec<f32> = path
            .windows(2)
            .filter(|step| step.iter().all(|p| p.y < lowest + 0.01))
            .map(|step| (step[0].z - step[1].z) / dt)
            .collect();
        speeds.sort_by(f32::total_cmp);
        let planted = speeds[speeds.len() / 2];
        assert!(
            (planted / speed - 1.0).abs() < 0.08,
            "{name}: {planted} m/s, not {speed}"
        );
    }
}

/// The kit's climbing cycles do keep their holds at the speeds [`CLIMBS`] names, on a face
/// [`FACE`] before the figure: while a hand holds, it goes back along the face that fast, and its
/// fingers reach the face.
#[test]
fn holds_go_at_the_clips_speeds() {
    let Some(layer) = layer(&mut World::mirrored()) else {
        return;
    };
    let skeleton = &layer.model.skins[0].skeleton;
    let hand = skeleton.joint("hand_l").expect("the left hand");
    let bind = skeleton.joints()[hand].inverse_bind.inverse();
    let ways = [Vec3::Y, -Vec3::Y, Vec3::X, -Vec3::X];
    for ((name, speed), way) in CLIMBS.into_iter().zip(ways) {
        let clip = layer.clips.iter().find(|c| c.name() == name).unwrap();
        let steps = 120;
        let dt = clip.duration() / steps as f32;
        let path: Vec<Vec3> = (0..=steps)
            .map(|i| {
                let mut pose = layer.rest.clone();
                clip.sample(i as f32 * dt, &mut pose).unwrap();
                (skeleton.palette(&pose)[hand] * bind).transform_point3(Vec3::ZERO)
            })
            .collect();
        let mut speeds: Vec<f32> = path
            .windows(2)
            .map(|step| (step[0] - step[1]).dot(way) / dt)
            .collect();
        speeds.sort_by(f32::total_cmp);
        // It holds for more than half of the cycle.
        let held = speeds[speeds.len() * 6 / 10];
        assert!(
            (held / speed - 1.0).abs() < 0.08,
            "{name}: {held} m/s, not {speed}"
        );
        let nearest = path.iter().map(|p| FACE - p.z).fold(f32::MAX, f32::min);
        // The wrist; the fingers reach some 13 cm on.
        assert!((0.0..0.13).contains(&nearest), "{name}: {nearest} m off");
    }
}

/// A climber's palms lie towards the face and its fingers close towards its palms. Which side of
/// a hand its palm is on follows from the order of its fingers.
#[test]
fn palms_hold_the_face() {
    let Some(layer) = layer(&mut World::mirrored()) else {
        return;
    };
    let skeleton = &layer.model.skins[0].skeleton;
    for name in CLIMBS.map(|(name, _)| name).into_iter().chain([HANG]) {
        let clip = layer.clips.iter().find(|c| c.name() == name).unwrap();
        for i in 0..12 {
            let mut pose = layer.rest.clone();
            clip.sample(clip.duration() * i as f32 / 12.0, &mut pose)
                .unwrap();
            let palette = skeleton.palette(&pose);
            let at = |joint: String| {
                let joint = skeleton.joint(&joint).unwrap();
                let bind = skeleton.joints()[joint].inverse_bind.inverse();
                (palette[joint] * bind).transform_point3(Vec3::ZERO)
            };
            for (side, sign) in [("l", 1.0), ("r", -1.0)] {
                let joint = |name: &str| at(format!("{name}_{side}"));
                let knuckles = joint("middle_01") - joint("hand");
                let across = joint("index_01") - joint("pinky_01");
                let palm = (knuckles.cross(across) * sign).normalize();
                assert!(palm.z > 0.5, "{name} {i}: the {side} palm faces {palm}");
                let closes = (joint("middle_03") - joint("middle_01"))
                    .normalize()
                    .dot(palm);
                assert!(closes > 0.0, "{name} {i}: the {side} fingers bend {closes}");
            }
        }
    }
}
