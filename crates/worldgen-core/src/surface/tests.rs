use super::*;
use crate::{ChunkCoord, ChunkSnapshot, generate_chunk};

#[test]
fn lake_edges_cross_the_level_in_shallows_even_on_lower_ground() {
    for seed in ["green hills", "moor", "same seed"] {
        let surface = TerrainSurface::new(WorldConfig::from_seed_text(seed));
        for cell in [[0, 0], [-1, 0], [0, -1], [1, 2]] {
            let lake = Lake::of_region(cell, &surface.field);
            let [cx, cz] = lake.centre;
            let level = surface.water(cx, cz).surface;
            for i in 0..64 {
                let (dx, dz) = (std::f32::consts::TAU * i as f32 / 64.).sin_cos();
                let probe = |r: f32| surface.sample(cx + dx * r, cz + dz * r);
                // Locate the actual wet/dry transition without assuming a circular shore.
                let (mut lo, mut hi) = (0., lake.radius + 1.);
                for _ in 0..15 {
                    let mid = (lo + hi) * 0.5;
                    if probe(mid).water.is_wet() {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                let wet = probe(lo - 1.);
                let dry = probe(hi + 1.);
                assert!(wet.water.is_wet() && !dry.water.is_wet());
                assert_eq!(wet.water.surface, level);
                assert!(
                    (0.01..0.35).contains(&(level - wet.height)),
                    "{seed} {cell:?} {wet:?}"
                );
                assert!(
                    (0.01..0.35).contains(&(dry.height - level)),
                    "{seed} {cell:?} {dry:?}"
                );
            }
        }
    }
}

#[test]
fn shore_triangles_stay_at_lake_level_until_the_ground_hides_them() {
    let world = WorldConfig::from_seed_text("green hills");
    let surface = TerrainSurface::new(world);
    let [cx, cz] = Lake::of_region([0, 0], &surface.field).centre;
    let level = surface.water(cx, cz).surface;
    // The east bank near (202, 120) used to pull the mesh 2 m below the lake.
    for resolution in [8, 16, 32, 64] {
        let config = ChunkConfig::new(64., resolution).unwrap();
        let chunk = generate_chunk(world, ChunkCoord::new(3, 2), config).unwrap();
        let mut margin = 0;
        for &i in &chunk.water_indices {
            let i = i as usize;
            let [x, ground, z] = vertex(&chunk, i);
            let water = chunk.water_positions[3 * i + 1];
            assert_eq!(surface.mesh_height(config, x, z), ground);
            if chunk.water_depths[i] > 0. {
                assert_eq!(water, level);
            } else {
                margin += 1;
                assert!(ground >= level && water < ground, "open bank at {x},{z}");
                assert!(
                    water >= level - crate::chunk::SHORE_DIP,
                    "water drops at {x},{z}"
                );
            }
        }
        assert!(margin > 0);
    }
}

#[test]
fn headwaters_drain_into_a_contained_still_lake() {
    for seed in ["green hills", "same seed", "moor"] {
        let plain = TerrainSurface::new(WorldConfig::from_seed_text(seed));
        for s in [plain.clone(), plain.geological_valley()] {
            let axis = |z| s.river_axis_x(z);
            let mut last = f32::INFINITY;
            let mut previous = axis(-1280.);
            for row in -1280..=1280 {
                let z = row as f32;
                let x = axis(z);
                let level = s.water(x, z).surface;
                assert!(level <= last, "{seed} uphill at {z}");
                for probe in [previous, x, x - 2., x + 2.] {
                    let p = s.sample(probe, z);
                    assert!(
                        p.water.is_wet() && p.height < level,
                        "{seed} gap at {probe},{z}"
                    );
                    assert_eq!(p.water.surface, level);
                }
                if z > -1258. && z < 1238. {
                    assert!(level < last && s.shore(x, z).current > 0.);
                }
                previous = x;
                last = level;
            }
            for (z, radius) in [(-1280_f32, 22.), (1280., 42.)] {
                let x = axis(z);
                let pool = s.water(x, z).surface;

                for i in 0..=180 {
                    let angle = std::f32::consts::PI * i as f32 / 180.;
                    let probe =
                        |r: f32| s.sample(x + r * angle.cos(), z + z.signum() * r * angle.sin());
                    let inside = probe(radius * 0.75);
                    assert!(inside.water.is_wet() && inside.height < pool);
                    assert_eq!(inside.water.surface, pool);
                    assert_eq!(s.shore(inside.x, inside.z).current, 0.);
                    let rim = probe(radius + 2.);
                    assert!(
                        !rim.water.is_wet() && rim.height > pool,
                        "open rim at {rim:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn downstream_rows_share_a_submerged_mesh_edge_at_every_streaming_level() {
    for seed in ["green hills", "same seed", "moor"] {
        let plain = TerrainSurface::new(WorldConfig::from_seed_text(seed));
        for s in [plain.clone(), plain.geological_valley()] {
            for step in [2, 4, 8] {
                for row in (-1280..1280).step_by(step) {
                    let z = row as f32;
                    let next = z + step as f32;
                    let middle = (s.river_axis_x(z) + s.river_axis_x(next)) * 0.5;
                    let x = (middle / step as f32).round() * step as f32;
                    for at in [z, next] {
                        assert!(
                            s.sample(x, at).water_depth() > 0.,
                            "{seed} {:?} gap at {x},{at} spacing {step}",
                            s.relief
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn low_dry_cliffs_keep_rock_and_flat_lowlands_keep_soil() {
    let shore = surface().shore(900., 0.);
    assert!(shore.outside > 5.);
    assert!(shore.bank_height(shore.level).is_infinite());
    assert_eq!(crate::ground::ground_layers(-9., 2., 0., &shore), [1., 0.]);
    assert_eq!(crate::ground::ground_layers(-9., 0., 0., &shore), [0., 0.]);
    let grass = [0.1, 0.4, 0.2];
    assert_eq!(crate::ground::ground_color(-9., 0., grass), grass);
}

/// Grass thins out on steep ground, and what shows there is earth and rock, never the biome's
/// green: over the brown ground textures that came out blue-green.
#[test]
fn steep_ground_is_earth_and_rock_without_a_step() {
    let grass = [0.1, 0.4, 0.2];
    let at = |slope: f32| crate::ground::ground_color(-9., slope, grass);
    for slope in [1.1, 1.2, 1.3, 1.5, 3.] {
        let [r, g, b] = at(slope);
        assert!(r >= g && g >= b, "{slope}: {:?}", [r, g, b]);
    }
    for step in 0..200 {
        let slope = step as f32 * 0.01;
        for (a, b) in at(slope).into_iter().zip(at(slope + 0.01)) {
            assert!((a - b).abs() < 0.02, "a step at {slope}");
        }
    }
}

#[test]
fn downstream_never_climbs_and_steep_reaches_run_faster() {
    for seed in ["green hills", "same seed", "moor"] {
        let surface = TerrainSurface::new(WorldConfig::from_seed_text(seed));
        let mut last = f32::INFINITY;
        let mut currents = (1.0_f32, 0.0_f32);
        for row in -1200..=1200 {
            let z = row as f32;
            let x = river_centre_x(z, &surface.field);
            let water = surface.water(x, z);
            assert!(
                water.surface < last,
                "{seed} at {z}: {} after {last}",
                water.surface
            );
            assert!(water.is_wet() && surface.height(x, z) < water.surface);
            let current = surface.shore(x, z).current;
            currents = (currents.0.min(current), currents.1.max(current));
            last = water.surface;
        }
        assert!(currents.1 - currents.0 > 0.3);
    }
}

#[test]
fn bluffs_rise_beside_accessible_banks_and_valley_water_descends() {
    let surface = surface();
    let valley = surface.clone().geological_valley();
    let mut last = f32::INFINITY;
    let mut cliffs = [0; 2];
    for row in -240..240 {
        let z = row as f32;
        let x = river_centre_x(z, &surface.field);
        let width = RiverRow::at(z, &surface.field).width;
        let mut sides = [0.0_f32; 2];
        for (i, sign) in [-1.0, 1.0].into_iter().enumerate() {
            let height = |d: f32| surface.height(x + sign * (width + d), z);
            assert!(height(1.0) > surface.water(x, z).surface);
            for d in 1..13 {
                sides[i] = sides[i].max(height(d as f32 + 2.0) - height(d as f32));
            }
            if sides[i] > 4.0 {
                cliffs[i] += 1;
                let upstream = river_centre_x(z - 24., &surface.field);
                let downstream = river_centre_x(z + 24., &surface.field);
                assert!(
                    sign * (2. * x - upstream - downstream) > 0.,
                    "cliff on inner bend at {z}"
                );
            }
        }
        assert!(sides[0].min(sides[1]) < 1.0);
        let axis = valley::axis_x(z, valley.field.shared(Layer::Valley));
        let shore = valley.shore(axis, z);
        assert!(shore.level < last && shore.current > 0.0);
        last = shore.level;
    }
    assert!(cliffs.into_iter().all(|count| count > 60));
}

fn surface() -> TerrainSurface {
    TerrainSurface::new(WorldConfig::from_seed_text("same seed"))
}

/// The first chunk in a search around the river corridor (which stays
/// within |x| < 123) that has both wet and dry vertices.
fn wet_chunk(config: ChunkConfig) -> ChunkSnapshot {
    for z in -6..=6 {
        for x in -2..=1 {
            let chunk = generate_chunk(
                WorldConfig::from_seed_text("same seed"),
                ChunkCoord::new(x, z),
                config,
            )
            .unwrap();
            let wet = chunk
                .water_depths
                .iter()
                .filter(|depth| **depth > 0.0)
                .count();
            if wet > 0 && wet < chunk.water_depths.len() {
                return chunk;
            }
        }
    }
    panic!("the reference seed must cross water near the origin");
}

/// #127: the ground's layers are two bytes a vertex; the bed is all bank
/// gravel, and dry ground far from water is never gravel.
#[test]
fn the_ground_layers_follow_the_water() {
    let config = ChunkConfig::new(64.0, 32).unwrap();
    let chunk = wet_chunk(config);
    assert_eq!(chunk.ground.len(), chunk.water_depths.len() * 2);
    for (vertex, layers) in chunk.ground.as_chunks::<2>().0.iter().enumerate() {
        if chunk.water_depths[vertex] > 0.0 {
            assert_eq!(*layers, [0, 255]);
        }
        if chunk.wetness[vertex] == 0.0 && chunk.positions[vertex * 3 + 1] > -1.5 {
            assert_eq!(layers[1], 0, "gravel at a dry vertex {vertex}");
        }
    }
    let again = generate_chunk(
        WorldConfig::from_seed_text("same seed"),
        chunk.coord,
        config,
    )
    .unwrap();
    assert_eq!(again.ground, chunk.ground);
}

/// #124: the water mesh covers every cell with water at a corner, so the
/// ground, not the lattice, draws the waterline; its dry corners sit
/// under their ground; wet ones keep the body's level.
#[test]
fn water_cells_reach_the_true_waterline() {
    for resolution in [16, 64] {
        let config = ChunkConfig::new(64.0, resolution).unwrap();
        let chunk = wet_chunk(config);
        let side = (resolution + 1) as usize;
        let cells: std::collections::BTreeSet<[u32; 3]> = chunk
            .water_indices
            .as_chunks::<3>()
            .0
            .iter()
            .copied()
            .collect();
        for row in 0..resolution as usize {
            for column in 0..resolution as usize {
                let a = row * side + column;
                let (b, c) = (a + 1, a + side);
                let d = c + 1;
                let wet = [a, b, c, d].iter().any(|&v| chunk.water_depths[v] > 0.0);
                let drawn = cells.contains(&[a as u32, c as u32, b as u32]);
                assert_eq!(wet, drawn, "cell {row} {column}");
            }
        }
        let surface = surface();
        let used: std::collections::BTreeSet<u32> = chunk.water_indices.iter().copied().collect();
        let mut shore = 0;
        for &index in &used {
            let index = index as usize;
            let [x, ground, z] = vertex(&chunk, index);
            let level = chunk.water_positions[index * 3 + 1];
            if chunk.water_depths[index] > 0.0 {
                assert_eq!(level, surface.water(x, z).surface);
            } else {
                shore += 1;
                assert!(level < ground, "a shore vertex above its ground");
            }
        }
        assert!(shore > 0);
    }
}

/// #124: the flow attributes are the shore samples of each vertex, so
/// neighbouring chunks of any resolution agree on their shared vertices.
#[test]
fn water_attributes_are_shore_samples() {
    let config = ChunkConfig::new(64.0, 32).unwrap();
    let chunk = wet_chunk(config);
    let surface = surface();
    assert_eq!(
        chunk.water_attributes.len(),
        chunk.water_depths.len() * crate::WATER_ATTRIBUTES
    );
    let (mut river, mut slack) = (0, 0);
    for index in 0..chunk.water_depths.len() {
        let [x, _, z] = vertex(&chunk, index);
        let shore = surface.shore(x, z);
        let attributes = &chunk.water_attributes[index * 4..index * 4 + 4];
        assert_eq!(
            attributes,
            &[
                shore.flow_uv[0],
                shore.flow_uv[1],
                shore.current,
                shore.foam
            ]
        );
        assert_eq!(attributes[0], z, "u runs downstream");
        if chunk.water_depths[index] > 0.0 && shore.foam == 1.0 {
            river += 1;
            assert!((0.15..=1.0).contains(&shore.current));
        } else if chunk.water_depths[index] == 0.0 {
            slack += 1;
            assert_eq!(shore.current, 0.0);
        }
    }
    assert!(river > 0 && slack > 0, "{river} {slack}");
    // A chunk without water carries none.
    let dry = (-12..12)
        .map(|x| {
            generate_chunk(
                WorldConfig::from_seed_text("same seed"),
                ChunkCoord::new(x, 40),
                config,
            )
            .unwrap()
        })
        .find(|chunk| chunk.water_indices.is_empty())
        .expect("a dry chunk");
    assert!(dry.water_attributes.is_empty());
}

/// #124: shore vertices take the level of the body whose edge is
/// nearest, wet ones their own; the shore colours leave dry ground far
/// from water as it was.
#[test]
fn shore_samples_follow_the_nearest_body() {
    let surface = surface();
    let (mut wet, mut dry) = (0, 0);
    for step in 0..400 {
        let (x, z) = (-130.0 + step as f32 * 0.65, -40.0 + step as f32 * 0.37);
        let water = surface.water(x, z);
        let shore = surface.shore(x, z);
        if water.is_wet() {
            wet += 1;
            assert_eq!(shore.level, water.surface);
            assert!(shore.outside <= 0.0);
        } else {
            dry += 1;
            assert!(shore.outside >= -1e-3, "{x} {z}");
        }
    }
    assert!(wet > 0 && dry > 0);
}

fn vertex(chunk: &ChunkSnapshot, index: usize) -> [f32; 3] {
    let i = index * 3;
    [
        chunk.positions[i],
        chunk.positions[i + 1],
        chunk.positions[i + 2],
    ]
}

#[test]
fn height_is_the_reference_sample_height_on_land_and_water() {
    let surface = surface();
    let (mut wet, mut carved, mut dry) = (0, 0, 0);
    for row in -160..=160 {
        for column in -160..=160 {
            let (x, z) = (column as f32 * 1.37, row as f32 * 3.11);
            let sample = surface.sample(x, z);
            assert_eq!(surface.height(x, z).to_bits(), sample.height.to_bits());
            assert_eq!(surface.natural_height(x, z), sample.natural_height);
            assert_eq!(surface.water(x, z), sample.water);
            let lake = Lake::of_region(lake_region(x, z), &surface.field);
            let d = lake.outside(x, z);
            let carved_height = carve_wet(sample.natural_height, sample.water);
            if (-12.0..28.0).contains(&d) && x.abs() > RIVER_LIMIT {
                let [cx, cz] = lake.centre;
                let bank = surface.water(cx, cz).surface + 0.14 * d;
                let low = bank.min(carved_height);
                let high = bank.max(carved_height);
                assert!((low - 1e-5..=high + 1e-5).contains(&sample.height));
            } else {
                assert_eq!(sample.height, carved_height);
            }
            if sample.water.is_wet() {
                wet += 1;
                carved += usize::from(sample.height < sample.natural_height);
                assert!(sample.height <= sample.water.surface);
                assert!(sample.water_depth() >= 0.0);
            } else {
                dry += 1;
                assert_eq!(sample.water_depth(), 0.0);
            }
        }
    }
    assert!(wet > 0 && carved > 0 && dry > 0, "{wet} {carved} {dry}");
}

#[test]
fn chunk_vertices_normals_and_water_depths_are_final_surface_samples() {
    let config = ChunkConfig::new(64.0, 16).unwrap();
    let chunk = wet_chunk(config);
    let surface = surface();
    for index in 0..chunk.water_depths.len() {
        let [x, y, z] = vertex(&chunk, index);
        let sample = surface.sample(x, z);
        let gradient = surface.gradient(x, z);
        assert_eq!(y, sample.height);
        assert_eq!(&chunk.normals[index * 3..index * 3 + 3], &gradient.normal);
        assert_eq!(chunk.water_depths[index], sample.water_depth());
        // Wet vertices sit at their body's level; dry ones just under the
        // ground or at their nearest body's level, whichever is lower.
        let level = if sample.water.is_wet() {
            sample.water.surface
        } else {
            surface.shore(x, z).level.min(sample.height - 0.05)
        };
        assert_eq!(chunk.water_positions[index * 3 + 1], level);
    }
}

/// At a one-unit lattice step the central differences behind a normal are
/// the mesh's own neighbouring vertices, so every land and carved
/// shore/channel normal must equal the normal of the mesh's final heights.
#[test]
fn land_and_carved_channel_normals_match_the_final_mesh_heights() {
    let config = ChunkConfig::new(64.0, 64).unwrap();
    let chunk = wet_chunk(config);
    let surface = surface();
    let side = (config.resolution + 1) as usize;
    let (mut land, mut carved, mut corrected) = (0, 0, 0);
    for row in 1..side - 1 {
        for column in 1..side - 1 {
            let index = row * side + column;
            let [x, _, z] = vertex(&chunk, index);
            let height = |i: usize| chunk.positions[i * 3 + 1];
            let gradient_x = (height(index + 1) - height(index - 1)) / 2.0;
            let gradient_z = (height(index + side) - height(index - side)) / 2.0;
            let length = (gradient_x * gradient_x + 1.0 + gradient_z * gradient_z).sqrt();
            let expected = [-gradient_x / length, 1.0 / length, -gradient_z / length];
            assert_eq!(&chunk.normals[index * 3..index * 3 + 3], &expected);

            let near_carve = [index - side, index - 1, index, index + 1, index + side]
                .into_iter()
                .any(|i| {
                    let [x, y, z] = vertex(&chunk, i);
                    y < surface.natural_height(x, z)
                });
            if near_carve {
                carved += 1;
                let natural_x =
                    (surface.natural_height(x + 1.0, z) - surface.natural_height(x - 1.0, z)) / 2.0;
                corrected += usize::from(natural_x != gradient_x);
            } else {
                land += 1;
            }
        }
    }
    assert!(
        land > 0 && carved > 0 && corrected > 0,
        "{land} {carved} {corrected}"
    );
}

#[test]
fn rooted_instances_stand_on_the_final_surface() {
    let config = ChunkConfig::new(64.0, 16).unwrap();
    let surface = surface();
    let (mut rooted, mut on_carved_ground) = (0, 0);
    for z in -8..=8 {
        for x in -2..=1 {
            let chunk = generate_chunk(
                WorldConfig::from_seed_text("same seed"),
                ChunkCoord::new(x, z),
                config,
            )
            .unwrap();
            for instance in chunk.trees.iter().chain(&chunk.shrubs) {
                let [x, y, z] = instance.position;
                let sample = surface.sample(x, z);
                assert_eq!(y, sample.height);
                rooted += 1;
                on_carved_ground += usize::from(sample.height < sample.natural_height);
            }
            // Rocks sit in the final surface, sunk at most half their
            // height (`docs/rocks.md`).
            for rock in &chunk.rocks {
                let [x, y, z] = rock.position;
                let sample = surface.sample(x, z);
                let (_, height) = crate::rock_extent(rock).unwrap();
                assert!(y <= sample.height && y >= sample.height - height * 0.6);
                rooted += 1;
                on_carved_ground += usize::from(sample.height < sample.natural_height);
            }
        }
    }
    assert!(
        rooted > 0 && on_carved_ground > 0,
        "{rooted} {on_carved_ground}"
    );
}

#[test]
fn same_resolution_north_south_borders_match_across_negative_coordinates() {
    let config = ChunkConfig::new(64.0, 16).unwrap();
    let world = WorldConfig::from_seed_text("same seed");
    let side = (config.resolution + 1) as usize;
    for x in -2..=1 {
        let north = generate_chunk(world, ChunkCoord::new(x, -1), config).unwrap();
        let south = generate_chunk(world, ChunkCoord::new(x, 0), config).unwrap();
        for column in 0..side {
            let n = (side - 1) * side + column;
            let s = column;
            assert_eq!(vertex(&north, n), vertex(&south, s));
            assert_eq!(
                north.normals[n * 3..n * 3 + 3],
                south.normals[s * 3..s * 3 + 3]
            );
            assert_eq!(
                north.colors[n * 3..n * 3 + 3],
                south.colors[s * 3..s * 3 + 3]
            );
            assert_eq!(north.water_depths[n], south.water_depths[s]);
        }
    }
}

#[test]
fn mixed_lod_coincident_samples_are_identical() {
    let coarse_config = ChunkConfig::new(64.0, 16).unwrap();
    let fine_config = ChunkConfig::new(64.0, 64).unwrap();
    let coarse = wet_chunk(coarse_config);
    let world = WorldConfig::from_seed_text("same seed");
    let fine = generate_chunk(world, coarse.coord, fine_config).unwrap();
    let coarse_side = (coarse_config.resolution + 1) as usize;
    let fine_side = (fine_config.resolution + 1) as usize;
    for row in 0..coarse_side {
        for column in 0..coarse_side {
            let c = row * coarse_side + column;
            let f = row * 4 * fine_side + column * 4;
            assert_eq!(vertex(&coarse, c), vertex(&fine, f));
            assert_eq!(
                coarse.normals[c * 3..c * 3 + 3],
                fine.normals[f * 3..f * 3 + 3]
            );
            assert_eq!(
                coarse.colors[c * 3..c * 3 + 3],
                fine.colors[f * 3..f * 3 + 3]
            );
            assert_eq!(coarse.water_depths[c], fine.water_depths[f]);
        }
    }
}

#[test]
fn sampling_does_not_depend_on_order() {
    let surface = surface();
    let points: Vec<(f32, f32)> = (-50..50)
        .map(|i| (i as f32 * 7.3 - 11.0, i as f32 * -5.9 + 3.0))
        .collect();
    let forward: Vec<_> = points
        .iter()
        .map(|&(x, z)| (surface.sample(x, z), surface.gradient(x, z)))
        .collect();
    let mut backward: Vec<_> = points
        .iter()
        .rev()
        .map(|&(x, z)| (surface.sample(x, z), surface.gradient(x, z)))
        .collect();
    backward.reverse();
    assert_eq!(forward, backward);
}

/// The water memo (#29) changes no bit: across a lake bowl, the river
/// and dry ground, in row order with one memo as a chunk samples, and in
/// scattered order where it mostly misses.
#[test]
fn water_memo_matches_the_reference_sampler() {
    let surface = surface();
    let lake = (-3..3)
        .flat_map(|z| (-3..3).map(move |x| [x, z]))
        .map(|region| Lake::of_region(region, &surface.field))
        .next()
        .unwrap();
    let mut points: Vec<(f32, f32)> = Vec::new();
    // Rows across the lake, then rows across the river corridor (|x| < 123).
    for ([centre_x, centre_z], spacing) in [(lake.centre, 1.875), ([0.0, 37.0], 2.8)] {
        for row in -45..45 {
            for column in -45..45 {
                points.push((
                    centre_x + column as f32 * spacing,
                    centre_z + row as f32 * spacing,
                ));
            }
        }
    }
    let (mut lake_wet, mut river_wet, mut dry) = (0, 0, 0);
    let mut memo = WaterMemo::default();
    let mut check = |memo: &mut WaterMemo, (x, z): (f32, f32)| {
        let sample = surface.sample_with(x, z, memo);
        assert_eq!(sample, surface.sample(x, z));
        assert_eq!(
            surface.height_with(x, z, memo).to_bits(),
            surface.height(x, z).to_bits()
        );
        assert_eq!(surface.gradient_with(x, z, memo), surface.gradient(x, z));
        match WaterChannel::at(x, z, &surface.field) {
            channel if channel.depth <= 0.0 => dry += 1,
            channel if channel.is_lake() => lake_wet += 1,
            _ => river_wet += 1,
        }
    };
    for &point in &points {
        check(&mut memo, point);
    }
    for &point in points.iter().step_by(97) {
        check(&mut WaterMemo::default(), point);
        check(&mut memo, point);
    }
    assert!(
        lake_wet > 0 && river_wet > 0 && dry > 0,
        "{lake_wet} {river_wet} {dry}"
    );
}

#[test]
fn mesh_height_follows_the_chunk_triangulation() {
    let config = ChunkConfig::new(64.0, 16).unwrap();
    let chunk = wet_chunk(config);
    let surface = surface();
    let side = config.resolution + 1;
    for triangle in chunk.indices.as_chunks::<3>().0 {
        let corners = triangle.map(|index| vertex(&chunk, index as usize));
        let centroid = [0, 1, 2].map(|axis| corners.iter().map(|c| c[axis]).sum::<f32>() / 3.0);
        let mesh = surface.mesh_height(config, centroid[0], centroid[2]);
        assert!((mesh - centroid[1]).abs() < 1e-4, "{mesh} {centroid:?}");
    }
    for index in 0..side * side {
        let [x, y, z] = vertex(&chunk, index as usize);
        assert!((surface.mesh_height(config, x, z) - y).abs() < 1e-4);
    }
}

#[test]
fn lattice_coordinates_match_chunk_vertices() {
    let config = ChunkConfig::new(37.5, 7).unwrap();
    let chunk = generate_chunk(
        WorldConfig::from_seed_text("same seed"),
        ChunkCoord::new(-3, 2),
        config,
    )
    .unwrap();
    let side = (config.resolution + 1) as usize;
    for row in 0..side {
        for column in 0..side {
            let [x, _, z] = vertex(&chunk, row * side + column);
            assert_eq!(x, lattice_coordinate(config, -3 * 7 + column as i64));
            assert_eq!(z, lattice_coordinate(config, 2 * 7 + row as i64));
        }
    }
}

#[test]
fn height_quantization_is_millimetre_exact() {
    for quantized in [-8_191_999, -12_345, -1, 0, 1, 999, 1_000, 8_191_999] {
        assert_eq!(quantize_height(dequantize_height(quantized)), quantized);
    }
    let surface = surface();
    for i in -200..200 {
        let height = surface.height(i as f32 * 3.7, i as f32 * -2.3);
        let quantized = quantize_height(height);
        assert!((dequantize_height(quantized) - height).abs() <= HEIGHT_QUANTUM * 0.5 + 1e-6);
        assert_eq!(quantize_height(-height), -quantized);
    }
    assert_eq!(quantize_height(0.0015), 2);
    assert_eq!(quantize_height(-0.0015), -2);
}

/// Over the brown ground texture a green with much blue in it is minty.
#[test]
fn bare_ground_is_no_minty_green() {
    use crate::Biome::*;
    for biome in [Plains, Forest, Drylands, Tundra] {
        let [_, g, b] = crate::ground::terrain_color(0., 0., biome);
        assert!(b < 0.7 * g, "{biome:?}: {b} of blue to {g} of green");
    }
}
