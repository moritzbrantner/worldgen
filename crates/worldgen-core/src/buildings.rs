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

use crate::{
    ChunkConfig, ChunkCoord, FinalSurface, TerrainSurface, cell_units, chunk_origin, seeds::Layer,
};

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
        WALL_TOP + span * 0.5 * (30.0_f32).to_radians().tan() + 0.185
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
    /// The footprint's centre on its base: [`PLINTH_BURY`] under the highest
    /// ground below the footprint, so the uphill side buries no more than
    /// that much of the kit's 0.5 m plinth (on flat enough ground, the lowest
    /// ground).
    pub position: [f32; 3],
    /// Quarter turns about +y (0–3), counter-clockwise seen from above:
    /// the plan's +z (its door side) faces `[sin, cos]` of `quarter × 90°`.
    pub quarter: u8,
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
    /// The plan's footprint turned by `quarter`: its extent along world x
    /// and z.
    pub fn extent(&self) -> [f32; 2] {
        let [width, depth] = self.plan.footprint();
        if self.quarter.is_multiple_of(2) {
            [width, depth]
        } else {
            [depth, width]
        }
    }

    /// The yaw in radians (`quarter` × 90°).
    pub fn yaw(&self) -> f32 {
        f32::from(self.quarter) * std::f32::consts::FRAC_PI_2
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

    /// Whether world `(x, z)` lies in [`Self::clearing`] at `margin`.
    pub fn clears(&self, x: f32, z: f32, margin: f32) -> bool {
        in_clearing(&self.clearing(margin), x, z)
    }

    /// A point of the plan's frame (x, y, z from the footprint's centre on
    /// the base) in world space.
    pub fn to_world(&self, [x, y, z]: [f32; 3]) -> [f32; 3] {
        let (sin, cos) = self.yaw().sin_cos();
        let [px, py, pz] = self.position;
        [px + x * cos + z * sin, py + y, pz - x * sin + z * cos]
    }
}

/// How deep a foundation must be before socles are drawn under the walls,
/// metres: shallower, the kit's plinth meets the ground.
pub const SOCLE_MIN: f32 = 0.02;

/// Whether world `(x, z)` lies in a [`BuildingPlacement::clearing`].
pub fn in_clearing(&[cx, cz, hx, hz, yaw]: &[f32; 5], x: f32, z: f32) -> bool {
    let (sin, cos) = yaw.sin_cos();
    let (dx, dz) = (x - cx, z - cz);
    // The inverse of `to_world`'s turn.
    let (local_x, local_z) = (dx * cos - dz * sin, dx * sin + dz * cos);
    local_x.abs() <= hx && local_z.abs() <= hz
}

/// How much of a chunk a building's spot may wander from the chunk's centre.
const SPOT_RANGE: f32 = 0.36;

