use std::collections::{BTreeMap, BTreeSet};

use super::*;
use crate::{ChunkConfig, WorldConfig, generate_chunk};

/// The world's far ring (`worldgen_runtime::FAR_RING`).
const RING: FarRing = FarRing {
    base_step: 32,
    base_half: 320,
    levels: 6,
};
const SIZE: f32 = 64.0;

fn world() -> WorldConfig {
    WorldConfig::from_seed_text("green hills")
}

fn terrain() -> FarTerrain {
    FarTerrain::new(TerrainSurface::new(world()), RING, SIZE)
}

/// The world's 7 × 7 ring around `center` at its LOD bands (32, 16, 8).
fn ring_chunks(center: ChunkCoord) -> Vec<ShownChunk> {
    let mut shown = Vec::new();
    for dz in -3i32..=3 {
        for dx in -3i32..=3 {
            let distance = dx.abs().max(dz.abs());
            let resolution = match distance {
                0 | 1 => 32,
                2 => 16,
                _ => 8,
            };
            shown.push(ShownChunk {
                coord: ChunkCoord::new(center.x + dx, center.z + dz),
                resolution,
            });
        }
    }
    shown
}

fn vertex(mesh: &FarTerrainMesh, index: u32) -> [f32; 3] {
    let i = index as usize * 3;
    [
        mesh.positions[i],
        mesh.positions[i + 1],
        mesh.positions[i + 2],
    ]
}

/// Edges used by exactly one triangle, as world-position pairs (metres).
fn open_edges(mesh: &FarTerrainMesh) -> Vec<([i32; 2], [i32; 2])> {
    let mut counts: BTreeMap<([i32; 2], [i32; 2]), u32> = BTreeMap::new();
    for triangle in mesh.indices.as_chunks::<3>().0 {
        for (a, b) in [(0, 1), (1, 2), (2, 0)] {
            let at = |i: usize| {
                let [x, _, z] = vertex(mesh, triangle[i]);
                [x as i32, z as i32]
            };
            let (p, q) = (at(a), at(b));
            let key = if p < q { (p, q) } else { (q, p) };
            *counts.entry(key).or_default() += 1;
        }
    }
    counts
        .into_iter()
        .filter(|(_, count)| *count == 1)
        .map(|(edge, _)| edge)
        .collect()
}

#[test]
fn the_ring_is_a_few_thousand_triangles_out_to_ten_kilometres() {
    let mesh = terrain().build(ChunkCoord::ORIGIN, &ring_chunks(ChunkCoord::ORIGIN));
    assert_eq!(RING.reach(), 10_240.0);
    assert!(
        (3_000..6_000).contains(&mesh.triangles()),
        "{} triangles",
        mesh.triangles()
    );
    let reach = mesh
        .positions
        .as_chunks::<3>()
        .0
        .iter()
        .map(|p| p[0].abs().max(p[2].abs()))
        .fold(0.0f32, f32::max);
    assert!(reach >= RING.reach());
}

#[test]
fn every_triangle_faces_up_and_none_covers_a_shown_chunk() {
    let center = ChunkCoord::new(3, -2);
    let shown = ring_chunks(center);
    let mesh = terrain().build(center, &shown);
    let holes: BTreeSet<(i32, i32)> = shown.iter().map(|c| (c.coord.x, c.coord.z)).collect();
    for triangle in mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = [0, 1, 2].map(|i| vertex(&mesh, triangle[i]));
        // Counter-clockwise from above: the flat-projected normal points up.
        let cross = (b[2] - a[2]) * (c[0] - a[0]) - (b[0] - a[0]) * (c[2] - a[2]);
        assert!(cross > 0.0, "triangle {a:?} {b:?} {c:?} faces down");
        let centroid = [(a[0] + b[0] + c[0]) / 3.0, (a[2] + b[2] + c[2]) / 3.0];
        let chunk = centroid.map(|v| ((v + SIZE / 2.0) / SIZE).floor() as i32);
        assert!(!holes.contains(&(chunk[0], chunk[1])), "{centroid:?}");
    }
}

