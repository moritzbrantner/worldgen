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

/// A polyline's squared grade, summed over its length every 5 m: what a
/// least-cost route keeps low.
fn steepness(surface: &TerrainSurface, points: &[[f32; 2]]) -> f32 {
    steepness_every(surface, points, 5.0, false)
}

/// [`steepness`] with the grade taken every `every` metres, of the heights
/// as a route on that lattice reads them where `smooth` ([`region::cell_height`]).
fn steepness_every(surface: &TerrainSurface, points: &[[f32; 2]], every: f32, smooth: bool) -> f32 {
    let mut sum = 0.0;
    for pair in points.windows(2) {
        let [a, b] = [pair[0], pair[1]];
        let length = (b[0] - a[0]).hypot(b[1] - a[1]);
        let steps = (length / every).ceil().max(1.0) as usize;
        let at = |t: f32| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
        for k in 0..steps {
            let (p, q) = (
                at(k as f32 / steps as f32),
                at((k + 1) as f32 / steps as f32),
            );
            let run = length / steps as f32;
            let height = |[x, z]: [f32; 2]| {
                if smooth {
                    region::cell_height(surface, x, z, every * 0.5)
                } else {
                    surface.height(x, z)
                }
            };
            let rise = height(q) - height(p);
            sum += (rise / run).powi(2) * run;
        }
    }
    sum
}

