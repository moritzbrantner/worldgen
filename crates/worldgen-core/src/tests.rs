//! Whole chunks: determinism, borders, ecology and the golden hashes of both surface profiles.

use crate::{
    chunk::chunk_origin,
    relief::{climate_at, terrain_height_with_climate},
    seeds::SeedField,
    *,
};

fn config() -> ChunkConfig {
    ChunkConfig::new(64.0, 16).unwrap()
}

fn world() -> WorldConfig {
    WorldConfig::from_seed_text("same seed")
}

#[test]
fn chunk_generation_is_exactly_deterministic() {
    let first = generate_chunk(world(), ChunkCoord::new(3, -2), config()).unwrap();
    let second = generate_chunk(world(), ChunkCoord::new(3, -2), config()).unwrap();

    assert_eq!(first, second);
}

#[test]
fn neighbouring_chunks_share_identical_terrain_borders() {
    let config = ChunkConfig::new(37.5, 7).unwrap();
    let west = generate_chunk(world(), ChunkCoord::new(-1, 4), config).unwrap();
    let east = generate_chunk(world(), ChunkCoord::new(0, 4), config).unwrap();
    let vertices_per_side = (config.resolution + 1) as usize;

    for row in 0..vertices_per_side {
        let west_edge = (row * vertices_per_side + config.resolution as usize) * 3;
        let east_edge = row * vertices_per_side * 3;
        assert_eq!(
            &west.positions[west_edge..west_edge + 3],
            &east.positions[east_edge..east_edge + 3],
        );
        assert_eq!(
            &west.colors[west_edge..west_edge + 3],
            &east.colors[east_edge..east_edge + 3],
        );
    }
}

#[test]
fn neighbouring_chunks_share_identical_terrain_border_normals() {
    let fine_config = ChunkConfig::new(64.0, 32).unwrap();
    let coarse_config = ChunkConfig::new(64.0, 16).unwrap();
    let west = generate_chunk(world(), ChunkCoord::new(-1, 4), fine_config).unwrap();
    let east = generate_chunk(world(), ChunkCoord::new(0, 4), coarse_config).unwrap();
    let west_side = (fine_config.resolution + 1) as usize;
    let east_side = (coarse_config.resolution + 1) as usize;

    assert_eq!(west.normals.len(), west.positions.len());
    assert_eq!(east.normals.len(), east.positions.len());
    for east_row in 0..east_side {
        let west_row = east_row * 2;
        let west_edge = (west_row * west_side + fine_config.resolution as usize) * 3;
        let east_edge = east_row * east_side * 3;
        assert_eq!(
            &west.positions[west_edge..west_edge + 3],
            &east.positions[east_edge..east_edge + 3],
        );
        assert_eq!(
            &west.normals[west_edge..west_edge + 3],
            &east.normals[east_edge..east_edge + 3],
        );
    }
}

#[test]
fn chunk_edges_belong_to_the_higher_index() {
    for size in [0.125_f32, 64.0, 120.0, 240.0] {
        for index in -128..=128 {
            let edge = (index as f32 + 0.5) * size;
            assert_eq!(ChunkCoord::axis_index(edge.next_down(), size), index);
            assert_eq!(ChunkCoord::axis_index(edge, size), index + 1);
            assert_eq!(ChunkCoord::axis_index(edge.next_up(), size), index + 1);
        }
    }
}

#[test]
fn negative_chunk_coordinates_have_the_expected_world_space_origin() {
    let config = config();
    let chunk = generate_chunk(world(), ChunkCoord::new(-2, -3), config).unwrap();

    assert_eq!(&chunk.positions[..3], &[-160.0, chunk.positions[1], -224.0]);
}

#[test]
fn generation_order_does_not_change_any_chunk() {
    let config = config();
    let target = ChunkCoord::new(2, -1);
    let before = generate_chunk(world(), target, config).unwrap();

    for coord in [
        ChunkCoord::new(-3, 2),
        ChunkCoord::new(0, 0),
        ChunkCoord::new(1, 4),
        ChunkCoord::new(-2, -3),
    ] {
        let _ = generate_chunk(world(), coord, config).unwrap();
    }

    let after = generate_chunk(world(), target, config).unwrap();
    assert_eq!(before, after);
}

