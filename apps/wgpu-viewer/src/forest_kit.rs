//! asset-tooling's Greyhaven tree, pine and nature kits (#155), read from the directories
//! `apps/web-three/scripts/fetch-forest-kits.sh` fills: every model `worldgen_forest` draws
//! (each tree entry's three individuals, the bushes), each level a glTF scene whose primitives
//! carry positions, normals, UVs, the tint in `COLOR_0` and the wind weights in `_WIND`, with the
//! kits' materials (base colour atlases in KTX2 / Basis Universal, transcoded to RGBA8 with their
//! mip chains by `basisu`). Node transforms are baked into the meshes. The tree kits' descriptor
//! gives each level's switch distance. The kits become `worldgen_forest`'s [`ForestKit`], which
//! the browser's WebGPU lane reads from the page's fetch instead.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use glam::{Mat4, Vec2, Vec3, Vec4};
use render_engine::{material::TextureData, mesh::MeshData};
use serde_json::Value;
use worldgen_forest::{BUSH_SWITCH, KitName, Model, TREE_SWITCH};
use worldgen_scene::forest::{Crown, ForestKit, KitMaterial, KitModel, KitPart};

use crate::{
    meadow_kit::{elements, floats, indices, transcode_as},
    outpost_kit::node_transform,
};

/// Where the fetch script puts the kits: one directory per release.
pub fn default_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../web-three/public/kits")
}

/// The fetched kits, or `None` with a warning that says how to fetch them when none is there.
/// A kit that is missing leaves its trees or bushes to the primitives, with a warning.
pub fn load_or_warn() -> Option<ForestKit> {
    let root = default_root();
    let mut kit = ForestKit::default();
    let mut loader = Loader::default();
    for name in KitName::ALL {
        let dir = root.join(name.release());
        if let Err(error) = loader.kit(&mut kit, name, &dir) {
            eprintln!(
                "{}: primitives ({error}); fetch it with apps/web-three/scripts/fetch-forest-kits.sh",
                name.release()
            );
        }
    }
    kit.materials = loader.materials;
    kit.textures = loader.textures;
    (!kit.models.is_empty()).then_some(kit)
}

/// The kits under `root`, or why one of them cannot be read.
#[cfg(test)]
pub fn load(root: &Path) -> Result<ForestKit, String> {
    let mut kit = ForestKit::default();
    let mut loader = Loader::default();
    for name in KitName::ALL {
        loader.kit(&mut kit, name, &root.join(name.release()))?;
    }
    kit.materials = loader.materials;
    kit.textures = loader.textures;
    Ok(kit)
}

