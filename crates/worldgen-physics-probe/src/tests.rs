use super::*;
use worldgen_core::{ChunkConfig, ChunkCoord, ChunkSnapshot, TerrainSurface, WorldConfig};

const SEED: u64 = 42;

fn config() -> ChunkConfig {
    ChunkConfig::new(64.0, 32).expect("near-field chunk config")
}

fn chunk(x: i32, z: i32) -> ChunkSnapshot {
    worldgen_core::generate_chunk(WorldConfig::new(SEED), ChunkCoord { x, z }, config())
        .expect("generated chunk")
}

fn geometry(chunk: &ChunkSnapshot) -> ChunkGeometry<'_> {
    ChunkGeometry {
        chunk_x: chunk.coord.x,
        chunk_z: chunk.coord.z,
        resolution: chunk.config.resolution,
        positions: &chunk.positions,
        overhang_positions: &chunk.cave_positions,
        overhang_indices: &chunk.cave_indices,
    }
}

fn probe_with(chunks: &[ChunkSnapshot]) -> PhysicsProbe {
    let mut probe = PhysicsProbe::new().expect("probe");
    for chunk in chunks {
        probe
            .replace_chunk(geometry(chunk))
            .expect("admitted chunk");
    }
    probe
}

/// 3×3 chunks around `(cx, cz)`.
fn ring(cx: i32, cz: i32) -> Vec<ChunkSnapshot> {
    (-1..=1)
        .flat_map(|dz| (-1..=1).map(move |dx| chunk(cx + dx, cz + dz)))
        .collect()
}

/// A chunk's drawn surface at `(x, z)`: its own vertices and triangle split.
fn drawn_height(chunk: &ChunkSnapshot, x: f32, z: f32) -> (f32, u32) {
    let resolution = chunk.config.resolution as usize;
    let side = resolution + 1;
    let step = chunk.config.size / resolution as f32;
    let x0 = chunk.positions[0];
    let z0 = chunk.positions[2];
    let column = (((x - x0) / step).floor() as usize).min(resolution - 1);
    let row = (((z - z0) / step).floor() as usize).min(resolution - 1);
    let corner = |r: usize, c: usize| chunk.positions[(r * side + c) * 3 + 1];
    let u = (x - (x0 + step * column as f32)) / step;
    let v = (z - (z0 + step * row as f32)) / step;
    let height = worldgen_core::interpolate_cell(
        [
            corner(row, column),
            corner(row, column + 1),
            corner(row + 1, column),
            corner(row + 1, column + 1),
        ],
        u,
        v,
    );
    let triangle = (row * resolution + column) as u32 * 2 + u32::from(u + v > 1.0);
    (height, triangle)
}

#[test]
fn shape_keys_round_trip_with_negative_chunks() {
    for kind in [
        ShapeKind::Dynamic,
        ShapeKind::Ground,
        ShapeKind::Overhang,
        ShapeKind::Character,
    ] {
        for (x, z) in [
            (0, 0),
            (-1, 1),
            (-7, -12),
            (CHUNK_COORDINATE_LIMIT - 1, -CHUNK_COORDINATE_LIMIT),
        ] {
            assert_eq!(decode_shape_key(shape_key(kind, x, z)), (kind, x, z));
        }
    }
    assert_ne!(
        shape_key(ShapeKind::Ground, -1, 0),
        shape_key(ShapeKind::Overhang, -1, 0)
    );
}