#[test]
fn different_seeds_change_chunk_output() {
    let coordinate = ChunkCoord::new(1, 1);
    let alpha = generate_chunk(WorldConfig::from_seed_text("alpha"), coordinate, config()).unwrap();
    let beta = generate_chunk(WorldConfig::from_seed_text("beta"), coordinate, config()).unwrap();

    assert_ne!(alpha.positions, beta.positions);
}

#[test]
fn climate_fields_and_biomes_are_deterministic_across_chunk_borders() {
    let config = ChunkConfig::new(64.0, 16).unwrap();
    let west = generate_chunk(world(), ChunkCoord::new(-1, 2), config).unwrap();
    let east = generate_chunk(world(), ChunkCoord::new(0, 2), config).unwrap();
    let side = (config.resolution + 1) as usize;

    for row in 0..side {
        let west_index = row * side + config.resolution as usize;
        let east_index = row * side;
        assert_eq!(west.biomes[west_index], east.biomes[east_index]);
        assert_eq!(west.temperatures[west_index], east.temperatures[east_index]);
        assert_eq!(west.moistures[west_index], east.moistures[east_index]);
        assert_eq!(
            west.continentalness[west_index],
            east.continentalness[east_index]
        );
    }
}

#[test]
fn green_hills_dryland_to_tundra_is_walkable_across_the_old_scarp() {
    let surface = TerrainSurface::new(WorldConfig::from_seed_text("green hills"));
    let mut crossings = 0;
    for z in -235..-130 {
        for x in 385..465 {
            let a = surface.sample(x as f32, z as f32);
            if a.biome != Biome::Drylands {
                continue;
            }
            let b = surface.sample(x as f32 + 1., z as f32);
            if b.biome == Biome::Tundra {
                crossings += 1;
                assert!((a.height - b.height).abs() < 0.5, "step at {x},{z}");
            }
        }
    }
    assert!(crossings >= 100);
}

#[test]
fn climate_thresholds_do_not_step_the_ground() {
    for overrides in [
        serde_json::json!({}),
        // Each threshold moved.
        serde_json::json!({
            "tundra": { "maxTemperature": 0.1 },
            "alpine": { "minContinentalness": -0.15, "minRuggedness": 0.2 },
            "drylands": { "maxMoisture": -0.45 },
            "forest": { "minMoisture": 0.3 },
        }),
        // No plains between the drylands and the forest.
        serde_json::json!({
            "drylands": { "maxMoisture": 0.05 },
            "forest": { "minMoisture": 0.05 },
        }),
    ] {
        let rules = BiomeRules::DEFAULT.overridden(&overrides).unwrap();
        let mut field = SeedField::uniform(world().seed);
        field.biomes = rules;
        let cold = rules.tundra.max_temperature;
        let continental = rules.alpine.min_continentalness;
        let rugged = rules.alpine.min_ruggedness;
        let (dry, wet) = (rules.drylands.max_moisture, rules.forest.min_moisture);
        // Zero in every field under the default rules.
        let climate = Climate {
            temperature: cold + 0.28,
            moisture: dry + 0.2,
            continentalness: continental - 0.22,
            ruggedness: rugged + 0.05,
        };
        let across: [(&str, &dyn Fn(f32) -> Climate); 5] = [
            ("cold", &|offset| Climate {
                temperature: cold + offset,
                moisture: dry - 0.2,
                ..climate
            }),
            ("dry", &|offset| Climate {
                moisture: dry + offset,
                ..climate
            }),
            ("wet", &|offset| Climate {
                moisture: wet + offset,
                ..climate
            }),
            ("continental", &|offset| Climate {
                continentalness: continental + offset,
                ..climate
            }),
            ("rugged", &|offset| Climate {
                ruggedness: rugged + offset,
                continentalness: continental + 0.28,
                ..climate
            }),
        ];
        for (threshold, at) in across {
            let (a, b) = (at(-0.00001), at(0.00001));
            assert_ne!(rules.biome(a), rules.biome(b), "{threshold} {overrides}");
            for (x, z) in [(436., -176.), (-220., 170.), (100., 240.)] {
                let height = |c| terrain_height_with_climate(x, z, &field, c);
                let step = (height(a) - height(b)).abs();
                assert!(
                    step < 0.01,
                    "{threshold} threshold of {overrides} at {x},{z} steps {step} metres"
                );
            }
        }
    }
}

