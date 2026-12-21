//! The buildings (#126): asset-tooling's modular `outpost-kit` fitted to
//! `worldgen-core`'s [`BuildingPlacement`]s. Generation owns where a building
//! stands, its plan, turn, roof and collision; this crate owns how the kit's
//! compositions assemble it there and the stone foundation under it on a
//! slope. Every renderer composes buildings here: the native viewer and the
//! browser's WebGPU lane through `worldgen-scene`'s building layer, the
//! WebGL 2 lane through `worldgen-wasm`. Presentation only.

use std::collections::BTreeMap;

use glam::{Mat4, Quat, Vec3};
use serde_json::Value;
use worldgen_core::MAX_TREADS;
pub use worldgen_core::{BuildingPlacement, BuildingPlan, RoofVariant};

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
/// whether its shingle stands in for the building's slate (a kit without a
/// roof's `slate.<level>`; the renderers draw that shingle in slate).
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
                        if item.is_roof() {
                            keys.insert((item.key.clone(), slate_level(variant)));
                        }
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
        self.level_window(building, eye, tan_half_fov, tier).0
    }

    /// The active level and, if available, the next tier-eligible level with
    /// the fraction of the current level's switch distance already travelled.
    pub fn level_window(
        &self,
        building: &BuildingPlacement,
        eye: Vec3,
        tan_half_fov: f32,
        tier: Tier,
    ) -> (usize, Option<(usize, f32)>) {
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
        let mut last = 0;
        while let Some(level) = allowed.next() {
            last = level.level;
            let threshold = level.min_screen_size * scale;
            if threshold <= size {
                return (
                    last,
                    allowed
                        .next()
                        .map(|next| (next.level, threshold / size.max(f32::MIN_POSITIVE))),
                );
            }
        }
        (last, None)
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
                // A slate roof's coarser level is the kit's `slate.<level>` where it has one
                // (asset-tooling #1009); else the shingle level stands in, drawn in slate.
                let slate_coarse = coarse
                    .filter(|_| slate && item.is_roof())
                    .map(|variant| slate_level(variant));
                let wanted = match coarse {
                    Some(variant) => variant.clone(),
                    None if item.is_roof() => roof.to_owned(),
                    None => item.variant.clone(),
                };
                let key = slate_coarse
                    .into_iter()
                    .chain([wanted, item.variant.clone()])
                    .map(|variant| (item.key.clone(), variant))
                    .find(|key| has(key))?;
                let stands_in = slate && item.is_roof() && !is_slate(&key.1);
                Some(Part {
                    key,
                    // Door meshes are authored about the left hinge. Swing inward,
                    // keeping the threshold and the central aisle free.
                    transform: world_from_plan
                        * item.transform
                        * worldgen_core::module_pose(&item.key),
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

/// The slate variant of a roof module's coarser level (`slate.lod1`).
fn slate_level(level: &str) -> String {
    format!("{}.{level}", RoofVariant::Slate.variant())
}

/// Whether a roof module's variant is slate at any level (`slate`, `slate.lod2`).
fn is_slate(variant: &str) -> bool {
    let slate = RoofVariant::Slate.variant();
    variant == slate
        || variant
            .strip_prefix(slate)
            .is_some_and(|rest| rest.starts_with('.'))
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

/// The plan's frame in the world: turned by its yaw, on its base.
pub fn building_transform(building: &BuildingPlacement) -> Mat4 {
    Mat4::from_rotation_translation(
        Quat::from_rotation_y(building.yaw()),
        Vec3::from_array(building.position),
    )
}

/// Floats per building of [`pack`]: x, y, z, yaw, plan, roof,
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
                b.yaw,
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
            yaw: f[3],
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
            yaw: f32::from(quarter) * std::f32::consts::FRAC_PI_2,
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

    /// Slate buildings take a roof's `slate.<level>` at its coarser levels where the kit has
    /// it (#161); without it the shingle level stands in, drawn in slate.
    #[test]
    fn slate_roofs_take_the_kits_slate_coarse_levels() {
        let descriptor = serde_json::json!({ "compositions": {
            "house": {
                "items": [
                    { "key": "outpost.kit.wall", "translation": [0, 0, 0], "variant": "default", "yawDegrees": 0 },
                    { "key": "outpost.kit.roof", "translation": [0, 0, 0], "variant": "default", "yawDegrees": 0 },
                ],
                "itemLevels": { "lod1": ["lod1", "lod1"], "lod2": ["lod2", "lod2"], "lod3": ["lod3", "lod3"] },
            },
            "farmhouse": { "items": [] },
            "smithy": { "items": [] },
        }});
        let compositions = Compositions::from_descriptor(&descriptor).unwrap();
        let modules = compositions.modules();
        let roof = |variant: &str| ("outpost.kit.roof".to_owned(), variant.to_owned());
        assert!(modules.contains(&roof("slate.lod1")));
        assert!(!modules.contains(&("outpost.kit.wall".to_owned(), "slate.lod1".to_owned())));
        let slate = BuildingPlacement {
            plan: BuildingPlan::House,
            roof: RoofVariant::Slate,
            ..building(1, 0.0)
        };
        let placed = compositions.placed(&slate, 2, |_| true);
        assert_eq!(placed[0].key.1, "lod2");
        assert_eq!(placed[1].key, roof("slate.lod2"));
        assert!(!placed[1].slate);
        // A kit without them: the shingle level stands in.
        let placed = compositions.placed(&slate, 2, |key| !key.1.starts_with("slate."));
        assert_eq!(placed[1].key, roof("lod2"));
        assert!(placed[1].slate);
        // Shingle buildings keep the shingle levels.
        let shingle = BuildingPlacement {
            roof: RoofVariant::Shingle,
            ..slate
        };
        let placed = compositions.placed(&shingle, 3, |_| true);
        assert_eq!(placed[1].key, roof("lod3"));
        assert!(!placed[1].slate);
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
        // The kit's own slate coarse roofs (asset-tooling #1009), none standing in.
        let roofs: Vec<_> = far.iter().filter(|p| p.key.0.contains(".roof")).collect();
        assert!(!roofs.is_empty());
        assert!(roofs.iter().all(|p| p.key.1 == "slate.lod2" && !p.slate));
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