#[test]
fn heightfield_rays_land_on_the_drawn_triangles() {
    let chunks = ring(-3, 2);
    let probe = probe_with(&chunks);
    let mut worst = 0.0f32;
    for chunk in &chunks {
        let x0 = chunk.positions[0];
        let z0 = chunk.positions[2];
        for row in 0..23 {
            for column in 0..23 {
                // Irregular offsets so samples fall inside both triangles of many cells.
                let x = x0 + 0.37 + column as f32 * 2.77;
                let z = z0 + 0.61 + row as f32 * 2.71;
                let (drawn, triangle) = drawn_height(chunk, x, z);
                let hit = probe
                    .ground_ray(x, z, 500.0, 1000.0)
                    .expect("ray")
                    .expect("terrain below every near-field point");
                if hit.kind == ShapeKind::Overhang {
                    continue;
                }
                assert_eq!(hit.kind, ShapeKind::Ground);
                assert_eq!((hit.chunk_x, hit.chunk_z), (chunk.coord.x, chunk.coord.z));
                assert_eq!(hit.triangle, Some(triangle), "at ({x}, {z})");
                worst = worst.max((hit.point[1] - drawn).abs());
            }
        }
    }
    assert!(
        worst <= 1.0e-3,
        "ray heights depart from the drawn mesh by {worst} m"
    );
}

#[test]
fn rays_agree_with_the_canonical_sampler_mesh() {
    let surface = TerrainSurface::new(WorldConfig::new(SEED));
    let chunks = ring(1, -4);
    let probe = probe_with(&chunks);
    let (x0, z0) = (chunks[0].positions[0], chunks[0].positions[2]);
    for step in 0..400 {
        let x = x0 + 3.0 + (step % 20) as f32 * 9.13;
        let z = z0 + 3.0 + (step / 20) as f32 * 9.07;
        let hit = probe.ground_ray(x, z, 500.0, 1000.0).unwrap().unwrap();
        if hit.kind == ShapeKind::Ground {
            let sampled = surface.mesh_height(config(), x, z);
            assert!(
                (hit.point[1] - sampled).abs() <= 1.0e-3,
                "({x}, {z}): ray {} vs mesh_height {sampled}",
                hit.point[1]
            );
        }
    }
}

#[test]
fn seams_and_corners_of_negative_chunks_have_no_gaps() {
    let chunks = ring(-2, -5);
    let probe = probe_with(&chunks);
    let step = 2.0;
    let x0 = chunks[0].positions[0];
    let z0 = chunks[0].positions[2];
    // Every lattice line of the 3×3 block, the shared seams and corners included, sampled at
    // and between lattice points, by rays and by capsule sweeps.
    for line in 0..=96 {
        for along in 0..=192 {
            let a = x0 + line as f32 * step;
            let b = z0 + along as f32 * 1.0;
            for (x, z) in [(a, b), (b - z0 + x0, z0 + line as f32 * step)] {
                let hit = probe.ground_ray(x, z, 500.0, 1000.0).unwrap();
                assert!(hit.is_some(), "ray at ({x}, {z}) fell through");
            }
        }
    }
    for seam in [x0 + 64.0, x0 + 128.0] {
        for along in 0..48 {
            let z = z0 + along as f32 * 4.0;
            let sweep = probe
                .capsule_sweep(
                    V(seam, 500.0, z),
                    V(0.0, -1000.0, 0.0),
                    CHARACTER_HALF_SEGMENT,
                    CHARACTER_RADIUS,
                )
                .unwrap();
            assert!(
                sweep.is_some(),
                "capsule at seam ({seam}, {z}) fell through"
            );
        }
    }
}

#[test]
fn load_order_and_reloads_give_identical_geometry_and_keys() {
    let chunks = ring(-1, -1);
    let forward = probe_with(&chunks);
    let mut reversed = chunks.clone();
    reversed.reverse();
    let mut churned = probe_with(&reversed);
    // Evict and reload every other chunk; the reload reuses its preparation.
    for chunk in chunks.iter().step_by(2) {
        churned.remove_chunk(chunk.coord.x, chunk.coord.z);
    }
    for chunk in chunks.iter().step_by(2) {
        churned.replace_chunk(geometry(chunk)).unwrap();
    }
    assert_eq!(forward.terrain_keys(), churned.terrain_keys());
    let diagnostics = churned.step().unwrap();
    assert_eq!(diagnostics.preparations, 9);
    assert_eq!(diagnostics.prepared_reuses, 5);

    let x0 = chunks[0].positions[0];
    let z0 = chunks[0].positions[2];
    for index in 0..900 {
        let x = x0 + (index % 30) as f32 * 6.4;
        let z = z0 + (index / 30) as f32 * 6.4;
        assert_eq!(
            forward.ground_ray(x, z, 500.0, 1000.0).unwrap(),
            churned.ground_ray(x, z, 500.0, 1000.0).unwrap(),
            "({x}, {z})"
        );
    }
}

