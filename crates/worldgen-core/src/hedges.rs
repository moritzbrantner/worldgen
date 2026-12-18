//! Bushes beyond the scenery lattice's shrubs: along the forests' edges, as loose hedgerows
//! along the edges of the open country's fields, and round the houses. The lattice grows one
//! tree or shrub per 7 m cell wherever its ecology allows, which scatters bushes evenly; real
//! bushes gather where woodland meets open ground and where people draw lines across it.
//!
//! Candidates sit on a world-space grid of [`HEDGE_STEP`]-metre cells, each jittered within its
//! cell and owned by the chunk its jittered point falls in, so a bush is the same whatever level
//! of detail or order built its chunk. A candidate becomes a bush where
//!
//! - **a forest edge** runs: the plains meet the forest biome within [`EDGE_REACH`] of it;
//! - **a field edge** runs: the open plains are divided into fields, the cells of a jittered
//!   [`FIELD`]-metre grid (a Voronoi pattern); about [`HEDGED_SHARE`] of the borders between two
//!   fields carry a hedgerow, broken by gaps where a slow noise is low;
//! - **a house's garden** ends: a band [`GARDEN`] beyond its clearing, open in front of its door;
//!
//! and the ground is dry, not near the water, not steep, clear of trees, the lattice's shrubs,
//! the buildings and the rocks. The bushes are ordinary shrubs (`ChunkSnapshot::shrubs`): the
//! forests pick their kind by the trees around them, hawthorn, bramble and elder in the open.

use crate::{
    Biome, BuildingPlacement, ChunkCoord, PlantLattice, SHRUB_CLEARANCE, WorldInstance, biome_at,
    cell_units, chunk_origin, climate_at, in_clearing, seeds::Layer, smoothstep,
    surface::WaterMemo,
};

/// Candidate cell side, metres: a hedgerow's bushes stand about this far apart.
pub const HEDGE_STEP: f32 = 3.5;
/// A field's mean width, metres: the spacing of the jittered grid whose Voronoi cells are the
/// fields.
pub const FIELD: f32 = 58.0;
/// How far (m) from the border between two fields a hedgerow's bushes stand.
const FIELD_BAND: f32 = 1.3;
/// The share of the borders between fields that carry a hedgerow.
pub const HEDGED_SHARE: f32 = 0.55;
/// How far (m) from a point the forest biome must be for it to lie on a forest edge.
pub const EDGE_REACH: f32 = 7.0;
/// The share of the candidates on a forest edge that grow a bush.
const EDGE_SHARE: f32 = 0.5;
/// The band round a house's clearing its garden bushes stand in: from this far beyond its
/// clearing (m) ...
const GARDEN: f32 = crate::GARDEN_HEDGE[0];
/// ... to this far, the garden's edge (`land_use`).
const GARDEN_END: f32 = crate::GARDEN_HEDGE[1];
/// The share of a garden's candidates that grow a bush.
const GARDEN_SHARE: f32 = 0.7;
/// The steepest ground (gradient) a hedge bush grows on.
const HEDGE_SLOPE: f32 = 0.7;

/// What draws a hedge bush to a candidate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hedge {
    ForestEdge,
    FieldEdge,
    Garden,
}

/// The hedge bushes of chunk `coord`, in candidate order: a pure function of the world and the
/// chunk. `building` is the chunk's own; `rocks` its rocks, which the bushes keep clear of.
pub(crate) fn hedge_shrubs(
    coord: ChunkCoord,
    building: Option<&BuildingPlacement>,
    rocks: &[WorldInstance],
    lattice: &mut PlantLattice,
    memo: &mut WaterMemo,
) -> Vec<WorldInstance> {
    let surface = lattice.surface;
    // The geological valley (`docs/geological-valley.md`) has no fields or
    // houses, and its own detail.
    if surface.is_geological_valley() {
        return Vec::new();
    }
    let size = lattice.config.size;
    let [origin_x, origin_z] = chunk_origin(coord, size);
    let terrain = surface.field.shared(Layer::Terrain);
    let ecology = surface.field.shared(Layer::Ecology);
    let biome = |x: f32, z: f32| biome_at(climate_at(x, z, terrain));
    let garden = building.map(|b| (b.clearing(GARDEN), b.clearing(GARDEN_END), b.yaw()));
    // Every cell whose jittered point may fall in the chunk.
    let first = |origin: f32| (origin / HEDGE_STEP).floor() as i32 - 1;
    let last = |origin: f32| ((origin + size) / HEDGE_STEP).ceil() as i32;
    let mut bushes = Vec::new();
    for iz in first(origin_z)..=last(origin_z) {
        for ix in first(origin_x)..=last(origin_x) {
            let [jx, jz, keep, turn] = cell_units(ix, iz, ecology, 0x6865_6467);
            let x = (ix as f32 + 0.15 + 0.7 * jx) * HEDGE_STEP;
            let z = (iz as f32 + 0.15 + 0.7 * jz) * HEDGE_STEP;
            if !(origin_x..origin_x + size).contains(&x)
                || !(origin_z..origin_z + size).contains(&z)
            {
                continue;
            }
            let here = biome(x, z);
            let Some(hedge) = hedge_at(x, z, here, keep, ecology, garden, &biome) else {
                continue;
            };
            if building.is_some_and(|b| b.clears(x, z, SHRUB_CLEARANCE)) {
                continue;
            }
            if rocks.iter().any(|rock| {
                let [rx, _, rz] = rock.position;
                (rx - x).powi(2) + (rz - z).powi(2) < (1.0 + rock.scale).powi(2)
            }) {
                continue;
            }
            let sample = surface.sample_with(x, z, memo);
            let water = sample.water;
            let y = sample.height;
            if water.is_wet() || surface.shore_with(x, z, memo).bank_height(y).abs() < 2.0 {
                continue;
            }
            if surface.gradient_with(x, z, memo).slope > HEDGE_SLOPE {
                continue;
            }
            // Clear of the lattice's trunks and bushes, whichever chunk owns them.
            if lattice.plant_within(x, z, 2.4, 2.0, memo) {
                continue;
            }
            let [size_unit, _, _, _] = cell_units(ix, iz, ecology, 0x6865_6468);
            // Hedge bushes are grown: the upper part of the shrubs' scale range.
            let grown = match hedge {
                Hedge::Garden | Hedge::FieldEdge => 0.45 + 0.55 * size_unit,
                Hedge::ForestEdge => 0.3 + 0.7 * size_unit,
            };
            bushes.push(WorldInstance {
                position: [x, y, z],
                rotation: turn * std::f32::consts::TAU,
                scale: 0.24 + grown * 0.48,
                species: None,
                rock: None,
            });
        }
    }
    bushes
}

