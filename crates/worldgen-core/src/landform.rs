//! A regular relief grid blended into the upland before the river cuts its banks.
//! Quantized millimetres keep surface equality exact; clones share the samples.
use crate::{interpolate_cell, noise::smoothstep};

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Landform {
    center: [i32; 2],
    size: [i32; 2],
    columns: usize,
    heights: Vec<i32>,
}

impl Landform {
    pub fn new(
        center: [f32; 2],
        size: [f32; 2],
        columns: usize,
        heights: &[f32],
    ) -> Result<Self, &'static str> {
        if columns < 2
            || heights.len() / columns < 2
            || !heights.len().is_multiple_of(columns)
            || size.iter().any(|&v| v < 0.001)
            || center
                .iter()
                .chain(&size)
                .chain(heights)
                .any(|v| !v.is_finite() || v.abs() >= 2_000_000.)
        {
            return Err("expected a finite rectangular landform grid in metres");
        }
        let mm = |x: f32| (x * 1000.).round() as i32;
        Ok(Self {
            center: center.map(mm),
            size: size.map(mm),
            columns,
            heights: heights.iter().copied().map(mm).collect(),
        })
    }

    pub fn lift(&self, x: f32, z: f32) -> f32 {
        let u = (x * 1000. - self.center[0] as f32) / self.size[0] as f32;
        let v = (z * 1000. - self.center[1] as f32) / self.size[1] as f32;
        let radius = u * u + v * v;
        if radius >= 0.25 {
            return 0.;
        }
        let rows = self.heights.len() / self.columns;
        let x = (u + 0.5) * (self.columns - 1) as f32;
        let z = (v + 0.5) * (rows - 1) as f32;
        let i = (x as usize).min(self.columns - 2);
        let j = (z as usize).min(rows - 2);
        let a = j * self.columns + i;
        let b = a + self.columns;
        let samples = [a, a + 1, b, b + 1].map(|id| self.heights[id] as f32 * 0.001);
        interpolate_cell(samples, x - i as f32, z - j as f32)
            * (1. - smoothstep(0.08, 0.25, radius))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChunkConfig, ChunkCoord, TerrainSurface, WorldConfig};

    #[test]
    fn relief_is_part_of_the_shared_ground_and_tapers_to_the_original_world() {
        let base = TerrainSurface::new(WorldConfig::from_seed_text("green hills"));
        let center = [224., 0.];
        let stamped = base
            .clone()
            .with_landform(
                center,
                [120., 100.],
                3,
                &[1., 2., 3., 4., 22., 6., 7., 8., 9.],
            )
            .unwrap();
        assert_eq!(base.height(164., 0.), stamped.height(164., 0.));
        assert_eq!(base.height(224., 50.), stamped.height(224., 50.));
        assert!(
            (stamped.natural_height(224., 0.) - base.natural_height(224., 0.) - 22.).abs() < 0.001
        );
        let config = ChunkConfig::new(64., 32).unwrap();
        let left = stamped
            .generate_chunk(ChunkCoord::new(3, 0), config)
            .unwrap();
        let right = stamped
            .generate_chunk(ChunkCoord::new(4, 0), config)
            .unwrap();
        for row in 0..33 {
            let a = (33 * row + 32) * 3;
            let b = 33 * row * 3;
            assert_eq!(left.positions[a..a + 3], right.positions[b..b + 3]);
            assert_eq!(left.normals[a..a + 3], right.normals[b..b + 3]);
            let (x, z) = (left.positions[a], left.positions[a + 2]);
            assert_eq!(left.positions[a + 1], stamped.height(x, z));
            assert_eq!(stamped.height(x, z), stamped.mesh_height(config, x, z));
        }
        let axis = base.river_axis_x(0.);
        let ridge = base
            .clone()
            .with_landform([axis, 0.], [160.; 2], 2, &[30.; 4])
            .unwrap();
        assert_eq!(ridge.sample(axis, 0.), base.sample(axis, 0.));
    }

    #[test]
    fn rejects_incomplete_and_non_finite_grids() {
        for points in [
            &[1., 2., 3.][..],
            &[0., 1., 2., f32::NAN],
            &[1., 2., 3., 4., 5.],
        ] {
            assert!(Landform::new([0.; 2], [10.; 2], 2, points).is_err());
        }
    }
}