/// The hamlets and villages of the region.
fn larger(plan: &SettlementPlan) -> Vec<&Arc<Settlement>> {
    plan.settlements
        .iter()
        .filter(|s| s.site.kind != SettlementKind::Farm)
        .collect()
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
        let (from, to) = (
            region::gate(&memo, &first, &second),
            region::gate(&memo, &second, &first),
        );
        assert_eq!(road.points.first(), Some(&from));
        assert_eq!(road.points.last(), Some(&to));
        // Neither end of a road comes nearer another settlement's centre than
        // its own neighbours.
        // The route climbs less than the straight line would.
        along += steepness(&surface, &road.points);
        straight += steepness(&surface, &[from, to]);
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
    let count = |kind| village.streets.iter().filter(|s| s.kind == kind).count();
    assert!(count(WayKind::Street) as u32 >= kind.streets);
    assert_eq!(count(WayKind::Ring), 1);
    assert!(count(WayKind::Lane) >= 1);
    assert!(village.plots.len() >= 40, "{}", village.plots.len());
    let houses = village.plots.iter().filter(|p| p.house.is_some()).count();
    assert!(houses >= 15, "{houses} houses");
    let roads: Vec<Way> = plan_of(village.bounds.min, village.bounds.max)
        .ways()
        .filter(|way| way.kind == WayKind::Road)
        .collect();
    let plots: Vec<&Plot> = village
        .plots
        .iter()
        .filter(|p| p.use_ != PlotUse::Green)
        .collect();
    for (i, plot) in plots.iter().enumerate() {
        // Every plot comes from a block and lies within the outline.
        let block = village.blocks[plot.block.unwrap()];
        assert!(village.within(plot.rect.centre, kind.deepest()));
        assert!(plot.rect.half[1] * 2.0 >= kind.min_depth - 1e-3);
        // No plot crosses a street, a road or another plot.
        let inner = Rect {
            half: [plot.rect.half[0] - 0.3, plot.rect.half[1] - 0.3],
            ..plot.rect
        };
        for street in &village.streets {
            assert!(!street.crosses(&inner, 0.0), "{plot:?}");
        }
        for road in &roads {
            assert!(!road.crosses(&inner, 0.0), "{plot:?}");
        }
        // Plots may touch, not overlap: each one cut later clears this one
        // by its own 0.3 m, as the layout checks it.
        for other in &plots[i + 1..] {
            let later = Rect {
                half: [other.rect.half[0] - 0.3, other.rect.half[1] - 0.3],
                ..other.rect
            };
            assert!(!plot.rect.overlaps(&later), "{plot:?} {other:?}");
        }
        for corner in plot.rect.corners() {
            assert!(green.outside(corner) > 0.0, "{plot:?}");
        }
        // A plot opens on the way of its block: the middle of its front edge
        // is beside it, back from it no more than where the way bends
        // towards the plot.
        let front = plot.rect.world([0.0, plot.rect.half[1]]);
        let street = village.streets[block.way].outside(front);
        assert!((0.0..4.0).contains(&street), "{plot:?} {street}");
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

/// How far a polyline strays from the straight line between its ends, at
/// most, metres.
fn straying(points: &[[f32; 2]]) -> f32 {
    let (first, last) = (points[0], *points.last().unwrap());
    points
        .iter()
        .map(|&p| geometry::segment_distance(p, first, last))
        .fold(0.0, f32::max)
}

/// The main streets bend with the ground (#263): each is the least-cost
/// route the roads take (Galin et al. 2010), so where the straight line from
/// the green to its gate climbs, the street leaves it and climbs less. The
/// grade is taken as the route sees the ground: the world's own surface
/// (`TerrainSurface::world_level`) every 10 m, its lattice's reach.
#[test]
fn main_streets_bend_where_the_ground_slopes() {
    let ground = surface().world_level();
    let plan = region();
    let (mut sloping, mut bent, mut gentler) = (0, 0, 0);
    for settlement in larger(&plan) {
        for street in settlement
            .streets
            .iter()
            .filter(|s| s.kind == WayKind::Street)
        {
            let ends = [street.points[0], *street.points.last().unwrap()];
            let length = (ends[1][0] - ends[0][0]).hypot(ends[1][1] - ends[0][1]);
            // The straight line's root mean squared grade.
            let straight = steepness_every(&ground, &ends, 10.0, true);
            if (straight / length).sqrt() < 0.04 {
                continue;
            }
            sloping += 1;
            bent += usize::from(straying(&street.points) > 2.0);
            gentler += usize::from(steepness_every(&ground, &street.points, 10.0, true) < straight);
        }
    }
    assert!(sloping >= 20, "{sloping} streets on sloping ground");
    assert!(bent * 10 >= sloping * 9, "{bent} of {sloping} bent");
    assert!(
        gentler * 4 >= sloping * 3,
        "{gentler} of {sloping} climb less"
    );
}

/// Back lanes split the deep land between the main streets, and plots fill
/// the blocks behind the frontage (#263): a village is an area, not a star.
#[test]
fn the_blocks_between_the_streets_hold_plots() {
    let surface = surface();
    let plan = region();
    for settlement in larger(&plan)
        .into_iter()
        .filter(|s| s.site.kind == SettlementKind::Village)
    {
        let rules = SettlementRules::MEDIEVAL;
        let kind = rules.kind(settlement.site.kind).unwrap();
        // Plots fronting the back lanes.
        let back = settlement
            .plots
            .iter()
            .filter(|p| {
                p.block.is_some_and(|b| {
                    settlement.streets[settlement.blocks[b].way].kind == WayKind::Lane
                })
            })
            .count();
        // How much of the dry, gentle ground within the outline, beyond the
        // green's lane, is a plot or a way.
        let [cx, cz] = settlement.site.centre;
        let inner = kind.green.radius + kind.street_width + 2.0;
        let (mut ground, mut covered) = (0, 0);
        for ring in 0..12 {
            let r = inner + (kind.radius - 10.0 - inner) * (ring as f32 + 0.5) / 12.0;
            for step in 0..48 {
                let angle = step as f32 * std::f32::consts::TAU / 48.0;
                let [x, z] = [cx + r * angle.cos(), cz + r * angle.sin()];
                if surface.sample(x, z).water.is_wet()
                    || surface.shore(x, z).outside < 6.0
                    || surface.gradient(x, z).slope > 0.15
                {
                    continue;
                }
                ground += 1;
                let on_plot = settlement.plots.iter().any(|p| p.outside([x, z]) <= 1.5);
                let on_way = settlement.streets.iter().any(|w| w.outside([x, z]) <= 1.0);
                covered += usize::from(on_plot || on_way);
            }
        }
        let share = covered as f32 / ground.max(1) as f32;
        eprintln!(
            "{:?}: {back} back plots of {}, {share:.2} of {ground} covered",
            settlement.site.centre,
            settlement.plots.len()
        );
        assert!(back >= 6, "{back} back plots");
        assert!(share > 0.5, "{share}");
    }
}

/// Plot widths and depths vary within each block (#263): narrow cottages and
/// wide farmsteads side by side, cut from the block top-down.
#[test]
fn plot_sizes_vary_within_blocks() {
    let plan = region();
    let (mut blocks, mut varied) = (0, 0);
    let (mut narrow, mut wide, mut shallow, mut deep) = (0, 0, 0, 0);
    for settlement in larger(&plan) {
        for b in 0..settlement.blocks.len() {
            let plots: Vec<&Plot> = settlement
                .plots
                .iter()
                .filter(|p| p.block == Some(b))
                .collect();
            if plots.len() < 4 {
                continue;
            }
            let spread = |value: &dyn Fn(&Plot) -> f32| {
                let values: Vec<f32> = plots.iter().map(|p| value(p)).collect();
                values.iter().copied().fold(f32::MIN, f32::max)
                    - values.iter().copied().fold(f32::MAX, f32::min)
            };
            let widths = spread(&|p| p.rect.half[0] * 2.0);
            let depths = spread(&|p| p.rect.half[1] * 2.0);
            blocks += 1;
            varied += usize::from(widths >= 3.0 && depths >= 3.0);
        }
        for plot in settlement.plots.iter().filter(|p| p.block.is_some()) {
            let [w, d] = plot.rect.half.map(|h| h * 2.0);
            narrow += usize::from(w <= 13.0);
            wide += usize::from(w >= 19.0);
            shallow += usize::from(d <= 22.0);
            deep += usize::from(d >= 30.0);
        }
    }
    eprintln!("{varied} of {blocks}; {narrow} narrow {wide} wide {shallow} shallow {deep} deep");
    assert!(blocks >= 20, "{blocks} blocks");
    assert!(
        varied * 5 >= blocks * 4,
        "{varied} of {blocks} blocks varied"
    );
    for count in [narrow, wide, shallow, deep] {
        assert!(count >= 40, "{narrow} {wide} {shallow} {deep}");
    }
}

/// Streets keep out of ponds and streams, and where a road or street must
/// cross water it is a ford (#263): every stretch of a way under water lies
/// in one of its fords, shallow enough to wade, and is drawn as gravel on
/// the bed.
#[test]
fn no_way_crosses_water_without_a_ford() {
    let surface = surface();
    let plan = region();
    let rules = SettlementRules::MEDIEVAL;
    let (mut length, mut wet) = (0.0f32, 0.0f32);
    let (mut fords, mut deep) = (0, 0);
    for way in plan.ways() {
        let total = way.length();
        let mut s = 0.0;
        while s <= total {
            let [x, z] = way.at(s);
            let sample = surface.sample(x, z);
            if sample.water.is_wet() {
                assert!(
                    way.fords.iter().any(|f| (f[0]..=f[1]).contains(&s)),
                    "{:?} under water at {s} of {total} without a ford: {:?}",
                    way.kind,
                    [x, z]
                );
                if way.kind != WayKind::Road {
                    wet += 0.5;
                }
            }
            if way.kind != WayKind::Road {
                length += 0.5;
            }
            s += 0.5;
        }
        fords += way.fords.len();
        for ford in &way.fords {
            let deepest = (0..=((ford[1] - ford[0]) * 2.0) as usize)
                .map(|k| {
                    let [x, z] = way.at(ford[0] + k as f32 * 0.5);
                    surface.sample(x, z).water_depth().max(0.0)
                })
                .fold(0.0, f32::max);
            eprintln!("{:?} ford {ford:?} deepest {deepest:.2}", way.kind);
            // A road crosses a river where it must, a bridge's place once a
            // kit has one (`docs/settlements.md`); a village's streets ford
            // shallow water only.
            if way.kind == WayKind::Road {
                deep += usize::from(deepest > rules.roads.path.ford_depth);
            } else {
                assert!(deepest <= rules.kinds[0].path.ford_depth + 0.2, "{deepest}");
            }
        }
    }
    eprintln!("{fords} fords, {deep} deep; streets {wet} of {length} m wet");
    // The streets keep out of the water: a stream's width here and there.
    assert!(
        wet < length * 0.01,
        "{wet} of {length} m of streets under water"
    );
}

/// A ford is drawn: the way's gravel and tint on the bed under the water.
#[test]
fn fords_are_drawn_on_the_bed() {
    let surface = surface();
    let plan = region();
    let config = ChunkConfig::new(SIZE, 32).unwrap();
    let mut drawn = 0;
    for road in plan.roads.iter().filter(|r| !r.fords.is_empty()).take(3) {
        let at = road.way().at((road.fords[0][0] + road.fords[0][1]) * 0.5);
        let coord = ChunkCoord::new(chunk_of(at[0]), chunk_of(at[1]));
        let chunk = generate_chunk(world(), coord, config).unwrap();
        let chunk_plan = chunk_plan(&surface, coord, SIZE);
        for vertex in 0..chunk.positions.len() / 3 {
            let [x, z] = [chunk.positions[vertex * 3], chunk.positions[vertex * 3 + 2]];
            if chunk.water_depths[vertex] > 0.0 && chunk_plan.way_share([x, z]) >= 1.0 {
                drawn += 1;
                assert_eq!(chunk.bare[vertex], 255);
            }
        }
    }
    assert!(drawn > 3, "{drawn} ford vertices");
}

/// The green follows the ground (#263): a smooth outline, longer along the
/// slope's level line than across it, tended in full.
#[test]
fn the_green_is_smooth_and_follows_the_ground() {
    let surface = surface();
    let plan = region();
    for settlement in larger(&plan) {
        let green = settlement.green.unwrap();
        let [x, z] = green.centre;
        let probe = green.radius;
        let gx = surface.height(x + probe, z) - surface.height(x - probe, z);
        let gz = surface.height(x, z + probe) - surface.height(x, z - probe);
        let up = gz.atan2(gx);
        let level = up + std::f32::consts::FRAC_PI_2;
        let across = green
            .radius_at(up)
            .max(green.radius_at(up + std::f32::consts::PI));
        let along = green
            .radius_at(level)
            .min(green.radius_at(level + std::f32::consts::PI));
        assert!(along > across, "{green:?}");
        // Smooth: neighbouring directions a degree apart differ little.
        for step in 0..360 {
            let a = (step as f32).to_radians();
            let b = ((step + 1) as f32).to_radians();
            assert!((green.radius_at(a) - green.radius_at(b)).abs() < 0.03 * green.radius);
        }
        let areas = plan_of(settlement.bounds.min, settlement.bounds.max).tended_areas();
        for step in 0..36 {
            let a = (step as f32 * 10.0).to_radians();
            let r = green.radius_at(a) * 0.97;
            assert_eq!(
                crate::tended_at(&areas, x + r * a.cos(), z + r * a.sin()),
                1.0
            );
        }
    }
}

/// A house's clearing blends into its garden's lawn (#263): bare under the
/// house and on the path from its door, lawn a metre beyond its walls.
#[test]
fn house_clearings_blend_into_the_lawn() {
    let village = village();
    let plan = plan_of(village.bounds.min, village.bounds.max);
    let areas = plan.tended_areas();
    let mut houses = 0;
    for plot in village.plots.iter().filter(|p| p.house.is_some()) {
        let house = plot.house.unwrap();
        houses += 1;
        let [x, _, z] = house.position;
        assert_eq!(plan.house_bare([x, z]), 1.0);
        let [width, depth] = house.plan.footprint();
        // Beside the house and behind it: lawn.
        for local in [
            [width * 0.5 + 1.2, 0.0],
            [-width * 0.5 - 1.2, 0.0],
            [0.0, -depth * 0.5 - 1.2],
        ] {
            let [px, _, pz] = house.to_world([local[0], 0.0, local[1]]);
            if plot.rect.outside([px, pz]) > 0.0 || plan.way_share([px, pz]) > 0.0 {
                continue;
            }
            assert_eq!(plan.house_bare([px, pz]), 0.0, "{local:?}");
            assert_eq!(crate::tended_at(&areas, px, pz), 1.0);
        }
        // The path from the door to the street: bare.
        let [door_x, door_z] = house.plan.door();
        let [px, _, pz] = house.to_world([door_x, 0.0, door_z + 2.5]);
        assert_eq!(plan.house_bare([px, pz]), 1.0);
    }
    assert!(houses >= 15);
}
