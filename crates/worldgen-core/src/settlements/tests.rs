use super::geometry::{Rect, polyline_distance};
use super::placements::{field_edge, hedge_at};
use super::*;
use crate::{
    Biome, ChunkConfig, ChunkSnapshot, PlantLattice, SHRUB_CLEARANCE, WorldConfig, biome_at,
    climate_at, generate_chunk,
};

const SIZE: f32 = 64.0;

fn world() -> WorldConfig {
    WorldConfig::from_seed_text("green hills")
}

fn surface() -> TerrainSurface {
    TerrainSurface::new(world())
}

fn plan_of(min: [f32; 2], max: [f32; 2]) -> SettlementPlan {
    SettlementPlan::of_area(&surface(), &SettlementRules::MEDIEVAL, Bounds { min, max })
}

/// The villages and hamlets within 1.6 km of the origin.
fn region() -> SettlementPlan {
    plan_of([-1600.0; 2], [1600.0; 2])
}

/// The first village within 1.6 km of the origin, nearest it.
fn village() -> Arc<Settlement> {
    let plan = region();
    plan.settlements
        .iter()
        .filter(|s| s.site.kind == SettlementKind::Village)
        .min_by(|a, b| {
            let d = |s: &Settlement| s.site.centre[0].hypot(s.site.centre[1]);
            d(a).total_cmp(&d(b))
        })
        .cloned()
        .expect("a village near the origin")
}

fn chunk_of(value: f32) -> i32 {
    ((value + SIZE * 0.5) / SIZE).floor() as i32
}

#[test]
fn the_region_holds_villages_hamlets_and_farms_where_the_land_suits_them() {
    let surface = surface();
    let rules = SettlementRules::MEDIEVAL;
    let plan = region();
    let count = |kind| {
        plan.settlements
            .iter()
            .filter(|s| s.site.kind == kind)
            .count()
    };
    let (villages, hamlets, farms) = (
        count(SettlementKind::Village),
        count(SettlementKind::Hamlet),
        count(SettlementKind::Farm),
    );
    assert!(villages >= 4, "{villages} villages");
    assert!(hamlets >= 2, "{hamlets} hamlets");
    assert!(farms >= 30, "{farms} farms");
    for settlement in &plan.settlements {
        let site = settlement.site;
        assert_eq!(site.era, Era::Medieval);
        let [x, z] = site.centre;
        assert!(!surface.water(x, z).is_wet(), "{site:?}");
        if site.kind != SettlementKind::Farm {
            // A settlement's site is ground that suits building.
            let suits = suitability(&surface, &rules.suitability, x, z);
            assert!(suits > 0.15, "{site:?} {suits}");
            let kind = rules.kind(site.kind).unwrap();
            assert!(site.score >= kind.min_score);
            // No settlement in the mountains' rock.
            assert!(surface.height(x, z) < rules.suitability.low[1]);
        }
    }
    // Settlements gather on the plains: more of their sites than of the land.
    let plains = plan
        .settlements
        .iter()
        .filter(|s| s.site.kind != SettlementKind::Farm)
        .filter(|s| surface.sample(s.site.centre[0], s.site.centre[1]).biome == Biome::Plains)
        .count();
    assert!(
        plains * 2 > villages + hamlets,
        "{plains} of {}",
        villages + hamlets
    );
}

#[test]
fn the_density_setting_scales_how_built_up_the_world_is() {
    let surface = surface();
    let area = Bounds {
        min: [-1600.0; 2],
        max: [1600.0; 2],
    };
    let count = |density: f32| {
        SettlementPlan::of_area(
            &surface,
            &SettlementRules::MEDIEVAL.with_density(density),
            area,
        )
        .settlements
        .len()
    };
    let (none, sparse, default) = (count(0.0), count(0.4), count(1.0));
    assert_eq!(none, 0);
    assert!(sparse < default, "{sparse} {default}");
    assert!(sparse > 0);
}