#[test]
fn the_mesh_is_closed_except_at_its_outer_edge_and_the_shown_chunks() {
    let center = ChunkCoord::new(-1, 4);
    // A ring with one chunk still pending: the far ring fills it.
    let mut shown = ring_chunks(center);
    shown.retain(|c| c.coord != ChunkCoord::new(center.x + 3, center.z));
    let mesh = terrain().build(center, &shown);
    let holes: BTreeSet<(i32, i32)> = shown.iter().map(|c| (c.coord.x, c.coord.z)).collect();
    let bound = |axis: usize, pick: fn(i32, i32) -> i32| {
        mesh.positions
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| p[axis] as i32)
            .reduce(pick)
            .unwrap()
    };
    let x_bounds = [bound(0, i32::min), bound(0, i32::max)];
    let z_bounds = [bound(2, i32::min), bound(2, i32::max)];
    let chunk_side = |p: [i32; 2], q: [i32; 2]| {
        // The edge's midpoint nudged to both sides; exactly one is shown.
        let mid = [(p[0] + q[0]) as f32 / 2.0, (p[1] + q[1]) as f32 / 2.0];
        let normal = [(q[1] - p[1]).signum() as f32, (p[0] - q[0]).signum() as f32];
        let side = |s: f32| {
            let at = [mid[0] + normal[0] * s, mid[1] + normal[1] * s];
            let chunk = at.map(|v| ((v + SIZE / 2.0) / SIZE).floor() as i32);
            holes.contains(&(chunk[0], chunk[1]))
        };
        side(0.5) != side(-0.5)
    };
    let mut seam = 0;
    for (p, q) in open_edges(&mesh) {
        let outer = (p[0] == q[0] && x_bounds.contains(&p[0]))
            || (p[1] == q[1] && z_bounds.contains(&p[1]));
        if outer {
            continue;
        }
        assert!(chunk_side(p, q), "open edge {p:?}–{q:?} inside the ring");
        seam += 1;
    }
    // The ring's border, at the outer chunks' 8 m step, and the pending
    // chunk's four sides at its neighbours' steps.
    assert!(seam > 4 * 7 * 8, "{seam} seam edges");
}

#[test]
fn its_border_is_the_shown_chunks_own_edge() {
    let center = ChunkCoord::ORIGIN;
    let mut shown = ring_chunks(center);
    // A pending chunk beside the camera: the far ring meets 32-step chunks.
    shown.retain(|c| c.coord != ChunkCoord::new(1, 0));
    let mesh = terrain().build(center, &shown);
    let far: BTreeMap<[i32; 2], usize> = mesh
        .positions
        .as_chunks::<3>()
        .0
        .iter()
        .enumerate()
        .map(|(i, p)| ([p[0] as i32, p[2] as i32], i))
        .collect();
    let mut matched = 0;
    for chunk in [
        ShownChunk {
            coord: ChunkCoord::new(3, 1),
            resolution: 8,
        },
        ShownChunk {
            coord: ChunkCoord::new(0, 0),
            resolution: 32,
        },
        ShownChunk {
            coord: ChunkCoord::new(2, 0),
            resolution: 16,
        },
    ] {
        let snapshot = generate_chunk(
            world(),
            chunk.coord,
            ChunkConfig::new(SIZE, chunk.resolution).unwrap(),
        )
        .unwrap();
        for (i, p) in snapshot.positions.as_chunks::<3>().0.iter().enumerate() {
            let Some(&j) = far.get(&[p[0] as i32, p[2] as i32]) else {
                continue;
            };
            if p[0].fract() != 0.0 || p[2].fract() != 0.0 {
                continue;
            }
            let at =
                |values: &[f32], k: usize| [values[k * 3], values[k * 3 + 1], values[k * 3 + 2]];
            assert_eq!(at(&mesh.positions, j), at(&snapshot.positions, i));
            assert_eq!(at(&mesh.normals, j), at(&snapshot.normals, i));
            assert_eq!(at(&mesh.colors, j), at(&snapshot.colors, i));
            matched += 1;
        }
    }
    // (3, 1)'s outer side and its corners, (0, 0)'s and (2, 0)'s sides
    // facing the pending chunk.
    assert!(matched >= 9 + 17 + 17, "{matched} shared vertices");
}