#[test]
fn climate_model_produces_multiple_biomes_over_world_space() {
    let mut biomes = std::collections::BTreeSet::new();
    for z in -24..=24 {
        for x in -24..=24 {
            let climate = climate_at(x as f32 * 64.0, z as f32 * 64.0, world().seed);
            biomes.insert(BiomeRules::DEFAULT.biome(climate) as u8);
        }
    }
    assert!(
        biomes.len() >= 4,
        "expected at least four generated biome types"
    );
}

#[test]
fn hydrology_is_deterministic_and_continuous_at_chunk_borders() {
    let config = ChunkConfig::new(64.0, 16).unwrap();
    let west = generate_chunk(world(), ChunkCoord::new(-1, 0), config).unwrap();
    let east = generate_chunk(world(), ChunkCoord::new(0, 0), config).unwrap();
    let side = (config.resolution + 1) as usize;
    for row in 0..side {
        let west_index = row * side + config.resolution as usize;
        let east_index = row * side;
        assert_eq!(
            west.water_positions[west_index * 3..west_index * 3 + 3],
            east.water_positions[east_index * 3..east_index * 3 + 3]
        );
        assert_eq!(west.water_depths[west_index], east.water_depths[east_index]);
    }
}

#[test]
fn dry_land_is_not_lowered_or_flooded_by_an_inactive_watercourse() {
    let config = ChunkConfig::new(64.0, 16).unwrap();
    let world = WorldConfig::from_seed_text("green hills");
    let chunk = generate_chunk(world, ChunkCoord::ORIGIN, config).unwrap();
    let mut dry_vertex_count = 0;

    for (vertex_index, position) in chunk.positions.as_chunks::<3>().0.iter().enumerate() {
        let &[x, generated_y, z] = position;
        let surface = TerrainSurface::new(world);
        if !surface.water(x, z).is_wet() {
            dry_vertex_count += 1;
            assert_eq!(generated_y, surface.natural_height(x, z));
            assert_eq!(chunk.water_depths[vertex_index], 0.0);
        }
    }

    assert!(
        dry_vertex_count > 0,
        "the fixture must exercise dry terrain"
    );
}

#[test]
fn ecology_is_deterministic_and_keeps_instances_inside_chunk_ownership() {
    let config = ChunkConfig::new(64.0, 16).unwrap();
    let coord = ChunkCoord::new(3, -2);
    let first = generate_chunk(world(), coord, config).unwrap();
    let second = generate_chunk(world(), coord, config).unwrap();
    assert_eq!(first.trees, second.trees);
    assert_eq!(first.shrubs, second.shrubs);
    assert_eq!(first.rocks, second.rocks);
    let [origin_x, origin_z] = chunk_origin(coord, config.size);
    for instance in first.trees.iter().chain(&first.shrubs) {
        let [x, _, z] = instance.position;
        assert!((origin_x..origin_x + config.size).contains(&x));
        assert!((origin_z..origin_z + config.size).contains(&z));
    }
    // Rocks lie in world space (`docs/rocks.md`): anywhere the chunk
    // owns, up to its borders.
    assert!(!first.rocks.is_empty());
    for rock in &first.rocks {
        let [x, _, z] = rock.position;
        assert!((origin_x..origin_x + config.size).contains(&x));
        assert!((origin_z..origin_z + config.size).contains(&z));
    }
}

