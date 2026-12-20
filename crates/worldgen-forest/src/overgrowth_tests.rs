use crate::KitName;
use std::collections::BTreeMap;

use super::*;
use crate::{ENTRIES, pack, tests::fit, unpack};
use worldgen_core::{ChunkConfig, ChunkCoord, ChunkSnapshot, WorldConfig, generate_chunk};

fn chunk_at(x: i32, z: i32, resolution: u32) -> ChunkSnapshot {
    generate_chunk(
        WorldConfig::from_seed_text("green hills"),
        ChunkCoord::new(x, z),
        ChunkConfig::new(64.0, resolution).unwrap(),
    )
    .unwrap()
}

fn chunk(x: i32, z: i32) -> ChunkSnapshot {
    chunk_at(x, z, 32)
}

fn coords() -> impl Iterator<Item = (i32, i32)> {
    // Round the origin, and the village south-west of it (#259), whose houses
    // stand every way round.
    (-5..=3).flat_map(|z| (-5..=3).map(move |x| (x, z)))
}

fn chunks() -> Vec<ChunkSnapshot> {
    coords().map(|(x, z)| chunk(x, z)).collect()
}

fn sizes() -> Sizes {
    Sizes::of(&fit())
}

fn key(plant: &Plant) -> &'static str {
    plant.model.entry().key
}

/// Lies on the ground (rather than standing on a host).
fn lies(plant: &Plant) -> bool {
    matches!(
        key(plant),
        "ivy.kit.ground-creeper"
            | "moss.kit.ground-mat"
            | "moss.kit.scatter"
            | "moss.kit.foot-ring"
            | "moss.kit.step-strip"
            | "moss.kit.corner-strip"
    )
}

#[test]
fn every_piece_is_an_overgrowth_entry_and_every_trunk_a_model() {
    for entry in ENTRIES.iter().filter(|e| e.role.is_overgrowth()) {
        assert!(
            matches!(entry.kit, KitName::Ivy | KitName::Moss),
            "{entry:?}"
        );
        assert_eq!(
            entry_of(entry.key),
            ENTRIES.iter().position(|e| e == entry).unwrap()
        );
    }
    assert!(!TRUNKS.is_empty() && !ROCK_TOPS.is_empty());
    for trunk in TRUNKS {
        assert!(Model::all().any(|m| m.key() == trunk.key), "{}", trunk.key);
        assert!(trunk.foot > 0.1 && trunk.middle > 0.1, "{trunk:?}");
    }
    for site in ROCK_TOPS {
        assert!(
            worldgen_rocks::PIECES.iter().any(|p| p.key == site.key),
            "{}",
            site.key
        );
        let n = Vec3::from_array(site.normal);
        assert!((n.length() - 1.0).abs() < 0.01 && n.y > 0.85, "{site:?}");
    }
}

#[test]
fn overgrowth_is_deterministic_and_packed_with_the_plants() {
    let (a, b) = (chunk(1, -1), chunk(1, -1));
    let first = overgrowth(&a.trees, &Ground::of(&a), &fit());
    assert!(!first.is_empty());
    assert_eq!(first, overgrowth(&b.trees, &Ground::of(&b), &fit()));
    let packed: Vec<Plant> = unpack(&pack(&a.trees, &a.shrubs, &Ground::of(&a), &fit()))
        .into_iter()
        .flatten()
        .filter(|(source, _)| matches!(source, crate::Source::Overgrowth(_)))
        .map(|(_, plant)| plant)
        .collect();
    assert_eq!(packed, first);
}

#[test]
fn the_world_grows_ivy_and_moss_of_every_kind() {
    let mut counts = BTreeMap::<&str, usize>::new();
    for chunk in chunks() {
        for plant in overgrowth(&chunk.trees, &Ground::of(&chunk), &fit()) {
            *counts.entry(key(&plant)).or_default() += 1;
        }
    }
    eprintln!("{counts:?}");
    for entry in ENTRIES.iter().filter(|e| e.role.is_overgrowth()) {
        assert!(
            counts.get(entry.key).copied().unwrap_or(0) > 0,
            "{}: {counts:?}",
            entry.key
        );
    }
}