#[test]
fn builds_are_deterministic_and_independent_of_the_cache() {
    let mut walked = terrain();
    let mut last = None;
    for x in 0..4 {
        let center = ChunkCoord::new(x, x / 2);
        last = Some(walked.build(center, &ring_chunks(center)));
    }
    let center = ChunkCoord::new(3, 1);
    let fresh = terrain().build(center, &ring_chunks(center));
    let walked = last.unwrap();
    assert!(
        walked.sampled < fresh.sampled / 4,
        "{} of {}",
        walked.sampled,
        fresh.sampled
    );
    assert_eq!(
        FarTerrainMesh {
            sampled: 0,
            ..walked
        },
        FarTerrainMesh {
            sampled: 0,
            ..fresh
        }
    );
}

#[test]
fn coarse_vertices_stay_put_as_the_camera_moves() {
    let mut terrain = terrain();
    let positions = |mesh: &FarTerrainMesh| -> BTreeMap<[i32; 2], u32> {
        mesh.positions
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| ([p[0] as i32, p[2] as i32], p[1].to_bits()))
            .collect()
    };
    let before = positions(&terrain.build(ChunkCoord::ORIGIN, &ring_chunks(ChunkCoord::ORIGIN)));
    let center = ChunkCoord::new(1, 0);
    let after = positions(&terrain.build(center, &ring_chunks(center)));
    // A vertex both builds share has the same height: lattices are world-aligned.
    // (Where the old ring stood, a seam vertex becomes far ground under the forest
    // impression, #152; beyond both rings nothing may move.)
    let beyond = |[x, z]: [i32; 2]| x.abs().max(z.abs()) > 224 && (x - 64).abs().max(z.abs()) > 224;
    let shared = before
        .iter()
        .filter(|(key, height)| after.get(*key) == Some(height))
        .count();
    let moved = before
        .iter()
        .filter(|(key, height)| beyond(**key) && after.get(*key).is_some_and(|h| h != *height))
        .count();
    assert_eq!(moved, 0);
    assert!(
        shared * 10 > before.len() * 8,
        "{shared} of {}",
        before.len()
    );
}

#[test]
fn forests_carry_a_canopy_and_open_ground_less() {
    let mut terrain = terrain();
    let surface = TerrainSurface::new(world());
    let mesh = terrain.build(ChunkCoord::ORIGIN, &ring_chunks(ChunkCoord::ORIGIN));
    let (mut forest, mut open) = (Vec::new(), Vec::new());
    for p in mesh.positions.as_chunks::<3>().0 {
        // Beyond the finest level: no seam vertices.
        if p[0].abs().max(p[2].abs()) < 700.0 {
            continue;
        }
        let sample = surface.sample(p[0], p[2]);
        if sample.water.channel_depth > 0.0 || (sample.water.surface - sample.height).abs() < 1.5 {
            continue;
        }
        let raise = p[1] - sample.height;
        match sample.biome {
            Biome::Forest => forest.push(raise),
            Biome::Drylands | Biome::Alpine => open.push(raise),
            _ => {}
        }
    }
    let mean = |values: &[f32]| values.iter().sum::<f32>() / values.len().max(1) as f32;
    assert!(
        forest.len() > 20 && open.len() > 20,
        "{} forest, {} open",
        forest.len(),
        open.len()
    );
    // Forest crowns stand about 3 m over the ground on average, sparse trees far less.
    assert!(
        (2.0..4.5).contains(&mean(&forest)),
        "forest {}",
        mean(&forest)
    );
    assert!(mean(&open) < mean(&forest) / 3.0, "open {}", mean(&open));
}

