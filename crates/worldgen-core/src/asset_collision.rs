//! Producer meshes, in metres in each asset's own frame. Generation only
//! selects and places them. No renderer or asynchronously fetched kit is
//! needed to run the physics probe, build a chunk or replay the seed.
use crate::{
    BuildingPlacement, Fixture, Furnishing, STEP_GOING, STEP_LANDING, STEP_RISE, STEP_WIDTH,
};
use glam::{Mat4, Vec3};
use serde::Deserialize;
use std::{collections::BTreeMap, sync::OnceLock};

#[derive(Deserialize)]
struct Mesh {
    vertices: Vec<[f32; 3]>,
    triangles: Vec<[u32; 3]>,
}
/// Convex solids: each piece is the hull of the vertices it names.
#[derive(Deserialize, Default)]
struct Solids {
    vertices: Vec<[f32; 3]>,
    pieces: Vec<Vec<u32>>,
}
impl Solids {
    fn each(&self) -> impl Iterator<Item = impl Iterator<Item = [f32; 3]>> {
        let corner = |&i: &u32| self.vertices[i as usize];
        self.pieces.iter().map(move |p| p.iter().map(corner))
    }
}
#[derive(Deserialize)]
struct Bounds {
    min: [f32; 3],
    max: [f32; 3],
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Model {
    variant: String,
    body: Mesh,
    /// None for what a body walks through.
    #[serde(default)]
    solids: Solids,
    bounds: Bounds,
    yaw_degrees: f32,
}
#[derive(Deserialize)]
struct Foundation {
    height: f32,
    body: Mesh,
    solids: Solids,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entrance {
    translation: [f32; 3],
    yaw_degrees: f32,
}
#[derive(Deserialize)]
struct Plan {
    shell: Mesh,
    solids: Solids,
    foundations: Vec<Foundation>,
    entrances: Vec<Entrance>,
}
#[derive(Deserialize)]
struct Catalog {
    schema: String,
    poses: BTreeMap<String, f32>,
    models: BTreeMap<String, Model>,
    plans: BTreeMap<String, Plan>,
    ramps: BTreeMap<u8, Mesh>,
}
fn catalog() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let data: Catalog = serde_json::from_str(include_str!("../data/collision.json"))
            .expect("baked kit collision");
        assert_eq!(data.schema, "kit-collision-v1");
        data
    })
}

pub fn interior_assets() -> impl Iterator<Item = (&'static str, &'static str)> {
    catalog()
        .models
        .iter()
        .map(|(key, model)| (key.as_str(), model.variant.as_str()))
}

pub fn module_pose(key: &str) -> Mat4 {
    Mat4::from_rotation_y(
        catalog()
            .poses
            .get(key)
            .copied()
            .unwrap_or_default()
            .to_radians(),
    )
}

impl Fixture {
    /// Same pivot, axis convention, scaling and orientation on both paths.
    pub fn transform(self) -> Mat4 {
        let model = &catalog().models[self.kind.key()];
        let min = Vec3::from(model.bounds.min);
        let size = Vec3::from(model.bounds.max) - min;
        let pivot = min + size * Vec3::new(0.5, 0.0, 0.5);
        Mat4::from_translation(self.base.into())
            * Mat4::from_rotation_y(f32::from(self.quarter) * std::f32::consts::FRAC_PI_2)
            * Mat4::from_scale(self.size.into())
            * Mat4::from_rotation_y(model.yaw_degrees.to_radians())
            * Mat4::from_scale(size.recip())
            * Mat4::from_translation(-pivot)
    }
}

/// The footing a building's walls reach down with; none on flat ground.
fn footing<'a>(plan: &'a Plan, placement: &BuildingPlacement) -> Option<&'a Foundation> {
    let depth = placement.socle_depth();
    (depth > 0.0).then(|| {
        plan.foundations
            .iter()
            .find(|f| f.height + 1e-4 >= depth)
            .or_else(|| plan.foundations.last())
            .expect("kit foundations")
    })
}

