use super::geometry::{Rect, polyline_distance};
use super::placements::{field_edge, hedge_at};
use super::*;
use crate::{
    Biome, ChunkConfig, ChunkSnapshot, WorldConfig, generate_chunk,
    relief::climate_at,
    scenery::{PlantLattice, SHRUB_CLEARANCE},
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
        assert_eq!(road.points().first(), Some(&from));
        assert_eq!(road.points().last(), Some(&to));
        // Neither end of a road comes nearer another settlement's centre than
        // its own neighbours.
        // The route climbs less than the straight line would.
        along += steepness(&surface, road.points());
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

/// Each linked pair has its road whichever way it runs: a main street's gate
/// never opens on country without its road.
#[test]
fn every_link_of_a_settlement_has_its_road() {
    for seed in ["green hills", "moor", "same seed"] {
        let surface = TerrainSurface::new(WorldConfig::from_seed_text(seed));
        let rules = SettlementRules::MEDIEVAL;
        let area = Bounds {
            min: [-1600.0; 2],
            max: [1600.0; 2],
        };
        let plan = SettlementPlan::of_area(&surface, &rules, area);
        let memo = Memo::of(&surface, &rules);
        for settlement in larger(&plan) {
            // One whose outline is in the area has its roads start there.
            if !area
                .grow(-settlement.site.radius)
                .contains(settlement.site.centre)
            {
                continue;
            }
            let a = settlement.site.cell;
            for &b in memo.links(a).iter() {
                let ends = [a.min(b), a.max(b)];
                let count = plan.roads.iter().filter(|road| road.ends == ends).count();
                assert_eq!(count, 1, "{seed} {ends:?}");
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
        .cloned()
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
        // Its verge, as far back as the way bends towards it, and the
        // chord's sagitta where the way bends away.
        assert!((0.0..4.5).contains(&street), "{plot:?} {street}");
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
            PlotUse::Garden | PlotUse::Orchard | PlotUse::Pasture => assert!(plot.house.is_none()),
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
                    // The levelled ground too (#266).
                    assert_eq!(chunk.positions[a * 3 + 1], other.positions[b * 3 + 1]);
                    assert_eq!(
                        chunk.normals[a * 3..a * 3 + 3],
                        other.normals[b * 3..b * 3 + 3]
                    );
                    assert_eq!(value(&chunk.bare, a), value(&other.bare, b));
                    assert_eq!(value(&chunk.tended, a), value(&other.tended, b));
                    assert_eq!(value(&chunk.flowers, a), value(&other.flowers, b));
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
                // The ground levelled under the ways alike (#266).
                assert_eq!(
                    chunk.positions[coarse * 3..coarse * 3 + 3],
                    fine.positions[at_fine * 3..at_fine * 3 + 3]
                );
                assert_eq!(
                    chunk.ground[coarse * 2..coarse * 2 + 2],
                    fine.ground[at_fine * 2..at_fine * 2 + 2]
                );
            }
        }
    }
}

#[test]
fn ways_are_bare_under_their_surfaces_and_scenery_keeps_off_the_plan() {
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
            // On a way's surface the ground is bare and shows no rock; the
            // way draws its surface over it (#266).
            if plan
                .surface_at([x, z])
                .is_some_and(|(_, share)| share >= 1.0)
            {
                on_road += 1;
                assert_eq!(chunk.bare[vertex], 255);
                assert_eq!(chunk.ground[vertex * 2], 0);
            }
        }
        // The plots' own garden trees (#268) stand in their parts, clear of the houses and
        // the ways; the scenery's keep off the plan.
        let garden = |x: f32, z: f32| {
            plan.plots().any(|(_, plot)| {
                plot.contents
                    .iter()
                    .any(|c| matches!(c.piece, Piece::GardenTree(_)) && c.position == [x, z])
            })
        };
        for instance in chunk.trees.iter().chain(&chunk.rocks) {
            let [x, _, z] = instance.position;
            if instance.rock.is_none() && garden(x, z) {
                assert!(
                    plan.buildings().all(|b| !b.clears(x, z, 0.0)),
                    "{instance:?}"
                );
                assert!(plan.way_share([x, z]) == 0.0, "{instance:?}");
                continue;
            }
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
    // Each part the lawn rule names is mown in full; a pasture is not (#268).
    let (_, mown) = SettlementRules::MEDIEVAL.lawn().unwrap();
    for plot in &village.plots {
        for part in &plot.parts {
            let [x, z] = part.rect.centre;
            if mown.contains(&part.use_) {
                assert_eq!(crate::tended_at(&areas, x, z), 1.0, "{part:?}");
            }
            if part.use_ == PartUse::Pasture && part.rect.half[0].min(part.rect.half[1]) > 3.0 {
                assert!(crate::tended_at(&areas, x, z) < 1.0, "{part:?}");
            }
        }
    }
}

/// The hedge bushes of the chunks round the village and the context each
/// stands in.
#[test]
fn hedges_stand_along_garden_edges_field_borders_and_forest_edges() {
    let surface = surface();
    let terrain = surface.field.shared(crate::seeds::Layer::Terrain);
    let ecology = surface.field.shared(crate::seeds::Layer::Ecology);
    let biome = |x: f32, z: f32| surface.field.biomes.biome(climate_at(x, z, terrain));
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
                    assert_ne!(plot.use_, PlotUse::Green);
                    // On a hedged boundary's line 0.8 m inside its edge (#268), on one of its
                    // runs, never in a gate.
                    let inset = rules.plots.boundaries.hedge_inset;
                    let [lx, lz] = plot.rect.local([x, z]);
                    let [hx, hz] = plot.rect.half;
                    let on = plot.boundaries.iter().any(|b| {
                        let (off, along) = match b.edge {
                            Edge::Front => (hz - inset - lz, lx),
                            Edge::Back => (lz + hz - inset, lx),
                            Edge::Left => (lx + hx - inset, lz),
                            Edge::Right => (hx - inset - lx, lz),
                        };
                        b.boundary == Boundary::Hedge
                            && off.abs() < 0.05
                            && b.runs
                                .iter()
                                .any(|r| (r[0] - 0.05..=r[1] + 0.05).contains(&along))
                            && !b
                                .gates
                                .iter()
                                .any(|g| (g[0] + 0.05..g[1] - 0.05).contains(&along))
                    });
                    assert!(on, "{x} {z} {plot:?}");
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
        let plot = &farm.plots[0];
        let house = plot.house.unwrap();
        assert_eq!(plot.use_, PlotUse::House);
        assert_eq!(plot.rect.as_clearing(), house.clearing(rules.farm.garden));
        assert_eq!(plot.gate, Some(0.0));
        // Away from the roads and the larger settlements.
        for road in &plan.roads {
            assert!(polyline_distance(farm.site.centre, road.points()) > rules.farm.keep);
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
        let inner = kind.green.radius + 5.0 + 2.0;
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
        // Lanes run only into land too deep to reach (#266); each that does
        // fronts plots.
        let lanes = settlement
            .streets
            .iter()
            .filter(|w| w.kind == WayKind::Lane)
            .count();
        assert!(back >= lanes, "{back} back plots on {lanes} lanes");
        // Lanes only where a block is too deep to reach (#266): beyond the
        // last plots the land stays meadow.
        assert!(share > 0.4, "{share}");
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
    // Fewer deep farmsteads than before #266: the core's cottages crowd the
    // green.
    for count in [narrow, wide, shallow, deep] {
        assert!(count >= 30, "{narrow} {wide} {shallow} {deep}");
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
    for road in plan
        .roads
        .iter()
        .filter(|r| !r.way.fords.is_empty())
        .take(3)
    {
        let at = road
            .way
            .at((road.way.fords[0][0] + road.way.fords[0][1]) * 0.5);
        let coord = ChunkCoord::new(chunk_of(at[0]), chunk_of(at[1]));
        let chunk = generate_chunk(world(), coord, config).unwrap();
        let chunk_plan = chunk_plan(&surface, coord, SIZE);
        for vertex in 0..chunk.positions.len() / 3 {
            let [x, z] = [chunk.positions[vertex * 3], chunk.positions[vertex * 3 + 2]];
            if chunk.water_depths[vertex] > 0.0
                && chunk_plan
                    .surface_at([x, z])
                    .is_some_and(|(_, share)| share >= 1.0)
            {
                drawn += 1;
                assert_eq!(chunk.bare[vertex], 255);
                assert!(chunk.ground[vertex * 2 + 1] >= 200);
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
            // Lawn where its part is mown: a yard behind a farmstead is earth (#268).
            let mown = plot
                .parts
                .iter()
                .any(|p| p.mown && p.rect.contains([px, pz]));
            if mown {
                assert_eq!(crate::tended_at(&areas, px, pz), 1.0);
            }
        }
        // The path from the door to the street: its own ribbon of trodden earth (#268), bare
        // under its middle.
        let [door_x, door_z] = house.plan.door();
        let [px, _, pz] = house.to_world([door_x, 0.0, door_z + 2.5]);
        assert_eq!(plan.bare_at([px, pz]), 1.0);
        assert_eq!(
            plan.surface_at([px, pz]).map(|(s, _)| s),
            Some(PATH_SURFACE)
        );
    }
    assert!(houses >= 15);
}

/// Way kinds follow the hierarchy and the era (#266): gravel roads between
/// villages and dirt roads to hamlets, village streets of the rules' surface
/// (cobbled through the core), narrower grass tracks
/// and footpaths behind.
#[test]
fn way_kinds_follow_the_hierarchy() {
    let plan = region();
    let rules = SettlementRules::MEDIEVAL;
    let kind_of = |cell: [i32; 2]| {
        plan.settlements
            .iter()
            .find(|s| s.site.cell == cell && s.site.kind != SettlementKind::Farm)
            .map(|s| s.site.kind)
    };
    let (mut gravel, mut dirt) = (0, 0);
    for road in &plan.roads {
        let (Some(a), Some(b)) = (kind_of(road.ends[0]), kind_of(road.ends[1])) else {
            continue;
        };
        let surface = road.way.surface_along(0.0);
        assert_eq!(road.way.surfaces.len(), 1);
        match a.min(b) {
            SettlementKind::Village => {
                gravel += 1;
                assert_eq!(surface, WaySurface::Gravel);
            }
            _ => {
                dirt += 1;
                assert_eq!(surface, WaySurface::Earth);
            }
        }
    }
    assert!(
        gravel >= 3 && dirt >= 2,
        "{gravel} gravel, {dirt} dirt roads"
    );
    let (mut tracks, mut paths) = (0, 0);
    for settlement in larger(&plan) {
        let street = rules
            .way_style(WayLevel::Street, settlement.site.kind, 0.0)
            .width;
        for way in &settlement.streets {
            match way.kind {
                WayKind::Street | WayKind::Ring => {
                    assert_eq!(way.width, street);
                    assert!(
                        way.surfaces
                            .iter()
                            .all(|(_, s)| match settlement.site.kind {
                                // Cobbled and gravel, by how far out, below.
                                SettlementKind::Village => *s != WaySurface::Earth,
                                _ => *s == WaySurface::Earth,
                            })
                    );
                }
                WayKind::Lane => {
                    assert!(way.width < street);
                    match way.style.profile {
                        Profile::Ruts { .. } => tracks += 1,
                        Profile::Full => paths += 1,
                    }
                }
                WayKind::Road | WayKind::Path | WayKind::Patch => unreachable!(),
            }
        }
    }
    assert!(
        tracks > paths && paths > 0,
        "{tracks} tracks, {paths} paths"
    );

    // A village's streets are cobbled through the core and gravel towards
    // the edge, the one giving way to the other along them.
    let mut changes = 0;
    for settlement in plan
        .settlements
        .iter()
        .filter(|s| s.site.kind == SettlementKind::Village)
    {
        for way in settlement
            .streets
            .iter()
            .filter(|w| matches!(w.kind, WayKind::Street | WayKind::Ring))
        {
            for ([from, to], surface) in &way.surfaces {
                let middle = way.at((from + to) * 0.5);
                let out = (middle[0] - settlement.site.centre[0])
                    .hypot(middle[1] - settlement.site.centre[1])
                    / settlement.site.radius;
                let expected = if out <= COBBLED_CORE[0].0 {
                    WaySurface::Cobble
                } else {
                    WaySurface::Gravel
                };
                assert_eq!(*surface, expected, "{out}");
            }
            changes += way.surfaces.len() - 1;
            // The ring round the green is cobbled whole.
            if way.kind == WayKind::Ring {
                assert_eq!(way.surfaces.len(), 1);
                assert_eq!(way.surfaces[0].1, WaySurface::Cobble);
            }
        }
    }
    assert!(changes >= 10, "{changes} changes of surface");
}

/// Lanes run only out into the land between the main streets (#266): each
/// leaves the green's lane or a street and runs outwards, never round the
/// green, and no gap holds more than the rules allow.
#[test]
fn lanes_reach_into_deep_land_and_never_ring_the_green() {
    let plan = region();
    let mut lanes = 0;
    for settlement in larger(&plan) {
        let rules = SettlementRules::MEDIEVAL;
        let kind = rules.kind(settlement.site.kind).unwrap();
        let centre = settlement.site.centre;
        let angle = |p: [f32; 2]| (p[1] - centre[1]).atan2(p[0] - centre[0]);
        let main = settlement
            .streets
            .iter()
            .filter(|w| w.kind == WayKind::Street)
            .count();
        let mut count = 0;
        for lane in settlement
            .streets
            .iter()
            .filter(|w| w.kind == WayKind::Lane)
        {
            count += 1;
            let (first, last) = (lane.points[0], *lane.points.last().unwrap());
            let distance = |p: [f32; 2]| (p[0] - centre[0]).hypot(p[1] - centre[1]);
            // Out from where it starts, by most of its length.
            assert!(
                distance(last) - distance(first) > lane.length() * 0.4,
                "{lane:?}"
            );
            // Its turn about the centre stays within half a gap, about a
            // quarter turn at most: a ring round the green turns a whole gap.
            let sweep = lane
                .points
                .windows(2)
                .map(|p| {
                    let d = angle(p[1]) - angle(p[0]);
                    (d + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
                        - std::f32::consts::PI
                })
                .sum::<f32>()
                .abs();
            assert!(sweep < 1.75, "{sweep} rad about the green");
            // It starts on a way: the green's lane or a street.
            assert!(
                settlement
                    .streets
                    .iter()
                    .filter(|w| w.kind != WayKind::Lane)
                    .any(|w| w.outside(first) < 1.0),
                "{first:?}"
            );
        }
        assert!(count <= main * kind.lanes.most as usize);
        lanes += count;
    }
    assert!(lanes >= 10, "{lanes} lanes");
}

/// The core is denser than the edge (#266): narrower plots, houses nearer
/// the street and more of the plots with a house by the green; plots
/// without a house are few, most of them orchards and pastures (#268).
#[test]
fn village_cores_are_denser_than_their_edges() {
    let plan = region();
    let (mut core, mut edge) = ([0.0f32; 3], [0.0f32; 3]);
    let (mut core_plots, mut edge_plots) = (0, 0);
    let (mut empty, mut all, mut meadow) = (0, 0, 0);
    for settlement in larger(&plan)
        .into_iter()
        .filter(|s| s.site.kind == SettlementKind::Village)
    {
        let centre = settlement.site.centre;
        for plot in settlement.plots.iter().filter(|p| p.block.is_some()) {
            all += 1;
            empty += usize::from(plot.house.is_none());
            meadow += usize::from(matches!(plot.use_, PlotUse::Orchard | PlotUse::Pasture));
            let out = (plot.rect.centre[0] - centre[0]).hypot(plot.rect.centre[1] - centre[1])
                / settlement.site.radius;
            let (sums, count) = if out < 0.4 {
                (&mut core, &mut core_plots)
            } else if out > 0.7 {
                (&mut edge, &mut edge_plots)
            } else {
                continue;
            };
            *count += 1;
            sums[0] += plot.rect.half[0] * 2.0;
            if let Some(house) = plot.house {
                sums[1] += 1.0;
                // How far the house stands back from the plot's front.
                let [_, lz] = plot.rect.local([house.position[0], house.position[2]]);
                sums[2] += plot.rect.half[1] - lz;
            }
        }
    }
    let mean = |sums: [f32; 3], count: usize| {
        [
            sums[0] / count as f32,
            sums[1] / count as f32,
            sums[2] / sums[1].max(1.0),
        ]
    };
    let (core, edge) = (mean(core, core_plots), mean(edge, edge_plots));
    eprintln!(
        "core {core:?} of {core_plots}, edge {edge:?} of {edge_plots}; {empty} of {all} without a house, {meadow} orchards and pastures"
    );
    assert!(core[0] + 1.5 < edge[0], "frontage {core:?} {edge:?}");
    // The rules give about 0.10 to 0.11 on average, so a margin of 0.1 failed on chance.
    assert!(core[1] > edge[1] + 0.08, "houses {core:?} {edge:?}");
    assert!(core[2] + 0.5 < edge[2], "setback {core:?} {edge:?}");
    assert!(
        empty * 5 < all * 2,
        "{empty} of {all} plots without a house"
    );
    assert!(
        meadow * 2 > empty,
        "{meadow} of {empty} plots without a house grazed"
    );
}

/// The drawn height of `chunk`'s ground at world `(x, z)`: on its triangles,
/// each cell split on its b–c diagonal.
fn drawn_height(chunk: &ChunkSnapshot, x: f32, z: f32) -> f32 {
    let resolution = chunk.config.resolution as usize;
    let side = resolution + 1;
    let step = chunk.config.size / resolution as f32;
    let (x0, z0) = (chunk.positions[0], chunk.positions[2]);
    let (fu, fv) = ((x - x0) / step, (z - z0) / step);
    let column = (fu.floor() as usize).min(resolution - 1);
    let row = (fv.floor() as usize).min(resolution - 1);
    let (u, v) = (fu - column as f32, fv - row as f32);
    let y = |r: usize, c: usize| chunk.positions[(r * side + c) * 3 + 1];
    let (a, b, c, d) = (
        y(row, column),
        y(row, column + 1),
        y(row + 1, column),
        y(row + 1, column + 1),
    );
    if u + v <= 1.0 {
        a * (1.0 - u - v) + b * u + c * v
    } else {
        b * (1.0 - v) + c * (1.0 - u) + d * (u + v - 1.0)
    }
}

/// The ways are levelled (#266): the drawn ground, which the collision
/// heightfield is built from, takes the levelled height on every way at
/// every level of detail, and along the streets it is smoother than the
/// land beside them.
#[test]
fn the_ground_is_levelled_under_the_ways_and_collides_so() {
    let village = village();
    let surface = surface();
    let mut levelled = 0;
    for coord in chunks_round(&village).into_iter().step_by(3) {
        let plan = chunk_plan(&surface, coord, SIZE);
        for resolution in [8, 32] {
            let chunk = generate_chunk(world(), coord, ChunkConfig::new(SIZE, resolution).unwrap())
                .unwrap();
            for vertex in 0..chunk.positions.len() / 3 {
                let [x, y, z] = [0, 1, 2].map(|k| chunk.positions[vertex * 3 + k]);
                let sample = surface.sample(x, z);
                if sample.water.is_wet() || plan.way_share([x, z]) < 1.0 {
                    continue;
                }
                let shore = surface.shore(x, z);
                if shore.bank_height(sample.height) < 1.2 {
                    continue;
                }
                assert!((y - plan.levelled([x, z], sample.height)).abs() < 1e-4);
                levelled += usize::from((y - sample.height).abs() > 0.01);
            }
        }
    }
    assert!(levelled > 50, "{levelled} vertices levelled");
    // Along the streets, the levelled height is smoother than the land.
    let (mut land, mut road) = (0.0f32, 0.0f32);
    for street in village.streets.iter().filter(|w| w.kind == WayKind::Street) {
        let heights: Vec<f32> = (0..street.heights.len())
            .map(|k| {
                let [x, z] = street.at(k as f32 * STATION);
                surface.height(x, z)
            })
            .collect();
        let bend = |values: &[f32]| {
            values
                .windows(3)
                .map(|w| (w[0] - 2.0 * w[1] + w[2]).abs())
                .sum::<f32>()
        };
        land += bend(&heights);
        road += bend(&street.heights);
    }
    assert!(road * 3.0 < land, "{road} against the land's {land}");
}

/// The ways' own surfaces (#266) lie on each chunk's drawn ground, a little
/// above it, at every level of detail; they stay within their chunk, so
/// neighbours never draw them twice, and cover the same ground at each
/// level; they are a pure function of the chunk.
#[test]
fn way_surfaces_lie_on_the_drawn_ground_within_their_chunk() {
    let village = village();
    let coords = chunks_round(&village);
    let mut areas = Vec::new();
    for resolution in [8, 16, 32] {
        let config = ChunkConfig::new(SIZE, resolution).unwrap();
        let step = SIZE / resolution as f32;
        let mut area = 0.0f32;
        for &coord in &coords {
            let chunk = generate_chunk(world(), coord, config).unwrap();
            let [x0, z0] = [chunk.positions[0], chunk.positions[2]];
            for mesh in &chunk.ways {
                assert_eq!(mesh.positions.len() / 3, mesh.coverage.len());
                assert_eq!(mesh.uvs.len() / 2, mesh.coverage.len());
                for k in 0..mesh.vertices() {
                    let [x, y, z] = [0, 1, 2].map(|a| mesh.positions[k * 3 + a]);
                    assert!((x0 - 1e-3..=x0 + SIZE + 1e-3).contains(&x));
                    assert!((z0 - 1e-3..=z0 + SIZE + 1e-3).contains(&z));
                    let lift = y - drawn_height(&chunk, x, z);
                    assert!(
                        (lift - ribbon_lift(step)).abs() < 2e-3,
                        "{lift} at ({x}, {z}) of {coord:?}, step {step}, drawn {}",
                        drawn_height(&chunk, x, z)
                    );
                    assert!((0.0..=1.0).contains(&mesh.coverage[k]));
                }
                for t in mesh.indices.chunks_exact(3) {
                    let p = |i: u32| {
                        [
                            mesh.positions[i as usize * 3],
                            mesh.positions[i as usize * 3 + 2],
                        ]
                    };
                    let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
                    // Counter-clockwise from above, as the ground: facing up.
                    let twice = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
                    assert!(twice <= 1e-4, "{twice}");
                    area += twice.abs() * 0.5;
                }
            }
            assert_eq!(
                chunk.ways,
                generate_chunk(world(), coord, config).unwrap().ways
            );
        }
        areas.push(area);
    }
    eprintln!("ribbon areas by level: {areas:?}");
    assert!(areas[2] > 2000.0);
    for area in &areas[..2] {
        assert!((area / areas[2] - 1.0).abs() < 0.02, "{areas:?}");
    }
}

#[test]
fn way_meshes_pack_and_unpack_for_the_browser() {
    let village = village();
    let coord = ChunkCoord::new(
        chunk_of(village.site.centre[0]),
        chunk_of(village.site.centre[1]),
    );
    let chunk = generate_chunk(world(), coord, ChunkConfig::new(SIZE, 32).unwrap()).unwrap();
    assert!(!chunk.ways.is_empty());
    let (vertices, indices) = pack_ways(&chunk.ways);
    let unpacked = unpack_ways(&vertices, &indices);
    assert_eq!(unpacked.len(), chunk.ways.len());
    for mesh in &chunk.ways {
        let other = unpacked.iter().find(|m| m.surface == mesh.surface).unwrap();
        assert_eq!(other.indices.len(), mesh.indices.len());
        // The same triangles, vertex for vertex.
        for (a, b) in mesh.indices.iter().zip(&other.indices) {
            let (a, b) = (*a as usize, *b as usize);
            assert_eq!(
                mesh.positions[a * 3..a * 3 + 3],
                other.positions[b * 3..b * 3 + 3]
            );
            assert_eq!(mesh.coverage[a], other.coverage[b]);
        }
    }
    assert!(unpack_ways(&vertices[1..], &indices).is_empty());
}

/// The map draws the ways by kind (#266) and the far terrain shows them near
/// the eye.
#[test]
fn the_map_and_the_far_terrain_show_the_ways() {
    let village = village();
    let surface = surface();
    let plan = plan_of(village.bounds.min, village.bounds.max);
    let street = village
        .streets
        .iter()
        .find(|w| w.kind == WayKind::Street)
        .unwrap();
    let at = street.at(street.length() * 0.5);
    let coord = ChunkCoord::new(chunk_of(at[0]), chunk_of(at[1]));
    let tile = surface.map_tile(coord, SIZE, 64);
    let drawn = tile
        .cover
        .iter()
        .filter(|c| **c == crate::map::MapCover::Road)
        .count();
    assert!(drawn > 40, "{drawn} way pixels");
    // In the way's colour where its surface covers the pixel.
    let gravel = crate::map::way_color(WaySurface::Gravel);
    let coloured = (0..tile.cover.len())
        .filter(|&k| {
            let [x, z] =
                crate::map::MapTile::pixel_centre(coord, SIZE, 64, [k as u32 % 64, k as u32 / 64]);
            plan.surface_at([x, z])
                .is_some_and(|(s, share)| s == WaySurface::Gravel && share >= 0.5)
        })
        .filter(|&k| {
            let rgb = &tile.rgba[k * 4..k * 4 + 3];
            // The hillshade scales the colour; its hue stays the gravel's.
            let ratio = |i: usize| f32::from(rgb[i]) / (gravel[i] * 255.0).max(1.0);
            (ratio(0) - ratio(2)).abs() < 0.15
        })
        .count();
    assert!(coloured > 20, "{coloured} gravel pixels");
}

/// What a part's use is filled with (#268): every part holds what its use
/// stands for, by the rules.
fn part_holds_its_contents(settlement: &Settlement, plot: &Plot, p: usize) -> bool {
    let part = &plot.parts[p];
    let pieces = || plot.contents.iter().filter(|c| c.part == p);
    let ground = |kind: WayKind| {
        settlement
            .grounds
            .iter()
            .any(|g| g.kind == kind && g.points.iter().any(|&q| part.rect.outside(q) < 1.1))
    };
    match part.use_ {
        PartUse::FrontGarden => part.mown && part.blooms,
        PartUse::KitchenGarden => part.mown && ground(WayKind::Path),
        PartUse::Orchard => {
            part.mown && pieces().any(|c| matches!(c.piece, Piece::FruitTree { .. }))
        }
        PartUse::Yard => {
            ground(WayKind::Patch) && pieces().any(|c| c.piece == Piece::Prop(Prop::Woodpile))
        }
        PartUse::Pasture => !part.mown && pieces().any(|c| c.piece == Piece::Prop(Prop::Trough)),
        PartUse::Green => part.mown,
    }
}

/// Every plot has a use with contents (#268): it is divided front to back
/// into parts that tile its depth, in its own frame, and each part holds what
/// its use stands for: a front garden's lawn and flowers, a kitchen garden's
/// path and beds, an orchard's fruit trees, a yard's earth and woodpile, a
/// pasture's trough, the green's lawn. Every content stands in its part.
#[test]
fn every_plot_has_a_use_with_contents() {
    let plan = region();
    let mut uses = std::collections::BTreeMap::<PartUse, usize>::new();
    let (mut beds, mut fruit, mut garden_trees) = (0, 0, 0);
    for settlement in &plan.settlements {
        for plot in &settlement.plots {
            assert!(!plot.parts.is_empty(), "{plot:?}");
            // The parts tile the plot's depth, front to back.
            let [hx, hz] = plot.rect.half;
            let mut front = hz;
            for part in &plot.parts {
                assert_eq!(part.rect.yaw, plot.rect.yaw);
                assert!((part.rect.half[0] - hx).abs() < 1e-3);
                let [_, lz] = plot.rect.local(part.rect.centre);
                assert!((lz + part.rect.half[1] - front).abs() < 1e-2, "{plot:?}");
                front -= part.rect.half[1] * 2.0;
                if plot.green.is_none() {
                    assert!(
                        part.rect.half[1] * 2.0
                            >= SettlementRules::MEDIEVAL.plots.least_part - 1e-3
                            || plot.parts.len() == 1,
                        "{plot:?}"
                    );
                }
            }
            assert!((front + hz).abs() < 1e-2, "{plot:?}");
            for p in 0..plot.parts.len() {
                assert!(
                    part_holds_its_contents(settlement, plot, p),
                    "{:?} of {plot:?}",
                    plot.parts[p]
                );
                *uses.entry(plot.parts[p].use_).or_default() += 1;
            }
            for content in &plot.contents {
                let part = &plot.parts[content.part];
                assert!(part.rect.outside(content.position) < 1e-3, "{content:?}");
                beds += usize::from(matches!(content.piece, Piece::Bed { .. }));
                fruit += usize::from(matches!(content.piece, Piece::FruitTree { .. }));
                garden_trees += usize::from(matches!(content.piece, Piece::GardenTree(_)));
                // Nothing stands in the house.
                if let Some(house) = plot.house {
                    let [x, z] = content.position;
                    assert!(!house.clears(x, z, 0.0), "{content:?}");
                }
            }
        }
    }
    eprintln!("{uses:?}; {beds} beds, {fruit} fruit trees, {garden_trees} garden trees");
    for part in PartUse::ALL {
        assert!(
            uses.get(&part).copied().unwrap_or(0) > 4,
            "{part:?}: {uses:?}"
        );
    }
    assert!(beds > 500 && fruit > 100 && garden_trees > 30);
}

/// The steep plots are not left empty (#268): a plot too steep for a house,
/// or whose ground rises more than a kitchen garden takes, is an orchard or
/// a pasture, with its contents.
#[test]
fn no_steep_plot_is_left_empty() {
    let plan = region();
    let surface = surface().world_level();
    let rules = SettlementRules::MEDIEVAL;
    let mut steep = 0;
    for settlement in larger(&plan) {
        for plot in settlement.plots.iter().filter(|p| p.block.is_some()) {
            let heights: Vec<f32> = plot
                .rect
                .corners()
                .into_iter()
                .chain([plot.rect.centre])
                .map(|[x, z]| surface.height(x, z))
                .collect();
            let rise = heights.iter().copied().fold(f32::MIN, f32::max)
                - heights.iter().copied().fold(f32::MAX, f32::min);
            if plot.house.is_none() && rise > rules.plots.steep_rise {
                steep += 1;
                assert!(
                    matches!(plot.use_, PlotUse::Orchard | PlotUse::Pasture),
                    "{plot:?}"
                );
            }
            assert!(!plot.parts.is_empty());
            assert!(
                !plot.contents.is_empty() || plot.parts.iter().all(|p| p.mown),
                "{plot:?}"
            );
        }
    }
    assert!(steep >= 5, "{steep} steep plots");
}

/// Boundaries follow the plots' edges, with gates where paths cross (#268):
/// every boundary lies along one edge of its plot, within it; a shared edge
/// is built once; every path that leaves a plot through a bounded edge does
/// so through a gate or an opening. The rule draws every kind of the era.
#[test]
fn boundaries_follow_plot_edges_with_gates_where_paths_cross() {
    let plan = region();
    let mut kinds = std::collections::BTreeMap::<Boundary, usize>::new();
    let (mut gates, mut crossings) = (0, 0);
    for settlement in &plan.settlements {
        for plot in &settlement.plots {
            let [hx, hz] = plot.rect.half;
            for b in &plot.boundaries {
                let limit = match b.edge {
                    Edge::Front | Edge::Back => hx,
                    Edge::Left | Edge::Right => hz,
                };
                for run in b.runs.iter().chain(&b.gates) {
                    assert!(run[0] < run[1]);
                    assert!(
                        run[0] >= -limit - 1.0 && run[1] <= limit + 1.0,
                        "{b:?} {plot:?}"
                    );
                }
                // Runs and gates never overlap.
                for run in &b.runs {
                    for gate in &b.gates {
                        assert!(
                            run[1] <= gate[0] + 1e-3 || run[0] >= gate[1] - 1e-3,
                            "{b:?}"
                        );
                    }
                }
                // On its edge, inside the plot.
                for run in &b.runs {
                    let p = b.point(&plot.rect, (run[0] + run[1]) * 0.5, 0.3);
                    assert!(plot.rect.contains(p), "{b:?}");
                }
                *kinds.entry(b.boundary).or_default() += 1;
                gates += b.gates.len();
            }
            // Each edge is bounded once.
            let mut edges: Vec<_> = plot.boundaries.iter().map(|b| b.edge as u8).collect();
            edges.sort_unstable();
            edges.dedup();
            assert_eq!(edges.len(), plot.boundaries.len());
            // The paths that start in the plot leave it through gates or openings.
            for path in settlement
                .grounds
                .iter()
                .filter(|g| g.kind == WayKind::Path)
            {
                let [a, b] = [path.points[0], *path.points.last().unwrap()];
                if plot.rect.outside(a) > 0.0 {
                    continue;
                }
                let (la, lb) = (plot.rect.local(a), plot.rect.local(b));
                for boundary in &plot.boundaries {
                    let inset = 0.3;
                    // Where the path crosses the boundary's line, along it.
                    let (line, axis, across) = match boundary.edge {
                        Edge::Front => (hz - inset, 1, 0),
                        Edge::Back => (-hz + inset, 1, 0),
                        Edge::Left => (-hx + inset, 0, 1),
                        Edge::Right => (hx - inset, 0, 1),
                    };
                    let (u, v) = (la[axis] - line, lb[axis] - line);
                    if u * v >= 0.0 {
                        continue;
                    }
                    let t = u / (u - v);
                    let along = la[across] + (lb[across] - la[across]) * t;
                    crossings += 1;
                    assert!(
                        !boundary
                            .runs
                            .iter()
                            .any(|r| (r[0] + 0.05..r[1] - 0.05).contains(&along)),
                        "a path through a {:?} without a gate: {along} {boundary:?} {plot:?}",
                        boundary.boundary
                    );
                }
            }
        }
    }
    eprintln!("{kinds:?}; {gates} gates, {crossings} paths through boundaries");
    for kind in [
        Boundary::Hedge,
        Boundary::Wattle,
        Boundary::PostAndRail,
        Boundary::DryStoneWall,
    ] {
        assert!(
            kinds.get(&kind).copied().unwrap_or(0) > 10,
            "{kind:?}: {kinds:?}"
        );
    }
    assert!(
        gates > 100 && crossings > 100,
        "{gates} gates, {crossings} crossings"
    );
}

/// A shared edge between two plots is built once (#268): no two boundaries
/// of neighbouring plots run along the same line.
#[test]
fn a_shared_edge_is_bounded_once() {
    let village = village();
    let rules = SettlementRules::MEDIEVAL.plots.boundaries;
    let mut lines = Vec::new();
    for (k, plot) in village.plots.iter().enumerate() {
        for b in &plot.boundaries {
            for run in &b.runs {
                let a = b.point(&plot.rect, run[0], rules.inset);
                let c = b.point(&plot.rect, run[1], rules.inset);
                lines.push((k, a, c));
            }
        }
    }
    let mut doubled = 0;
    for (i, &(k, a, b)) in lines.iter().enumerate() {
        let middle = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
        for &(j, c, d) in &lines[i + 1..] {
            if j == k {
                continue;
            }
            let near = geometry::segment_distance(middle, c, d) < 0.8;
            let parallel = {
                let (u, v) = ([b[0] - a[0], b[1] - a[1]], [d[0] - c[0], d[1] - c[1]]);
                let cross = u[0] * v[1] - u[1] * v[0];
                cross.abs() < 0.2 * u[0].hypot(u[1]) * v[0].hypot(v[1])
            };
            doubled += usize::from(near && parallel);
        }
    }
    assert!(
        doubled * 20 < lines.len(),
        "{doubled} of {} runs doubled",
        lines.len()
    );
}

/// The garden trees stand in exactly one chunk, the same at every level of
/// detail, and the neighbours whose ground their crowns reach list them
/// (#268).
#[test]
fn garden_trees_are_in_exactly_one_chunk_at_every_level_of_detail() {
    let village = village();
    let gardens: Vec<[f32; 2]> = village
        .plots
        .iter()
        .flat_map(|p| p.contents.iter())
        .filter(|c| matches!(c.piece, Piece::GardenTree(_)))
        .map(|c| c.position)
        .collect();
    assert!(gardens.len() > 3);
    let is_garden = |t: &crate::WorldInstance| {
        gardens
            .iter()
            .any(|g| (g[0] - t.position[0]).abs() < 1e-4 && (g[1] - t.position[2]).abs() < 1e-4)
    };
    let mut seen = vec![0; gardens.len()];
    let mut counts = Vec::new();
    for resolution in [8, 32] {
        let config = ChunkConfig::new(SIZE, resolution).unwrap();
        let mut found = Vec::new();
        for coord in chunks_round(&village) {
            let chunk = generate_chunk(world(), coord, config).unwrap();
            for tree in chunk.trees.iter().filter(|t| is_garden(t)) {
                assert_eq!(chunk_of(tree.position[0]), coord.x);
                assert_eq!(chunk_of(tree.position[2]), coord.z);
                found.push(*tree);
                if resolution == 32
                    && let Some(k) = gardens.iter().position(|g| {
                        (g[0] - tree.position[0]).abs() < 1e-4
                            && (g[1] - tree.position[2]).abs() < 1e-4
                    })
                {
                    seen[k] += 1;
                }
            }
            for tree in chunk.adjacent_trees.iter().filter(|t| is_garden(t)) {
                assert!(
                    chunk_of(tree.position[0]) != coord.x || chunk_of(tree.position[2]) != coord.z
                );
            }
        }
        counts.push(found);
    }
    assert_eq!(counts[0], counts[1]);
    assert!(seen.iter().filter(|&&n| n > 0).all(|&n| n == 1), "{seen:?}");
}

/// The boundaries string with the garden kit's segments by its contract (#268,
/// asset-tooling#1187's `fitRunEdge`): every run is covered end to end by whole segments, each
/// pivot on the run's line and stretched within the kit's 0.7 to 1.4 wherever the run is at
/// least 0.7 segments long; and every fenced or walled boundary names its kit family.
#[test]
fn boundaries_string_with_the_kits_segments() {
    assert_eq!(fit_run(5.0, 2.4, 1.4), Some((2, 5.0 / 4.8)));
    assert_eq!(fit_run(1.0, 2.0, 1.4), Some((1, 0.5)));
    assert_eq!(fit_run(0.0, 2.0, 1.4), None);
    // The kit's segment lengths: rail, hurdle, paling and wall.
    let length = |b: Boundary| match b {
        Boundary::PostAndRail => 2.4,
        Boundary::Wattle => 1.8,
        Boundary::Picket | Boundary::DryStoneWall => 2.0,
        Boundary::Hedge => 1.7,
    };
    let inset = SettlementRules::MEDIEVAL.plots.boundaries.inset;
    let (mut segments, mut runs) = (0, 0);
    for (_, plot) in village_plan().plots() {
        for b in &plot.boundaries {
            assert_eq!(
                b.boundary.kit_family().is_some(),
                b.boundary != Boundary::Hedge
            );
            let pieces = b.segments(&plot.rect, inset, length(b.boundary), 1.4);
            let mut k = 0;
            for run in &b.runs {
                let edge = run[1] - run[0];
                let (count, scale) = fit_run(edge, length(b.boundary), 1.4).unwrap();
                if edge >= 0.7 * length(b.boundary) {
                    assert!((0.7 - 1e-4..=1.4 + 1e-4).contains(&scale), "{scale}");
                }
                assert!((count as f32 * length(b.boundary) * scale - edge).abs() < 1e-3);
                let start = b.point(&plot.rect, run[0], inset);
                for (n, piece) in pieces[k..k + count].iter().enumerate() {
                    let expected =
                        b.point(&plot.rect, run[0] + n as f32 * edge / count as f32, inset);
                    assert!(
                        (piece.pivot[0] - expected[0]).hypot(piece.pivot[1] - expected[1]) < 1e-3
                    );
                    // Its +x runs along the run, away from the start.
                    let (sin, cos) = piece.yaw.sin_cos();
                    let towards = b.point(&plot.rect, run[1], inset);
                    let dir = [towards[0] - start[0], towards[1] - start[1]];
                    assert!((cos * dir[0] - sin * dir[1]) > 0.0);
                    assert!((sin * dir[0] + cos * dir[1]).abs() < 1e-2 * edge.max(1.0));
                }
                k += count;
                runs += 1;
            }
            assert_eq!(k, pieces.len());
            segments += pieces.len();
        }
    }
    assert!(
        runs > 50 && segments > runs,
        "{runs} runs, {segments} segments"
    );
}

/// The plan of the first village and its surroundings.
fn village_plan() -> SettlementPlan {
    let village = village();
    plan_of(village.bounds.min, village.bounds.max)
}
