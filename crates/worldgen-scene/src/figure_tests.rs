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
        _ => 2.5,
    }
}

fn walker(velocity: Vec3, grounded: bool) -> Walker {
    Walker {
        feet: Vec3::ZERO,
        velocity,
        grounded,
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
        1.0,
        2.0,
        3.0,
        4.0,
        5.0,
        6.0,
        1.0, //
        0.0,
        0.0,
        0.0,
        f32::NAN,
        0.0,
        0.0,
        1.0, //
        9.0,
        9.0,
    ];
    let expected = Walker {
        feet: Vec3::new(1.0, 2.0, 3.0),
        velocity: Vec3::new(4.0, 5.0, 6.0),
        grounded: true,
    };
    assert_eq!(unpack_walkers(&packed), [expected]);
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