/// The ramps over a building's door steps, in its plan's frame: the supplied
/// approach fitted to local grade. Its toe is buried below the terrain so tiny
/// heightfield interpolation differences leave no vertical lip.
fn approaches(
    plan: &'static Plan,
    placement: &BuildingPlacement,
) -> impl Iterator<Item = (&'static Mesh, Mat4)> {
    let ramp = &catalog().ramps[&placement.treads().max(1)];
    let drop = placement.door_drop + 0.10;
    plan.entrances.iter().map(move |entrance| {
        let transform = Mat4::from_translation(entrance.translation.into())
            * Mat4::from_rotation_y(entrance.yaw_degrees.to_radians())
            * Mat4::from_scale(Vec3::new(1.0, drop, 1.0));
        (ramp, transform)
    })
}

/// A building's collision as one closed triangle mesh in world space: vertices
/// and triangles. It is hollow; a body that must not stay inside takes
/// [`building_solids`].
pub fn building_massing(placement: &BuildingPlacement) -> (Vec<f32>, Vec<u32>) {
    let data = catalog();
    let plan = &data.plans[placement.plan.composition()];
    let (mut positions, mut indices) = (Vec::new(), Vec::new());
    let mut place =
        |mesh: &Mesh, transform: Mat4| {
            let offset = (positions.len() / 3) as u32;
            positions.extend(mesh.vertices.iter().flat_map(|&v| {
                placement.to_world(transform.transform_point3(v.into()).to_array())
            }));
            indices.extend(mesh.triangles.iter().flatten().map(|i| offset + i));
        };
    place(&plan.shell, Mat4::IDENTITY);
    if let Some(footing) = footing(plan, placement) {
        place(&footing.body, Mat4::IDENTITY);
    }
    for item in placement.plan.fixtures() {
        place(&data.models[item.kind.key()].body, item.transform());
    }
    for (ramp, transform) in approaches(plan, placement) {
        place(ramp, transform);
    }
    (positions, indices)
}

/// How wide a person is, metres: nobody gets into a narrower gap on purpose.
const PERSON: f32 = 0.7;

fn bounds(corners: &[f32]) -> [Vec3; 2] {
    let corners = corners.as_chunks::<3>().0.iter().map(|&p| Vec3::from(p));
    corners.fold([Vec3::MAX, Vec3::MIN], |[low, high], p| {
        [low.min(p), high.max(p)]
    })
}

/// Boxes that fill the gaps narrower than a [`PERSON`] between a piece of
/// furniture and the walls beside it, as high as the piece: whoever jumped
/// into one would be wedged there.
fn wall_gaps(piece: &[f32], walls: &[Vec<f32>]) -> Vec<Vec<f32>> {
    let [low, high] = bounds(piece);
    let mut gaps = Vec::new();
    for wall in walls {
        let [from, to] = bounds(wall);
        // What a body on the floor stands against, not a lintel or the hearth's stone.
        if from.y > low.y + 0.5 || to.y < high.y {
            continue;
        }
        for (along, across) in [(Vec3::X, Vec3::Z), (Vec3::Z, Vec3::X)] {
            let beside = high.min(to).dot(across) - low.max(from).dot(across);
            // From the piece's far side almost through the wall: whoever is put into the piece
            // comes up on top of it instead of out between the two.
            let into = Vec3::splat(0.02);
            for (gap, start, end) in [(from - high, low, to - into), (low - to, from + into, high)]
            {
                let gap = gap.dot(along);
                if beside <= 0.0 || gap <= 0.0 || gap >= PERSON {
                    continue;
                }
                let least = start * along + low.max(from) * across + low * Vec3::Y;
                let most = end * along + high.min(to) * across + high * Vec3::Y;
                let corner = |i: u32| {
                    let pick = |bit: u32| if i & bit == 0 { 0.0 } else { 1.0 };
                    least + (most - least) * Vec3::new(pick(1), pick(2), pick(4))
                };
                gaps.push((0..8).flat_map(|i| corner(i).to_array()).collect());
            }
        }
    }
    gaps
}