#[test]
fn an_inner_chunks_level_of_detail_leaves_the_key_and_the_mesh() {
    let center = ChunkCoord::new(2, -1);
    let shown = ring_chunks(center);
    let mut finer = shown.clone();
    // The centre chunk at another resolution: it meets no far cell.
    finer
        .iter_mut()
        .find(|c| c.coord == center)
        .unwrap()
        .resolution = 16;
    assert_eq!(FarKey::new(center, &shown), FarKey::new(center, &finer));
    // An outer chunk's resolution is its seam's, so it is part of the key.
    let mut outer = shown.clone();
    outer[0].resolution = 16;
    assert_ne!(FarKey::new(center, &shown), FarKey::new(center, &outer));
    let key = FarKey::new(center, &shown);
    let by_key = terrain().build(key.center, &key.shown);
    assert_eq!(by_key, terrain().build(center, &shown));
}

#[test]
fn parts_split_the_mesh_and_a_chunk_arriving_changes_few_of_them() {
    let mut terrain = terrain();
    let first = terrain.build(ChunkCoord::ORIGIN, &ring_chunks(ChunkCoord::ORIGIN));
    // Four quadrants of the finest level, then each coarser level.
    assert_eq!(first.parts.len(), 4 + RING.levels as usize - 1);
    let triangles: usize = first.parts.iter().map(|p| p.indices.len() / 3).sum();
    assert_eq!(triangles, first.triangles());
    // The quadrants take the shown chunks' grid; the coarsest fits 16-bit vertices.
    for quadrant in &first.parts[..4] {
        assert_eq!(quadrant.compact_quantum(), 1.0 / 128.0);
    }
    assert!(first.parts.last().unwrap().compact_quantum() <= 0.5);
    // A chunk arriving east of the centre changes only the quadrants beside it.
    let mut pending = ring_chunks(ChunkCoord::ORIGIN);
    pending.retain(|c| c.coord != ChunkCoord::new(3, 1));
    let arrived = terrain.build(ChunkCoord::ORIGIN, &pending);
    let changed: Vec<usize> = (0..first.parts.len())
        .filter(|&i| first.parts[i].hash != arrived.parts[i].hash)
        .collect();
    assert_eq!(changed, [3]);
}

/// Each part's normal map (#158) covers its extent at two texels a step of its level, and a
/// chunk arriving keeps every map: a quadrant's extent stays.
#[test]
fn every_part_has_a_normal_map_kept_while_its_extent_is() {
    let mut mapped = terrain().with_normal_maps();
    let first = mapped.build(ChunkCoord::ORIGIN, &ring_chunks(ChunkCoord::ORIGIN));
    for (index, part) in first.parts.iter().enumerate() {
        let map = part.normal_map.as_ref().expect("a map per part");
        let level = index.saturating_sub(3) as u32;
        let step = RING.step(level) as f32;
        assert_eq!(map.texel, step / FAR_NORMAL_TEXELS_PER_STEP as f32);
        for p in part.positions.as_chunks::<3>().0 {
            let [u, v] = map.uv(p[0], p[2]);
            assert!((0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v));
        }
    }
    let texels: usize = first
        .parts
        .iter()
        .map(|p| p.normal_map.as_ref().unwrap().bytes() / 4)
        .sum();
    assert!(texels < 80_000, "{texels} texels");
    let mut pending = ring_chunks(ChunkCoord::ORIGIN);
    pending.retain(|c| c.coord != ChunkCoord::new(3, 1));
    let arrived = mapped.build(ChunkCoord::ORIGIN, &pending);
    for (before, after) in first.parts.iter().zip(&arrived.parts) {
        let (before, after) = (before.normal_map.as_ref(), after.normal_map.as_ref());
        assert!(Arc::ptr_eq(before.unwrap(), after.unwrap()));
    }
    // Without them, none.
    assert!(
        terrain()
            .build(ChunkCoord::ORIGIN, &ring_chunks(ChunkCoord::ORIGIN))
            .parts
            .iter()
            .all(|p| p.normal_map.is_none())
    );
}