fn read_json(path: &Path) -> Result<Value, String> {
    let text = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_slice(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// What a tree kit's descriptor says of one asset: its switch distances (the
/// `referenceMaxDistance` of every level but the last, for an unscaled instance at 60°) and its
/// crown (asset-tooling#1023), where it declares them.
#[derive(Default)]
struct Declared {
    switch: Option<Vec<f32>>,
    crown: Option<Crown>,
    /// The scatter kits' `maxDistance` (m): beyond it the piece is not drawn at all.
    max_distance: Option<f32>,
}

/// Each asset's [`Declared`] values from a kit's descriptor, by key; none without a descriptor.
fn descriptor(dir: &Path) -> BTreeMap<String, Declared> {
    let Ok(descriptor) = read_json(&dir.join("descriptor.json")) else {
        return BTreeMap::new();
    };
    let vec3 = |value: &Value| -> Option<Vec3> {
        let v: Vec<f32> = value
            .as_array()?
            .iter()
            .map(|c| c.as_f64().map(|c| c as f32))
            .collect::<Option<_>>()?;
        (v.len() == 3).then(|| Vec3::new(v[0], v[1], v[2]))
    };
    descriptor["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|asset| {
            let key = asset["key"].as_str()?.to_owned();
            // The kits' `lods` (nature bundle format), else their `lodChain` (the old-growth
            // kit's), whose impostor level the forests do not draw.
            let switch: Option<Vec<f32>> = asset["lods"]["levels"]
                .as_array()
                .or_else(|| asset["lodChain"]["levels"].as_array())
                .map(|levels| {
                    levels
                        .iter()
                        .take_while(|level| level["variant"].as_str() != Some("impostor"))
                        .map_while(|level| level["referenceMaxDistance"].as_f64().map(|d| d as f32))
                        .collect()
                });
            let crown = &asset["crown"];
            let declared = Declared {
                switch: switch.filter(|s| !s.is_empty()),
                crown: vec3(&crown["center"])
                    .zip(vec3(&crown["radii"]))
                    .filter(|(_, radii)| radii.min_element() > 0.0)
                    .map(|(center, radii)| Crown { center, radii }),
                max_distance: asset["maxDistance"]
                    .as_f64()
                    .map(|d| d as f32)
                    .filter(|d| *d > 0.0),
            };
            Some((key, declared))
        })
        .collect()
}

/// Shares textures and materials across models: the kits' models reuse their atlases.
#[derive(Default)]
struct Loader {
    textures: Vec<TextureData>,
    texture_paths: BTreeMap<PathBuf, usize>,
    materials: Vec<KitMaterial>,
}

impl Loader {
    /// Adds every model of kit `name` found in `dir`.
    fn kit(&mut self, kit: &mut ForestKit, name: KitName, dir: &Path) -> Result<(), String> {
        if !dir.join("scenes").is_dir() {
            return Err(format!("{} not fetched", dir.display()));
        }
        let declared = descriptor(dir);
        let mut found = 0;
        for model in Model::all().filter(|m| m.entry().kit == name) {
            let key = model.key();
            let scene = dir.join("scenes").join(&key);
            if !scene.is_dir() {
                continue;
            }
            let declares = declared.get(&key);
            let mut switch = declares.and_then(|d| d.switch.clone()).unwrap_or_else(|| {
                match name {
                    KitName::Nature => BUSH_SWITCH,
                    _ => TREE_SWITCH,
                }
                .to_vec()
            });
            let mut levels = Vec::new();
            for level in 0..=switch.len() {
                let file = if level == 0 {
                    "default.gltf".to_owned()
                } else {
                    format!("lod{level}.gltf")
                };
                let path = scene.join(file);
                if !path.exists() {
                    break;
                }
                levels.push(
                    self.scene(&path)
                        .map_err(|e| format!("{}: {e}", path.display()))?,
                );
            }
            if levels.is_empty() {
                continue;
            }
            // One switch fewer than levels: the last level drawn stays, unless the kit says
            // the piece ends ([`worldgen_scene::forest::KitModel::end_at`]).
            switch.truncate(levels.len() - 1);
            if let Some(max) = declares.and_then(|d| d.max_distance) {
                worldgen_scene::forest::KitModel::end_at(&mut levels, &mut switch, max);
            }
            let crown = declares.and_then(|d| d.crown);
            kit.models.insert(
                model,
                KitModel {
                    levels,
                    switch,
                    crown,
                },
            );
            found += 1;
        }
        if found == 0 {
            return Err(format!("{}: none of the forests' entries", dir.display()));
        }
        Ok(())
    }

    fn texture(&mut self, path: PathBuf) -> Result<usize, String> {
        let path = path
            .canonicalize()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if let Some(&index) = self.texture_paths.get(&path) {
            return Ok(index);
        }
        let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let texture = transcode_as(&bytes, wgpu::TextureFormat::Rgba8UnormSrgb)
            .ok_or_else(|| format!("{}: not Basis KTX2", path.display()))?;
        self.textures.push(texture);
        self.texture_paths.insert(path, self.textures.len() - 1);
        Ok(self.textures.len() - 1)
    }

    fn material(&mut self, gltf: &Value, dir: &Path, index: usize) -> Result<usize, String> {
        let material = &gltf["materials"][index];
        let pbr = &material["pbrMetallicRoughness"];
        let factor = |value: &Value, default: f32| value.as_f64().map_or(default, |v| v as f32);
        let color = &pbr["baseColorFactor"];
        let texture = {
            let texture = &pbr["baseColorTexture"];
            texture["index"].as_u64().and_then(|t| {
                let texture = &gltf["textures"][t as usize];
                let source = texture["extensions"]["KHR_texture_basisu"]["source"]
                    .as_u64()
                    .or_else(|| texture["source"].as_u64())?;
                Some(dir.join(gltf["images"][source as usize]["uri"].as_str()?))
            })
        };
        let loaded = KitMaterial {
            base_color: Vec4::new(
                factor(&color[0], 1.0),
                factor(&color[1], 1.0),
                factor(&color[2], 1.0),
                factor(&color[3], 1.0),
            ),
            base_color_texture: texture.map(|path| self.texture(path)).transpose()?,
            metallic: factor(&pbr["metallicFactor"], 1.0),
            roughness: factor(&pbr["roughnessFactor"], 1.0),
            alpha_cutoff: (material["alphaMode"].as_str() == Some("MASK"))
                .then(|| factor(&material["alphaCutoff"], 0.5)),
            double_sided: material["doubleSided"].as_bool().unwrap_or(false),
        };
        if let Some(existing) = self.materials.iter().position(|m| *m == loaded) {
            return Ok(existing);
        }
        self.materials.push(loaded);
        Ok(self.materials.len() - 1)
    }

    /// Every primitive of one level's scene, its node transforms baked in.
    fn scene(&mut self, path: &Path) -> Result<Vec<KitPart>, String> {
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
        let mut parts = Vec::new();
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
                let accessor = |name: &str| primitive["attributes"][name].as_u64();
                let attribute = |name: &str| -> Result<Vec<f32>, String> {
                    let index = accessor(name).ok_or_else(|| format!("no {name}"))?;
                    floats(&gltf, &buffers, index as usize)
                };
                let normal_matrix = transform.inverse().transpose();
                let positions: Vec<Vec3> = attribute("POSITION")?
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|p| transform.transform_point3(Vec3::from_array(*p)))
                    .collect();
                let vertices = positions.len();
                let mut mesh = MeshData {
                    positions,
                    normals: attribute("NORMAL")?
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .map(|n| {
                            normal_matrix
                                .transform_vector3(Vec3::from_array(*n))
                                .normalize_or(Vec3::Y)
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
                if accessor("COLOR_0").is_some() {
                    let colors = attribute("COLOR_0")?;
                    let channels = colors.len() / vertices.max(1);
                    mesh.colors = colors
                        .chunks(channels.max(1))
                        .map(|c| Vec4::new(c[0], c[1], c[2], c.get(3).copied().unwrap_or(1.0)))
                        .collect();
                }
                if let Some(wind) = accessor("_WIND") {
                    mesh.wind = wind_weights(&gltf, &buffers, wind as usize)?;
                }
                if mesh.normals.len() != vertices
                    || mesh.uvs.len() != vertices
                    || !(mesh.colors.is_empty() || mesh.colors.len() == vertices)
                    || !(mesh.wind.is_empty() || mesh.wind.len() == vertices)
                {
                    return Err("attribute counts differ".into());
                }
                let material = match primitive["material"].as_u64() {
                    Some(index) => self.material(&gltf, dir, index as usize)?,
                    None => return Err("primitive without material".into()),
                };
                parts.push(KitPart { mesh, material });
            }
        }
        Ok(parts)
    }
}

/// glTF `_WIND` (render-engine #312): the branch weight, the leaf flutter, a phase and a spare
/// value per vertex, as the tree kits write them (VEC4 of normalized `UNSIGNED_BYTE`); floats and
/// normalized shorts are converted.
fn wind_weights(
    gltf: &Value,
    buffers: &[Vec<u8>],
    accessor: usize,
) -> Result<Vec<[u8; 4]>, String> {
    let (elements, components, component_type) = elements(gltf, buffers, accessor)?;
    if components != 4 {
        return Err("_WIND is not a VEC4".into());
    }
    if component_type == 5121 {
        return Ok(elements
            .into_iter()
            .map(|e| [e[0], e[1], e[2], e[3]])
            .collect());
    }
    let values = floats(gltf, buffers, accessor)?;
    Ok(values
        .as_chunks::<4>()
        .0
        .iter()
        .map(|w| w.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The fetched kits load whole: every tree entry's three individuals at three levels, coarser
    /// each, with `_WIND` weights on every vertex and the descriptor's switch distances; the
    /// bushes at three levels; a mask material for the cards. Skipped where they were not
    /// fetched.
    #[test]
    fn the_fetched_kits_load() {
        let root = default_root();
        if KitName::ALL
            .iter()
            .any(|kit| !root.join(kit.release()).join("scenes").exists())
        {
            eprintln!("forest kits not fetched: skipped");
            return;
        }
        let kit = load(&root).expect("kits");
        assert_eq!(kit.models.len(), Model::all().count());
        for (model, source) in &kit.models {
            assert_eq!(source.levels.len(), source.switch.len() + 1, "{model:?}");
            assert!(source.switch.windows(2).all(|w| w[0] < w[1]));
            let triangles: Vec<usize> = source
                .levels
                .iter()
                .map(|parts| parts.iter().map(|p| p.mesh.indices.len() / 3).sum())
                .collect();
            assert!(
                triangles.windows(2).all(|w| w[1] < w[0]),
                "{model:?} {triangles:?}"
            );
            for part in source.levels.iter().flatten() {
                let mesh = &part.mesh;
                assert!(
                    mesh.indices
                        .iter()
                        .all(|&i| (i as usize) < mesh.positions.len())
                );
                if matches!(model.entry().kit, KitName::Trees | KitName::Pines) {
                    assert_eq!(mesh.wind.len(), mesh.positions.len(), "{model:?}");
                }
            }
            match model.entry().kit {
                KitName::Trees | KitName::Pines => {
                    assert_eq!(source.switch[..2], [90.0, 300.0], "{model:?}");
                    // The tree kits declare each crown (asset-tooling#1023), above the ground.
                    let crown = source.crown.expect("declared crown");
                    assert!(crown.center.y - crown.radii.y > 0.0, "{model:?} {crown:?}");
                }
                // Ground cover ends at 60 m: an empty level from there on.
                KitName::ForestFloor => {
                    assert_eq!(source.switch, vec![40.0, 60.0], "{model:?}");
                    assert!(source.levels.last().is_some_and(Vec::is_empty));
                }
                KitName::OldGrowth if !model.is_tree() => {
                    assert_eq!(source.switch.last(), Some(&60.0), "{model:?}");
                    assert!(source.levels.last().is_some_and(Vec::is_empty));
                }
                // The ancient trees' lod chain, without its impostor.
                KitName::OldGrowth => {
                    assert_eq!(source.switch, vec![90.0, 300.0, 450.0], "{model:?}");
                }
                _ => assert!(source.levels.iter().all(|l| !l.is_empty()), "{model:?}"),
            }
        }
        assert!(
            kit.materials
                .iter()
                .any(|m| m.alpha_cutoff.is_some() && m.double_sided)
        );
        assert!(kit.textures.iter().all(|t| t.levels.len() > 1));
    }
}