/// A building's collision as convex solids in its plan's frame
/// ([`BuildingPlacement::to_world`] places them), closer to the drawn models
/// than [`building_massing`]: the corners of every solid, x, y and z in metres.
/// Each solid is the convex hull of its corners.
pub fn building_solids(placement: &BuildingPlacement) -> Vec<Vec<f32>> {
    let data = catalog();
    let plan = &data.plans[placement.plan.composition()];
    let placed = |corners: &mut dyn Iterator<Item = [f32; 3]>, transform: Mat4| -> Vec<f32> {
        corners
            .flat_map(|v| transform.transform_point3(v.into()).to_array())
            .collect()
    };
    let mut solids: Vec<Vec<f32>> = Vec::new();
    solids.extend(
        plan.solids
            .each()
            .map(|mut s| placed(&mut s, Mat4::IDENTITY)),
    );
    if let Some(footing) = footing(plan, placement) {
        solids.extend(
            footing
                .solids
                .each()
                .map(|mut s| placed(&mut s, Mat4::IDENTITY)),
        );
    }
    // The floor's strips lie edge to edge: one solid, without joints to catch on.
    let (mut floor, mut furniture) = (Vec::new(), Vec::new());
    for item in placement.plan.fixtures() {
        for mut solid in data.models[item.kind.key()].solids.each() {
            let corners = placed(&mut solid, item.transform());
            if item.kind == Furnishing::Floor {
                floor.extend(corners);
            } else {
                furniture.push(corners);
            }
        }
    }
    let gaps: Vec<_> = furniture
        .iter()
        .flat_map(|piece| wall_gaps(piece, &solids))
        .collect();
    solids.push(floor);
    solids.extend(furniture);
    solids.extend(gaps);
    // Level with the floor as far as the drawn landing and first tread, then down over the edges
    // of the treads and into the ground: feet neither sink into the steps nor meet a lip.
    let [_, front] = placement.plan.door();
    let landing = STEP_LANDING + STEP_GOING * f32::from(placement.treads().min(1));
    let down = placement.door_drop + 0.10;
    let toe = landing + down * STEP_GOING / STEP_RISE;
    let half = STEP_WIDTH * 0.5;
    solids.push(
        [(-0.2, 0.0), (landing, 0.0), (toe, -down), (-0.2, -down)]
            .into_iter()
            .flat_map(|(out, y)| [-half, y, front + out, half, y, front + out])
            .collect(),
    );
    solids
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BuildingPlan, RoofVariant};

    /// Every solid has a volume, reaches as low and as high as the massing does or lower, and the
    /// room, the doorway and its approach stay free of them.
    #[test]
    fn solids_stand_where_the_massing_does_and_leave_the_way_in_free() {
        for plan in BuildingPlan::ALL {
            for foundation in [0.0, 0.7] {
                let placement = BuildingPlacement {
                    position: [0.0; 3],
                    yaw: 0.0,
                    plan,
                    roof: RoofVariant::Shingle,
                    ground_rise: 0.0,
                    foundation,
                    door_drop: 0.6,
                };
                let solids = building_solids(&placement);
                let [low, high] = bounds(&solids.concat());
                let (massing, _) = building_massing(&placement);
                let [low_before, high_before] = bounds(&massing);
                assert!((high.y - high_before.y).abs() < 0.02, "{plan:?} {high}");
                assert!(low.y <= low_before.y + 1e-3, "{plan:?} {low}");
                // The eaves and verges stand out as drawn: no more than half a metre.
                assert!((low - low_before).abs().max_element() < 0.5, "{plan:?}");
                let [_, front] = plan.door();
                for solid in &solids {
                    let [low, high] = bounds(solid);
                    assert!((high - low).min_element() > 0.05, "{plan:?} {low} {high}");
                    // From before the door to the middle of the room, 70 cm wide and 1.8 m high.
                    let free = low.x > 0.35
                        || high.x < -0.35
                        || low.y > 1.85
                        || high.y < 0.05
                        || low.z > front + 1.5
                        || high.z < 0.5;
                    assert!(free, "{plan:?}: {low} to {high} stands in the way in");
                }
            }
        }
    }
}
