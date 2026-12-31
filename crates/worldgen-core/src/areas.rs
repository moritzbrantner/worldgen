//! The areas of the world: hexagons about 2 km across, each with a kind computed from its own
//! terrain. A kind says which assets grow, lie and stand there, so a consumer can fetch what an
//! area needs before anyone reaches it, instead of everything at the start.
//!
//! Biomes are too small for that: their climate changes every 450 to 770 m, so one view holds three
//! to five of them. An area takes its kind from the biomes that cover most of it, and the river's
//! areas are its valley. Neighbours of one kind need nothing new from each other.
//!
//! Hexagons, because at most three meet at a point: a view with the ground ahead of it reaches a
//! fourth area in 1 % of places, against 23 % with squares of the same size, and every neighbour is
//! equally far. The borders are bent, so no straight line shows on the ground.

use serde::Serialize;

use crate::{Biome, ROCK_LINE, TerrainSurface, TreeSpecies};

/// The distance between the centres of two neighbouring areas (m).
pub const AREA_SPACING: f32 = 2200.0;

/// How far below the rocky heights their spruces still grow, at most (m of height).
const ROCK_FRAY: f32 = 2.0;

/// How far a border bends from the hexagon's edge, at most (m).
const BEND: f32 = 180.0;

/// The distance from an area's centre to its corners (m).
const RADIUS: f32 = AREA_SPACING / SQRT_3;

const SQRT_3: f32 = 1.732_050_8;

/// An area by its place in the hexagonal grid, in axial coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
pub struct AreaId {
    pub q: i32,
    pub r: i32,
}

/// What an area is like, which decides its assets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum AreaKind {
    /// The river's own ground: alders and oaks, water-worn stones.
    RiverValley,
    /// Forest and plains: oaks, beeches and their undergrowth.
    LowlandBroadleaf,
    /// Mostly tundra and mountains: spruces and birches, crags.
    UplandConifer,
    /// A good part drylands: Scots pines, limestone.
    DryPine,
}

impl AreaKind {
    pub const ALL: [Self; 4] = [
        Self::RiverValley,
        Self::LowlandBroadleaf,
        Self::UplandConifer,
        Self::DryPine,
    ];

    /// The trees that grow here. Their undergrowth, bushes, old trees and dead wood follow them
    /// (`worldgen-forest`), so these two or three decide most of what an area has to fetch. An
    /// area that reaches the [`ROCK_LINE`] needs spruces as well.
    pub fn trees(self) -> &'static [TreeSpecies] {
        use TreeSpecies::*;
        match self {
            Self::RiverValley => &[Alder, Oak, Birch],
            Self::LowlandBroadleaf => &[Oak, Beech],
            Self::UplandConifer => &[Spruce, Birch],
            Self::DryPine => &[ScotsPine, Birch],
        }
    }

    /// The tree that stands for `natural`, the one the ground would grow
    /// ([`crate::tree_species`]): itself where it grows here, else the nearest to it that does.
    /// `unit` in `0..1` parts a lowland's conifers between its two broadleaves, and the oaks and
    /// beeches of the conifers' areas between their conifer and birch.
    ///
    /// On the rocky and snowy heights only spruces grow, whatever the area: no tree stands there
    /// in leaf. They come down a little below, so that the woods do not change along one contour.
    pub fn tree(self, natural: TreeSpecies, height: f32, unit: f32) -> TreeSpecies {
        use TreeSpecies::*;
        if height > ROCK_LINE - ROCK_FRAY * unit {
            return Spruce;
        }
        if self.trees().contains(&natural) {
            return natural;
        }
        match (self, natural) {
            (Self::RiverValley, Beech) => Oak,
            (Self::LowlandBroadleaf, ScotsPine | Spruce) if unit < 0.5 => Beech,
            (Self::LowlandBroadleaf, _) => Oak,
            (Self::UplandConifer, ScotsPine) => Spruce,
            (Self::DryPine, Spruce) => ScotsPine,
            // The conifers lead their areas; birches fill in.
            (Self::UplandConifer, _) if unit < 0.7 => Spruce,
            (Self::DryPine, _) if unit < 0.7 => ScotsPine,
            _ => Birch,
        }
    }
}

/// The share of an area's samples that makes it upland, and dry.
const UPLAND: f32 = 0.36;
const DRY: f32 = 0.20;

/// How near the river has to pass an area's centre to make it the river's valley (m): the inner
/// radius, so that the river is always in one.
const VALLEY: f32 = AREA_SPACING / 2.0;

impl AreaId {
    /// The area that holds `(x, z)`.
    pub fn at(x: f32, z: f32) -> Self {
        let [x, z] = bent(x, z);
        Self::nearest(x, z)
    }

    /// The hexagon of the plain grid that holds `(x, z)`, by rounding its cube coordinates.
    fn nearest(x: f32, z: f32) -> Self {
        let q = (SQRT_3 / 3.0 * x - z / 3.0) / RADIUS;
        let r = 2.0 / 3.0 * z / RADIUS;
        let s = -q - r;
        let (near_q, near_r, near_s) = (q.round(), r.round(), s.round());
        let (off_q, off_r, off_s) = ((near_q - q).abs(), (near_r - r).abs(), (near_s - s).abs());
        let (q, r) = if off_q > off_r && off_q > off_s {
            (-near_r - near_s, near_r)
        } else if off_r > off_s {
            (near_q, -near_q - near_s)
        } else {
            (near_q, near_r)
        };
        Self {
            q: q as i32,
            r: r as i32,
        }
    }

