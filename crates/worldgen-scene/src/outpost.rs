//! The buildings drawn through render-engine (#126): the native viewer's and the browser's
//! WebGPU lane's shared building layer. [`BuildingLayer::load`] reads the outpost kit through
//! render-engine's kit reader into the `World`: the descriptor's compositions and every module
//! they place, each a glTF scene whose primitives keep the kit's PBR materials as the kit states
//! them (base colour, normal and metallic-roughness maps, KTX2); every building then gets its
//! instances.

use std::collections::BTreeMap;

use glam::Vec3;
use render_engine::world::{Instance, InstanceId, MaterialId, MeshId, ShadowCasting, World};
use render_engine_kits::{Files, Kit, Loader, Model};
use worldgen_core::BuildingPlacement;
pub(crate) use worldgen_core::interior_assets;
use worldgen_forest::{LevelState, levels_at};

use worldgen_outpost::{Compositions, ModuleKey, Tier};

/// The kit in a [`World`]: every module primitive as a mesh and material, uploaded once. Its
/// socles carry a building down a slope; nothing is drawn in their place (#194).
pub struct BuildingLayer {
    room: BTreeMap<&'static str, Model>,
    modules: BTreeMap<ModuleKey, Vec<(MeshId, MaterialId)>>,
    compositions: Compositions,
    /// The shingle the kit's coarser roofs are in, and the slate drawn in
    /// its place on slate buildings.
    shingle_to_slate: Option<(MaterialId, MaterialId)>,
}

/// Where buildings are seen from, for their level of detail (#146).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LodView {
    pub eye: Vec3,
    /// The tangent of half the vertical field of view.
    pub tan_half_fov: f32,
    pub tier: Tier,
}

impl BuildingLayer {
    /// The outpost kit's compositions and every module they place in `world` (textures once
    /// through `loader`); one material per kit material (by its glTF name), as the kit names
    /// them.
    pub fn load<F: Files>(
        world: &mut World,
        loader: &mut Loader,
        kit: &Kit<F>,
    ) -> Result<Self, String> {
        let compositions =
            Compositions::from_descriptor(kit.descriptor().ok_or("the kit has no descriptor")?)?;
        let mut named: BTreeMap<String, MaterialId> = BTreeMap::new();
        let mut modules = BTreeMap::new();
        for key in compositions.modules() {
            if !kit.has(&key.0, &key.1) {
                continue;
            }
            let model = loader
                .model(world, kit, &key.0, &key.1)
                .map_err(|e| e.to_string())?;
            let parts = model
                .parts
                .iter()
                .map(|part| {
                    // The kit's modules share its materials: one each in the world, until the
                    // reader keeps one per kit material itself (render-engine#555).
                    let material = *named.entry(part.name.clone()).or_insert(part.material);
                    if material != part.material {
                        world.remove_material(part.material);
                    }
                    (part.mesh, material)
                })
                .collect();
            modules.insert(key, parts);
        }
        let shingle_to_slate = named
            .get("outpost-shingle")
            .copied()
            .zip(named.get("outpost-slate").copied());
        let mut room = BTreeMap::new();
        for (key, variant) in interior_assets() {
            let model = loader
                .model(world, kit, key, variant)
                .map_err(|e| format!("{key}: {e}. Run fetch-outpost-kit.sh"))?;
            room.insert(key, model);
        }
        Ok(Self {
            room,
            modules,
            compositions,
            shingle_to_slate,
        })
    }

    /// A building's module instances at `level` (an index into
    /// [`worldgen_outpost::LEVELS`]): its socles and steps among them, and the slate
    /// drawn on the coarser shingle roofs of a slate building.
    pub fn instances(&self, building: &BuildingPlacement, level: usize) -> Vec<Instance> {
        let mut instances = Vec::new();
        for part in self
            .compositions
            .placed(building, level, |key| self.modules.contains_key(key))
        {
            for &(mesh, material) in &self.modules[&part.key] {
                let material = match self.shingle_to_slate {
                    Some((shingle, slate)) if part.slate && material == shingle => slate,
                    _ => material,
                };
                instances.push(Instance {
                    mesh,
                    material,
                    world_from_local: part.transform,
                    previous_world_from_local: None,
                    skin: None,
                    shadow: ShadowCasting::ALL,
                    appearance: Default::default(),
                });
            }
        }
        if level <= 1 {
            let plan = worldgen_outpost::building_transform(building);
            for item in building.plan.fixtures() {
                instances.extend(self.room[item.kind.key()].instances(plan * item.transform()));
            }
        }
        instances
    }

    /// The level `building` is drawn at from `view` (the kit's rule).
    pub fn level(&self, building: &BuildingPlacement, view: &LodView) -> usize {
        self.compositions
            .level(building, view.eye, view.tan_half_fov, view.tier)
    }

    /// Removes the kit's meshes from `world` (materials and textures stay,
    /// as render-engine keeps them).
    pub fn remove(self, world: &mut World) {
        for piece in self.room.into_values() {
            for part in piece.parts {
                world.remove_mesh(part.mesh);
            }
        }
        for (mesh, _) in self.modules.into_values().flatten() {
            world.remove_mesh(mesh);
        }
    }
}

type BuildingFade = ([usize; 2], LevelState);

/// A shown chunk's buildings as retained instances at their level of detail
/// (#146): each frame [`ShownBuildings::update`] swaps the instances of a
/// building whose level changed; an unchanged view edits nothing.
#[derive(Debug, Default)]
pub struct ShownBuildings {
    /// Per building, its level and instances.
    shown: Vec<(BuildingFade, Vec<InstanceId>)>,
}

impl ShownBuildings {
    /// Shows `buildings` at their levels from `view`; returns the instance
    /// edits.
    pub fn update(
        &mut self,
        world: &mut World,
        layer: &BuildingLayer,
        buildings: &[BuildingPlacement],
        view: &LodView,
    ) -> u32 {
        let mut edits = 0;
        if self.shown.len() != buildings.len() {
            edits += self.clear(world);
        }
        for (i, building) in buildings.iter().enumerate() {
            let (current, next) =
                layer
                    .compositions
                    .level_window(building, view.eye, view.tan_half_fov, view.tier);
            let (levels, state) = match next {
                Some((next, progress)) => ([current, next], levels_at(&[1.0], 2, progress)),
                None => ([current; 2], LevelState::default()),
            };
            let key = (levels, state);
            if self.shown.get(i).is_some_and(|(shown, _)| *shown == key) {
                continue;
            }
            if self.shown.len() == i {
                self.shown.push((key, Vec::new()));
            }
            let (shown, handles) = &mut self.shown[i];
            edits += crate::transition::show(world, handles, Some(state), |slot| {
                layer.instances(building, levels[slot])
            });
            *shown = key;
        }
        edits
    }

    /// Removes every instance; returns the edits.
    pub fn clear(&mut self, world: &mut World) -> u32 {
        let mut edits = 0;
        for (_, handles) in self.shown.drain(..) {
            for handle in handles {
                world.remove_instance(handle);
                edits += 1;
            }
        }
        edits
    }

    /// How many instances are shown.
    pub fn instances(&self) -> usize {
        self.shown.iter().map(|(_, handles)| handles.len()).sum()
    }

    /// The levels shown, per building.
    pub fn levels(&self) -> impl Iterator<Item = usize> + '_ {
        self.shown
            .iter()
            .map(|((levels, state), _)| levels[usize::from(state.level)])
    }
}
