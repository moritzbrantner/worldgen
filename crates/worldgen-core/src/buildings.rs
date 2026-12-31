//! Buildings at the former overhang arches' spots (#126, owner decision
//! 2026-12-08): each arch becomes a house, a farmhouse or a smithy assembled
//! by the renderers from asset-tooling's modular `outpost-kit`. Generation
//! owns where a building stands, which plan it follows, how it is turned,
//! its roof and its collision: a closed massing of its walls and roof
//! (the `cave_*` trimesh channels, near-field collision as before). The
//! renderers own the kit and fit its compositions to the placement.
//!
//! The plans are the kit's `compositions` (`house`, `farmhouse`, `smithy`):
//! footprints on a 2 m grid, 3.6 m walls with their outer faces on the
//! footprint's edges, and a 30° gable roof whose ridge runs along the plan's
//! ridge axis. Generation does not read the kit; its tests check the plans
//! against the kit's descriptor when it is fetched.

use serde::{Deserialize, Serialize};

use crate::math::StableMath;
use crate::{ChunkConfig, ChunkCoord, TerrainSurface};

/// Height of the kit's walls above the placement's base, metres.
pub const WALL_TOP: f32 = 3.6;
/// Height of the kit's chimney top above the base, metres.
pub const CHIMNEY_TOP: f32 = 6.397521;
/// The kit's chimney socle (`foundation-chimney-*`): half its width along
/// its wall and how far it stands out from it, metres. The chimney stands
/// within it.
pub const CHIMNEY_HALF_WIDTH: f32 = 0.66;
pub const CHIMNEY_DEPTH: f32 = 0.88;
/// The kit's door steps (`footings`): rise and going of a tread, width, the
/// slab from the wall to the first tread and the most treads, metres.
pub const STEP_RISE: f32 = 0.25;
pub const STEP_GOING: f32 = 0.3;
pub const STEP_WIDTH: f32 = 1.24;
pub const STEP_LANDING: f32 = 0.22;
pub const MAX_TREADS: u8 = 4;
/// How far a building's chimney and steps reach out of its footprint, at
/// most, metres: the scenery's clearings grow the footprint by this.
pub const ATTACHED_REACH: f32 = STEP_LANDING + STEP_GOING * MAX_TREADS as f32;

/// One of the kit's compositions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BuildingPlan {
    /// 8 × 6 m, ridge along x.
    House,
    /// 8 × 7 m with a hearth wall, ridge along x.
    Farmhouse,
    /// 6 × 7 m, ridge along z.
    Smithy,
}

impl BuildingPlan {
    pub const ALL: [Self; 3] = [Self::House, Self::Farmhouse, Self::Smithy];

    /// The kit composition's name.
    pub fn composition(self) -> &'static str {
        match self {
            Self::House => "house",
            Self::Farmhouse => "farmhouse",
            Self::Smithy => "smithy",
        }
    }

    /// Width (x) and depth (z) of the footprint, metres, unturned.
    pub fn footprint(self) -> [f32; 2] {
        match self {
            Self::House => [8.0, 6.0],
            Self::Farmhouse => [8.0, 7.0],
            Self::Smithy => [6.0, 7.0],
        }
    }

    /// The chimney's foot on the plan's outside: the centre of its wall face
    /// (x, z) and its turn in degrees, as the kit's compositions place it
    /// (its local +z points out of the wall).
    pub fn chimney(self) -> ([f32; 2], f32) {
        match self {
            Self::House => ([4.0, 0.0], 90.0),
            Self::Farmhouse => ([-4.0, 0.0], -90.0),
            Self::Smithy => ([0.0, -3.5], -180.0),
        }
    }

    /// The door's threshold: the middle of the plan's +z wall (x, z), where
    /// the kit's steps go down.
    pub fn door(self) -> [f32; 2] {
        [0.0, self.footprint()[1] * 0.5]
    }

    /// Whether the ridge runs along x (unturned); else along z.
    pub fn ridge_along_x(self) -> bool {
        !matches!(self, Self::Smithy)
    }

    /// Height of the roof's ridge above the base, metres (the kit's
    /// `ridgeTop` for the plan's span).
    pub fn ridge_top(self) -> f32 {
        let [width, depth] = self.footprint();
        let span = if self.ridge_along_x() { depth } else { width };
        // The kit's roofs: 30° from the wall top over half the span, plus
        // the roof's thickness at the ridge.
        WALL_TOP + span * 0.5 * (30.0_f32).to_radians().stable_tan() + 0.185
    }
}

