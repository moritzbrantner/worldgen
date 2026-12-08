//! The buildings (#126): asset-tooling's modular `outpost-kit` fitted to
//! `worldgen-core`'s [`BuildingPlacement`]s. Generation owns where a building
//! stands, its plan, turn, roof and collision; this crate owns how the kit's
//! compositions assemble it there and the stone foundation under it on a
//! slope. Every renderer composes buildings here: the native viewer and the
//! browser's WebGPU lane through the [`render`] layer, the WebGL 2 lane
//! through `worldgen-wasm`. Presentation only.

use std::collections::BTreeMap;

use glam::{Mat4, Quat, Vec3};
use serde::Serialize;
use serde_json::Value;
pub use worldgen_core::{BuildingPlacement, BuildingPlan, RoofVariant};

#[cfg(feature = "render")]
pub mod render;

/// A composition item: which module (and variant) stands where in the
/// plan's frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub key: String,
    pub variant: String,
    pub transform: Mat4,
}

impl Item {
    /// Roof modules take the building's roof variant; the rest keep theirs.
    pub fn is_roof(&self) -> bool {
        self.key.contains(".roof")
    }
}

/// The kit's compositions, one per [`BuildingPlan`].
#[derive(Debug, Clone, PartialEq)]
pub struct Compositions(BTreeMap<&'static str, Vec<Item>>);

/// A module of the kit: its key and variant.
pub type ModuleKey = (String, String);

impl Compositions {
    /// The compositions of the kit's `descriptor.json`.
    pub fn from_descriptor(descriptor: &Value) -> Result<Self, String> {
        let mut compositions = BTreeMap::new();
        for plan in BuildingPlan::ALL {
            let items = descriptor["compositions"][plan.composition()]["items"]
                .as_array()
                .ok_or_else(|| format!("no composition {}", plan.composition()))?
                .iter()
                .map(|item| {
                    let number = |value: &Value| value.as_f64().unwrap_or(0.0) as f32;
                    let t = &item["translation"];
                    Ok(Item {
                        key: item["key"].as_str().ok_or("item without key")?.to_owned(),
                        variant: item["variant"].as_str().unwrap_or("default").to_owned(),
                        transform: Mat4::from_rotation_translation(
                            Quat::from_rotation_y(number(&item["yawDegrees"]).to_radians()),
                            Vec3::new(number(&t[0]), number(&t[1]), number(&t[2])),
                        ),
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
            compositions.insert(plan.composition(), items);
        }
        Ok(Self(compositions))
    }

    /// Every module any composition may place, roof modules in both roof
    /// variants.
    pub fn modules(&self) -> Vec<ModuleKey> {
        let mut keys = std::collections::BTreeSet::new();
        for item in self.0.values().flatten() {
            keys.insert((item.key.clone(), item.variant.clone()));
            if item.is_roof() {
                for roof in [RoofVariant::Shingle, RoofVariant::Slate] {
                    keys.insert((item.key.clone(), roof.variant().to_owned()));
                }
            }
        }
        keys.into_iter().collect()
    }

    /// The items of a plan's composition.
    pub fn items(&self, plan: BuildingPlan) -> &[Item] {
        &self.0[plan.composition()]
    }

    /// Every module of a building as (module, world transform): roof modules
    /// take the building's roof variant where the kit has it; `has` says
    /// which modules the kit has.
    pub fn placed(
        &self,
        building: &BuildingPlacement,
        has: impl Fn(&ModuleKey) -> bool,
    ) -> Vec<(ModuleKey, Mat4)> {
        let world_from_plan = building_transform(building);
        let roof = building.roof.variant();
        self.items(building.plan)
            .iter()
            .filter_map(|item| {
                let wanted = if item.is_roof() {
                    roof
                } else {
                    item.variant.as_str()
                };
                let key = [wanted, item.variant.as_str()]
                    .into_iter()
                    .map(|variant| (item.key.clone(), variant.to_owned()))
                    .find(|key| has(key))?;
                Some((key, world_from_plan * item.transform))
            })
            .collect()
    }
}

/// The plan's frame in the world: turned by its quarter, on its base.
pub fn building_transform(building: &BuildingPlacement) -> Mat4 {
    Mat4::from_rotation_translation(
        Quat::from_rotation_y(building.yaw()),
        Vec3::from_array(building.position),
    )
}

/// The stone foundation's sides under a building on a slope, in world space:
/// its footprint and 0.1 m all round, from 0.2 m under the lowest ground up
/// to 0.1 m above the base, under the kit's plinth. UVs are metres / 2, so
/// the kit's stone keeps its scale. No top or bottom: the plinth and the
/// ground hide them. `None` where the ground is flat enough for the plinth.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Foundation {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
}

/// How deep a foundation must be before one is drawn, metres.
pub const FOUNDATION_MIN: f32 = 0.02;

pub fn foundation(building: &BuildingPlacement) -> Option<Foundation> {
    if building.foundation <= FOUNDATION_MIN {
        return None;
    }
    let [width, depth] = building.plan.footprint();
    let (hx, hz) = (width * 0.5 + 0.1, depth * 0.5 + 0.1);
    let (bottom, top) = (-building.foundation - 0.2, 0.1);
    let mut mesh = Foundation {
        positions: Vec::new(),
        normals: Vec::new(),
        uvs: Vec::new(),
        indices: Vec::new(),
    };
    for (a, b, normal) in [
        ([-hx, hz], [hx, hz], [0.0, 1.0]),
        ([hx, hz], [hx, -hz], [1.0, 0.0]),
        ([hx, -hz], [-hx, -hz], [0.0, -1.0]),
        ([-hx, -hz], [-hx, hz], [-1.0_f32, 0.0_f32]),
    ] {
        let base = mesh.positions.len() as u32;
        let length = (b[0] - a[0]).hypot(b[1] - a[1]);
        let n = Vec3::from_array(building.to_world([normal[0], 0.0, normal[1]]))
            - Vec3::from_array(building.position);
        for (along, y) in [(0.0, bottom), (1.0, bottom), (1.0, top), (0.0, top)] {
            let x = a[0] + (b[0] - a[0]) * along;
            let z = a[1] + (b[1] - a[1]) * along;
            mesh.positions.push(building.to_world([x, y, z]));
            mesh.normals.push(n.normalize().to_array());
            mesh.uvs.push([along * length * 0.5, y * 0.5]);
        }
        mesh.indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    Some(mesh)
}

/// Floats per building of [`pack`]: x, y, z, quarter, plan, roof,
/// foundation, ground rise.
pub const BUILDING_FLOATS: usize = 8;

/// Buildings packed [`BUILDING_FLOATS`] floats each, as they cross to the
/// page's WebGPU lane and back from it.
pub fn pack(buildings: &[BuildingPlacement]) -> Vec<f32> {
    buildings
        .iter()
        .flat_map(|b| {
            let plan = BuildingPlan::ALL
                .iter()
                .position(|p| *p == b.plan)
                .unwrap_or(0);
            let roof = usize::from(b.roof == RoofVariant::Slate);
            let [x, y, z] = b.position;
            [
                x,
                y,
                z,
                f32::from(b.quarter),
                plan as f32,
                roof as f32,
                b.foundation,
                b.ground_rise,
            ]
        })
        .collect()
}

/// [`pack`]'s inverse; a short tail is dropped.
pub fn unpack(packed: &[f32]) -> Vec<BuildingPlacement> {
    packed
        .as_chunks::<BUILDING_FLOATS>()
        .0
        .iter()
        .map(|f| BuildingPlacement {
            position: [f[0], f[1], f[2]],
            quarter: f[3] as u8 % 4,
            plan: BuildingPlan::ALL[(f[4] as usize).min(BuildingPlan::ALL.len() - 1)],
            roof: if f[5] >= 0.5 {
                RoofVariant::Slate
            } else {
                RoofVariant::Shingle
            },
            foundation: f[6],
            ground_rise: f[7],
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn building(quarter: u8, foundation: f32) -> BuildingPlacement {
        BuildingPlacement {
            position: [10.0, 2.0, -4.0],
            quarter,
            plan: BuildingPlan::Farmhouse,
            roof: RoofVariant::Slate,
            ground_rise: foundation + 0.4,
            foundation,
        }
    }

    #[test]
    fn packing_round_trips() {
        let buildings = vec![building(1, 0.0), building(3, 1.25)];
        assert_eq!(unpack(&pack(&buildings)), buildings);
    }

    #[test]
    fn foundations_reach_under_the_lowest_ground_and_face_out() {
        assert!(foundation(&building(0, 0.0)).is_none());
        for quarter in 0..4 {
            let b = building(quarter, 1.5);
            let mesh = foundation(&b).unwrap();
            let low = mesh.positions.iter().map(|p| p[1]).fold(f32::MAX, f32::min);
            assert!((low - (2.0 - 1.5 - 0.2)).abs() < 1e-5);
            for (p, n) in mesh.positions.iter().zip(&mesh.normals) {
                // Outward: from the centre towards the side.
                let out = (p[0] - 10.0) * n[0] + (p[2] + 4.0) * n[2];
                assert!(out > 0.0, "{quarter} {p:?} {n:?}");
            }
        }
    }

    #[test]
    fn a_descriptor_composes_its_plans_with_the_roof_variant() {
        let descriptor = serde_json::json!({ "compositions": {
            "house": { "items": [
                { "key": "outpost.kit.wall", "translation": [0, 0, 3], "variant": "default", "yawDegrees": 0 },
                { "key": "outpost.kit.roof", "translation": [1, 0, 0], "variant": "default", "yawDegrees": 90 },
            ]},
            "farmhouse": { "items": [] },
            "smithy": { "items": [] },
        }});
        let compositions = Compositions::from_descriptor(&descriptor).unwrap();
        assert_eq!(compositions.modules().len(), 3);
        let house = BuildingPlacement {
            plan: BuildingPlan::House,
            ..building(1, 0.0)
        };
        let placed = compositions.placed(&house, |_| true);
        assert_eq!(placed[1].0, ("outpost.kit.roof".into(), "slate".into()));
        // The wall's +z face turns with the building: quarter 1 faces +x.
        let wall = placed[0].1.transform_point3(Vec3::ZERO);
        assert!(
            (wall - Vec3::new(13.0, 2.0, -4.0)).length() < 1e-5,
            "{wall}"
        );
        // A kit without the slate roof keeps the item's own.
        let placed = compositions.placed(&house, |key| key.1 != "slate");
        assert_eq!(placed[1].0.1, "default");
    }
}
