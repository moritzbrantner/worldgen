//! Producer meshes, in metres in each asset's own frame. Generation only
//! selects and places them. No renderer or asynchronously fetched kit is
//! needed to run the physics probe, build a chunk or replay the seed.
use crate::{BuildingPlacement, Fixture};
use glam::{Mat4, Vec3};
use serde::Deserialize;
use std::{collections::BTreeMap, sync::OnceLock};

#[derive(Deserialize)]
struct Mesh {
    vertices: Vec<[f32; 3]>,
    triangles: Vec<[u32; 3]>,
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
    bounds: Bounds,
    yaw_degrees: f32,
}
#[derive(Deserialize)]
struct Foundation {
    height: f32,
    body: Mesh,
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
    let depth = placement.socle_depth();
    if depth > 0.0 {
        let footing = plan
            .foundations
            .iter()
            .find(|f| f.height + 1e-4 >= depth)
            .or_else(|| plan.foundations.last())
            .expect("kit foundations");
        place(&footing.body, Mat4::IDENTITY);
    }
    for item in placement.plan.fixtures() {
        place(&data.models[item.kind.key()].body, item.transform());
    }
    // Fit the supplied approach to local grade. Bury its toe below the terrain
    // so tiny heightfield interpolation differences leave no vertical lip.
    for entrance in &plan.entrances {
        place(
            &data.ramps[&placement.treads().max(1)],
            Mat4::from_translation(entrance.translation.into())
                * Mat4::from_rotation_y(entrance.yaw_degrees.to_radians())
                * Mat4::from_scale(Vec3::new(1.0, placement.door_drop + 0.10, 1.0)),
        );
    }
    (positions, indices)
}