#[test]
fn an_unchanged_chunk_keeps_its_bodies_and_a_changed_one_is_replaced() {
    let original = chunk(0, 0);
    let mut probe = probe_with(std::slice::from_ref(&original));
    let before = probe.world().body_id(shape_key(ShapeKind::Ground, 0, 0));
    probe.replace_chunk(geometry(&original)).unwrap();
    assert_eq!(
        probe.world().body_id(shape_key(ShapeKind::Ground, 0, 0)),
        before
    );

    let mut raised = original.clone();
    raised
        .positions
        .iter_mut()
        .skip(1)
        .step_by(3)
        .for_each(|y| *y += 1.0);
    probe.replace_chunk(geometry(&raised)).unwrap();
    let hit = probe.ground_ray(1.3, 1.7, 500.0, 1000.0).unwrap().unwrap();
    let (drawn, _) = drawn_height(&raised, 1.3, 1.7);
    assert!((hit.point[1] - drawn).abs() <= 1.0e-3);
    assert_eq!(
        probe.terrain_keys().len(),
        1 + usize::from(!original.cave_indices.is_empty())
    );
}

#[test]
fn streaming_keeps_resident_colliders_bounded() {
    let mut probe = PhysicsProbe::new().unwrap();
    let mut resident = BTreeMap::new();
    // Walk the near field east 12 chunks, then back west: 3×3 rings as worldgen-runtime keeps.
    let route = (0..12).chain((0..12).rev()).collect::<Vec<i32>>();
    let mut last = None;
    for &cx in &route {
        let wanted = ring(cx - 6, 3)
            .into_iter()
            .map(|chunk| ((chunk.coord.x, chunk.coord.z), chunk))
            .collect::<BTreeMap<_, _>>();
        for coord in resident.keys().copied().collect::<Vec<_>>() {
            if !wanted.contains_key(&coord) {
                probe.remove_chunk(coord.0, coord.1);
                resident.remove(&coord);
            }
        }
        for (coord, chunk) in wanted {
            probe.replace_chunk(geometry(&chunk)).unwrap();
            resident.insert(coord, chunk);
        }
        probe
            .recenter([(cx - 6) as f64 * 64.0, 40.0, 192.0])
            .unwrap();
        let report = probe.step().unwrap();
        let overhangs = resident
            .values()
            .filter(|c| !c.cave_indices.is_empty())
            .count();
        assert_eq!(report.ground_heightfields, 9);
        assert_eq!(report.overhang_meshes as usize, overhangs);
        assert_eq!(probe.terrain_keys().len(), 9 + overhangs);
        assert!(report.retired_heightfields < COMPACTION_RETIRED_LIMIT);
        last = Some(report);
    }
    let last = last.unwrap();
    // 9 chunks, 11 new columns of 3 east and 11 back west: each admission is prepared once or
    // reuses a cached preparation (the 16 cached entries cover the first columns back).
    assert_eq!(last.preparations + last.prepared_reuses, 9 + 22 * 3);
    assert!(last.prepared_reuses >= 12, "{last:?}");
    assert!(last.compactions > 0, "{last:?}");
}

#[test]
fn repeated_workloads_are_deterministic() {
    let first = reference::run_reference().unwrap();
    let second = reference::run_reference().unwrap();
    assert_eq!(first, second);
    assert_eq!(first.ray_hits, first.rays, "{first:?}");
    assert_eq!(first.sweep_hits, first.sweeps, "{first:?}");
    assert!(first.overhang_hits > 0, "{first:?}");
    assert_eq!(first.final_step.dynamic_bodies, DYNAMIC_BODY_COUNT);
    assert_eq!(first.final_step.characters, CHARACTER_COUNT);
}

