//! The buildings drawn through render-engine (#126): the native viewer's and
//! the browser's WebGPU lane's shared building layer. Each consumer reads
//! the kit its own way (files and `basisu` natively, the page's fetch and
//! three's KTX2 transcoder in the browser) into a [`Kit`]; this layer
//! uploads it once and gives every building its instances.

use std::collections::BTreeMap;

use glam::{Vec2, Vec3, Vec4};
use render_engine::{
    material::{StandardMaterial, TextureData},
    mesh::MeshData,
    world::{Instance, InstanceId, MaterialId, MeshId, ShadowCasting, World},
};
use worldgen_core::BuildingPlacement;

use worldgen_outpost::{Compositions, ModuleKey, Tier, foundation};

/// One material of the kit: textures by index into [`Kit::textures`].
#[derive(Debug, Clone, PartialEq)]
pub struct KitMaterial {
    pub name: String,
    pub base_color: Vec4,
    pub base_color_texture: Option<usize>,
    pub normal_texture: Option<usize>,
    pub metallic_roughness_texture: Option<usize>,
    pub metallic: f32,
    pub roughness: f32,
}

/// One primitive of a module: its mesh in the module's frame and its
/// material.
#[derive(Debug)]
pub struct KitPrimitive {
    pub mesh: MeshData,
    pub material: usize,
}

/// The kit as a consumer read it.
#[derive(Debug)]
pub struct Kit {
    pub compositions: Compositions,
    /// Per module key and variant, its primitives.
    pub modules: BTreeMap<ModuleKey, Vec<KitPrimitive>>,
    pub materials: Vec<KitMaterial>,
    pub textures: Vec<TextureData>,
}

impl Kit {
    /// The material foundations are drawn in: the kit's plinth stone.
    pub fn stone(&self) -> Option<usize> {
        self.materials
            .iter()
            .position(|m| m.name == "outpost-stone")
    }
}

/// The kit in a [`World`]: every module primitive as a mesh and material,
/// uploaded once.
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
    pub fn new(world: &mut World, kit: &Kit) -> Result<Self, String> {
        let stone = kit.stone().ok_or("no outpost-stone material")?;
        let textures: Vec<_> = kit.textures.iter().map(|t| world.add_texture(t)).collect();
        let texture = |index: Option<usize>| index.and_then(|i| textures.get(i).copied());
        let materials: Vec<MaterialId> = kit
            .materials
            .iter()
            .map(|m| {
                world.add_material(&StandardMaterial {
                    base_color: m.base_color,
                    base_color_texture: texture(m.base_color_texture),
                    normal_map_texture: texture(m.normal_texture),
                    metallic_roughness_texture: texture(m.metallic_roughness_texture),
                    metallic: m.metallic,
                    perceptual_roughness: m.roughness,
                    ..StandardMaterial::default()
                })
            })
            .collect();
        let modules = kit
            .modules
            .iter()
            .map(|(key, primitives)| {
                let meshes = primitives
                    .iter()
                    .filter_map(|p| Some((world.add_mesh(&p.mesh), *materials.get(p.material)?)))
                    .collect();
                (key.clone(), meshes)
            })
            .collect();
        let named = |name: &str| {
            kit.materials
                .iter()
                .position(|m| m.name == name)
                .map(|i| materials[i])
        };
        Ok(Self {
            modules,
            compositions: kit.compositions.clone(),
            stone: materials[stone],
            shingle_to_slate: named("outpost-shingle").zip(named("outpost-slate")),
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