/// The building of a chunk, if it has one: at the spot the overhang arch
/// stood on (the same cell hash and the same share of chunks), turned so the
/// ground under it is the flattest, and none where its footprint would
/// stand in water.
pub fn generate_building(
    coord: ChunkCoord,
    config: ChunkConfig,
    surface: &TerrainSurface,
) -> Option<BuildingPlacement> {
    if surface.source() == crate::SurfaceSource::GeologicalValley {
        return None;
    }
    let seed = surface.field.shared(Layer::Terrain);
    let [present, u, v, choice] = cell_units(coord.x, coord.z, seed, 0xca7e_0001);
    if present < 0.78 {
        return None;
    }
    let [roof, turn, _, _] = cell_units(coord.x, coord.z, seed, 0xb17d_0002);
    let [origin_x, origin_z] = chunk_origin(coord, config.size);
    let x = origin_x + config.size * (0.5 - SPOT_RANGE * 0.5 + u * SPOT_RANGE);
    let z = origin_z + config.size * (0.5 - SPOT_RANGE * 0.5 + v * SPOT_RANGE);
    let plan = if choice < 0.45 {
        BuildingPlan::House
    } else if choice < 0.75 {
        BuildingPlan::Farmhouse
    } else {
        BuildingPlan::Smithy
    };
    let roof = if roof < 0.6 {
        RoofVariant::Shingle
    } else {
        RoofVariant::Slate
    };
    // Around the spot, every 4 m up to 8 m away, every quarter turn: the
    // footing with the least rise of the ground over its base wins, then the
    // one nearest the spot, then the first turn from the hashed one.
    let first = (turn * 4.0) as u8 % 4;
    let mut best: Option<(f32, f32, BuildingPlacement)> = None;
    for dz in -2..=2 {
        for dx in -2..=2 {
            let offset = [dx as f32 * SEARCH_STEP, dz as f32 * SEARCH_STEP];
            let distance = offset[0].hypot(offset[1]);
            for step in 0..4 {
                let placement = BuildingPlacement {
                    position: [x + offset[0], 0.0, z + offset[1]],
                    quarter: (first + step) % 4,
                    plan,
                    roof,
                    ground_rise: 0.0,
                    foundation: 0.0,
                    door_drop: 0.0,
                };
                let Some((_, rise)) = footing(&placement, surface, 2) else {
                    continue;
                };
                if best.is_none_or(|(r, d, _)| (rise, distance) < (r, d)) {
                    best = Some((rise, distance, placement));
                }
            }
        }
    }
    let (_, _, mut placement) = best?;
    let (low, rise) = footing(&placement, surface, 4)?;
    let base = (low + rise - PLINTH_BURY).max(low);
    placement.position[1] = base;
    placement.ground_rise = rise;
    placement.foundation = base - low;
    // The ground on the first tread's line, in front of the door.
    let [door_x, door_z] = plan.door();
    let [x, _, z] = placement.to_world([door_x, 0.0, door_z + STEP_LANDING + STEP_GOING * 0.5]);
    placement.door_drop = (base - surface.height(x, z)).max(0.0);
    Some(placement)
}

/// How much of the kit's 0.5 m plinth the ground may hide on a building's
/// uphill side, metres.
pub const PLINTH_BURY: f32 = 0.4;

/// How far around its spot a building may move to find flatter ground,
/// per step (two steps each way), metres.
const SEARCH_STEP: f32 = 4.0;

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