/// Where a piece is, turned and sized: everything but its height and tilt, which follow the
/// drawn ground.
fn footprint(plant: &Plant) -> (u8, [i64; 3], f32) {
    let q = |v: f32| (v * 1000.0).round() as i64;
    // The turn about +y under the tilt towards the ground.
    let (_, rotation, _) = plant.world_from_local.to_scale_rotation_translation();
    let turn = Quat::from_rotation_arc(Vec3::Y, rotation * Vec3::Y).inverse() * rotation;
    (
        plant.model.entry,
        [q(plant.origin.x), q(plant.origin.z), q(plant.scale)],
        2.0 * turn.y.atan2(turn.w),
    )
}

/// Whether two sets of [`footprint`]s are the same: the same pieces at the same places and
/// sizes, turned alike (a piece tilted with the ground drawn under it turns a little with it).
fn same(a: &[(u8, [i64; 3], f32)], b: &[(u8, [i64; 3], f32)]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(p, q)| {
            let turn = (p.2 - q.2).rem_euclid(std::f32::consts::TAU);
            p.0 == q.0 && p.1 == q.1 && turn.min(std::f32::consts::TAU - turn) < 0.05
        })
}

/// The coarse lattice the overgrowth decides on is the same in a chunk's every lattice: the
/// finer ones hold the coarse one's vertices at the same heights and fields.
#[test]
fn the_finer_lattices_hold_the_coarse_one() {
    for (x, z) in [(0, 0), (2, -1), (-3, 2)] {
        let lattices = [chunk_at(x, z, 32), chunk_at(x, z, 16), chunk_at(x, z, 8)];
        let coarse = Ground::of(&lattices[2]);
        for chunk in &lattices {
            let ground = Ground::of(chunk);
            for i in 0..=32 {
                for j in 0..=32 {
                    let (px, pz) = (
                        coarse.positions[0] + i as f32 * 2.0,
                        coarse.positions[2] + j as f32 * 2.0,
                    );
                    let (a, b) = (ground.coarse(px, pz), coarse.coarse(px, pz));
                    let (a, b) = (a.unwrap(), b.unwrap());
                    assert!(
                        (a.0 - b.0).abs() < 1e-4,
                        "{x},{z} at {px},{pz}: {a:?} {b:?}"
                    );
                    assert!((a.1 - b.1).length() < 1e-4);
                    assert_eq!(ground.coarse_wetness(px, pz), coarse.coarse_wetness(px, pz));
                    assert_eq!(
                        ground.coarse_biome(px, pz, Biome::Forest as u8),
                        coarse.coarse_biome(px, pz, Biome::Forest as u8)
                    );
                }
            }
        }
    }
}

/// Every level of detail grows the same ivy and moss where it is shown: the 2 and 4 m lattices
/// every piece, the 8 m one the pieces on trunks, walls and rocks, all at the same place, turn
/// and size; only their heights follow the ground drawn there.
#[test]
fn overgrowth_is_the_same_at_every_level_of_detail() {
    let mut compared = 0;
    for (x, z) in coords() {
        let sets: Vec<Vec<(u8, [i64; 3], f32)>> = [32, 16, 8]
            .into_iter()
            .map(|resolution| {
                let chunk = chunk_at(x, z, resolution);
                let mut set: Vec<_> = overgrowth(&chunk.trees, &Ground::of(&chunk), &fit())
                    .iter()
                    .map(footprint)
                    .collect();
                set.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
                set
            })
            .collect();
        assert!(
            same(&sets[0], &sets[1]),
            "chunk {x},{z}: 2 m and 4 m lattices: {:?} {:?}",
            sets[0],
            sets[1]
        );
        let hosted: Vec<_> = sets[0]
            .iter()
            .filter(|(entry, _, _)| {
                !matches!(
                    ENTRIES[usize::from(*entry)].key,
                    "ivy.kit.ground-creeper"
                        | "moss.kit.ground-mat"
                        | "moss.kit.scatter"
                        | "moss.kit.foot-ring"
                        | "moss.kit.step-strip"
                        | "moss.kit.corner-strip"
                )
            })
            .copied()
            .collect();
        assert!(
            same(&hosted, &sets[2]),
            "chunk {x},{z}: 8 m lattice: {hosted:?} {:?}",
            sets[2]
        );
        compared += sets[0].len();
    }
    assert!(compared > 100, "{compared}");
}

