//! Asset-tooling's modular `outpost-kit` (#126): the buildings that stand
//! where the overhang arches stood. Read from the directory
//! `apps/web-three/scripts/fetch-outpost-kit.sh` fills: the descriptor's
//! compositions (`house`, `farmhouse`, `smithy`, the plans
//! `worldgen_core::BuildingPlan` names) and every module they place, each a
//! glTF scene of one mesh whose primitives use the kit's PBR materials
//! (base colour, normal and metallic-roughness maps, KTX2 / Basis Universal,
//! transcoded to RGBA8 with their mip chains by `basisu`). Node transforms are
//! baked into the meshes. The kit owns how a building looks; generation owns
//! where it stands and its collision.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use glam::{Mat4, Quat, Vec2, Vec3, Vec4};
use render_engine::{material::TextureData, mesh::MeshData};
use serde_json::Value;
use worldgen_core::{BuildingPlacement, BuildingPlan};

use crate::meadow_kit::{floats, indices, transcode_as};

/// Where the fetch script puts the kit.
pub fn default_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../web-three/public/kits/outpost")
}

/// One material of the kit: textures by index into [`OutpostKit::textures`].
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

/// The loaded kit.
#[derive(Debug)]
pub struct OutpostKit {
    /// Per module key and variant, its primitives.
    pub modules: BTreeMap<(String, String), Vec<KitPrimitive>>,
    pub materials: Vec<KitMaterial>,
    pub textures: Vec<TextureData>,
    /// Per plan, the composition's items.
    pub compositions: BTreeMap<&'static str, Vec<Item>>,
    /// The material the foundations under buildings on slopes are drawn in:
    /// the kit's plinth stone.
    pub stone: usize,
}

impl OutpostKit {
    /// The modules a building places, each with its plan-to-world transform.
    #[cfg(test)]
    pub fn parts<'a>(
        &'a self,
        building: &BuildingPlacement,
    ) -> impl Iterator<Item = (&'a [KitPrimitive], Mat4)> + 'a {
        placed(&self.compositions, building, |key| {
            self.modules.contains_key(key)
        })
        .map(|(key, transform)| (self.modules[&key].as_slice(), transform))
    }
}