#[test]
fn bodies_and_characters_rest_on_the_drawn_surface() {
    let chunks = ring(0, 0);
    let mut probe = probe_with(&chunks);
    // Resting requires a walkable patch for the entire four-way patrol.
    // Pick the least relief from the drawn mesh before running either controller.
    let (x, z) = chunks
        .iter()
        .filter(|c| c.cave_indices.is_empty())
        .flat_map(|c| {
            [12., 32., 52.].into_iter().flat_map(move |u| {
                [12., 32., 52.].map(|v| {
                    let x = c.positions[0] + u;
                    let z = c.positions[2] + v;
                    let mut range = (f32::INFINITY, f32::NEG_INFINITY);
                    for dz in (-8..=8).step_by(2) {
                        for dx in (-8..=8).step_by(2) {
                            let h = drawn_height(c, x + dx as f32, z + dz as f32).0;
                            range = (range.0.min(h), range.1.max(h));
                        }
                    }
                    ((x, z), range.1 - range.0)
                })
            })
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .expect("open patch for patrol")
        .0;
    let ground = probe
        .ground_ray(x, z, 500.0, 1000.0)
        .unwrap()
        .unwrap()
        .point[1];
    probe
        .recenter([f64::from(x), f64::from(ground) + 1.0, f64::from(z)])
        .unwrap();
    let mut report = probe.step().unwrap();
    for _ in 0..239 {
        report = probe.step().unwrap();
    }
    assert_eq!(report.grounded_characters, CHARACTER_COUNT, "{report:?}");
    for (key, [px, py, pz]) in probe.moving_positions() {
        let below = probe.ground_ray(px, pz, py, 50.0).unwrap();
        let chunk = chunks
            .iter()
            .find(|c| {
                let (x0, z0) = (c.positions[0], c.positions[2]);
                (x0..=x0 + 64.0).contains(&px) && (z0..=z0 + 64.0).contains(&pz)
            })
            .expect("bodies stay in the near field");
        let (drawn, _) = drawn_height(chunk, px, pz);
        let bottom = match decode_shape_key(key).0 {
            ShapeKind::Character => py - CHARACTER_HALF_SEGMENT - CHARACTER_RADIUS,
            _ => py - 0.45 * 3.0f32.sqrt(),
        };
        let below = below.map(|hit| hit.kind);
        if below == Some(ShapeKind::Ground) {
            // Never under the drawn ground; a body resting on a slope may stand a little off it.
            assert!(
                py >= drawn,
                "{key:x} centre {py} under the drawn ground {drawn}"
            );
            if decode_shape_key(key).0 == ShapeKind::Character {
                assert!(
                    (bottom - drawn).abs() <= 0.25,
                    "character foot {bottom} vs drawn {drawn}"
                );
            }
        }
    }
}

#[test]
fn malformed_terrain_fails_closed() {
    let chunk = chunk(0, 0);
    let mut off = chunk.positions.clone();
    off[3 * 40] += 0.5;
    let bad = ChunkGeometry {
        positions: &off,
        ..geometry(&chunk)
    };
    assert!(matches!(
        PreparedChunk::new(bad),
        Err(ProbeError::NotALattice { .. })
    ));
    let short = ChunkGeometry {
        positions: &chunk.positions[3..],
        ..geometry(&chunk)
    };
    assert!(matches!(
        PreparedChunk::new(short),
        Err(ProbeError::InvalidPositionsLength { .. })
    ));
    let mesh = ChunkGeometry {
        overhang_positions: &[0.0, 0.0, 0.0],
        overhang_indices: &[0, 0],
        ..geometry(&chunk)
    };
    assert!(matches!(
        PreparedChunk::new(mesh),
        Err(ProbeError::InvalidOverhangMesh)
    ));
    let far = ChunkGeometry {
        chunk_x: CHUNK_COORDINATE_LIMIT,
        ..geometry(&chunk)
    };
    assert!(matches!(
        PhysicsProbe::new().unwrap().replace_chunk(far),
        Err(ProbeError::ChunkOutOfRange { .. })
    ));
}
