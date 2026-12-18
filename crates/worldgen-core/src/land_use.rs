//! Land use (#255): how far people tend the ground at a point, `0` wild to `1` kept. The
//! renderers' grass grows a mown lawn where the ground is tended and the wild meadow elsewhere,
//! with a soft edge between (`worldgen_meadow::field`).
//!
//! The value is one density layer in the manner of Horizon Zero Dawn's placement maps (Guerrilla,
//! GDC 2017, `docs/techniques.md`): every source of tended ground is a [`TendedArea`], an oriented
//! rectangle tended in full a set distance beyond its edge and fading out over a further one; a
//! point takes the most any area tends it ([`tended_at`]), and the snapshot carries the value at
//! each lattice vertex ([`tended_layer`], `ChunkSnapshot::tended`). The first source is the garden
//! round each house ([`BuildingPlacement::garden`]), inside the hedges' band that `hedges.rs` lays
//! round it; parks, squares and yards from a settlements layer join [`tended_areas`], and every
//! consumer reads the same layer.
//!
//! Tile independence: the value is a pure function of the world position and the areas, so a
//! vertex two chunks share gets the same value from both, at every level of detail, as long as
//! every area that reaches a point is among its chunk's areas. A garden lies within its house's
//! chunk (`gardens_stay_in_their_chunk`); a source that crosses chunk borders must be gathered by
//! world position for each chunk it reaches.

use crate::{BuildingPlacement, smoothstep};

/// The band round a house's clearing its garden hedge stands in, from this far beyond the
/// clearing to that far (m); the hedge is open in front of the door (`hedges.rs`).
pub const GARDEN_HEDGE: [f32; 2] = [1.8, 3.8];
/// How far beyond a house's clearing its garden is tended in full (m): out to the hedge's outer
/// side.
pub const GARDEN_LAWN: f32 = GARDEN_HEDGE[1];
/// Over how many metres beyond [`GARDEN_LAWN`] the garden fades into the wild meadow.
pub const GARDEN_FADE: f32 = 2.5;

/// One source of tended ground: an oriented rectangle, tended in full out to [`Self::full`]
/// beyond its edge and fading out over a further [`Self::fade`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TendedArea {
    /// Centre x and z, half extents along its own x and z, and yaw, as
    /// [`BuildingPlacement::clearing`] gives them.
    pub area: [f32; 5],
    /// How far beyond the rectangle it is tended in full, metres.
    pub full: f32,
    /// Over how many metres beyond that the tending fades out.
    pub fade: f32,
}

impl TendedArea {
    /// How far it tends world `(x, z)`, `0` to `1`: in full within the rectangle and
    /// [`Self::full`] beyond it, easing out over [`Self::fade`].
    pub fn at(&self, x: f32, z: f32) -> f32 {
        let [cx, cz, hx, hz, yaw] = self.area;
        let (sin, cos) = yaw.sin_cos();
        let (dx, dz) = (x - cx, z - cz);
        // The inverse of `BuildingPlacement::to_world`'s turn, as `in_clearing`.
        let (local_x, local_z) = (dx * cos - dz * sin, dx * sin + dz * cos);
        let beyond = (local_x.abs() - hx)
            .max(0.0)
            .hypot((local_z.abs() - hz).max(0.0));
        1.0 - smoothstep(self.full, self.full + self.fade.max(1e-3), beyond)
    }

    /// How far beyond the rectangle it tends anything, metres.
    pub fn reach(&self) -> f32 {
        self.full + self.fade
    }
}

impl BuildingPlacement {
    /// The garden round the building: its clearing, tended in full out to the hedge's outer side
    /// ([`GARDEN_LAWN`]), fading into the wild over [`GARDEN_FADE`]. It is open at the door as the
    /// hedge is not: the lawn runs on in front of it.
    pub fn garden(&self) -> TendedArea {
        TendedArea {
            area: self.clearing(0.0),
            full: GARDEN_LAWN,
            fade: GARDEN_FADE,
        }
    }
}

/// How far world `(x, z)` is tended, `0` to `1`: the most any of `areas` tends it.
pub fn tended_at(areas: &[TendedArea], x: f32, z: f32) -> f32 {
    areas.iter().map(|area| area.at(x, z)).fold(0.0, f32::max)
}

/// Every tended area of a chunk whose `buildings` are these: the one place the sources of tended
/// ground are gathered, so every consumer sees the same land use. Today the houses' gardens.
pub fn tended_areas(buildings: &[BuildingPlacement]) -> Vec<TendedArea> {
    buildings.iter().map(BuildingPlacement::garden).collect()
}