#[test]
fn dry_banks_carry_alder_and_understory_without_planting_the_channel() {
    let surface = TerrainSurface::new(world());
    let config = ChunkConfig::new(64.0, 32).unwrap();
    let mut counts = [0; 2];
    for z in -3..=3 {
        for x in -2..=2 {
            let (trees, shrubs, _) = generate_instances(ChunkCoord::new(x, z), config, &surface);
            for plant in trees.iter().chain(&shrubs) {
                let [x, y, z] = plant.position;
                let shore = surface.shore(x, z);
                if shore.outside < 5.0 && y > shore.level && y - shore.level < 1.2 {
                    assert!(!surface.water(x, z).is_wet());
                    if plant.species == Some(TreeSpecies::Alder) {
                        counts[0] += 1;
                    }
                    if plant.species.is_none() {
                        counts[1] += 1;
                    }
                }
            }
        }
    }
    assert!(counts[0] > 2 && counts[1] > 15, "{counts:?}");
}

/// Every tree has a species and nothing else does (#155), and it is one that
/// grows in the area there or just over its border, or a spruce on the rocky
/// and snowy heights or just below. Over 12 km every species grows, conifers
/// more on steep and cold ground than on the plains, and
/// broadleaves still lead the plains.
#[test]
fn trees_take_their_species_from_the_ground() {
    let world = WorldConfig::from_seed_text("green hills");
    let surface = TerrainSurface::new(world);
    let config = ChunkConfig::new(64.0, 16).unwrap();
    let mut counts = std::collections::BTreeMap::<TreeSpecies, u32>::new();
    // Conifers and trees on the plains, and on steep (slope over 0.5) ground.
    let (mut plains, mut steep) = ([0u32; 2], [0u32; 2]);
    let mut heights = 0;
    for z in -12..12 {
        for x in -12..12 {
            let chunk = generate_chunk(world, ChunkCoord::new(x * 8, z * 8), config).unwrap();
            assert!(
                chunk
                    .shrubs
                    .iter()
                    .chain(&chunk.rocks)
                    .all(|i| i.species.is_none())
            );
            for tree in &chunk.trees {
                let species = tree.species.expect("a tree has a species");
                *counts.entry(species).or_default() += 1;
                let [x, height, z] = tree.position;
                if height > ROCK_LINE {
                    heights += 1;
                    assert_eq!(species, TreeSpecies::Spruce, "on the heights at {x}, {z}");
                }
                let near_heights = species == TreeSpecies::Spruce && height > ROCK_LINE - 2.0;
                let grows = near_heights
                    || (0..=24).any(|i| {
                        let (u, v) = (i as f32 * std::f32::consts::TAU / 8.0).sin_cos();
                        let reach = 80.0 * (i / 8) as f32 / 2.0;
                        let area = AreaId::at(x + reach * u, z + reach * v);
                        surface.area_kind(area).trees().contains(&species)
                    });
                assert!(grows, "{species:?} at {x}, {z}");
                let sample = surface.sample(x, z);
                let conifer = u32::from(species.is_conifer());
                if sample.biome == Biome::Plains {
                    plains[0] += conifer;
                    plains[1] += 1;
                }
                if surface.gradient(x, z).slope > 0.5 {
                    steep[0] += conifer;
                    steep[1] += 1;
                }
            }
        }
    }
    eprintln!(
        "species {counts:?}, plains conifers {plains:?}, steep conifers {steep:?}, on the heights {heights}"
    );
    assert!(heights > 0, "no tree on the heights");
    for species in TreeSpecies::ALL {
        assert!(counts.get(&species).is_some_and(|&n| n > 0), "{species:?}");
    }
    let share = |[conifers, all]: [u32; 2]| f64::from(conifers) / f64::from(all.max(1));
    assert!(share(plains) < 0.5, "{plains:?}");
    assert!(share(steep) > share(plains), "{steep:?} {plains:?}");
}