/// Every module of a building's composition as (module key and variant,
/// world transform): roof modules take the building's roof variant where the
/// kit has it; `has` says which modules the kit has.
pub fn placed<'a>(
    compositions: &'a BTreeMap<&'static str, Vec<Item>>,
    building: &BuildingPlacement,
    has: impl Fn(&(String, String)) -> bool + 'a,
) -> impl Iterator<Item = ((String, String), Mat4)> + 'a {
    let world_from_plan = building_transform(building);
    let roof = building.roof.variant();
    compositions[building.plan.composition()]
        .iter()
        .filter_map(move |item| {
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
}

/// The plan's frame in the world: turned by its quarter, on its base.
pub fn building_transform(building: &BuildingPlacement) -> Mat4 {
    Mat4::from_rotation_translation(
        Quat::from_rotation_y(building.yaw()),
        Vec3::from_array(building.position),
    )
}

/// The fetched kit, or `None` with a warning that says how to fetch it:
/// the viewer then draws each building's collision massing.
pub fn load_or_warn() -> Option<OutpostKit> {
    load(&default_dir())
        .inspect_err(|error| {
            eprintln!(
                "buildings: massing only ({error}); run apps/web-three/scripts/fetch-outpost-kit.sh"
            );
        })
        .ok()
}

/// The kit, or why it cannot be read.
pub fn load(dir: &Path) -> Result<OutpostKit, String> {
    let descriptor: Value = read_json(&dir.join("descriptor.json"))?;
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

    let mut loader = Loader::default();
    let mut modules = BTreeMap::new();
    let roofs = ["default", "slate"];
    for items in compositions.values() {
        for item in items {
            let variants: &[&str] = if item.is_roof() { &roofs } else { &[] };
            for variant in variants.iter().copied().chain([item.variant.as_str()]) {
                let key = (item.key.clone(), variant.to_owned());
                if modules.contains_key(&key) {
                    continue;
                }
                let path = dir
                    .join("scenes")
                    .join(&item.key)
                    .join(format!("{variant}.gltf"));
                if !path.exists() {
                    continue;
                }
                let primitives = loader
                    .module(&path)
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                modules.insert(key, primitives);
            }
        }
    }
    let stone = loader
        .materials
        .iter()
        .position(|material| material.name == "outpost-stone")
        .ok_or("no outpost-stone material")?;
    Ok(OutpostKit {
        modules,
        materials: loader.materials,
        textures: loader.textures,
        compositions,
        stone,
    })
}

fn read_json(path: &Path) -> Result<Value, String> {
    let text = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_slice(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Shares textures and materials across modules: the kit's modules reuse the
/// same resource files.
#[derive(Default)]
struct Loader {
    textures: Vec<TextureData>,
    texture_paths: BTreeMap<(PathBuf, bool), usize>,
    materials: Vec<KitMaterial>,
}

impl Loader {
    fn texture(&mut self, path: PathBuf, srgb: bool) -> Result<usize, String> {
        let path = path
            .canonicalize()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if let Some(&index) = self.texture_paths.get(&(path.clone(), srgb)) {
            return Ok(index);
        }
        let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let format = if srgb {
            wgpu::TextureFormat::Rgba8UnormSrgb
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        };
        let texture = transcode_as(&bytes, format)
            .ok_or_else(|| format!("{}: not Basis KTX2", path.display()))?;
        self.textures.push(texture);
        self.texture_paths
            .insert((path, srgb), self.textures.len() - 1);
        Ok(self.textures.len() - 1)
    }

    fn material(&mut self, gltf: &Value, dir: &Path, index: usize) -> Result<usize, String> {
        let material = &gltf["materials"][index];
        let image = |texture: &Value| -> Option<PathBuf> {
            let texture = &gltf["textures"][texture["index"].as_u64()? as usize];
            let source = texture["extensions"]["KHR_texture_basisu"]["source"]
                .as_u64()
                .or_else(|| texture["source"].as_u64())?;
            Some(dir.join(gltf["images"][source as usize]["uri"].as_str()?))
        };
        let pbr = &material["pbrMetallicRoughness"];
        let factor = |value: &Value, default: f32| value.as_f64().map_or(default, |v| v as f32);
        let color = &pbr["baseColorFactor"];
        let mut loaded = KitMaterial {
            name: material["name"].as_str().unwrap_or_default().to_owned(),
            base_color: Vec4::new(
                factor(&color[0], 1.0),
                factor(&color[1], 1.0),
                factor(&color[2], 1.0),
                factor(&color[3], 1.0),
            ),
            base_color_texture: None,
            normal_texture: None,
            metallic_roughness_texture: None,
            metallic: factor(&pbr["metallicFactor"], 1.0),
            roughness: factor(&pbr["roughnessFactor"], 1.0),
        };
        if let Some(path) = image(&pbr["baseColorTexture"]) {
            loaded.base_color_texture = Some(self.texture(path, true)?);
        }
        if let Some(path) = image(&material["normalTexture"]) {
            loaded.normal_texture = Some(self.texture(path, false)?);
        }
        if let Some(path) = image(&pbr["metallicRoughnessTexture"]) {
            loaded.metallic_roughness_texture = Some(self.texture(path, false)?);
        }
        if let Some(existing) = self.materials.iter().position(|m| *m == loaded) {
            return Ok(existing);
        }
        self.materials.push(loaded);
        Ok(self.materials.len() - 1)
    }

    /// Every primitive of a module's scene, its node transforms baked in.
    fn module(&mut self, path: &Path) -> Result<Vec<KitPrimitive>, String> {
        let gltf = read_json(path)?;
        let dir = path.parent().unwrap_or(Path::new("."));
        let buffers = gltf["buffers"]
            .as_array()
            .ok_or("no buffers")?
            .iter()
            .map(|buffer| {
                let uri = buffer["uri"].as_str().ok_or("buffer without uri")?;
                fs::read(dir.join(uri)).map_err(|e| format!("{uri}: {e}"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let scene = gltf["scene"].as_u64().unwrap_or(0) as usize;
        let mut stack: Vec<(usize, Mat4)> = gltf["scenes"][scene]["nodes"]
            .as_array()
            .ok_or("no scene nodes")?
            .iter()
            .filter_map(|node| node.as_u64().map(|n| (n as usize, Mat4::IDENTITY)))
            .collect();
        let mut primitives = Vec::new();
        while let Some((index, parent)) = stack.pop() {
            let node = &gltf["nodes"][index];
            let transform = parent * node_transform(node);
            if let Some(children) = node["children"].as_array() {
                stack.extend(
                    children
                        .iter()
                        .filter_map(|child| child.as_u64().map(|c| (c as usize, transform))),
                );
            }
            let Some(mesh) = node["mesh"].as_u64() else {
                continue;
            };
            for primitive in gltf["meshes"][mesh as usize]["primitives"]
                .as_array()
                .ok_or("mesh without primitives")?
            {
                let attribute = |name: &str| -> Result<Vec<f32>, String> {
                    let index = primitive["attributes"][name]
                        .as_u64()
                        .ok_or_else(|| format!("no {name}"))?;
                    floats(&gltf, &buffers, index as usize)
                };
                let normal_matrix = transform.inverse().transpose();
                let mut mesh = MeshData {
                    positions: attribute("POSITION")?
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .map(|p| transform.transform_point3(Vec3::from_array(*p)))
                        .collect(),
                    normals: attribute("NORMAL")?
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .map(|n| {
                            normal_matrix
                                .transform_vector3(Vec3::from_array(*n))
                                .normalize_or_zero()
                        })
                        .collect(),
                    uvs: attribute("TEXCOORD_0")?
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|uv| Vec2::from_array(*uv))
                        .collect(),
                    indices: indices(
                        &gltf,
                        &buffers,
                        primitive["indices"].as_u64().ok_or("no indices")? as usize,
                    )?,
                    ..MeshData::default()
                };
                match attribute("TANGENT") {
                    Ok(tangents) => {
                        mesh.tangents = tangents
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .map(|t| {
                                let xyz = transform.transform_vector3(Vec3::new(t[0], t[1], t[2]));
                                xyz.normalize_or_zero().extend(t[3])
                            })
                            .collect();
                    }
                    Err(_) => mesh
                        .generate_tangents()
                        .map_err(|e| format!("tangents: {e:?}"))?,
                }
                let material = match primitive["material"].as_u64() {
                    Some(index) => self.material(&gltf, dir, index as usize)?,
                    None => return Err("primitive without material".into()),
                };
                primitives.push(KitPrimitive { mesh, material });
            }
        }
        Ok(primitives)
    }
}

fn node_transform(node: &Value) -> Mat4 {
    let number = |value: &Value, default: f32| value.as_f64().map_or(default, |v| v as f32);
    if let Some(matrix) = node["matrix"].as_array() {
        let values: Vec<f32> = matrix.iter().map(|v| number(v, 0.0)).collect();
        if let Ok(columns) = <[f32; 16]>::try_from(values) {
            return Mat4::from_cols_array(&columns);
        }
    }
    let t = &node["translation"];
    let r = &node["rotation"];
    let s = &node["scale"];
    Mat4::from_scale_rotation_translation(
        Vec3::new(number(&s[0], 1.0), number(&s[1], 1.0), number(&s[2], 1.0)),
        Quat::from_xyzw(
            number(&r[0], 0.0),
            number(&r[1], 0.0),
            number(&r[2], 0.0),
            number(&r[3], 1.0),
        ),
        Vec3::new(number(&t[0], 0.0), number(&t[1], 0.0), number(&t[2], 0.0)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use worldgen_core::RoofVariant;

    /// The fetched kit loads whole and a house assembles on its placement:
    /// every item resolves to a module, the roof follows the building's
    /// variant, and the modules stay within the massing's footprint and
    /// ridge. Skipped where the kit was not fetched.
    #[test]
    fn the_fetched_kit_assembles_every_plan() {
        let dir = default_dir();
        if !dir.join("descriptor.json").exists() {
            eprintln!("outpost kit not fetched: skipped");
            return;
        }
        let kit = load(&dir).expect("the kit loads");
        assert!(kit.textures.len() >= 10, "{}", kit.textures.len());
        for plan in BuildingPlan::ALL {
            for roof in [RoofVariant::Shingle, RoofVariant::Slate] {
                let building = BuildingPlacement {
                    position: [0.0, 0.0, 0.0],
                    quarter: 0,
                    plan,
                    roof,
                    ground_rise: 0.0,
                    foundation: 0.0,
                };
                let parts: Vec<_> = kit.parts(&building).collect();
                assert_eq!(parts.len(), kit.compositions[plan.composition()].len());
                let [width, depth] = plan.footprint();
                for (primitives, transform) in parts {
                    for primitive in primitives {
                        assert_eq!(
                            primitive.mesh.tangents.len(),
                            primitive.mesh.positions.len()
                        );
                        for p in &primitive.mesh.positions {
                            let p = transform.transform_point3(*p);
                            // Within the footprint plus the roof's eaves and
                            // verges and the chimney.
                            assert!(p.x.abs() <= width * 0.5 + 0.9, "{plan:?} {p}");
                            assert!(p.z.abs() <= depth * 0.5 + 0.9, "{plan:?} {p}");
                            assert!(p.y >= -0.1 && p.y <= plan.ridge_top() + 1.2, "{plan:?} {p}");
                        }
                    }
                }
            }
        }
    }
}