/// What, if anything, draws a hedge bush to `(x, z)`, which lies in biome `here`; `keep` is the
/// candidate's own uniform value.
fn hedge_at(
    x: f32,
    z: f32,
    here: Biome,
    keep: f32,
    key: u64,
    garden: Option<([f32; 5], [f32; 5], f32)>,
    biome: &impl Fn(f32, f32) -> Biome,
) -> Option<Hedge> {
    if let Some((inner, outer, yaw)) = garden
        && in_clearing(&outer, x, z)
    {
        if in_clearing(&inner, x, z) || keep >= GARDEN_SHARE {
            return None;
        }
        // Open in front of the door, on the plan's +z side.
        let (sin, cos) = yaw.sin_cos();
        let (dx, dz) = (x - inner[0], z - inner[1]);
        let (local_x, local_z) = (dx * cos - dz * sin, dx * sin + dz * cos);
        return (local_z < 0.0 || local_x.abs() > 2.5).then_some(Hedge::Garden);
    }
    if here != Biome::Plains && here != Biome::Forest {
        return None;
    }
    let other = if here == Biome::Plains {
        Biome::Forest
    } else {
        Biome::Plains
    };
    let edge = [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)]
        .iter()
        .any(|(dx, dz)| biome(x + dx * EDGE_REACH, z + dz * EDGE_REACH) == other);
    if edge {
        return (keep < EDGE_SHARE).then_some(Hedge::ForestEdge);
    }
    if here == Biome::Plains && field_edge(x, z, key) && keep < 0.85 {
        return Some(Hedge::FieldEdge);
    }
    None
}

/// Whether `(x, z)` lies on a hedged border between two fields: within [`FIELD_BAND`] of the
/// border between its nearest two field sites, if that border is hedged ([`HEDGED_SHARE`]) and
/// not in one of the hedgerow's gaps.
pub(crate) fn field_edge(x: f32, z: f32, key: u64) -> bool {
    let (fx, fz) = ((x / FIELD).floor() as i32, (z / FIELD).floor() as i32);
    let mut nearest = [(f32::INFINITY, [0i32; 2], [0.0f32; 2]); 2];
    for cz in fz - 1..=fz + 1 {
        for cx in fx - 1..=fx + 1 {
            let [sx, sz, _, _] = cell_units(cx, cz, key, 0x6669_656c);
            let site = [
                (cx as f32 + 0.15 + 0.7 * sx) * FIELD,
                (cz as f32 + 0.15 + 0.7 * sz) * FIELD,
            ];
            let d = (site[0] - x).powi(2) + (site[1] - z).powi(2);
            if d < nearest[0].0 {
                nearest[1] = nearest[0];
                nearest[0] = (d, [cx, cz], site);
            } else if d < nearest[1].0 {
                nearest[1] = (d, [cx, cz], site);
            }
        }
    }
    let [(d1, a, s1), (d2, b, s2)] = nearest;
    // Distance to the bisector of the two sites.
    let apart = ((s1[0] - s2[0]).powi(2) + (s1[1] - s2[1]).powi(2)).sqrt();
    if (d2 - d1) / (2.0 * apart.max(1e-3)) > FIELD_BAND {
        return false;
    }
    // One value per border, whichever side asks.
    let (low, high) = if a < b { (a, b) } else { (b, a) };
    let [hedged, _, _, _] = cell_units(
        low[0].wrapping_mul(7919) ^ high[0],
        low[1].wrapping_mul(7919) ^ high[1],
        key,
        0x6865_6467,
    );
    if hedged >= HEDGED_SHARE {
        return false;
    }
    // Gaps: where a slow noise along the hedgerow is low.
    gap_noise(x, z, key) > 0.3
}

