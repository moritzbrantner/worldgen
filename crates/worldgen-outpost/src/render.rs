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
    world::{Instance, MaterialId, MeshId, ShadowCasting, World},
};
use worldgen_core::BuildingPlacement;

use crate::{Compositions, ModuleKey, foundation};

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
        Ok(Self {
            modules,
            compositions: kit.compositions.clone(),
            stone: materials[stone],
        })
    }

    /// A building's module instances, and its foundation's mesh where the
    /// ground falls away under it (the caller owns it with the chunk, and
    /// draws it with [`Self::stone`]).
    pub fn instances(&self, building: &BuildingPlacement) -> (Vec<Instance>, Option<MeshData>) {
        let mut instances = Vec::new();
        for (key, transform) in self
            .compositions
            .placed(building, |key| self.modules.contains_key(key))
        {
            for &(mesh, material) in &self.modules[&key] {
                instances.push(Instance {
                    mesh,
                    material,
                    world_from_local: transform,
                    skin: None,
                    shadow: ShadowCasting::ALL,
                    appearance: Default::default(),
                });
            }
        }
        (instances, foundation_mesh(building))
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