#[test]
fn ivy_climbs_its_trunk_and_moss_rings_its_foot() {
    let mut checked = 0;
    for resolution in [32, 8] {
        for (x, z) in coords() {
            let chunk = chunk_at(x, z, resolution);
            let ground = Ground::of(&chunk);
            let plants = overgrowth(&chunk.trees, &ground, &fit());
            for plant in plants
                .iter()
                .filter(|p| key(p) == "ivy.kit.column-wrap" || key(p) == "moss.kit.foot-ring")
            {
                // On the axis of a grown tree's trunk as it stands, scaled to its bark.
                let found = chunk.trees.iter().find_map(|t| {
                    let planted = plant_tree(t)?;
                    let trunk = trunk_of(planted.model, &fit())?;
                    let standing = root(planted, &ground, &fit());
                    let axis = standing.world_from_local.transform_point3(Vec3::new(
                        trunk.centre[0],
                        0.0,
                        trunk.centre[1],
                    ));
                    let d = (axis.x - plant.origin.x).hypot(axis.z - plant.origin.z);
                    (d < 1e-3).then_some((planted, standing, trunk, axis))
                });
                let Some((planted, standing, trunk, axis)) = found else {
                    // A moss ring round a stone's foot.
                    assert_eq!(key(plant), "moss.kit.foot-ring");
                    assert!(chunk.rocks.iter().any(|r| {
                        (r.position[0] - plant.origin.x).hypot(r.position[2] - plant.origin.z)
                            < 1e-3
                    }));
                    continue;
                };
                checked += 1;
                if key(plant) == "ivy.kit.column-wrap" {
                    let expected =
                        (trunk.middle * planted.scale / sizes().wrap_radius).clamp(0.4, 2.2);
                    assert!((plant.scale - expected).abs() < 1e-4, "{plant:?}");
                    // Standing at the trunk's foot on the drawn ground, as the tree does.
                    assert!((plant.origin.y - axis.y).abs() < 1e-4);
                    assert!((standing.origin.y - axis.y).abs() < 0.5);
                } else {
                    let expected =
                        (trunk.foot * planted.scale / sizes().ring_half_width).clamp(0.5, 2.5);
                    assert!((plant.scale - expected).abs() < 1e-4, "{plant:?}");
                    let (height, _) = ground.sample(plant.origin.x, plant.origin.z).unwrap();
                    assert!((plant.origin.y - (height - 0.01)).abs() < 1e-4);
                }
            }
        }
    }
    assert!(checked > 10, "{checked}");
}