/// The tended value at each vertex of `positions` (x, y, z), a byte `0..=255` a vertex; empty
/// when no area tends any of them, as for a chunk without one.
pub fn tended_layer(positions: &[f32], areas: &[TendedArea]) -> Vec<u8> {
    if areas.is_empty() {
        return Vec::new();
    }
    let layer: Vec<u8> = positions
        .as_chunks::<3>()
        .0
        .iter()
        .map(|&[x, _, z]| (tended_at(areas, x, z) * 255.0).round() as u8)
        .collect();
    if layer.iter().all(|&value| value == 0) {
        return Vec::new();
    }
    layer
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChunkConfig, ChunkCoord, TerrainSurface, WorldConfig, chunk_origin};

    fn houses(radius: i32) -> Vec<(ChunkCoord, BuildingPlacement)> {
        let surface = TerrainSurface::new(WorldConfig::from_seed_text("green hills"));
        let config = ChunkConfig::new(64.0, 16).unwrap();
        let mut found = Vec::new();
        for cz in -radius..=radius {
            for cx in -radius..=radius {
                let coord = ChunkCoord::new(cx, cz);
                if let Some(building) = crate::generate_building(coord, config, &surface) {
                    found.push((coord, building));
                }
            }
        }
        found
    }

    #[test]
    fn a_garden_is_tended_in_full_then_fades_into_the_wild() {
        let area = TendedArea {
            area: [10.0, -4.0, 4.0, 3.0, 0.4],
            full: 2.0,
            fade: 3.0,
        };
        let (sin, cos) = 0.4f32.sin_cos();
        // A point `along` metres out of the rectangle's +x side, in world space.
        let out = |along: f32| {
            let local = [4.0 + along, 0.0];
            [
                10.0 + local[0] * cos + local[1] * sin,
                -4.0 - local[0] * sin + local[1] * cos,
            ]
        };
        assert_eq!(area.at(10.0, -4.0), 1.0);
        for along in [0.0, 1.0, 2.0] {
            let [x, z] = out(along);
            assert!((area.at(x, z) - 1.0).abs() < 1e-4, "{along}");
        }
        let mut last = 1.0;
        for step in 1..=12 {
            let [x, z] = out(2.0 + step as f32 * 0.25);
            let value = area.at(x, z);
            assert!(value <= last + 1e-6);
            last = value;
        }
        let [x, z] = out(area.reach() + 0.01);
        assert_eq!(area.at(x, z), 0.0);
        assert_eq!(tended_at(&[], x, z), 0.0);
        assert_eq!(tended_at(&[area, area], 10.0, -4.0), 1.0);
    }

    /// Tile independence: a garden never reaches beyond its house's chunk, so a chunk's own areas
    /// are all that tend its ground.
    #[test]
    fn gardens_stay_in_their_chunk() {
        let found = houses(12);
        assert!(found.len() > 50, "{}", found.len());
        for (coord, building) in found {
            let garden = building.garden();
            let [cx, cz, hx, hz, yaw] = garden.area;
            let (sin, cos) = yaw.sin_cos();
            let [origin_x, origin_z] = chunk_origin(coord, 64.0);
            let (hx, hz) = (hx + garden.reach(), hz + garden.reach());
            for [lx, lz] in [[hx, hz], [hx, -hz], [-hx, hz], [-hx, -hz]] {
                let (x, z) = (cx + lx * cos + lz * sin, cz - lx * sin + lz * cos);
                assert!(
                    (origin_x..origin_x + 64.0).contains(&x)
                        && (origin_z..origin_z + 64.0).contains(&z),
                    "{coord:?}'s garden reaches ({x}, {z})"
                );
            }
        }
    }

    #[test]
    fn the_snapshot_carries_the_layer_alike_at_every_level_of_detail() {
        let world = WorldConfig::from_seed_text("green hills");
        let (coord, building) = houses(4)[0];
        let chunks: Vec<_> = [8, 16, 32]
            .map(|resolution| {
                let config = ChunkConfig::new(64.0, resolution).unwrap();
                crate::generate_chunk(world, coord, config).unwrap()
            })
            .into_iter()
            .collect();
        for chunk in &chunks {
            assert_eq!(chunk.buildings, vec![building]);
            assert_eq!(chunk.tended.len(), chunk.positions.len() / 3);
            assert_eq!(
                chunk.tended,
                tended_layer(&chunk.positions, &tended_areas(&chunk.buildings))
            );
            // The clearing is tended in full; the chunk's border not at all.
            let side = chunk.config.resolution as usize + 1;
            let border =
                (0..side).flat_map(|i| [i, (side - 1) * side + i, i * side, i * side + side - 1]);
            assert!(border.into_iter().all(|vertex| chunk.tended[vertex] == 0));
            assert!(chunk.tended.contains(&255));
        }
        // A vertex the levels share has the same value at each.
        let fine = &chunks[2];
        for (level, chunk) in chunks.iter().enumerate().take(2) {
            let ratio = 32 / [8, 16][level];
            let side = chunk.config.resolution as usize + 1;
            for row in 0..side {
                for column in 0..side {
                    let at_fine = row * ratio * 33 + column * ratio;
                    assert_eq!(chunk.tended[row * side + column], fine.tended[at_fine]);
                }
            }
        }
        // A chunk without a house has no layer.
        let empty = (-6..=6)
            .flat_map(|z| (-6..=6).map(move |x| ChunkCoord::new(x, z)))
            .map(|coord| crate::generate_chunk(world, coord, ChunkConfig::new(64.0, 8).unwrap()))
            .find_map(|chunk| chunk.ok().filter(|chunk| chunk.buildings.is_empty()))
            .unwrap();
        assert!(empty.tended.is_empty());
    }
}
