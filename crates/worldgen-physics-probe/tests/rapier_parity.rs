//! Physics Engine's prepared heightfields and overhang meshes against Rapier's trimesh
//! colliders over the same generated near-field chunks (the demo's actual terrain geometry).
//! Tolerances are documented in docs/physics-probe.md.

#[path = "support/rapier_scene.rs"]
mod rapier_scene;

use rapier_scene::RapierScene;
use worldgen_core::{ChunkConfig, ChunkCoord, ChunkSnapshot, WorldConfig};
use worldgen_physics_probe::{
    CHARACTER_HALF_SEGMENT, CHARACTER_RADIUS, ChunkGeometry, PhysicsProbe, ShapeKind, Vector,
};

/// Ray heights: both are exact intersections with the same triangles.
const RAY_TOLERANCE: f32 = 1.0e-3;
/// Capsule time of impact, in metres along the cast.
const SWEEP_TOLERANCE: f32 = 2.0e-2;
/// Character centres on the same route, per tick.
const TRAVERSAL_TOLERANCE: f32 = 0.05;

/// Re-pinned from 42 when #130 changed the generated terrain: about half of all
/// seeds put the near field on alpine slopes steeper than 60°, where the two
/// character controllers slide differently (as before #130).
const SEED: u64 = 1;

fn chunk(x: i32, z: i32) -> ChunkSnapshot {
    worldgen_core::generate_chunk(
        WorldConfig::new(SEED),
        ChunkCoord { x, z },
        ChunkConfig::new(64.0, 32).expect("near-field config"),
    )
    .expect("generated chunk")
}

/// The 3×3 near field around the first chunk with an overhang west and north of the origin,
/// so the field spans negative coordinates.
fn near_field() -> (Vec<ChunkSnapshot>, ChunkSnapshot) {
    let centre = (1..12)
        .flat_map(|d| (0..=d).map(move |k| (-d + k, -k)))
        .map(|(x, z)| chunk(x, z))
        .find(|chunk| !chunk.cave_indices.is_empty())
        .expect("an overhang near the origin");
    let ring = (-1..=1)
        .flat_map(|dz| (-1..=1).map(move |dx| (dx, dz)))
        .map(|(dx, dz)| chunk(centre.coord.x + dx, centre.coord.z + dz))
        .collect();
    (ring, centre)
}

fn probe(chunks: &[ChunkSnapshot]) -> PhysicsProbe {
    let mut probe = PhysicsProbe::new().unwrap();
    for chunk in chunks {
        probe
            .replace_chunk(ChunkGeometry {
                chunk_x: chunk.coord.x,
                chunk_z: chunk.coord.z,
                resolution: chunk.config.resolution,
                positions: &chunk.positions,
                overhang_positions: &chunk.cave_positions,
                overhang_indices: &chunk.cave_indices,
            })
            .unwrap();
    }
    probe
}

/// World-space bounds (x0, z0) of the near field's first vertex.
fn origin(chunks: &[ChunkSnapshot]) -> (f32, f32) {
    chunks
        .iter()
        .map(|c| (c.positions[0], c.positions[2]))
        .fold((f32::MAX, f32::MAX), |(x, z), (cx, cz)| {
            (x.min(cx), z.min(cz))
        })
}

/// Aim the independent probes from the placed plan. The order and topology
/// of the collision vertices are properties of the current producer bake.
fn overhang_centre(chunk: &ChunkSnapshot) -> [f32; 3] {
    chunk.buildings[0].to_world([0.0, worldgen_core::WALL_TOP, 0.0])
}