#[test]
fn hybrid_overhangs_are_deterministic_and_have_closed_trimesh_faces() {
    let config = ChunkConfig::new(64.0, 16).unwrap();
    let mut found = None;
    for z in -8..=8 {
        for x in -8..=8 {
            let chunk = generate_chunk(world(), ChunkCoord::new(x, z), config).unwrap();
            if !chunk.cave_indices.is_empty() {
                found = Some((ChunkCoord::new(x, z), chunk));
                break;
            }
        }
        if found.is_some() {
            break;
        }
    }
    let (coord, first) = found.expect("reference seed must produce an overhang");
    let second = generate_chunk(world(), coord, config).unwrap();
    assert_eq!(first.cave_positions, second.cave_positions);
    assert_eq!(first.cave_indices, second.cave_indices);
    assert!(!first.cave_positions.is_empty());
    assert_eq!(first.cave_indices.len() % 3, 0);
}

#[test]
fn chunk_mesh_has_the_requested_shape() {
    let config = config();
    let chunk = generate_chunk(world(), ChunkCoord::ORIGIN, config).unwrap();
    let vertices_per_side = config.resolution + 1;

    assert_eq!(
        chunk.positions.len(),
        (vertices_per_side * vertices_per_side * 3) as usize
    );
    assert_eq!(chunk.colors.len(), chunk.positions.len());
    assert_eq!(chunk.normals.len(), chunk.positions.len());
    for normal in chunk.normals.as_chunks::<3>().0 {
        let length_squared = normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2];
        assert!((length_squared - 1.0).abs() < 0.000_01);
        assert!(normal[1] > 0.0);
    }
    assert_eq!(
        chunk.indices.len(),
        (config.resolution * config.resolution * 6) as usize
    );
}

#[test]
fn compatibility_world_uses_the_origin_chunk() {
    let seed = "finite demo";
    let compatibility = generate_world(seed);
    let world = WorldConfig::from_seed_text(seed);
    let chunk = generate_chunk(world, ChunkCoord::ORIGIN, ChunkConfig::DEMO).unwrap();

    assert_eq!(compatibility.positions, chunk.positions);
    assert_eq!(compatibility.colors, chunk.colors);
    assert_eq!(compatibility.indices, chunk.indices);
    assert_eq!(compatibility.trees, chunk.trees);
    assert_eq!(compatibility.rocks, chunk.rocks);
}

#[test]
fn invalid_chunk_config_is_rejected() {
    assert_eq!(
        ChunkConfig::new(0.0, 16),
        Err(ChunkGenerationError::InvalidSize)
    );
    assert_eq!(
        ChunkConfig::new(32.0, 0),
        Err(ChunkGenerationError::ZeroResolution)
    );
}

fn fnv1a(hash: &mut u64, bytes: &[u8]) {
    for byte in bytes {
        *hash ^= u64::from(*byte);
        *hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
}

fn hash_floats(hash: &mut u64, values: &[f32]) {
    for value in values {
        fnv1a(hash, &value.to_bits().to_le_bytes());
    }
}

/// Positions, climate, biomes, water and topology: the channels the final
/// surface sampler (#86) must not change anywhere.
fn surface_hash(chunk: &ChunkSnapshot) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325;
    hash_floats(&mut hash, &chunk.positions);
    fnv1a(&mut hash, &chunk.biomes);
    hash_floats(&mut hash, &chunk.temperatures);
    hash_floats(&mut hash, &chunk.moistures);
    hash_floats(&mut hash, &chunk.continentalness);
    for index in chunk.indices.iter().chain(&chunk.water_indices) {
        fnv1a(&mut hash, &index.to_le_bytes());
    }
    hash_floats(&mut hash, &chunk.water_positions);
    hash_floats(&mut hash, &chunk.water_depths);
    hash
}