#[test]
fn pieces_on_the_ground_lie_on_the_drawn_ground() {
    let mut checked = 0;
    for resolution in [32, 16] {
        for (x, z) in coords() {
            let chunk = chunk_at(x, z, resolution);
            let ground = Ground::of(&chunk);
            for plant in overgrowth(&chunk.trees, &ground, &fit())
                .iter()
                .filter(|p| lies(p))
            {
                let (height, normal) = ground.sample(plant.origin.x, plant.origin.z).unwrap();
                let sunk = height - plant.origin.y;
                let strip = key(plant).contains("strip");
                // On it, sunk at most 2 cm (a strip's height may be held at the socle's foot).
                if !strip {
                    assert!((0.0..=0.021).contains(&sunk), "{plant:?} {sunk}");
                } else {
                    assert!(sunk >= 0.0, "a strip floats: {plant:?} {sunk}");
                }
                let up = plant
                    .world_from_local
                    .transform_vector3(Vec3::Y)
                    .normalize();
                assert!((up - normal).length() < 1e-3, "{plant:?}");
                assert!(normal.y >= SLOPE - 0.3);
                assert!(!ground.built(plant.origin.x, plant.origin.z, 0.5) || strip);
                assert!(ground.coarse_wetness(plant.origin.x, plant.origin.z) < UNDER_WATER);
                checked += 1;
            }
        }
    }
    assert!(checked > 50, "{checked}");
}

#[test]
fn moss_caps_lie_on_rock_tops_above_the_ground() {
    let mut caps = 0;
    for chunk in chunks() {
        let ground = Ground::of(&chunk);
        for plant in overgrowth(&chunk.trees, &ground, &fit())
            .iter()
            .filter(|p| key(p) == "moss.kit.top-cap")
        {
            caps += 1;
            let up = plant
                .world_from_local
                .transform_vector3(Vec3::Y)
                .normalize();
            assert!(up.y >= 0.8, "{plant:?}");
            assert!(ground.coarse_wetness(plant.origin.x, plant.origin.z) < UNDER_WATER);
            // At one of its rock's sites, above the rock's foot.
            assert!(
                chunk
                    .rocks
                    .iter()
                    .filter_map(|r| Some((r, worldgen_rocks::place(r)?)))
                    .any(|(r, rock)| {
                        ROCK_TOPS
                            .iter()
                            .filter(|t| t.key == worldgen_rocks::PIECES[rock.piece].key)
                            .any(|t| {
                                let at = rock
                                    .world_from_local
                                    .transform_point3(Vec3::from_array(t.centre));
                                (at - plant.origin).length() < 1e-4 && at.y > r.position[1]
                            })
                    })
            );
        }
    }
    assert!(caps > 0);
}

/// A building at the origin of its own ground: a flat lattice round it.
fn flat_ground(positions: &mut Vec<f32>, wetness: &mut Vec<f32>, biomes: &mut Vec<u8>) {
    let resolution = 32;
    for row in 0..=resolution {
        for column in 0..=resolution {
            positions.extend([-32.0 + column as f32 * 2.0, 10.0, -32.0 + row as f32 * 2.0]);
        }
    }
    wetness.resize(positions.len() / 3, 0.0);
    biomes.resize(positions.len() / 3, 0);
}