/// The roof covering a building gets: the kit's roof variants.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RoofVariant {
    /// Wooden shingles (the kit's `default`).
    Shingle,
    Slate,
}

impl RoofVariant {
    /// The kit's variant name.
    pub fn variant(self) -> &'static str {
        match self {
            Self::Shingle => "default",
            Self::Slate => "slate",
        }
    }
}

/// Where a building stands and how it is built.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildingPlacement {
    /// The floor centre, just above the highest sampled ground.
    pub position: [f32; 3],
    /// The turn about +y in radians, counter-clockwise seen from above: the
    /// plan's +z (its door side) faces world `[sin, cos]` of it. A house on a
    /// village plot faces its street (#259); only quarter turns were made
    /// before.
    pub yaw: f32,
    pub plan: BuildingPlan,
    pub roof: RoofVariant,
    /// How far the ground under the footprint rises from its lowest to its
    /// highest point, metres.
    pub ground_rise: f32,
    /// Height of the stone foundation under the base down to the lowest
    /// ground, metres (0 on flat ground): the renderers draw it, and the
    /// massing reaches down through it, so no corner floats.
    pub foundation: f32,
    /// How far the ground in front of the door lies under the base, metres
    /// (0 where it is level with or above it): the door steps go down this
    /// far ([`BuildingPlacement::treads`], #146).
    #[serde(default)]
    pub door_drop: f32,
}

impl BuildingPlacement {
    /// The plan's footprint turned by its yaw: the extent of its bounds along
    /// world x and z.
    pub fn extent(&self) -> [f32; 2] {
        let [width, depth] = self.plan.footprint();
        let (sin, cos) = self.yaw.stable_sin_cos();
        let (sin, cos) = (sin.abs(), cos.abs());
        [width * cos + depth * sin, width * sin + depth * cos]
    }

    /// The yaw in radians.
    pub fn yaw(&self) -> f32 {
        self.yaw
    }

    /// How many of the kit's treads go down from the door: the door drop in
    /// [`STEP_RISE`]s, none for under half a rise, at most [`MAX_TREADS`].
    pub fn treads(&self) -> u8 {
        if self.door_drop < STEP_RISE * 0.5 {
            return 0;
        }
        ((self.door_drop / STEP_RISE).round() as u8).clamp(1, MAX_TREADS)
    }

    /// How deep the socles under the walls and the chimney reach below the
    /// base, metres: through the foundation and 0.2 m into the ground, so
    /// none floats where the ground falls away under them (0 on flat
    /// ground, where the kit's plinth stands on it).
    pub fn socle_depth(&self) -> f32 {
        if self.foundation <= SOCLE_MIN {
            0.0
        } else {
            self.foundation + 0.2
        }
    }

    /// The ground a building keeps clear around it, `margin` metres beyond
    /// its footprint, chimney and steps: the centre (x, z), half extents
    /// along its plan's x and z, and its yaw. Scenery and meadows leave it
    /// empty.
    pub fn clearing(&self, margin: f32) -> [f32; 5] {
        let [width, depth] = self.plan.footprint();
        let grow = ATTACHED_REACH + margin;
        [
            self.position[0],
            self.position[2],
            width * 0.5 + grow,
            depth * 0.5 + grow,
            self.yaw(),
        ]
    }

    /// The ground no grass grows on (#146, #263): the footprint and a hand's
    /// breadth round it, as [`Self::clearing`] gives it. The rest of the
    /// clearing is the garden's lawn: the ground's `bare` layer eases the
    /// grass in from the walls and keeps it off the door's steps and path
    /// (`SettlementPlan::house_bare`), and the scenery keeps off the whole
    /// clearing.
    pub fn grass_clearing(&self) -> [f32; 5] {
        self.clearing(GRASS_CLEARING - ATTACHED_REACH)
    }