#[test]
fn vertical_rays_hit_the_same_surface_as_rapier() {
    let (chunks, _) = near_field();
    let engine = probe(&chunks);
    let rapier = RapierScene::new(&chunks);
    let (x0, z0) = origin(&chunks);
    let (mut rays, mut overhangs, mut worst) = (0, 0, 0.0f32);
    // Over the whole 192 m field (its outer rim aside): every half metre, which lands on every
    // lattice line, seam and corner, and every 0.37 m from an offset start, between them.
    let exact = (0..384).flat_map(|r| (0..384).map(move |c| (c as f32 * 0.5, r as f32 * 0.5)));
    let between = (0..518)
        .flat_map(|r| (0..518).map(move |c| (0.11 + c as f32 * 0.37, 0.11 + r as f32 * 0.37)));
    let first = chunks[0].coord;
    for (dx, dz) in exact.chain(between) {
        let (x, z) = (x0 + dx, z0 + dz);
        let ours = engine.ground_ray(x, z, 500.0, 1000.0).unwrap();
        let theirs = rapier.ray([x, 500.0, z], [0.0, -1.0, 0.0], 1000.0);
        let rapier_hit = theirs.is_some();
        let (Some(ours), Some(theirs)) = (ours, theirs) else {
            panic!("({x}, {z}): engine {ours:?}, Rapier hit {rapier_hit}");
        };
        assert_eq!(ours.kind, theirs.kind, "({x}, {z})");
        if ours.kind == ShapeKind::Ground {
            // A point on a seam touches two (or four) chunks at the same height: the engine
            // deterministically reports the lowest key (see docs), Rapier any of them.
            let on_seam = |d: f32| d % 64.0 == 0.0;
            let touching = |chunk: (i32, i32)| {
                let (cx, cz) = (chunk.0 - first.x, chunk.1 - first.z);
                let near = |d: f32, c: i32| {
                    let lo = c as f32 * 64.0;
                    (lo..=lo + 64.0).contains(&d)
                };
                near(dx, cx) && near(dz, cz)
            };
            if on_seam(dx) || on_seam(dz) {
                assert!(touching((ours.chunk_x, ours.chunk_z)), "({x}, {z})");
                assert!(touching(theirs.chunk), "({x}, {z})");
            } else {
                assert_eq!((ours.chunk_x, ours.chunk_z), theirs.chunk, "({x}, {z})");
            }
        }
        worst = worst.max((ours.point[1] - (500.0 - theirs.distance)).abs());
        rays += 1;
        overhangs += usize::from(ours.kind == ShapeKind::Overhang);
    }
    println!("rays {rays}, overhang hits {overhangs}, worst height difference {worst} m");
    assert!(overhangs > 0);
    assert!(
        worst <= RAY_TOLERANCE,
        "worst ray height difference {worst} m"
    );
}

#[test]
fn rays_under_and_into_the_overhang_match_rapier() {
    let (chunks, centre) = near_field();
    let engine = probe(&chunks);
    let rapier = RapierScene::new(&chunks);
    let [cx, roof, cz] = overhang_centre(&centre);
    let (mut worst, mut overhang_hits) = (0.0f32, 0);
    // Horizontal rays at several heights through the walls and openings, and
    // upward rays from under the roof.
    for (origin, direction) in (0..40)
        .map(|i| {
            let y = roof - 6.0 + i as f32 * 0.25;
            ([cx - 20.0, y, cz + (i % 5) as f32 - 2.0], [1.0, 0.0, 0.0])
        })
        .chain((0..40).map(|i| {
            let x = cx - 3.0 + (i % 8) as f32 * 0.8;
            let z = cz - 4.0 + (i / 8) as f32 * 2.0;
            ([x, roof - 2.0, z], [0.0, 1.0, 0.0])
        }))
    {
        let ours = engine
            .terrain_ray(
                Vector(origin[0], origin[1], origin[2]),
                Vector(
                    direction[0] * 40.0,
                    direction[1] * 40.0,
                    direction[2] * 40.0,
                ),
            )
            .unwrap();
        let theirs = rapier.ray(origin, direction, 40.0);
        match (ours, theirs) {
            (None, None) => {}
            (Some(ours), Some(theirs)) => {
                assert_eq!(ours.kind, theirs.kind, "{origin:?} {direction:?}");
                worst = worst.max((ours.fraction * 40.0 - theirs.distance).abs());
                overhang_hits += usize::from(ours.kind == ShapeKind::Overhang);
            }
            (ours, theirs) => panic!(
                "{origin:?} {direction:?}: engine {ours:?}, Rapier hit {}",
                theirs.is_some()
            ),
        }
    }
    println!("overhang rays: {overhang_hits} overhang hits, worst distance difference {worst} m");
    assert!(overhang_hits >= 40, "{overhang_hits}");
    assert!(worst <= RAY_TOLERANCE, "{worst}");
}