/// Smooth value noise in `0..1` over a 9 m lattice.
fn gap_noise(x: f32, z: f32, key: u64) -> f32 {
    const SPACING: f32 = 9.0;
    let (fx, fz) = (x / SPACING, z / SPACING);
    let (ix, iz) = (fx.floor(), fz.floor());
    let (u, v) = (smoothstep(0.0, 1.0, fx - ix), smoothstep(0.0, 1.0, fz - iz));
    let (ix, iz) = (ix as i32, iz as i32);
    let corner = |dx: i32, dz: i32| cell_units(ix + dx, iz + dz, key, 0x6761_7073)[0];
    let top = corner(0, 0) + (corner(1, 0) - corner(0, 0)) * u;
    let bottom = corner(0, 1) + (corner(1, 1) - corner(0, 1)) * u;
    top + (bottom - top) * v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChunkConfig, TerrainSurface, WorldConfig, generate_chunk};

    #[test]
    fn hedges_are_deterministic_and_independent_of_the_level_of_detail() {
        let world = WorldConfig::from_seed_text("green hills");
        let (mut hedges, mut chunks) = (0, 0);
        for cz in -3..=3 {
            for cx in -3..=3 {
                let coord = ChunkCoord::new(cx, cz);
                let shrubs: Vec<_> = [8, 16, 32]
                    .map(|resolution| {
                        let config = ChunkConfig::new(64.0, resolution).unwrap();
                        generate_chunk(world, coord, config).unwrap().shrubs
                    })
                    .into_iter()
                    .collect();
                assert_eq!(shrubs[0], shrubs[1]);
                assert_eq!(shrubs[1], shrubs[2]);
                let surface = TerrainSurface::new(world);
                let config = ChunkConfig::new(64.0, 16).unwrap();
                let (_, lattice_shrubs, _) = crate::generate_instances(coord, config, &surface);
                assert_eq!(lattice_shrubs, shrubs[2]);
                hedges += shrubs[2].len();
                chunks += 1;
            }
        }
        assert!(hedges > chunks, "{hedges} shrubs over {chunks} chunks");
    }

    #[test]
    fn field_edges_are_thin_lines() {
        let key = 0x1234_5678;
        let mut on = 0;
        let total = 200 * 200;
        for z in 0..200 {
            for x in 0..200 {
                on += usize::from(field_edge(x as f32 * 2.0, z as f32 * 2.0, key));
            }
        }
        let share = on as f32 / total as f32;
        // Two bands of 2.6 m per 58 m field, about half of them hedged, a fifth in gaps.
        assert!((0.01..0.08).contains(&share), "{share}");
    }

    #[test]
    fn hedge_bushes_keep_clear_of_houses_water_and_trunks() {
        let world = WorldConfig::from_seed_text("green hills");
        let surface = TerrainSurface::new(world);
        let config = ChunkConfig::new(64.0, 16).unwrap();
        let mut kinds = [0usize; 3];
        for cz in -4..=4 {
            for cx in -4..=4 {
                let coord = ChunkCoord::new(cx, cz);
                let mut memo = WaterMemo::default();
                let building = crate::generate_building(coord, config, &surface);
                let (trees, _, rocks) = crate::generate_instances(coord, config, &surface);
                let mut lattice = PlantLattice::new(&surface, config);
                let bushes =
                    hedge_shrubs(coord, building.as_ref(), &rocks, &mut lattice, &mut memo);
                for bush in &bushes {
                    let [x, y, z] = bush.position;
                    assert_eq!(chunk_of(x), cx);
                    assert_eq!(chunk_of(z), cz);
                    assert!(!surface.water(x, z).is_wet());
                    assert_eq!(y, surface.height(x, z));
                    assert!(building.is_none_or(|b| !b.clears(x, z, SHRUB_CLEARANCE)));
                    for tree in &trees {
                        let [tx, _, tz] = tree.position;
                        assert!((tx - x).powi(2) + (tz - z).powi(2) > 2.4 * 2.4);
                    }
                    let here = biome_at(climate_at(x, z, surface.field.shared(Layer::Terrain)));
                    let garden =
                        building.map(|b| (b.clearing(GARDEN), b.clearing(GARDEN_END), b.yaw()));
                    let biome = |x: f32, z: f32| {
                        biome_at(climate_at(x, z, surface.field.shared(Layer::Terrain)))
                    };
                    let key = surface.field.shared(Layer::Ecology);
                    let kind = hedge_at(x, z, here, 0.0, key, garden, &biome).unwrap();
                    kinds[kind as usize] += 1;
                }
            }
        }
        assert!(kinds.iter().all(|&n| n > 0), "{kinds:?}");
    }

    fn chunk_of(value: f32) -> i32 {
        ((value + 32.0) / 64.0).floor() as i32
    }
}