    /// Whether world `(x, z)` lies in [`Self::clearing`] at `margin`.
    pub fn clears(&self, x: f32, z: f32, margin: f32) -> bool {
        in_clearing(&self.clearing(margin), x, z)
    }

    /// A point of the plan's frame (x, y, z from the footprint's centre on
    /// the base) in world space.
    pub fn to_world(&self, [x, y, z]: [f32; 3]) -> [f32; 3] {
        let (sin, cos) = self.yaw().stable_sin_cos();
        let [px, py, pz] = self.position;
        [px + x * cos + z * sin, py + y, pz - x * sin + z * cos]
    }
}

/// How far beyond its footprint (m) a building keeps grass off hard
/// ([`BuildingPlacement::grass_clearing`]).
pub const GRASS_CLEARING: f32 = 0.2;

/// How deep a foundation must be before socles are drawn under the walls,
/// metres: shallower, the kit's plinth meets the ground.
pub const SOCLE_MIN: f32 = 0.02;

/// Whether world `(x, z)` lies in a [`BuildingPlacement::clearing`].
pub fn in_clearing(&[cx, cz, hx, hz, yaw]: &[f32; 5], x: f32, z: f32) -> bool {
    let (sin, cos) = yaw.stable_sin_cos();
    let (dx, dz) = (x - cx, z - cz);
    // The inverse of `to_world`'s turn.
    let (local_x, local_z) = (dx * cos - dz * sin, dx * sin + dz * cos);
    local_x.abs() <= hx && local_z.abs() <= hz
}

/// With `lift` ([`fit_building`]), how far the ground before the door may fall
/// below and rise above the footing's highest point, metres: the kit's four
/// treads go down, the floor goes up.
const LIFTED_DROP: (f32, f32) = (0.9, f32::MIN);
/// With `lift`, the deepest foundation, metres.
const LIFTED_FOUNDATION: f32 = 1.3;

/// Fits a building of `plan` and `roof` to the ground (#126, #259): at each of
/// `spots` (world x, z; the first is where it is meant to stand) and each of
/// `yaws`, the footing with the least rise of the ground over its base wins,
/// then the one nearest the first spot, then the earliest turn. None where
/// every footing stands in water, needs a foundation over a metre or a door
/// drop past the kit's steps. Where it stands and how it faces come from its
/// plot (`settlements`); this only settles it on the ground. With `lift`, a
/// door facing rising ground (a street uphill) lifts the floor to the ground
/// before it instead of ruling the footing out.
pub(crate) fn fit_building(
    surface: &TerrainSurface,
    plan: BuildingPlan,
    roof: RoofVariant,
    spots: &[[f32; 2]],
    yaws: &[f32],
    lift: bool,
) -> Option<BuildingPlacement> {
    let [first_x, first_z] = *spots.first()?;
    let mut best: Option<(f32, f32, BuildingPlacement)> = None;
    for &[x, z] in spots {
        let distance = (x - first_x).stable_hypot(z - first_z);
        for &yaw in yaws {
            let placement = BuildingPlacement {
                position: [x, 0.0, z],
                yaw,
                plan,
                roof,
                ground_rise: 0.0,
                foundation: 0.0,
                door_drop: 0.0,
            };
            let Some((low, rise)) = footing(&placement, surface, 2) else {
                continue;
            };
            let [_, front] = plan.door();
            let [px, _, pz] = placement.to_world([0.0, 0.0, front + 0.85]);
            let drop = low + rise - surface.height(px, pz);
            let (most, least) = if lift { LIFTED_DROP } else { (0.47, -0.18) };
            if drop > most || drop < least || surface.water(px, pz).is_wet() {
                continue;
            }
            if best.is_none_or(|(r, d, _)| (rise, distance) < (r, d)) {
                best = Some((rise, distance, placement));
            }
        }
    }
    let (_, _, mut placement) = best?;
    let (low, rise) = footing(&placement, surface, 8)?;
    let [_, front] = plan.door();
    let [px, _, pz] = placement.to_world([0.0, 0.0, front + 0.85]);
    let door_ground = if lift {
        surface.height(px, pz)
    } else {
        f32::MIN
    };
    let base = (low + rise).max(door_ground) + 0.045;
    if base - low > if lift { LIFTED_FOUNDATION } else { 1.0 } {
        return None;
    }
    placement.position[1] = base;
    placement.ground_rise = rise;
    placement.foundation = base - low;
    // The ground on the first tread's line, in front of the door.
    let [door_x, door_z] = plan.door();
    let [x, _, z] = placement.to_world([door_x, 0.0, door_z + STEP_LANDING + STEP_GOING * 0.5]);
    placement.door_drop = (base - surface.height(x, z)).max(0.0);
    (placement.door_drop
        <= if lift {
            STEP_RISE * MAX_TREADS as f32
        } else {
            0.60
        })
    .then_some(placement)
}