/// The building's collision: a closed trimesh of its foundation and walls
/// (a box from the lowest ground to the wall top over the footprint), its
/// gable roof (a prism to the ridge), its chimney and, where the ground falls
/// away in front of the door, its steps (a ramp).
pub fn building_massing(placement: &BuildingPlacement) -> (Vec<f32>, Vec<u32>) {
    let [width, depth] = placement.plan.footprint();
    let (hx, hz) = (width * 0.5, depth * 0.5);
    let ridge = placement.plan.ridge_top();
    // Plan-frame vertices: the walls' box, then the ridge's two ends.
    let bottom = -placement.foundation;
    let mut local = vec![
        [-hx, bottom, -hz],
        [hx, bottom, -hz],
        [hx, bottom, hz],
        [-hx, bottom, hz],
        [-hx, WALL_TOP, -hz],
        [hx, WALL_TOP, -hz],
        [hx, WALL_TOP, hz],
        [-hx, WALL_TOP, hz],
    ];
    if placement.plan.ridge_along_x() {
        local.extend([[-hx, ridge, 0.0], [hx, ridge, 0.0]]);
    } else {
        local.extend([[0.0, ridge, -hz], [0.0, ridge, hz]]);
    }
    let mut positions: Vec<f32> = local
        .into_iter()
        .flat_map(|point| placement.to_world(point))
        .collect();
    // Outward-facing triangles (counter-clockwise seen from outside).
    let mut indices = vec![
        0, 1, 2, 0, 2, 3, // floor, facing down
        0, 4, 5, 0, 5, 1, // -z wall
        1, 5, 6, 1, 6, 2, // +x wall
        2, 6, 7, 2, 7, 3, // +z wall
        3, 7, 4, 3, 4, 0, // -x wall
    ];
    if placement.plan.ridge_along_x() {
        // Slopes down to -z and +z; gables at -x and +x.
        indices.extend([4, 8, 9, 4, 9, 5, 6, 9, 8, 6, 8, 7, 4, 7, 8, 5, 9, 6]);
    } else {
        // Slopes down to -x and +x; gables at -z and +z.
        indices.extend([4, 7, 9, 4, 9, 8, 5, 8, 9, 5, 9, 6, 4, 8, 5, 6, 9, 7]);
    }
    // The chimney with its socle (#146): a box from under the socle to its
    // top, standing out of its wall.
    let ([cx, cz], yaw) = placement.plan.chimney();
    let (sin, cos) = yaw.to_radians().sin_cos();
    let chimney = |[x, y, z]: [f32; 3]| [cx + x * cos + z * sin, y, cz - x * sin + z * cos];
    let low = -placement.socle_depth().max(0.3);
    let (w, d) = (CHIMNEY_HALF_WIDTH, CHIMNEY_DEPTH);
    let corners = [
        [-w, low, 0.0],
        [w, low, 0.0],
        [w, low, d],
        [-w, low, d],
        [-w, CHIMNEY_TOP, 0.0],
        [w, CHIMNEY_TOP, 0.0],
        [w, CHIMNEY_TOP, d],
        [-w, CHIMNEY_TOP, d],
    ]
    .map(chimney);
    push_solid(
        placement,
        &mut positions,
        &mut indices,
        &corners,
        &BOX_FACES,
    );
    // The door steps: a ramp from the threshold down to the ground in front.
    let treads = placement.treads();
    if treads > 0 {
        let [door_x, door_z] = placement.plan.door();
        let (w, h) = (STEP_WIDTH * 0.5, STEP_RISE * f32::from(treads));
        let reach = door_z + STEP_LANDING + STEP_GOING * f32::from(treads);
        let ramp = [
            [door_x - w, 0.0, door_z],
            [door_x + w, 0.0, door_z],
            [door_x - w, -h, door_z],
            [door_x + w, -h, door_z],
            [door_x - w, -h, reach],
            [door_x + w, -h, reach],
        ];
        push_solid(placement, &mut positions, &mut indices, &ramp, &RAMP_FACES);
    }
    (positions, indices)
}

/// A box's faces over its corners: the bottom four, then the top four in
/// the same order.
const BOX_FACES: [&[u32]; 6] = [
    &[0, 1, 2, 3],
    &[4, 5, 6, 7],
    &[0, 1, 5, 4],
    &[1, 2, 6, 5],
    &[2, 3, 7, 6],
    &[3, 0, 4, 7],
];

/// A ramp's faces over its corners: the top edge at the wall, the bottom
/// edge at the wall, the bottom edge in front.
const RAMP_FACES: [&[u32]; 5] = [
    &[0, 1, 5, 4],
    &[2, 3, 5, 4],
    &[0, 1, 3, 2],
    &[0, 2, 4],
    &[1, 3, 5],
];