#[test]
fn woods_cover_about_the_share_of_land_trees_grow_on() {
    let mesh = terrain().build(ChunkCoord::ORIGIN, &ring_chunks(ChunkCoord::ORIGIN));
    let surface = TerrainSurface::new(world());
    let mut wooded: BTreeMap<u8, (u32, u32)> = BTreeMap::new();
    for p in mesh.positions.as_chunks::<3>().0 {
        if p[0].abs().max(p[2].abs()) < 700.0 {
            continue;
        }
        let sample = surface.sample(p[0], p[2]);
        if sample.water.channel_depth > 0.0 || (sample.water.surface - sample.height).abs() < 1.5 {
            continue;
        }
        let entry = wooded.entry(sample.biome as u8).or_default();
        entry.1 += 1;
        // Under a wood: at least half its canopy height.
        if p[1] - sample.height > 1.5 {
            entry.0 += 1;
        }
    }
    let share = |biome: Biome| {
        let (woods, all) = wooded.get(&(biome as u8)).copied().unwrap_or_default();
        (all >= 40).then(|| woods as f32 / all as f32)
    };
    if let Some(plains) = share(Biome::Plains) {
        assert!((0.2..0.65).contains(&plains), "plains {plains}");
    }
    if let Some(forest) = share(Biome::Forest) {
        assert!(forest > 0.6, "forest {forest}");
    }
    if let Some(drylands) = share(Biome::Drylands) {
        assert!(drylands < 0.35, "drylands {drylands}");
    }
}

/// The far terrain shows the settlements' ways near the eye (#266): a vertex
/// on a road takes its colour, one far from every way none, and nothing is
/// tinted beyond `FAR_WAYS`.
#[test]
fn far_vertices_on_the_ways_take_their_colour() {
    let surface = TerrainSurface::new(world());
    // The village at (289, -464) and its roads.
    let middle = [289.0, -464.0];
    let plan = SettlementPlan::of_area(
        &surface,
        &crate::SettlementRules::MEDIEVAL,
        Bounds {
            min: [middle[0] - FAR_WAYS, middle[1] - FAR_WAYS],
            max: [middle[0] + FAR_WAYS, middle[1] + FAR_WAYS],
        },
    );
    // The road nearest the village.
    let road = &plan
        .roads
        .iter()
        .min_by(|a, b| {
            let d = |r: &crate::settlements::Road| r.way.project(middle).distance;
            d(a).total_cmp(&d(b))
        })
        .unwrap()
        .way;
    let (mut on, mut off) = (0, 0);
    for k in 0..40 {
        let p = road.at(road.length() * k as f32 / 40.0);
        let key = (p[0].round() as i32, p[1].round() as i32);
        if (p[0] - middle[0]).abs().max((p[1] - middle[1]).abs()) > FAR_WAYS * 0.6 {
            continue;
        }
        let (color, share) = far_way(&plan, middle, key, RING).expect("on the road");
        assert!(share > 0.1 && share <= FAR_WAY_TINT, "{share}");
        assert_eq!(color, road.surface_along(0.0).color());
        on += 1;
    }
    for x in -20..20 {
        let key = (middle[0] as i32 + x * 13, middle[1] as i32 + 700);
        let point = [key.0 as f32, key.1 as f32];
        if plan.ways().all(|way| way.project(point).distance > 200.0) {
            assert!(far_way(&plan, middle, key, RING).is_none_or(|(_, s)| s == 0.0));
            off += 1;
        }
    }
    let beyond = (middle[0] as i32 + FAR_WAYS as i32 + 10, middle[1] as i32);
    assert!(far_way(&plan, middle, beyond, RING).is_none());
    assert!(on >= 5 && off >= 1, "{on} on, {off} off");
}
