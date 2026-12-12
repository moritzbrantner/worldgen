//! The buildings drawn through render-engine (#126): the native viewer's and the browser's
//! WebGPU lane's shared building layer. [`BuildingLayer::load`] reads the outpost kit through
//! render-engine's kit reader into the `World`: the descriptor's compositions and every module
//! they place, each a glTF scene whose primitives keep the kit's PBR materials as the kit states
//! them (base colour, normal and metallic-roughness maps, KTX2); every building then gets its
//! instances.

use std::collections::BTreeMap;

use glam::{Vec2, Vec3};
use render_engine::{
    mesh::MeshData,
    world::{Instance, InstanceId, MaterialId, MeshId, ShadowCasting, World},
};
use render_engine_kits::{Files, Kit, Loader};
use worldgen_core::BuildingPlacement;

use worldgen_outpost::{Compositions, ModuleKey, Tier, foundation};

/// The kit in a [`World`]: every module primitive as a mesh and material, uploaded once.
pub struct BuildingLayer {
    modules: BTreeMap<ModuleKey, Vec<(MeshId, MaterialId)>>,
    compositions: Compositions,
    stone: MaterialId,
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
        let stone = *named
            .get("outpost-stone")
            .ok_or("no outpost-stone material")?;
        let shingle_to_slate = named
            .get("outpost-shingle")
            .copied()
            .zip(named.get("outpost-slate").copied());
        Ok(Self {
            modules,
            compositions,
            stone,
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
        instances
    }

    /// The level `building` is drawn at from `view` (the kit's rule).
    pub fn level(&self, building: &BuildingPlacement, view: &LodView) -> usize {
        self.compositions
            .level(building, view.eye, view.tan_half_fov, view.tier)
    }

    /// The plain stone foundation's mesh under a building on a slope, for a
    /// kit without socles; the caller owns it with the chunk and draws it with
    /// [`Self::stone`].
    pub fn foundation(&self, building: &BuildingPlacement) -> Option<MeshData> {
        if self.compositions.has_socles() {
            return None;
        }
        foundation_mesh(building)
    }

    /// The foundations' material.
    pub fn stone(&self) -> MaterialId {
        self.stone
    }

    /// Removes the kit's meshes from `world` (materials and textures stay,
    /// as render-engine keeps them).
    pub fn remove(self, world: &mut World) {
        for (mesh, _) in self.modules.into_values().flatten() {
            world.remove_mesh(mesh);
        }
    }
}

/// [`foundation`] as render-engine mesh data, with tangents for the stone's
/// normal map.
pub fn foundation_mesh(building: &BuildingPlacement) -> Option<MeshData> {
    let sides = foundation(building)?;
    let mut mesh = MeshData {
        positions: sides
            .positions
            .iter()
            .map(|p| Vec3::from_array(*p))
            .collect(),
        normals: sides.normals.iter().map(|n| Vec3::from_array(*n)).collect(),
        uvs: sides.uvs.iter().map(|uv| Vec2::from_array(*uv)).collect(),
        indices: sides.indices,
        ..MeshData::default()
    };
    mesh.generate_tangents().ok()?;
    Some(mesh)
}

/// A shown chunk's buildings as retained instances at their level of detail
/// (#146): each frame [`ShownBuildings::update`] swaps the instances of a
/// building whose level changed; an unchanged view edits nothing.
#[derive(Debug, Default)]
pub struct ShownBuildings {
    /// Per building, its level and instances.
    shown: Vec<(usize, Vec<InstanceId>)>,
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
            let level = layer.level(building, view);
            if self.shown.get(i).is_some_and(|(shown, _)| *shown == level) {
                continue;
            }
            let handles: Vec<InstanceId> = layer
                .instances(building, level)
                .into_iter()
                .map(|instance| world.add_instance(instance))
                .collect();
            edits += handles.len() as u32;
            if let Some((old_level, old)) = self.shown.get_mut(i) {
                for handle in old.drain(..) {
                    world.remove_instance(handle);
                    edits += 1;
                }
                *old_level = level;
                *old = handles;
            } else {
                self.shown.push((level, handles));
            }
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
        self.shown.iter().map(|(level, _)| *level)
    }
}