/// Every house's ivy and moss keeps to its plain walls: on the wall's face, its span along it
/// clear of the windows, door and chimney, under the eaves, facing out of its wall, for every
/// plan and turn.
#[test]
fn house_ivy_and_moss_keep_to_plain_walls() {
    let (mut positions, mut wetness, mut biomes) = (Vec::new(), Vec::new(), Vec::new());
    flat_ground(&mut positions, &mut wetness, &mut biomes);
    let mut pieces = BTreeMap::<&str, usize>::new();
    for plan in BuildingPlan::ALL {
        for quarter in 0..4u8 {
            for seed in 0..40 {
                let building = BuildingPlacement {
                    position: [seed as f32 * 0.37, 10.0, quarter as f32 * 0.11],
                    yaw: f32::from(quarter) * std::f32::consts::FRAC_PI_2,
                    plan,
                    roof: worldgen_core::RoofVariant::Shingle,
                    ground_rise: 0.0,
                    foundation: 0.0,
                    door_drop: 0.0,
                };
                let ground = Ground {
                    positions: &positions,
                    resolution: 32,
                    buildings: &[],
                    rocks: &[],
                    wetness: &wetness,
                    biomes: &biomes,
                    tended: &[],
                    bare: &[],
                };
                let mut plants = Vec::new();
                on_building(&building, &ground, &sizes(), true, &mut plants);
                for plant in &plants {
                    *pieces.entry(key(plant)).or_default() += 1;
                    let (sin, cos) = building.yaw().sin_cos();
                    let d = plant.origin - Vec3::from_array(building.position);
                    // Back into the plan's frame.
                    let (x, z) = (d.x * cos - d.z * sin, d.x * sin + d.z * cos);
                    let [width, depth] = plan.footprint();
                    let on_face = |v: f32, half: f32| (v.abs() - (half + WALL_OUT)).abs() < 1e-3;
                    // Standing on the ground, not above it.
                    assert!(plant.origin.y <= 10.0 + 1e-4, "{plant:?}");
                    if key(plant) == "ivy.kit.corner-wrap" {
                        assert!(on_face(x, width * 0.5) && on_face(z, depth * 0.5));
                        assert!(
                            plant.origin.y + plant.scale * sizes().corner_height
                                <= 10.0 + EAVES + 1e-3
                        );
                        continue;
                    }
                    let (side, s) = if on_face(z, depth * 0.5) {
                        (if z > 0.0 { Side::Front } else { Side::Back }, x)
                    } else {
                        assert!(on_face(x, width * 0.5), "{plant:?} {x} {z}");
                        (if x > 0.0 { Side::East } else { Side::West }, z)
                    };
                    // Faces out of its wall.
                    let facing = plant
                        .world_from_local
                        .transform_vector3(Vec3::Z)
                        .normalize();
                    let out = Quat::from_rotation_y(building.yaw() + side.yaw()) * Vec3::Z;
                    assert!((facing - out).length() < 1e-3, "{plant:?}");
                    let ([lo, hi], height) = match key(plant) {
                        "ivy.kit.wall-patch" => sizes().wall_patch,
                        "ivy.kit.runner" => sizes().runner,
                        "moss.kit.step-strip" => {
                            let half = sizes().step_strip_half;
                            ([-half, half], 0.0)
                        }
                        "moss.kit.corner-strip" => {
                            let half = sizes().corner_strip_half;
                            ([-half, half], 0.0)
                        }
                        other => panic!("{other} on a building"),
                    };
                    assert!(plant.origin.y + plant.scale * height <= 10.0 + EAVES + 1e-3);
                    if key(plant).contains("strip") {
                        // On the north walls only.
                        assert!(out.z < -0.3, "{plant:?}");
                    }
                    let (a, b) = (
                        s + side.along() * lo * plant.scale,
                        s + side.along() * hi * plant.scale,
                    );
                    assert!(plain(plan, side, a.min(b), a.max(b)), "{plant:?}");
                }
            }
        }
    }
    eprintln!("{pieces:?}");
    for key in [
        "ivy.kit.corner-wrap",
        "ivy.kit.wall-patch",
        "ivy.kit.runner",
        "moss.kit.step-strip",
    ] {
        assert!(
            pieces.get(key).copied().unwrap_or(0) > 10,
            "{key}: {pieces:?}"
        );
    }
}

#[test]
fn a_corners_runs_are_its_walls_ends() {
    // The corner (+x, +z) unturned: its front across the front wall's east end, its side back
    // along the east wall's front end.
    let plan = BuildingPlan::House;
    let c = &corners()[0];
    assert_eq!(corner_run(plan, c.front.0, c.front.1, 1.0), (3.0, 4.0));
    assert_eq!(corner_run(plan, c.side.0, c.side.1, 1.0), (2.0, 3.0));
    // Each corner's +z and +x faces point out of the walls it names.
    for c in corners() {
        let turn = Quat::from_rotation_y(c.yaw);
        for ((side, _), axis) in [(c.front, Vec3::Z), (c.side, Vec3::X)] {
            let out = Quat::from_rotation_y(side.yaw()) * Vec3::Z;
            assert!((turn * axis - out).length() < 1e-5, "{side:?}");
        }
    }
}