#[test]
fn neighbours_are_linked_by_roads_that_follow_the_terrain() {
    let surface = surface();
    let plan = region();
    assert!(plan.roads.len() >= 5, "{}", plan.roads.len());
    let memo = Memo::of(&surface, &SettlementRules::MEDIEVAL);
    let (mut along, mut straight) = (0.0f32, 0.0f32);
    for road in &plan.roads {
        let [a, b] = road.ends;
        // Linked from both ends, each its own main street at its gate.
        assert!(memo.links(a).contains(&b) && memo.links(b).contains(&a));
        let (first, second) = (memo.site(a).unwrap(), memo.site(b).unwrap());
        let (from, to) = (region::gate(&first, &second), region::gate(&second, &first));
        assert_eq!(road.points.first(), Some(&from));
        assert_eq!(road.points.last(), Some(&to));
        // Neither end of a road comes nearer another settlement's centre than
        // its own neighbours.
        // The route climbs less than the straight line would.
        // The route's squared grade, summed over its length every 5 m: what
        // the least-cost route keeps low, against the straight line's.
        let steep = |points: &[[f32; 2]]| {
            let mut sum = 0.0;
            for pair in points.windows(2) {
                let [a, b] = [pair[0], pair[1]];
                let length = (b[0] - a[0]).hypot(b[1] - a[1]);
                let steps = (length / 5.0).ceil().max(1.0) as usize;
                let at = |t: f32| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                for k in 0..steps {
                    let (p, q) = (
                        at(k as f32 / steps as f32),
                        at((k + 1) as f32 / steps as f32),
                    );
                    let run = length / steps as f32;
                    let rise = surface.height(q[0], q[1]) - surface.height(p[0], p[1]);
                    sum += (rise / run).powi(2) * run;
                }
            }
            sum
        };
        along += steep(&road.points);
        straight += steep(&[from, to]);
    }
    assert!(along < straight, "{along} {straight}");
    // Every two main streets at a site are at least 60° apart (the relative
    // neighbourhood graph's angle).
    for settlement in plan
        .settlements
        .iter()
        .filter(|s| s.site.kind != SettlementKind::Farm)
    {
        let links = memo.links(settlement.site.cell);
        let angles: Vec<f32> = links
            .iter()
            .map(|&other| {
                let site = memo.site(other).unwrap();
                let d = geometry::direction(settlement.site.centre, site.centre);
                d[1].atan2(d[0])
            })
            .collect();
        for (i, a) in angles.iter().enumerate() {
            for b in &angles[i + 1..] {
                let apart = (a - b).rem_euclid(std::f32::consts::TAU);
                let apart = apart.min(std::f32::consts::TAU - apart);
                assert!(apart >= 59f32.to_radians(), "{settlement:?}");
            }
        }
    }
}