    /// The middle of the hexagon.
    pub fn centre(self) -> [f32; 2] {
        let (q, r) = (self.q as f32, self.r as f32);
        [RADIUS * SQRT_3 * (q + r / 2.0), RADIUS * 1.5 * r]
    }
}

/// `(x, z)` moved by up to [`BEND`] along each axis, slowly enough that no area breaks apart.
fn bent(x: f32, z: f32) -> [f32; 2] {
    [
        x + BEND * (z / 310.0 + 1.3 * (x / 470.0).sin()).sin(),
        z + BEND * (x / 350.0 + 1.1 * (z / 420.0).sin()).sin(),
    ]
}

impl TerrainSurface {
    /// The kind of `area`: the river's valley where the river passes near its centre, else by the
    /// biomes at nineteen points of it.
    pub fn area_kind(&self, area: AreaId) -> AreaKind {
        let [x, z] = area.centre();
        if (-3..=3).any(|step| {
            let along = step as f32 * VALLEY / 3.0;
            (self.river_axis_x(z + along) - x).hypot(along) < VALLEY
        }) {
            return AreaKind::RiverValley;
        }
        let ring = |count: usize, radius: f32| {
            (0..count).map(move |i| {
                let turn = i as f32 / count as f32 * std::f32::consts::TAU;
                [x + radius * turn.cos(), z + radius * turn.sin()]
            })
        };
        let points = std::iter::once([x, z])
            .chain(ring(6, RADIUS * 0.4))
            .chain(ring(12, RADIUS * 0.75));
        let (mut upland, mut dry, mut all) = (0.0, 0.0, 0.0);
        for [x, z] in points {
            match self.biome_at(x, z) {
                Biome::Tundra | Biome::Alpine => upland += 1.0,
                Biome::Drylands => dry += 1.0,
                Biome::Forest | Biome::Plains => {}
            }
            all += 1.0;
        }
        if upland / all >= UPLAND {
            AreaKind::UplandConifer
        } else if dry / all >= DRY {
            AreaKind::DryPine
        } else {
            AreaKind::LowlandBroadleaf
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::WorldConfig;

    #[test]
    fn every_hexagon_holds_its_own_centre_and_has_six_equally_far_neighbours() {
        for q in -4..=4 {
            for r in -4..=4 {
                let area = AreaId { q, r };
                let [x, z] = area.centre();
                assert_eq!(AreaId::nearest(x, z), area);
                for (dq, dr) in [(1, 0), (0, 1), (-1, 1), (-1, 0), (0, -1), (1, -1)] {
                    let next = AreaId {
                        q: q + dq,
                        r: r + dr,
                    };
                    let [u, w] = next.centre();
                    assert!(((u - x).hypot(w - z) - AREA_SPACING).abs() < 1.0);
                }
            }
        }
    }

    #[test]
    fn a_view_with_the_ground_ahead_of_it_seldom_reaches_a_fourth_area() {
        let (mut places, mut many) = (0, 0);
        for i in 0..40 {
            for k in 0..40 {
                let [x, z] = [i as f32 * 331.0 - 6000.0, k as f32 * 317.0 - 6000.0];
                let near: BTreeSet<AreaId> = (0..=12)
                    .flat_map(|u| (0..=12).map(move |v| [u as f32 * 80.0, v as f32 * 80.0]))
                    .map(|[u, v]| AreaId::at(x + u, z + v))
                    .collect();
                places += 1;
                many += usize::from(near.len() > 3);
                assert!(near.len() <= 4, "{} areas at {x}, {z}", near.len());
            }
        }
        assert!(many * 40 < places, "{many} of {places}");
    }

    #[test]
    fn every_kind_grows_only_its_own_trees_and_spruces_on_the_heights() {
        for kind in AreaKind::ALL {
            for natural in TreeSpecies::ALL {
                for unit in [0.0, 0.3, 0.7] {
                    let tree = kind.tree(natural, 5.0, unit);
                    assert!(
                        kind.trees().contains(&tree),
                        "{kind:?} {natural:?} {tree:?}"
                    );
                    assert_eq!(kind.tree(natural, 8.1, unit), TreeSpecies::Spruce);
                }
            }
        }
        for species in TreeSpecies::ALL {
            assert!(AreaKind::ALL.iter().any(|k| k.trees().contains(&species)));
        }
    }

    #[test]
    fn the_river_stays_in_its_valley_and_every_kind_is_somewhere() {
        for seed in ["green hills", "other", "valley", "north"] {
            let surface = TerrainSurface::new(WorldConfig::from_seed_text(seed));
            for z in (-9000..=9000).step_by(150).map(|z| z as f32) {
                let x = surface.river_axis_x(z);
                let area = AreaId::nearest(x, z);
                let [u, w] = area.centre();
                if (x - u).hypot(z - w) < VALLEY * 0.9 {
                    assert_eq!(surface.area_kind(area), AreaKind::RiverValley, "{seed} {z}");
                }
            }
            let kinds: BTreeSet<AreaKind> = (-6..=6)
                .flat_map(|q| (-6..=6).map(move |r| AreaId { q, r }))
                .map(|area| surface.area_kind(area))
                .collect();
            assert_eq!(kinds.len(), AreaKind::ALL.len(), "{seed}: {kinds:?}");
        }
    }
}
