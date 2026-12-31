//! Land use (#255): how far people tend the ground at a point, `0` wild to `1` kept. The
//! renderers' grass grows a mown lawn where the ground is tended and the wild meadow elsewhere,
//! with a soft edge between (`worldgen_meadow::field`).
//!
//! The value is one density layer in the manner of Horizon Zero Dawn's placement maps (Guerrilla,
//! GDC 2017, `docs/techniques.md`): every source of tended ground is a [`TendedArea`], an oriented
//! rectangle tended in full a set distance beyond its edge and fading out over a further one; a
//! point takes the most any area tends it ([`tended_at`]), and the snapshot carries the value at
//! each lattice vertex ([`tended_layer`], `ChunkSnapshot::tended`). The sources are the
//! settlements' plots the lawn rule names (#259): the gardens, house plots and the village green
//! (`SettlementPlan::tended_areas`); a lone farm's plot is the garden round its house that this
//! module laid before.
//!
//! Tile independence: the value is a pure function of the world position and the areas, so a
//! vertex two chunks share gets the same value from both, at every level of detail, as long as
//! every area that reaches a point is among its chunk's areas: a chunk gathers the plots of its
//! ground and a margin by world position (`settlements::chunk_plan`).

use crate::math::StableMath;
use crate::noise::smoothstep;

/// One source of tended ground: an oriented rectangle, tended in full out to [`Self::full`]
/// beyond its edge and fading out over a further [`Self::fade`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TendedArea {
    /// Centre x and z, half extents along its own x and z, and yaw, as
    /// [`crate::BuildingPlacement::clearing`] gives them.
    pub area: [f32; 5],
    /// How far beyond the rectangle it is tended in full, metres.
    pub full: f32,
    /// Over how many metres beyond that the tending fades out.
    pub fade: f32,
    /// How [`Self::full`] varies with the direction from the centre ([`lobed`]): all zero for
    /// the same each way. A round area with lobes (no half extents) is the village green
    /// (#263).
    pub lobes: [f32; 4],
}

/// A smooth closed outline's radius towards `angle` (radians from +x towards +z) as a share of
/// its mean: `1 + a cos 2θ + b sin 2θ + c cos 3θ + d sin 3θ` for `lobes` `[a, b, c, d]`, the
/// low terms of a Fourier series, so it is round where they are small.
pub fn lobed(lobes: [f32; 4], angle: f32) -> f32 {
    if lobes == [0.0; 4] {
        return 1.0;
    }
    let [a, b, c, d] = lobes;
    let (sin2, cos2) = (2.0 * angle).stable_sin_cos();
    let (sin3, cos3) = (3.0 * angle).stable_sin_cos();
    1.0 + a * cos2 + b * sin2 + c * cos3 + d * sin3
}

impl TendedArea {
    /// How far it tends world `(x, z)`, `0` to `1`: in full within the rectangle and
    /// [`Self::full`] beyond it, easing out over [`Self::fade`].
    pub fn at(&self, x: f32, z: f32) -> f32 {
        let [cx, cz, hx, hz, yaw] = self.area;
        let (dx, dz) = (x - cx, z - cz);
        // Beyond its circumscribed circle and reach it tends nothing: cheaper than the turn.
        let far = hx.stable_hypot(hz) + self.reach();
        if dx * dx + dz * dz > far * far {
            return 0.0;
        }
        let (sin, cos) = yaw.stable_sin_cos();
        // The inverse of `BuildingPlacement::to_world`'s turn, as `in_clearing`.
        let (local_x, local_z) = (dx * cos - dz * sin, dx * sin + dz * cos);
        let beyond = (local_x.abs() - hx)
            .max(0.0)
            .stable_hypot((local_z.abs() - hz).max(0.0));
        let full = self.full * lobed(self.lobes, dz.stable_atan2(dx));
        1.0 - smoothstep(full, full + self.fade.max(1e-3), beyond)
    }

    /// How far beyond the rectangle it tends anything, metres.
    pub fn reach(&self) -> f32 {
        let [a, b, c, d] = self.lobes;
        self.full * (1.0 + a.stable_hypot(b) + c.stable_hypot(d)) + self.fade
    }
}

/// How far world `(x, z)` is tended, `0` to `1`: the most any of `areas` tends it.
pub fn tended_at(areas: &[TendedArea], x: f32, z: f32) -> f32 {
    areas.iter().map(|area| area.at(x, z)).fold(0.0, f32::max)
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
    use crate::{ChunkConfig, ChunkCoord, TerrainSurface, WorldConfig, settlements::chunk_plan};

    #[test]
    fn a_garden_is_tended_in_full_then_fades_into_the_wild() {
        let area = TendedArea {
            area: [10.0, -4.0, 4.0, 3.0, 0.4],
            full: 2.0,
            fade: 3.0,
            lobes: [0.0; 4],
        };
        let (sin, cos) = 0.4f32.stable_sin_cos();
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

    #[test]
    fn the_snapshot_carries_the_layer_alike_at_every_level_of_detail() {
        let world = WorldConfig::from_seed_text("green hills");
        let surface = TerrainSurface::new(world);
        let coord = (-6..=6)
            .flat_map(|z| (-6..=6).map(move |x| ChunkCoord::new(x, z)))
            .find(|&coord| {
                !crate::chunk_buildings(coord, ChunkConfig::new(64.0, 8).unwrap(), &surface)
                    .is_empty()
            })
            .expect("a house near the origin");
        let chunks: Vec<_> = [8, 16, 32]
            .map(|resolution| {
                let config = ChunkConfig::new(64.0, resolution).unwrap();
                crate::generate_chunk(world, coord, config).unwrap()
            })
            .into_iter()
            .collect();
        let areas = chunk_plan(&surface, coord, 64.0).tended_areas();
        for chunk in &chunks {
            assert_eq!(chunk.tended.len(), chunk.positions.len() / 3);
            assert_eq!(chunk.tended, tended_layer(&chunk.positions, &areas));
            // A house's garden is tended in full.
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
        // A chunk nothing tends has no layer.
        let empty = (-6..=6)
            .flat_map(|z| (-6..=6).map(move |x| ChunkCoord::new(x, z)))
            .find(|&coord| chunk_plan(&surface, coord, 64.0).tended_areas().is_empty())
            .map(|coord| {
                crate::generate_chunk(world, coord, ChunkConfig::new(64.0, 8).unwrap()).unwrap()
            })
            .unwrap();
        assert!(empty.tended.is_empty());
    }
}