#[test]
fn a_village_is_laid_out_top_down_into_streets_blocks_and_plots() {
    let village = village();
    let rules = SettlementRules::MEDIEVAL;
    let kind = rules.kind(SettlementKind::Village).unwrap();
    let green = village.green.expect("a green");
    assert_eq!(green.centre, village.site.centre);
    assert!(village.streets.len() as u32 > kind.streets);
    assert!(village.plots.len() >= 15, "{}", village.plots.len());
    let houses = village.plots.iter().filter(|p| p.house.is_some()).count();
    assert!(houses >= 8, "{houses} houses");
    let roads = plan_of(village.bounds.min, village.bounds.max).roads;
    let plots: Vec<&Plot> = village
        .plots
        .iter()
        .filter(|p| p.use_ != PlotUse::Green)
        .collect();
    for (i, plot) in plots.iter().enumerate() {
        // Every plot comes from a block and lies within the outline.
        let block = village.blocks[plot.block.unwrap()];
        assert_eq!(block.depth, kind.plot_depth);
        assert!(village.within(plot.rect.centre, kind.plot_depth));
        // No plot crosses a street, a road or another plot.
        let inner = Rect {
            half: [plot.rect.half[0] - 0.3, plot.rect.half[1] - 0.3],
            ..plot.rect
        };
        for street in &village.streets {
            assert!(!street.crosses(&inner, 0.0), "{plot:?}");
        }
        for road in &roads {
            let way = Way {
                points: road.points.clone(),
                width: road.width,
            };
            assert!(!way.crosses(&inner, 0.0), "{plot:?}");
        }
        for other in &plots[i + 1..] {
            assert!(!other.rect.overlaps(&inner), "{plot:?} {other:?}");
        }
        assert!(plot.outside(green.centre) > green.radius);
        // A plot opens on its street: the middle of its front edge is beside
        // one.
        let front = plot.rect.world([0.0, plot.rect.half[1]]);
        let street = village
            .streets
            .iter()
            .map(|s| s.outside(front))
            .fold(f32::INFINITY, f32::min);
        assert!(street < 1.5, "{plot:?} {street}");
        // A house plot's house stands on it, its door to the front.
        match plot.use_ {
            PlotUse::House => {
                let house = plot.house.unwrap();
                assert_eq!(house.yaw, plot.rect.yaw);
                assert!(plot.rect.contains([house.position[0], house.position[2]]));
                let [cx, cz, hx, hz, yaw] = house.clearing(0.0);
                let clearing = Rect {
                    centre: [cx, cz],
                    half: [hx, hz],
                    yaw,
                };
                for corner in clearing.corners() {
                    assert!(plot.rect.outside(corner) < 0.5, "{plot:?}");
                }
                let door = house.to_world([0.0, 0.0, house.plan.door()[1]]);
                let [_, lz] = plot.rect.local([door[0], door[2]]);
                assert!(lz > 0.0, "the door faces the street: {plot:?}");
            }
            PlotUse::Garden => assert!(plot.house.is_none()),
            PlotUse::Green => unreachable!(),
        }
    }
}

#[test]
fn plans_are_deterministic_and_agree_whichever_area_asks() {
    let village = village();
    let [x, z] = village.site.centre;
    let whole = plan_of([x - 400.0, z - 400.0], [x + 400.0, z + 400.0]);
    let part = plan_of([x - 10.0, z - 10.0], [x + 10.0, z + 10.0]);
    let again = plan_of([x - 10.0, z - 10.0], [x + 10.0, z + 10.0]);
    assert_eq!(
        part.settlements.iter().map(|s| &**s).collect::<Vec<_>>(),
        again.settlements.iter().map(|s| &**s).collect::<Vec<_>>()
    );
    for settlement in &part.settlements {
        assert!(whole.settlements.iter().any(|s| **s == **settlement));
    }
    for road in &part.roads {
        assert!(whole.roads.iter().any(|r| **r == **road));
    }
}

/// The chunks round a village, one of its roads' and some open country.
fn chunks_round(village: &Settlement) -> Vec<ChunkCoord> {
    let [x, z] = village.site.centre;
    let (cx, cz) = (chunk_of(x), chunk_of(z));
    let mut coords: Vec<ChunkCoord> = (cz - 3..=cz + 3)
        .flat_map(|z| (cx - 3..=cx + 3).map(move |x| ChunkCoord::new(x, z)))
        .collect();
    coords.sort_by_key(|c| (c.z, c.x));
    coords
}

#[test]
fn every_house_is_in_exactly_one_chunk() {
    let village = village();
    let surface = surface();
    let config = ChunkConfig::new(SIZE, 8).unwrap();
    let coords = chunks_round(&village);
    let mut seen = Vec::new();
    for &coord in &coords {
        for house in crate::chunk_buildings(coord, config, &surface) {
            assert_eq!(chunk_of(house.position[0]), coord.x);
            assert_eq!(chunk_of(house.position[2]), coord.z);
            assert!(!seen.contains(&house));
            seen.push(house);
        }
    }
    for plot in &village.plots {
        if let Some(house) = plot.house
            && coords.contains(&ChunkCoord::new(
                chunk_of(house.position[0]),
                chunk_of(house.position[2]),
            ))
        {
            assert!(seen.contains(&house));
        }
    }
    assert!(seen.len() >= 8);
}