/// Appends a convex solid of plan-frame `corners` and polygon `faces` (each
/// a fan over its corners, in either order) to the massing, every triangle
/// turned to face away from the solid's centre.
fn push_solid(
    placement: &BuildingPlacement,
    positions: &mut Vec<f32>,
    indices: &mut Vec<u32>,
    corners: &[[f32; 3]],
    faces: &[&[u32]],
) {
    let base = (positions.len() / 3) as u32;
    let n = corners.len() as f32;
    let centre = corners.iter().fold([0.0; 3], |c, p| {
        [c[0] + p[0] / n, c[1] + p[1] / n, c[2] + p[2] / n]
    });
    let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    for face in faces {
        for k in 1..face.len() - 1 {
            let [a, b, c] = [face[0], face[k], face[k + 1]];
            let [pa, pb, pc] = [a, b, c].map(|i| corners[i as usize]);
            let (u, v) = (sub(pb, pa), sub(pc, pa));
            let normal = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ];
            let out = sub(pa, centre);
            let outward = normal[0] * out[0] + normal[1] * out[1] + normal[2] * out[2] > 0.0;
            indices.extend(if outward { [a, b, c] } else { [a, c, b] }.map(|i| base + i));
        }
    }
    positions.extend(corners.iter().flat_map(|&p| placement.to_world(p)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WorldConfig;

    fn surface() -> TerrainSurface {
        TerrainSurface::new(WorldConfig::from_seed_text("green hills"))
    }

    fn buildings() -> Vec<BuildingPlacement> {
        let config = ChunkConfig::new(64.0, 16).unwrap();
        let surface = surface();
        (-8..8)
            .flat_map(|z| (-8..8).map(move |x| ChunkCoord::new(x, z)))
            .filter_map(|coord| generate_building(coord, config, &surface))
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
                // Never buried beyond the plinth's allowance.
                assert!(ground <= base + PLINTH_BURY + 1e-4, "{building:?}");
                assert!(!surface.water(x, z).is_wet());
            }
        }
        // The flattest footing around the spot keeps foundations low: most
        // need none or under a metre.
        let low = placed.iter().filter(|b| b.foundation < 1.0).count();
        assert!(low * 10 >= placed.len() * 9, "{low} of {}", placed.len());
    }

    #[test]
    fn placement_is_deterministic_and_turns_the_footprint() {
        assert_eq!(buildings(), buildings());
        let building = buildings()[0];
        let [width, depth] = building.plan.footprint();
        let extent = building.extent();
        assert_eq!(extent[0] * extent[1], width * depth);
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
            for quarter in 0..4 {
                let placement = BuildingPlacement {
                    position: [10.0, 2.0, -5.0],
                    quarter,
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
                let [width, depth] = plan.footprint();
                let span = if plan.ridge_along_x() { depth } else { width };
                let roof = 0.5 * span * (plan.ridge_top() - WALL_TOP) * (width * depth / span);
                let chimney = 2.0 * CHIMNEY_HALF_WIDTH * CHIMNEY_DEPTH * (CHIMNEY_TOP + 0.3);
                // Two treads down 0.6 m: a ramp 0.5 m high over 0.82 m.
                assert_eq!(placement.treads(), 2);
                let steps = 0.5 * 0.5 * (STEP_LANDING + 2.0 * STEP_GOING) * STEP_WIDTH;
                let expected = width * depth * WALL_TOP + roof + chimney + steps;
                assert!(
                    (volume - expected).abs() < 1e-2 * expected,
                    "{plan:?} {volume}"
                );
                let top = positions
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|p| p[1])
                    .fold(f32::MIN, f32::max);
                assert!((top - 2.0 - plan.ridge_top().max(CHIMNEY_TOP)).abs() < 1e-4);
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
                let Some(building) = generate_building(coord, config, &surface) else {
                    continue;
                };
                let treads = building.treads();
                with_steps += usize::from(treads > 0);
                // The treads end within half a rise of the ground, unless the
                // drop is past the kit's four.
                let reach = f32::from(treads) * STEP_RISE;
                if treads < MAX_TREADS {
                    assert!((reach - building.door_drop).abs() <= STEP_RISE * 0.5 + 1e-4);
                }
                // The whole clearing is in the building's own chunk, so a chunk
                // clears its scenery alone.
                let [cx, cz, hx, hz, _] = building.clearing(3.0);
                let reach = hx.hypot(hz);
                let [ox, oz] = crate::chunk_origin(coord, config.size);
                assert!(
                    cx - reach >= ox && cx + reach <= ox + config.size,
                    "{building:?}"
                );
                assert!(
                    cz - reach >= oz && cz + reach <= oz + config.size,
                    "{building:?}"
                );
                let (trees, shrubs, rocks) = crate::generate_instances(coord, config, &surface);
                for instance in trees.iter().chain(&shrubs).chain(&rocks) {
                    let [x, _, z] = instance.position;
                    assert!(!building.clears(x, z, 0.0), "{building:?} {instance:?}");
                }
            }
        }
        assert!(with_steps > 0);
    }
}