/// The ground channels: everything but the colours and the water surface
/// mesh (#124).
fn ground_hash(chunk: &ChunkSnapshot) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325;
    hash_floats(&mut hash, &chunk.positions);
    hash_floats(&mut hash, &chunk.normals);
    fnv1a(&mut hash, &chunk.biomes);
    hash_floats(&mut hash, &chunk.temperatures);
    hash_floats(&mut hash, &chunk.moistures);
    hash_floats(&mut hash, &chunk.continentalness);
    for index in &chunk.indices {
        fnv1a(&mut hash, &index.to_le_bytes());
    }
    hash_floats(&mut hash, &chunk.water_depths);
    for index in &chunk.cave_indices {
        fnv1a(&mut hash, &index.to_le_bytes());
    }
    hash_floats(&mut hash, &chunk.cave_positions);
    for instance in chunk.trees.iter().chain(&chunk.shrubs).chain(&chunk.rocks) {
        hash_floats(&mut hash, &instance.position);
        hash_floats(&mut hash, &[instance.rotation, instance.scale]);
    }
    hash
}

/// Ground, collision and scenery after river grading and furnishing.
#[test]
fn ground_channels_match_both_profiles() {
    for (&(seed, coord, size, resolution), expected) in GOLDEN_CHUNKS.iter().zip([
        (0x2083_e1cc_4cc0_1e66, 0x4189_e5d3_515b_d22e),
        (0xda1b_1713_3b2d_4428, 0x1937_b914_3a8d_5d05),
        (0x1579_e3d5_59b3_1a6c, 0xff21_688f_5ffd_b168),
        (0xfb0f_f536_d7c3_a560, 0xa74c_9b6c_ab24_9cb2),
        (0x57fc_4bd1_d8fa_a118, 0xc000_99e3_231e_8c5b),
        (0xdfdf_3b05_4f75_ce5f, 0x58ff_25c5_1a94_d839),
    ]) {
        let world = WorldConfig::from_seed_text(seed);
        let coord = ChunkCoord::new(coord.0, coord.1);
        let config = ChunkConfig::new(size, resolution).unwrap();
        let default = ground_hash(&generate_chunk(world, coord, config).unwrap());
        let valley = ground_hash(
            &TerrainSurface::new(world)
                .geological_valley()
                .generate_chunk(coord, config)
                .unwrap(),
        );
        assert_eq!((default, valley), expected, "{seed} {coord:?}");
    }
}

/// Every channel, including the normals, colours, overhangs and instances
/// that #86 deliberately corrected where water carves the ground.
fn snapshot_hash(chunk: &ChunkSnapshot) -> u64 {
    let mut hash = surface_hash(chunk);
    hash_floats(&mut hash, &chunk.normals);
    hash_floats(&mut hash, &chunk.colors);
    for index in &chunk.cave_indices {
        fnv1a(&mut hash, &index.to_le_bytes());
    }
    hash_floats(&mut hash, &chunk.cave_positions);
    for instance in chunk.trees.iter().chain(&chunk.shrubs).chain(&chunk.rocks) {
        hash_floats(&mut hash, &instance.position);
        hash_floats(&mut hash, &[instance.rotation, instance.scale]);
    }
    hash
}

/// Surface and complete snapshots across seeds, sizes and resolutions.
#[test]
fn reference_samples_match_the_graded_world() {
    for (seed, coord, size, resolution, surface, whole) in [
        (
            "same seed",
            (3, -2),
            64.0,
            16,
            0x8275_3a72_af44_4d28,
            Some(0x3699_35d5_3f0f_7efb),
        ),
        (
            "same seed",
            (-1, 4),
            37.5,
            7,
            0x4aff_e27a_45d4_215f,
            Some(0xc079_f415_5286_72f0),
        ),
        (
            "finite demo",
            (0, 0),
            240.0,
            128,
            0xddc1_59e4_488e_28f9,
            None,
        ),
        (
            "green hills",
            (2, 5),
            120.0,
            48,
            0x3c2e_9c0d_e176_5645,
            Some(0x8330_4b2f_fa0a_832e),
        ),
        ("same seed", (6, 3), 64.0, 16, 0x92b2_bb53_e963_3730, None),
        ("same seed", (-6, -3), 64.0, 16, 0x9654_32eb_de7b_fd29, None),
    ] {
        let chunk = generate_chunk(
            WorldConfig::from_seed_text(seed),
            ChunkCoord::new(coord.0, coord.1),
            ChunkConfig::new(size, resolution).unwrap(),
        )
        .unwrap();
        assert_eq!(surface_hash(&chunk), surface, "{seed} {coord:?}");
        if let Some(whole) = whole {
            assert_eq!(snapshot_hash(&chunk), whole, "{seed} {coord:?}");
        }
    }
}