/// The buildings chunk `coord` owns (#259): those of the settlement plan
/// whose centre lies in it, so each is in exactly one chunk's snapshot and
/// collision whatever borders its walls cross. Empty in the geological valley.
pub fn chunk_buildings(
    coord: ChunkCoord,
    config: ChunkConfig,
    surface: &TerrainSurface,
) -> Vec<BuildingPlacement> {
    crate::settlements::chunk_plan(surface, coord, config.size).owned_buildings(coord, config.size)
}

/// The lowest ground under `placement`'s footprint and how far the ground
/// rises over it, sampled on a `(cells + 1)²` grid; `None` where any sample
/// is in water.
fn footing(
    placement: &BuildingPlacement,
    surface: &TerrainSurface,
    cells: u32,
) -> Option<(f32, f32)> {
    let [width, depth] = placement.plan.footprint();
    let mut low = f32::MAX;
    let mut high = f32::MIN;
    for i in 0..=cells {
        for j in 0..=cells {
            let local = [
                width * (i as f32 / cells as f32 - 0.5),
                0.0,
                depth * (j as f32 / cells as f32 - 0.5),
            ];
            let [x, _, z] = placement.to_world(local);
            if surface.water(x, z).is_wet() {
                return None;
            }
            let ground = surface.height(x, z);
            low = low.min(ground);
            high = high.max(ground);
        }
    }
    Some((low, high - low))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{WorldConfig, building_massing};

    fn surface() -> TerrainSurface {
        TerrainSurface::new(WorldConfig::from_seed_text("green hills"))
    }

    fn buildings() -> Vec<BuildingPlacement> {
        let config = ChunkConfig::new(64.0, 16).unwrap();
        let surface = surface();
        (-8..8)
            .flat_map(|z| (-8..8).map(move |x| ChunkCoord::new(x, z)))
            .flat_map(|coord| chunk_buildings(coord, config, &surface))
            .collect()
    }

    #[test]
    fn buildings_stand_on_the_ground_out_of_the_water() {
        let surface = surface();
        let placed = buildings();
        assert!(placed.len() >= 20, "{}", placed.len());
        for plan in BuildingPlan::ALL {
            assert!(placed.iter().any(|b| b.plan == plan), "{plan:?}");
        }
        for building in &placed {
            let [width, depth] = building.plan.footprint();
            for (i, j) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0), (0.5, 0.5)] {
                let [x, _, z] = building.to_world([width * (i - 0.5), 0.0, depth * (j - 0.5)]);
                let ground = surface.height(x, z);
                let base = building.position[1];
                // Never floating: the foundation reaches every sample.
                assert!(base - building.foundation <= ground + 1e-4, "{building:?}");
                // No ground pokes through the finished floor.
                assert!(ground < base, "{building:?}");
                assert!(!surface.water(x, z).is_wet());
            }
        }
        // The flattest footing keeps foundations low: most need none or under a
        // metre, and a house facing its street uphill lifts its floor at most
        // [`LIFTED_FOUNDATION`] (#259). Two in three since #266 builds on more
        // of the villages' outer plots.
        let low = placed.iter().filter(|b| b.foundation < 1.0).count();
        assert!(low * 3 >= placed.len() * 2, "{low} of {}", placed.len());
        assert!(
            placed
                .iter()
                .all(|b| b.foundation <= LIFTED_FOUNDATION + 1e-4)
        );
    }

    #[test]
    fn placement_is_deterministic_and_turns_the_footprint() {
        assert_eq!(buildings(), buildings());
        let building = buildings()[0];
        let [width, depth] = building.plan.footprint();
        // The extent bounds the turned footprint's corners.
        let [ex, ez] = building.extent();
        for (i, j) in [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)] {
            let [x, _, z] = building.to_world([width * i, 0.0, depth * j]);
            assert!((x - building.position[0]).abs() <= ex * 0.5 + 1e-4);
            assert!((z - building.position[2]).abs() <= ez * 0.5 + 1e-4);
        }
        let square = BuildingPlacement {
            yaw: std::f32::consts::FRAC_PI_2,
            ..building
        };
        let [sx, sz] = square.extent();
        assert!((sx - depth).abs() < 1e-4 && (sz - width).abs() < 1e-4);
        // The plan's +z edge lies half its depth from the centre.
        let door = building.to_world([0.0, 0.0, depth * 0.5]);
        let distance = ((door[0] - building.position[0]).powi(2)
            + (door[2] - building.position[2]).powi(2))
        .sqrt();
        assert!((distance - depth * 0.5).abs() < 1e-4);
    }

    #[test]
    fn massing_is_closed_and_covers_the_footprint_to_the_ridge() {
        for plan in BuildingPlan::ALL {
            for quarter in 0..4u8 {
                let placement = BuildingPlacement {
                    position: [10.0, 2.0, -5.0],
                    yaw: f32::from(quarter) * std::f32::consts::FRAC_PI_2,
                    plan,
                    roof: RoofVariant::Shingle,
                    ground_rise: 0.0,
                    foundation: 0.0,
                    door_drop: 0.6,
                };
                let (positions, indices) = building_massing(&placement);
                assert_eq!(indices.len() % 3, 0);
                // Closed: every edge is used by exactly two triangles, in
                // opposite directions.
                let mut edges = std::collections::BTreeMap::new();
                for triangle in indices.as_chunks::<3>().0 {
                    for k in 0..3 {
                        let edge = (triangle[k], triangle[(k + 1) % 3]);
                        *edges.entry(edge).or_insert(0) += 1;
                    }
                }
                for (&(a, b), &count) in &edges {
                    assert_eq!(count, 1, "{plan:?} {quarter}");
                    assert_eq!(edges.get(&(b, a)), Some(&1), "{plan:?} {quarter}");
                }
                // Positive volume: outward faces.
                let point = |i: u32| {
                    let i = i as usize * 3;
                    [positions[i], positions[i + 1], positions[i + 2]]
                };
                let volume: f32 = indices
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|t| {
                        let [a, b, c] = [point(t[0]), point(t[1]), point(t[2])];
                        (a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
                            + a[2] * (b[0] * c[1] - b[1] * c[0]))
                            / 6.0
                    })
                    .sum();
                // Independent volumes of the kit's individual closed proxies,
                // including the two-tread ramp, furniture and plank floor.
                let expected = match plan {
                    BuildingPlan::House => 99.59684,
                    BuildingPlan::Farmhouse => 128.15822,
                    BuildingPlan::Smithy => 91.48488,
                };
                assert!((volume - expected).abs() < 0.002, "{plan:?} {volume}");
                let top = positions
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|p| p[1])
                    .fold(f32::MIN, f32::max);
                assert!((top - 2.0 - plan.ridge_top().max(6.38752)).abs() < 1e-4);
            }
        }
    }

    /// The plans match the fetched kit's compositions: footprint, ridge
    /// axis and ridge height. Skips when the kit is not fetched
    /// (`apps/web-three/scripts/fetch-outpost-kit.sh`).
    #[test]
    fn plans_match_the_kit_compositions() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../apps/web-three/public/kits/outpost/descriptor.json"
        );
        let Ok(text) = std::fs::read_to_string(path) else {
            eprintln!("outpost kit not fetched: skipped");
            return;
        };
        let descriptor: serde_json::Value = serde_json::from_str(&text).unwrap();
        for plan in BuildingPlan::ALL {
            let composition = &descriptor["compositions"][plan.composition()];
            let footprint = &composition["footprint"];
            assert_eq!(
                [
                    footprint["width"].as_f64().unwrap() as f32,
                    footprint["depth"].as_f64().unwrap() as f32
                ],
                plan.footprint(),
                "{plan:?}"
            );
            let roof_key = composition["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| {
                    item["key"].as_str().unwrap().ends_with(".roof")
                        || item["key"].as_str().unwrap().ends_with(".roof-wide")
                })
                .unwrap();
            let yaw = roof_key["yawDegrees"].as_f64().unwrap();
            // The kit's roof modules run along their x: unturned, the ridge is along x.
            assert_eq!(
                yaw.rem_euclid(180.0) == 0.0,
                plan.ridge_along_x(),
                "{plan:?}"
            );
            let asset = descriptor["assets"]
                .as_array()
                .unwrap()
                .iter()
                .find(|asset| asset["key"] == roof_key["key"])
                .unwrap();
            let ridge = asset["roof"]["ridgeTop"].as_f64().unwrap() as f32;
            assert!((ridge - plan.ridge_top()).abs() < 0.01, "{plan:?} {ridge}");
            // The chimney and the door steps stand where the plan says (#146).
            let number = |v: &serde_json::Value| v.as_f64().unwrap() as f32;
            let chimney = composition["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["key"] == "outpost.kit.chimney")
                .unwrap();
            let ([x, z], yaw) = plan.chimney();
            assert_eq!(number(&chimney["translation"][0]), x, "{plan:?}");
            assert_eq!(number(&chimney["translation"][2]), z, "{plan:?}");
            assert_eq!(number(&chimney["yawDegrees"]), yaw, "{plan:?}");
            let steps = &composition["steps"][0];
            let [x, z] = plan.door();
            assert_eq!(number(&steps["translation"][0]), x, "{plan:?}");
            assert_eq!(number(&steps["translation"][2]), z, "{plan:?}");
        }
        let footings = &descriptor["footings"];
        assert_eq!(footings["stepRise"].as_f64().unwrap() as f32, STEP_RISE);
        assert_eq!(footings["stepGoing"].as_f64().unwrap() as f32, STEP_GOING);
        assert_eq!(footings["stepWidth"].as_f64().unwrap() as f32, STEP_WIDTH);
        let asset = |key: &str| {
            descriptor["assets"]
                .as_array()
                .unwrap()
                .iter()
                .find(|asset| asset["key"] == key)
                .unwrap()
                .clone()
        };
        let socle = asset("outpost.kit.foundation-chimney-100")["bounds"].clone();
        assert_eq!(socle["max"][0].as_f64().unwrap() as f32, CHIMNEY_HALF_WIDTH);
        assert_eq!(socle["max"][2].as_f64().unwrap() as f32, CHIMNEY_DEPTH);
        let chimney = asset("outpost.kit.chimney");
        assert_eq!(
            chimney["footprint"]["height"].as_f64().unwrap() as f32,
            CHIMNEY_TOP
        );
        let steps = asset("outpost.kit.steps-4")["bounds"].clone();
        assert!((steps["max"][2].as_f64().unwrap() as f32 - ATTACHED_REACH).abs() < 1e-4);
    }

    #[test]
    fn door_steps_reach_the_ground_and_scenery_keeps_clear() {
        let surface = surface();
        let config = ChunkConfig::new(64.0, 16).unwrap();
        let mut with_steps = 0;
        for z in -8..8 {
            for x in -8..8 {
                let coord = ChunkCoord::new(x, z);
                let (trees, shrubs, rocks) = crate::generate_instances(coord, config, &surface);
                for building in chunk_buildings(coord, config, &surface) {
                    let treads = building.treads();
                    with_steps += usize::from(treads > 0);
                    // The treads end within half a rise of the ground, unless the
                    // drop is past the kit's four.
                    let reach = f32::from(treads) * STEP_RISE;
                    if treads < MAX_TREADS {
                        assert!((reach - building.door_drop).abs() <= STEP_RISE * 0.5 + 1e-4);
                    }
                }
                // No scenery in any house's clearing, whichever chunk owns the
                // house (#259).
                let plan = crate::chunk_plan(&surface, coord, config.size);
                for instance in trees.iter().chain(&shrubs).chain(&rocks) {
                    let [x, _, z] = instance.position;
                    for building in plan.buildings() {
                        assert!(!building.clears(x, z, 0.0), "{building:?} {instance:?}");
                    }
                }
            }
        }
        assert!(with_steps > 0);
    }
}