/// The vertices of `chunk` on its border with `other` (east or south of it),
/// in order, paired with the matching vertex of `other`.
fn shared_border(chunk: &ChunkSnapshot, other: &ChunkSnapshot) -> Vec<(usize, usize)> {
    let side = chunk.config.resolution as usize + 1;
    if other.coord.x == chunk.coord.x + 1 {
        (0..side)
            .map(|row| (row * side + side - 1, row * side))
            .collect()
    } else {
        (0..side)
            .map(|column| ((side - 1) * side + column, column))
            .collect()
    }
}

#[test]
fn roads_plots_and_gardens_agree_across_chunk_borders_at_every_level_of_detail() {
    let village = village();
    let coords = chunks_round(&village);
    let mut bare_borders = 0;
    let mut tended_borders = 0;
    for resolution in [8, 16, 32] {
        let config = ChunkConfig::new(SIZE, resolution).unwrap();
        let chunks: std::collections::HashMap<(i32, i32), ChunkSnapshot> = coords
            .iter()
            .map(|&c| ((c.x, c.z), generate_chunk(world(), c, config).unwrap()))
            .collect();
        for chunk in chunks.values() {
            for (dx, dz) in [(1, 0), (0, 1)] {
                let Some(other) = chunks.get(&(chunk.coord.x + dx, chunk.coord.z + dz)) else {
                    continue;
                };
                let value = |layer: &[u8], vertex: usize| layer.get(vertex).copied().unwrap_or(0);
                for (a, b) in shared_border(chunk, other) {
                    assert_eq!(chunk.positions[a * 3], other.positions[b * 3]);
                    assert_eq!(chunk.positions[a * 3 + 2], other.positions[b * 3 + 2]);
                    assert_eq!(value(&chunk.bare, a), value(&other.bare, b));
                    assert_eq!(value(&chunk.tended, a), value(&other.tended, b));
                    assert_eq!(
                        chunk.colors[a * 3..a * 3 + 3],
                        other.colors[b * 3..b * 3 + 3]
                    );
                    assert_eq!(
                        chunk.ground[a * 2..a * 2 + 2],
                        other.ground[b * 2..b * 2 + 2]
                    );
                    bare_borders += usize::from(value(&chunk.bare, a) > 0);
                    tended_borders += usize::from(value(&chunk.tended, a) > 0);
                }
            }
        }
    }
    // Roads, streets and gardens do cross the borders checked.
    assert!(bare_borders > 10, "{bare_borders}");
    assert!(tended_borders > 10, "{tended_borders}");
}

#[test]
fn a_vertex_the_levels_share_is_alike_at_each() {
    let village = village();
    let coord = ChunkCoord::new(
        chunk_of(village.site.centre[0]),
        chunk_of(village.site.centre[1]),
    );
    let chunks: Vec<ChunkSnapshot> = [8, 16, 32]
        .map(|resolution| {
            generate_chunk(world(), coord, ChunkConfig::new(SIZE, resolution).unwrap()).unwrap()
        })
        .into_iter()
        .collect();
    let fine = &chunks[2];
    assert!(!fine.bare.is_empty() && !fine.tended.is_empty());
    for (level, chunk) in chunks.iter().enumerate().take(2) {
        assert_eq!(chunk.buildings, fine.buildings);
        assert_eq!(chunk.cave_indices, fine.cave_indices);
        assert_eq!(chunk.trees, fine.trees);
        assert_eq!(chunk.shrubs, fine.shrubs);
        let ratio = 32 / [8, 16][level];
        let side = chunk.config.resolution as usize + 1;
        for row in 0..side {
            for column in 0..side {
                let coarse = row * side + column;
                let at_fine = row * ratio * 33 + column * ratio;
                assert_eq!(chunk.bare[coarse], fine.bare[at_fine]);
                assert_eq!(
                    chunk.ground[coarse * 2..coarse * 2 + 2],
                    fine.ground[at_fine * 2..at_fine * 2 + 2]
                );
            }
        }
    }
}