#[test]
fn capsule_sweeps_match_rapier() {
    let (chunks, centre) = near_field();
    let engine = probe(&chunks);
    let rapier = RapierScene::new(&chunks);
    let (x0, z0) = origin(&chunks);
    let (mut sweeps, mut embedded, mut worst) = (0, 0, 0.0f32);
    let mut compare = |start: [f32; 3], direction: [f32; 3], reach: f32| {
        let theirs = rapier.capsule(start, direction, reach);
        if theirs.as_ref().is_some_and(|hit| hit.distance == 0.0) {
            // Starts embedded in the overhang: a long cast of Physics Engine can miss the
            // initial overlap (moritzbrantner/physics-engine#615); a player never starts so.
            embedded += 1;
            return;
        }
        let ours = engine
            .capsule_sweep(
                Vector(start[0], start[1], start[2]),
                Vector(
                    direction[0] * reach,
                    direction[1] * reach,
                    direction[2] * reach,
                ),
                CHARACTER_HALF_SEGMENT,
                CHARACTER_RADIUS,
            )
            .unwrap();
        match (ours, theirs) {
            (None, None) => {}
            (Some(ours), Some(theirs)) => {
                assert_eq!(ours.kind, theirs.kind, "{start:?} {direction:?}");
                worst = worst.max((ours.fraction * reach - theirs.distance).abs());
            }
            (ours, theirs) => panic!(
                "{start:?} {direction:?}: engine {ours:?}, Rapier hit {}",
                theirs.is_some()
            ),
        }
        sweeps += 1;
    };
    // Downward sweeps from 4 m above the ground over the field (seams included), as a falling
    // player meets it, and sideways sweeps into the overhang.
    for row in 0..64 {
        for column in 0..64 {
            let (x, z) = (x0 + column as f32 * 3.0, z0 + row as f32 * 3.0);
            let top = engine
                .ground_ray(x, z, 500.0, 1000.0)
                .unwrap()
                .unwrap()
                .point[1];
            compare([x, top + 4.0, z], [0.0, -1.0, 0.0], 8.0);
        }
    }
    let [cx, roof, cz] = overhang_centre(&centre);
    for i in 0..30 {
        let y = roof - 4.5 + (i % 6) as f32 * 0.5;
        let z = cz - 2.0 + (i / 6) as f32;
        compare([cx - 15.0, y, z], [1.0, 0.0, 0.0], 30.0);
        compare([cx, y, z], [-1.0, 0.0, 0.0], 15.0);
    }
    println!(
        "capsule sweeps {sweeps} ({embedded} embedded starts skipped): worst time-of-impact \
         difference {worst} m"
    );
    assert!(
        embedded * 50 <= sweeps,
        "{embedded} of {sweeps} starts embedded"
    );
    assert!(worst <= SWEEP_TOLERANCE, "{worst}");
}

