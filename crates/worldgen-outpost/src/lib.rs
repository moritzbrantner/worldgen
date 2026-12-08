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
use worldgen_core::MAX_TREADS;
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

/// A module of the kit: its key and variant.
pub type ModuleKey = (String, String);

/// The levels of detail a building is drawn at (asset-tooling #992): the
/// kit's modules (`lod0`), their coarser variants (`lod1`–`lod3`) and one
/// impostor mesh.
pub const LEVELS: [&str; 5] = ["lod0", "lod1", "lod2", "lod3", "impostor"];
/// [`LEVELS`]' index of the impostor.
pub const IMPOSTOR: usize = 4;

/// The kit's GPU tiers (its `lodPolicy`): which levels each draws and how
/// much larger on screen a level must be there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tier {
    #[default]
    High,
    Mid,
    Low,
}

impl Tier {
    /// The tier of a render-engine quality profile's name (`high`, `medium`,
    /// `low`).
    pub fn of_quality(name: &str) -> Self {
        match name {
            "low" => Self::Low,
            "medium" => Self::Mid,
            _ => Self::High,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::High => "high",
            Self::Mid => "mid",
            Self::Low => "low",
        }
    }
}

/// One level of a plan's `lodChain`.
#[derive(Debug, Clone, PartialEq)]
struct Level {
    /// Index into [`LEVELS`].
    level: usize,
    min_screen_size: f32,
    tiers: Vec<String>,
}

/// A socle under a wall, corner or chimney: its module family
/// (`outpost.kit.foundation`, `-half`, `-corner`, `-chimney`) and where it
/// stands in the plan's frame. Its height variant follows the building.
#[derive(Debug, Clone, PartialEq)]
pub struct Footing {
    pub family: String,
    pub transform: Mat4,
}

/// One plan's composition: its modules at every level, its socles and door
/// steps, and its level-of-detail chain.
#[derive(Debug, Clone, PartialEq)]
struct Composition {
    items: Vec<Item>,
    /// Per coarser level (`lod1`–`lod3`), each item's variant; empty for a
    /// kit without levels.
    item_levels: [Vec<String>; 3],
    impostor: Option<String>,
    footings: Vec<Footing>,
    steps: Vec<Mat4>,
    levels: Vec<Level>,
    /// The bounding sphere's centre in the plan's frame and its radius.
    sphere: (Vec3, f32),
}

/// The kit's compositions, one per [`BuildingPlan`], and its socle heights.
#[derive(Debug, Clone, PartialEq)]
pub struct Compositions {
    plans: BTreeMap<&'static str, Composition>,
    /// The socles' heights, metres, ascending (the kit's `footings`).
    socle_heights: Vec<f32>,
    tier_scales: BTreeMap<String, f32>,
}

/// One module of a building as drawn: the module, its world transform and
/// whether its shingle stands in for the building's slate (the kit's coarser
/// roofs are shingle only; the renderers draw them in slate).
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub key: ModuleKey,
    pub transform: Mat4,
    pub slate: bool,
}

fn number(value: &Value) -> f32 {
    value.as_f64().unwrap_or(0.0) as f32
}

fn placement_transform(item: &Value) -> Mat4 {
    let t = &item["translation"];
    Mat4::from_rotation_translation(
        Quat::from_rotation_y(number(&item["yawDegrees"]).to_radians()),
        Vec3::new(number(&t[0]), number(&t[1]), number(&t[2])),
    )
}