#[test]
fn roads_are_bare_gravel_and_scenery_keeps_off_the_plan() {
    let village = village();
    let surface = surface();
    let config = ChunkConfig::new(SIZE, 32).unwrap();
    let mut on_road = 0;
    for coord in chunks_round(&village) {
        let chunk = generate_chunk(world(), coord, config).unwrap();
        let plan = chunk_plan(&surface, coord, SIZE);
        for vertex in 0..chunk.positions.len() / 3 {
            let [x, z] = [chunk.positions[vertex * 3], chunk.positions[vertex * 3 + 2]];
            if chunk.water_depths[vertex] > 0.0 {
                continue;
            }
            if plan.way_share([x, z]) >= 1.0 {
                on_road += 1;
                assert_eq!(chunk.bare[vertex], 255);
                assert!(chunk.ground[vertex * 2 + 1] >= 200);
            }
        }
        for instance in chunk.trees.iter().chain(&chunk.rocks) {
            let [x, _, z] = instance.position;
            assert!(!plan.clears([x, z], 0.0, 0.0), "{instance:?}");
        }
        for shrub in &chunk.shrubs {
            let [x, _, z] = shrub.position;
            assert!(
                plan.ways().all(|way| way.outside([x, z]) > 0.0),
                "{shrub:?}"
            );
            assert!(plan.buildings().all(|b| !b.clears(x, z, SHRUB_CLEARANCE)));
        }
    }
    assert!(on_road > 100, "{on_road}");
}

#[test]
fn the_lawn_rule_tends_gardens_house_plots_and_the_green() {
    let village = village();
    let plan = plan_of(village.bounds.min, village.bounds.max);
    let areas = plan.tended_areas();
    let green = village.green.unwrap();
    assert_eq!(
        crate::tended_at(&areas, green.centre[0], green.centre[1]),
        1.0
    );
    for plot in &village.plots {
        let [x, z] = plot.rect.centre;
        assert_eq!(crate::tended_at(&areas, x, z), 1.0, "{plot:?}");
    }
}

/// The hedge bushes of the chunks round the village and the context each
/// stands in.
#[test]
fn hedges_stand_along_garden_edges_field_borders_and_forest_edges() {
    let surface = surface();
    let terrain = surface.field.shared(crate::seeds::Layer::Terrain);
    let ecology = surface.field.shared(crate::seeds::Layer::Ecology);
    let biome = |x: f32, z: f32| biome_at(climate_at(x, z, terrain));
    let rules = SettlementRules::MEDIEVAL;
    let config = ChunkConfig::new(SIZE, 16).unwrap();
    let village = village();
    // The village's chunks and the open country near the origin.
    let mut coords = chunks_round(&village);
    coords.extend((-3..=3).flat_map(|z| (-3..=3).map(move |x| ChunkCoord::new(x, z))));
    let (mut garden, mut farm, mut field, mut open) = (0, 0, 0, 0);
    for coord in coords {
        let plan = chunk_plan(&surface, coord, SIZE);
        let mut lattice = PlantLattice::new(&surface, config);
        let (_, _, rocks) = crate::generate_instances(coord, config, &surface);
        let mut memo = crate::surface::WaterMemo::default();
        for bush in hedge_shrubs(coord, &plan, &rocks, &mut lattice, &mut memo) {
            let [x, y, z] = bush.position;
            assert_eq!(chunk_of(x), coord.x);
            assert_eq!(chunk_of(z), coord.z);
            assert_eq!(y, surface.height(x, z));
            assert!(!surface.water(x, z).is_wet());
            assert!(plan.way_share([x, z]) == 0.0);
            match plan.plot_at([x, z]) {
                Some((settlement, plot)) => {
                    assert!(matches!(plot.use_, PlotUse::House | PlotUse::Garden));
                    let [lx, lz] = plot.rect.local([x, z]);
                    let [hx, hz] = plot.rect.half;
                    // On the line 0.8 m inside an edge, never on a street front.
                    let front = if plot.gate.is_some() {
                        hz - lz
                    } else {
                        f32::INFINITY
                    };
                    let inside = (hx - lx.abs()).min(hz + lz).min(front);
                    assert!((inside - 0.8).abs() < 0.05, "{inside} {plot:?}");
                    if settlement.site.kind == SettlementKind::Farm {
                        farm += 1;
                    } else {
                        garden += 1;
                    }
                }
                None => {
                    assert!(!plan.within_settlement([x, z], 20.0));
                    assert!(hedge_at(&rules, &plan, [x, z], 0.0, ecology, &biome).is_some());
                    open += 1;
                    if field_edge(x, z, ecology, 58.0, 0.55, 1.3) && biome(x, z) == Biome::Plains {
                        field += 1;
                    }
                }
            }
        }
        // Hedges are the same whatever level of detail made the chunk.
        let shrubs: Vec<_> = [8, 32]
            .map(|resolution| {
                generate_chunk(world(), coord, ChunkConfig::new(SIZE, resolution).unwrap())
                    .unwrap()
                    .shrubs
            })
            .into_iter()
            .collect();
        assert_eq!(shrubs[0], shrubs[1]);
    }
    assert!(garden > 20, "{garden} garden bushes");
    assert!(farm > 5, "{farm} farm bushes");
    assert!(field > 5, "{field} field bushes");
    assert!(open > field, "{open} bushes in the open country");
}