#[test]
fn characters_traverse_like_rapier_across_seams_and_beside_the_building() {
    let (chunks, centre) = near_field();
    let mut engine = probe(&chunks);
    let rapier = RapierScene::new(&chunks);
    let [cx, _, cz] = overhang_centre(&centre);
    let ground = |x: f32, z: f32| {
        engine
            .ground_ray(x, z, 500.0, 1000.0)
            .unwrap()
            .expect("ground")
            .point[1]
    };
    let lift = CHARACTER_HALF_SEGMENT + CHARACTER_RADIUS + 0.1;
    // Across the chunk seams east-west, north-south, diagonally, and along the side of the
    // building (#126; the overhang arch's underpass before), 1.5 m clear of its wall.
    let [extent_x, extent_z] = centre.buildings[0].extent();
    let (side_x, side_z) = (cx + extent_x * 0.5 + 1.5, cz - extent_z * 0.5 - 12.0);
    // Pick routes on the drawn ground before simulation. A fixed offset from
    // the house can miss the seam or run into a new vertical cutbank.
    let centre_x = centre.coord.x as f32 * 64.;
    let centre_z = centre.coord.z as f32 * 64.;
    let surface = worldgen_core::TerrainSurface::new(WorldConfig::new(SEED));
    let crossing = |vx: f32, vz: f32| {
        let mut candidates = Vec::new();
        for sx in [-32., 32.] {
            for sz in [-32., 32.] {
                for offset in [-24., -12., 0., 12., 24.] {
                    let x = centre_x + if vx == 0. { offset } else { sx - 5. * vx };
                    let z = centre_z + if vz == 0. { offset } else { sz - 5. * vz };
                    let steepest = (0..=40)
                        .map(|i| {
                            let t = i as f32 * 0.25;
                            surface.gradient(x + t * vx, z + t * vz).slope
                        })
                        .fold(0_f32, f32::max);
                    candidates.push((steepest, x, z));
                }
            }
        }
        let (_, x, z) = candidates
            .into_iter()
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap();
        ([x, ground(x, z) + lift, z], vec![[vx, vz]; 600])
    };
    let routes: Vec<([f32; 3], Vec<[f32; 2]>)> = vec![
        crossing(4., 0.),
        crossing(0., 4.),
        crossing(2.8, 2.8),
        (
            [side_x, ground(side_x, side_z) + lift, side_z],
            vec![[0.0, 3.0]; 480],
        ),
    ];
    let mut worst = 0.0f32;
    for (index, (start, route)) in routes.into_iter().enumerate() {
        let ours = engine.traverse(start, &route).unwrap();
        let theirs = rapier.traverse(start, &route);
        if index < 3 {
            for axis in [0, 2] {
                if route[0][axis / 2] != 0. {
                    let chunk = |v: f32| ((v + 32.) / 64.).floor();
                    assert_ne!(
                        chunk(start[axis]),
                        chunk(ours.last().unwrap().centre[axis]),
                        "missed seam"
                    );
                    assert_ne!(
                        chunk(start[axis]),
                        chunk(theirs.last().unwrap().0[axis]),
                        "Rapier missed seam"
                    );
                }
            }
        }
        let mut grounded = 0;
        for (tick, (ours, (theirs, rapier_grounded))) in ours.iter().zip(&theirs).enumerate() {
            let difference = (0..3)
                .map(|axis| (ours.centre[axis] - theirs[axis]).abs())
                .fold(0.0f32, f32::max);
            worst = worst.max(difference);
            assert!(
                difference <= TRAVERSAL_TOLERANCE,
                "route from {start:?}, tick {tick}: engine {:?} vs Rapier {theirs:?}",
                ours.centre
            );
            grounded += usize::from(ours.grounded && *rapier_grounded);
        }
        assert!(
            grounded * 10 >= route.len() * 9,
            "{grounded} of {}",
            route.len()
        );
    }
    println!("traversal: worst centre difference {worst} m");
}

/// Keep the old northbound approach as a barrier case. The bank now
/// climbs over 10 m in 5 m, above both controllers' 45 degree limit.
#[test]
fn controllers_cannot_walk_up_the_cutbank() {
    let (chunks, _) = near_field();
    let mut engine = probe(&chunks);
    let rapier = RapierScene::new(&chunks);
    let x = -82.83241;
    let z = -123.96014;
    let floor = |z| engine.ground_ray(x, z, 500., 1000.).unwrap().unwrap().point[1];
    let start = [
        x,
        floor(z) + CHARACTER_HALF_SEGMENT + CHARACTER_RADIUS + 0.1,
        z,
    ];
    assert!(floor(-115.) - floor(-120.) > 8.);
    let route = vec![[0., 4.]; 180];
    let ours = engine.traverse(start, &route).unwrap();
    let theirs = rapier.traverse(start, &route);
    for walk in [
        ours.iter().map(|p| p.centre).collect::<Vec<_>>(),
        theirs.iter().map(|p| p.0).collect(),
    ] {
        let furthest = walk.iter().map(|p| p[2]).fold(z, f32::max);
        assert!(furthest > z + 2. && furthest < -115., "{furthest}");
    }
}