/// The chunks both golden tests hash: (seed, coord, size, resolution).
const GOLDEN_CHUNKS: [(&str, (i32, i32), f32, u32); 6] = [
    ("same seed", (3, -2), 64.0, 16),
    ("same seed", (-1, 4), 37.5, 7),
    ("finite demo", (0, 0), 240.0, 128),
    ("green hills", (2, 5), 120.0, 48),
    ("same seed", (6, 3), 64.0, 16),
    ("same seed", (-6, -3), 64.0, 16),
];

fn golden_hashes(
    generate: impl Fn(WorldConfig, ChunkCoord, ChunkConfig) -> ChunkSnapshot,
) -> Vec<u64> {
    GOLDEN_CHUNKS
        .iter()
        .map(|&(seed, coord, size, resolution)| {
            snapshot_hash(&generate(
                WorldConfig::from_seed_text(seed),
                ChunkCoord::new(coord.0, coord.1),
                ChunkConfig::new(size, resolution).unwrap(),
            ))
        })
        .collect()
}

/// Complete graded terrain, water, vegetation and building snapshots.
#[test]
fn default_output_matches_its_golden_hash() {
    let hashes =
        golden_hashes(|world, coord, config| generate_chunk(world, coord, config).unwrap());
    assert_eq!(
        hashes,
        [
            0x3699_35d5_3f0f_7efb,
            0xc079_f415_5286_72f0,
            0xee0d_5d3c_953f_58e9,
            0x8330_4b2f_fa0a_832e,
            0x0a23_3cc9_954f_79b8,
            0x68e9_c8c8_27da_1c1a,
        ],
        "default chunk output drifted from its fixture"
    );
    let demo = generate_world("finite demo");
    let mut hash = 0xcbf2_9ce4_8422_2325;
    hash_floats(&mut hash, &demo.positions);
    hash_floats(&mut hash, &demo.colors);
    hash_floats(&mut hash, &demo.spawn);
    assert_eq!(
        hash, 0xc4b7_7225_9d33_ad4c,
        "default demo world drifted from its fixture"
    );
}

/// Pins the opt-in geological valley's output: its chunks (every channel)
/// and its visual detail meshes.
#[test]
fn valley_output_matches_its_golden_hash() {
    let chunks = golden_hashes(|world, coord, config| {
        TerrainSurface::new(world)
            .geological_valley()
            .generate_chunk(coord, config)
            .unwrap()
    });
    assert_eq!(
        chunks,
        [
            0x175b_6e24_e5fc_61d1,
            0x0c0a_f518_41dd_3cc1,
            0xfe7f_21f2_6f1c_cf42,
            0x9eb3_a5fe_fb26_b438,
            0x5299_7226_a8a9_fc9b,
            0xd42e_1180_8eae_fe13
        ],
        "valley chunk output changed"
    );

    let mut hash = 0xcbf2_9ce4_8422_2325;
    for (seed, coord) in [("same seed", (-1, 0)), ("green hills", (0, -3))] {
        let mesh = generate_valley_detail(
            WorldConfig::from_seed_text(seed),
            ChunkCoord::new(coord.0, coord.1),
            ChunkConfig::new(ChunkConfig::DEMO.size, 24).unwrap(),
        )
        .unwrap();
        hash_floats(&mut hash, &mesh.positions);
        hash_floats(&mut hash, &mesh.normals);
        hash_floats(&mut hash, &mesh.colors);
        fnv1a(&mut hash, &mesh.materials);
        for index in &mesh.indices {
            fnv1a(&mut hash, &index.to_le_bytes());
        }
    }
    assert_eq!(hash, 0xa71b_26f1_02d6_ac3d, "valley detail output changed");
}