impl Compositions {
    /// The compositions of the kit's `descriptor.json` (v1, or v2 with
    /// levels, socles and steps, #146).
    pub fn from_descriptor(descriptor: &Value) -> Result<Self, String> {
        let mut plans = BTreeMap::new();
        for plan in BuildingPlan::ALL {
            let composition = &descriptor["compositions"][plan.composition()];
            let items = composition["items"]
                .as_array()
                .ok_or_else(|| format!("no composition {}", plan.composition()))?
                .iter()
                .map(|item| {
                    Ok(Item {
                        key: item["key"].as_str().ok_or("item without key")?.to_owned(),
                        variant: item["variant"].as_str().unwrap_or("default").to_owned(),
                        transform: placement_transform(item),
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
            let item_levels = ["lod1", "lod2", "lod3"].map(|level| {
                composition["itemLevels"][level]
                    .as_array()
                    .map(|variants| {
                        variants
                            .iter()
                            .map(|v| v.as_str().unwrap_or("").to_owned())
                            .collect()
                    })
                    .unwrap_or_default()
            });
            let footings = composition["foundations"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|footing| {
                    Some(Footing {
                        family: format!("outpost.kit.{}", footing["module"].as_str()?),
                        transform: placement_transform(footing),
                    })
                })
                .collect();
            let steps = composition["steps"]
                .as_array()
                .into_iter()
                .flatten()
                .map(placement_transform)
                .collect();
            let chain = &composition["lodChain"];
            let levels = chain["levels"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|level| {
                    let name = level["level"].as_str()?;
                    Some(Level {
                        level: LEVELS.iter().position(|l| *l == name)?,
                        min_screen_size: number(&level["minScreenSize"]),
                        tiers: level["tiers"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|t| t.as_str().map(str::to_owned))
                            .collect(),
                    })
                })
                .collect();
            let centre = &chain["boundingSphere"]["center"];
            let sphere = (
                Vec3::new(number(&centre[0]), number(&centre[1]), number(&centre[2])),
                number(&chain["boundingSphere"]["radius"]),
            );
            plans.insert(
                plan.composition(),
                Composition {
                    items,
                    item_levels,
                    impostor: composition["impostor"]["key"].as_str().map(str::to_owned),
                    footings,
                    steps,
                    levels,
                    sphere,
                },
            );
        }
        let socle_heights = descriptor["footings"]["foundationHeights"]
            .as_array()
            .into_iter()
            .flatten()
            .map(number)
            .collect();
        let tier_scales = descriptor["lodPolicy"]["tiers"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(name, tier)| (name.clone(), number(&tier["minScreenSizeScale"]).max(1e-3)))
            .collect();
        Ok(Self {
            plans,
            socle_heights,
            tier_scales,
        })
    }

    /// Every module any composition may place at any level: roof modules in
    /// both roof variants, impostors in both, every socle height and every
    /// flight of steps.
    pub fn modules(&self) -> Vec<ModuleKey> {
        let mut keys = std::collections::BTreeSet::new();
        for composition in self.plans.values() {
            for item in &composition.items {
                keys.insert((item.key.clone(), item.variant.clone()));
                if item.is_roof() {
                    for roof in [RoofVariant::Shingle, RoofVariant::Slate] {
                        keys.insert((item.key.clone(), roof.variant().to_owned()));
                    }
                }
            }
            for (i, item) in composition.items.iter().enumerate() {
                for variants in &composition.item_levels {
                    if let Some(variant) = variants.get(i).filter(|v| !v.is_empty()) {
                        keys.insert((item.key.clone(), variant.clone()));
                    }
                }
            }
            if let Some(impostor) = &composition.impostor {
                for roof in [RoofVariant::Shingle, RoofVariant::Slate] {
                    keys.insert((impostor.clone(), roof.variant().to_owned()));
                }
            }
            for footing in &composition.footings {
                for &height in &self.socle_heights {
                    keys.insert((socle_key(&footing.family, height), "default".to_owned()));
                }
            }
            if !composition.steps.is_empty() {
                for treads in 1..=MAX_TREADS {
                    keys.insert((steps_key(treads), "default".to_owned()));
                }
            }
        }
        keys.into_iter().collect()
    }

    /// The items of a plan's composition (its finest level).
    pub fn items(&self, plan: BuildingPlan) -> &[Item] {
        &self.plans[plan.composition()].items
    }

    /// Whether the kit has socles: then they replace the plain foundation.
    pub fn has_socles(&self) -> bool {
        !self.socle_heights.is_empty() && self.plans.values().any(|c| !c.footings.is_empty())
    }

    /// The level `building` is drawn at seen from `eye` (world metres) with a
    /// vertical field of view whose half angle has tangent `tan_half_fov`, on
    /// `tier`: the kit's rule, the finest of the tier's levels whose minimum
    /// screen size (scaled by the tier) its bounding sphere still covers. A
    /// kit without a chain draws the finest level.
    pub fn level(
        &self,
        building: &BuildingPlacement,
        eye: Vec3,
        tan_half_fov: f32,
        tier: Tier,
    ) -> usize {
        let composition = &self.plans[building.plan.composition()];
        let (centre, radius) = composition.sphere;
        let centre = building_transform(building).transform_point3(centre);
        let distance = (centre - eye).length().max(1e-3);
        let size = radius / (distance * tan_half_fov.max(1e-3));
        let scale = self.tier_scales.get(tier.name()).copied().unwrap_or(1.0);
        let mut allowed = composition
            .levels
            .iter()
            .filter(|level| level.tiers.iter().any(|t| t == tier.name()));
        allowed
            .clone()
            .find(|level| level.min_screen_size * scale <= size)
            .or_else(|| allowed.next_back())
            .map_or(0, |level| level.level)
    }

    /// Every module of a building at `level` (an index into [`LEVELS`]) as
    /// drawn: roof modules take the building's roof variant where the kit
    /// has it; the socles and steps fit its foundation and door drop; `has`
    /// says which modules the kit has.
    pub fn placed(
        &self,
        building: &BuildingPlacement,
        level: usize,
        has: impl Fn(&ModuleKey) -> bool,
    ) -> Vec<Part> {
        let world_from_plan = building_transform(building);
        let composition = &self.plans[building.plan.composition()];
        let roof = building.roof.variant();
        let slate = building.roof == RoofVariant::Slate;
        let default = || "default".to_owned();
        if level >= IMPOSTOR
            && let Some(impostor) = &composition.impostor
        {
            let key = (impostor.clone(), roof.to_owned());
            let key = if has(&key) {
                key
            } else {
                (impostor.clone(), default())
            };
            return has(&key)
                .then_some(Part {
                    key,
                    transform: world_from_plan,
                    slate: false,
                })
                .into_iter()
                .collect();
        }
        let level = level.min(3);
        let mut parts: Vec<Part> = composition
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| {
                let coarse = (level > 0)
                    .then(|| composition.item_levels[level - 1].get(i))
                    .flatten()
                    .filter(|v| !v.is_empty());
                let wanted = match coarse {
                    Some(variant) => variant.as_str(),
                    None if item.is_roof() => roof,
                    None => item.variant.as_str(),
                };
                let key = [wanted, item.variant.as_str()]
                    .into_iter()
                    .map(|variant| (item.key.clone(), variant.to_owned()))
                    .find(|key| has(key))?;
                let stands_in = slate && item.is_roof() && key.1 != RoofVariant::Slate.variant();
                Some(Part {
                    key,
                    transform: world_from_plan * item.transform,
                    slate: stands_in,
                })
            })
            .collect();
        if let Some(height) = self.socle_height(building) {
            for footing in &composition.footings {
                let key = (socle_key(&footing.family, height), default());
                if has(&key) {
                    parts.push(Part {
                        key,
                        transform: world_from_plan * footing.transform,
                        slate: false,
                    });
                }
            }
        }
        let treads = building.treads();
        if treads > 0 && level <= 1 {
            for &transform in &composition.steps {
                let key = (steps_key(treads), default());
                if has(&key) {
                    parts.push(Part {
                        key,
                        transform: world_from_plan * transform,
                        slate: false,
                    });
                }
            }
        }
        parts
    }

    /// The socles' height under `building`: the kit's lowest that reaches its
    /// [`BuildingPlacement::socle_depth`], at most its highest; `None` on
    /// flat ground or without socles.
    pub fn socle_height(&self, building: &BuildingPlacement) -> Option<f32> {
        let depth = building.socle_depth();
        if depth <= 0.0 {
            return None;
        }
        self.socle_heights
            .iter()
            .copied()
            .find(|&h| h + 1e-4 >= depth)
            .or_else(|| self.socle_heights.last().copied())
    }
}

/// A socle module's key: its family and height in centimetres
/// (`outpost.kit.foundation-chimney-150`).
pub fn socle_key(family: &str, height: f32) -> String {
    format!("{family}-{:03}", (height * 100.0).round() as u32)
}

/// The key of the kit's flight of `treads` steps.
pub fn steps_key(treads: u8) -> String {
    format!("outpost.kit.steps-{treads}")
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
/// foundation, ground rise, door drop.
pub const BUILDING_FLOATS: usize = 9;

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
                b.door_drop,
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
            door_drop: f[8],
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
            door_drop: 0.0,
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
        let placed = compositions.placed(&house, 0, |_| true);
        assert_eq!(placed[1].key, ("outpost.kit.roof".into(), "slate".into()));
        // The wall's +z face turns with the building: quarter 1 faces +x.
        let wall = placed[0].transform.transform_point3(Vec3::ZERO);
        assert!(
            (wall - Vec3::new(13.0, 2.0, -4.0)).length() < 1e-5,
            "{wall}"
        );
        // A kit without the slate roof keeps the item's own.
        let placed = compositions.placed(&house, 0, |key| key.1 != "slate");
        assert_eq!(placed[1].key.1, "default");
        // A v1 kit: no levels, socles or steps; every distance draws the modules.
        assert!(!compositions.has_socles());
        assert_eq!(
            compositions.level(&house, Vec3::new(500.0, 0.0, 0.0), 0.58, Tier::High),
            0
        );
    }

    fn kit() -> Option<Compositions> {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../apps/web-three/public/kits/outpost/descriptor.json"
        );
        let text = std::fs::read_to_string(path).ok()?;
        let descriptor: Value = serde_json::from_str(&text).ok()?;
        descriptor["footings"]
            .is_object()
            .then(|| Compositions::from_descriptor(&descriptor).unwrap())
    }

    /// The fetched v2 kit (#146): levels by distance, socles reaching the
    /// ground, steps down to it and slate standing in for the coarse
    /// shingle roofs. Skips without the kit.
    #[test]
    fn the_kit_draws_levels_socles_and_steps() {
        let Some(kit) = kit() else {
            eprintln!("outpost kit v2 not fetched: skipped");
            return;
        };
        assert!(kit.has_socles());
        let tan = (30f32).to_radians().tan();
        let house = BuildingPlacement {
            position: [0.0, 0.0, 0.0],
            door_drop: 0.6,
            ..building(0, 1.3)
        };
        let at = |distance: f32, tier| kit.level(&house, Vec3::new(distance, 3.0, 0.0), tan, tier);
        assert_eq!(at(20.0, Tier::High), 0);
        assert_eq!(at(100.0, Tier::High), 1);
        assert_eq!(at(200.0, Tier::High), 2);
        assert_eq!(at(2000.0, Tier::High), IMPOSTOR);
        // The low tier never draws the finest level, and switches earlier.
        assert_eq!(at(5.0, Tier::Low), 1);
        assert!(at(100.0, Tier::Low) >= at(100.0, Tier::High));
        let modules = kit.modules();
        let has = |key: &ModuleKey| modules.contains(key);
        let near = kit.placed(&house, 0, has);
        // Socles 1.5 m high (the foundation and 0.2 m under the ground), the
        // chimney's among them, and two treads.
        assert!(near.iter().any(|p| p.key.0 == "outpost.kit.foundation-150"));
        assert!(
            near.iter()
                .any(|p| p.key.0 == "outpost.kit.foundation-chimney-150")
        );
        assert_eq!(
            near.iter()
                .filter(|p| p.key.0 == "outpost.kit.steps-2")
                .count(),
            1
        );
        assert!(near.iter().all(|p| !p.slate));
        let far = kit.placed(&house, 2, has);
        assert!(far.iter().all(|p| !p.key.0.contains("steps")));
        assert!(far.iter().any(|p| p.slate && p.key.0.contains(".roof")));
        let impostor = kit.placed(&house, IMPOSTOR, has);
        assert_eq!(impostor.len(), 1);
        assert_eq!(
            impostor[0].key,
            ("outpost.kit.impostor-farmhouse".into(), "slate".into())
        );
        // Every module a building draws is one the kit lists.
        for level in 0..LEVELS.len() {
            for part in kit.placed(&house, level, |_| true) {
                assert!(modules.contains(&part.key), "{level} {:?}", part.key);
            }
        }
        // Flat ground: no socles.
        assert!(
            kit.placed(&building(0, 0.0), 0, has)
                .iter()
                .all(|p| !p.key.0.contains("foundation"))
        );
    }
}