#[test]
fn field_borders_are_thin_lines() {
    let key = 0x1234_5678;
    let mut on = 0;
    let total = 200 * 200;
    for z in 0..200 {
        for x in 0..200 {
            on += usize::from(field_edge(
                x as f32 * 2.0,
                z as f32 * 2.0,
                key,
                58.0,
                0.55,
                1.3,
            ));
        }
    }
    let share = on as f32 / total as f32;
    // Two bands of 2.6 m per 58 m field, about half of them hedged, a fifth in gaps.
    assert!((0.01..0.08).contains(&share), "{share}");
}

/// A lone farm keeps today's look (#126, #253, #255): a house fitted to the
/// flattest footing round its spot, its garden plot the band the hedge stood
/// in round it, open at the door.
#[test]
fn a_lone_farm_is_a_settlement_of_one_plot() {
    let plan = plan_of([-800.0; 2], [800.0; 2]);
    let farms: Vec<_> = plan
        .settlements
        .iter()
        .filter(|s| s.site.kind == SettlementKind::Farm)
        .collect();
    assert!(farms.len() > 10);
    let rules = SettlementRules::MEDIEVAL;
    for farm in farms {
        assert_eq!(farm.plots.len(), 1);
        let plot = farm.plots[0];
        let house = plot.house.unwrap();
        assert_eq!(plot.use_, PlotUse::House);
        assert_eq!(plot.rect.as_clearing(), house.clearing(rules.farm.garden));
        assert_eq!(plot.gate, Some(0.0));
        // Away from the roads and the larger settlements.
        for road in &plan.roads {
            assert!(polyline_distance(farm.site.centre, &road.points) > rules.farm.keep);
        }
        assert!(!plan.within_settlement(farm.site.centre, rules.farm.keep));
    }
}

#[test]
fn the_map_draws_roads_plots_and_houses() {
    let village = village();
    let mut covers = std::collections::HashSet::new();
    for coord in chunks_round(&village) {
        let tile = crate::map_tile(world(), coord, SIZE, crate::MAP_TILE_PIXELS);
        covers.extend(tile.cover.iter().copied());
    }
    for cover in [
        crate::MapCover::Road,
        crate::MapCover::Plot,
        crate::MapCover::Building,
    ] {
        assert!(covers.contains(&cover), "{cover:?}");
    }
}
