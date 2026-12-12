//! Asset-tooling's `greyhaven-meadow` kit for the meadow (#125), read from
//! the directory `apps/web-three/scripts/fetch-meadow-kit.sh` fills, which the
//! page serves too. Each piece is a glTF scene of one mesh (positions,
//! normals, UVs and `COLOR_0` over one shared atlas); the atlas is KTX2 (Basis
//! Universal), transcoded to RGBA8 with its mip chain by the `basisu` crate,
//! as the MMORPG's native client reads its kits.

use std::{
    fs,
    path::{Path, PathBuf},
};

use glam::{Vec2, Vec3, Vec4};
use render_engine::{
    material::{Sampler, TextureData},
    mesh::MeshData,
};
use serde_json::Value;
use worldgen_meadow::{Species, VARIANTS};
use worldgen_scene::meadow::Kit;

/// Where the fetch script puts the kit.
pub fn default_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../web-three/public/kits/greyhaven-meadow")
}

/// The kit when grass is drawn at all; a kit that cannot be read draws no
/// grass, with a warning that says how to fetch it.
pub fn for_quality(grass: Option<worldgen_meadow::Quality>, dir: &Path) -> Option<Kit> {
    grass?;
    load(dir)
        .inspect_err(|error| {
            eprintln!("meadow: no grass ({error}); run apps/web-three/scripts/fetch-meadow-kit.sh");
        })
        .ok()
}

/// Every species' meshes and the shared atlas.
pub fn load(dir: &Path) -> Result<Kit, String> {
    let mut atlas = None;
    let mut meshes = Vec::new();
    for species in Species::ALL {
        let mut pair = Vec::new();
        for variant in VARIANTS {
            let path = dir
                .join("scenes")
                .join(species.key())
                .join(format!("{variant}.gltf"));
            let (mesh, image) =
                read_piece(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            match &atlas {
                None => atlas = Some(image),
                Some(first) if *first != image => {
                    return Err(format!("{} uses another atlas", path.display()));
                }
                Some(_) => {}
            }
            pair.push(mesh);
        }
        let [full, lod1]: [MeshData; 2] = pair.try_into().expect("two variants");
        meshes.push([full, lod1]);
    }
    let atlas = atlas.ok_or("no pieces")?;
    let bytes = fs::read(&atlas).map_err(|e| format!("{}: {e}", atlas.display()))?;
    Ok(Kit {
        meshes,
        atlas: transcode(&bytes).ok_or_else(|| format!("{}: not Basis KTX2", atlas.display()))?,
    })
}

/// The atlas's mip chain as sRGB RGBA8.
pub(crate) fn transcode(bytes: &[u8]) -> Option<TextureData> {
    transcode_as(bytes, wgpu::TextureFormat::Rgba8UnormSrgb)
}

/// A KTX2 (Basis Universal) texture's mip chain as RGBA8 in `format`.
pub(crate) fn transcode_as(bytes: &[u8], format: wgpu::TextureFormat) -> Option<TextureData> {
    let transcoder = basisu::Transcoder::new(bytes).ok()?;
    let (width, height) = transcoder.base_dimensions();
    let levels = (0..transcoder.level_count())
        .map(|level| {
            transcoder
                .transcode(
                    level,
                    basisu::TargetFormat::Rgba32,
                    basisu::DecodeFlags::NONE,
                )
                .ok()
        })
        .collect::<Option<Vec<_>>>()?;
    Some(TextureData {
        width,
        height,
        format,
        levels,
        // The kit's sampler: repeat, trilinear.
        sampler: Sampler::default(),
    })
}

/// One piece's mesh and the path of the atlas it samples.
fn read_piece(path: &Path) -> Result<(MeshData, PathBuf), String> {
    let text = fs::read(path).map_err(|e| e.to_string())?;
    let gltf: Value = serde_json::from_slice(&text).map_err(|e| e.to_string())?;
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
    let primitive = &gltf["meshes"][0]["primitives"][0];
    let attribute = |name: &str| -> Result<Vec<f32>, String> {
        let index = primitive["attributes"][name]
            .as_u64()
            .ok_or_else(|| format!("no {name}"))?;
        floats(&gltf, &buffers, index as usize)
    };
    let positions = attribute("POSITION")?;
    let normals = attribute("NORMAL")?;
    let uvs = attribute("TEXCOORD_0")?;
    let colors = attribute("COLOR_0")?;
    let indices = indices(
        &gltf,
        &buffers,
        primitive["indices"].as_u64().ok_or("no indices")? as usize,
    )?;
    let vertices = positions.len() / 3;
    let channels = colors.len() / vertices.max(1);
    let mesh = MeshData {
        positions: positions
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| Vec3::from_array(*p))
            .collect(),
        normals: normals
            .as_chunks::<3>()
            .0
            .iter()
            .map(|n| Vec3::from_array(*n))
            .collect(),
        uvs: uvs
            .as_chunks::<2>()
            .0
            .iter()
            .map(|uv| Vec2::from_array(*uv))
            .collect(),
        colors: colors
            .chunks(channels.max(1))
            .map(|c| Vec4::new(c[0], c[1], c[2], c.get(3).copied().unwrap_or(1.0)))
            .collect(),
        indices,
        ..MeshData::default()
    };
    if mesh.normals.len() != vertices || mesh.uvs.len() != vertices || mesh.colors.len() != vertices
    {
        return Err("attribute counts differ".into());
    }
    let image = gltf["images"][0]["uri"].as_str().ok_or("no image")?;
    let image = dir.join(image);
    let image = image
        .canonicalize()
        .map_err(|e| format!("{}: {e}", image.display()))?;
    Ok((mesh, image))
}

/// An accessor's bytes: the element count, components per element, its
/// component type and, per element, the slice it starts at.
pub(crate) fn elements<'a>(
    gltf: &Value,
    buffers: &'a [Vec<u8>],
    accessor: usize,
) -> Result<(Vec<&'a [u8]>, usize, u64), String> {
    let accessor = &gltf["accessors"][accessor];
    let view =
        &gltf["bufferViews"][accessor["bufferView"].as_u64().ok_or("sparse accessor")? as usize];
    let buffer = buffers
        .get(view["buffer"].as_u64().unwrap_or(0) as usize)
        .ok_or("missing buffer")?;
    let count = accessor["count"].as_u64().ok_or("no count")? as usize;
    let components = match accessor["type"].as_str() {
        Some("SCALAR") => 1,
        Some("VEC2") => 2,
        Some("VEC3") => 3,
        Some("VEC4") => 4,
        other => return Err(format!("accessor type {other:?}")),
    };
    let component_type = accessor["componentType"]
        .as_u64()
        .ok_or("no component type")?;
    let size = match component_type {
        5120 | 5121 => 1,
        5122 | 5123 => 2,
        5125 | 5126 => 4,
        other => return Err(format!("component type {other}")),
    };
    let start = view["byteOffset"].as_u64().unwrap_or(0) as usize
        + accessor["byteOffset"].as_u64().unwrap_or(0) as usize;
    let stride = view["byteStride"]
        .as_u64()
        .map_or(size * components, |stride| stride as usize);
    let elements = (0..count)
        .map(|i| {
            let at = start + i * stride;
            buffer
                .get(at..at + size * components)
                .ok_or_else(|| "accessor outside its buffer".to_owned())
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok((elements, components, component_type))
}

/// A float accessor, or a normalized integer one, as floats.
pub(crate) fn floats(
    gltf: &Value,
    buffers: &[Vec<u8>],
    accessor: usize,
) -> Result<Vec<f32>, String> {
    let (elements, components, component_type) = elements(gltf, buffers, accessor)?;
    let mut out = Vec::with_capacity(elements.len() * components);
    for element in elements {
        for c in 0..components {
            out.push(match component_type {
                5126 => f32::from_le_bytes(element[c * 4..c * 4 + 4].try_into().expect("4 bytes")),
                5123 => {
                    f32::from(u16::from_le_bytes([element[c * 2], element[c * 2 + 1]])) / 65535.0
                }
                5121 => f32::from(element[c]) / 255.0,
                other => return Err(format!("float attribute of component type {other}")),
            });
        }
    }
    Ok(out)
}

pub(crate) fn indices(
    gltf: &Value,
    buffers: &[Vec<u8>],
    accessor: usize,
) -> Result<Vec<u32>, String> {
    let (elements, _, component_type) = elements(gltf, buffers, accessor)?;
    elements
        .into_iter()
        .map(|element| match component_type {
            5121 => Ok(u32::from(element[0])),
            5123 => Ok(u32::from(u16::from_le_bytes([element[0], element[1]]))),
            5125 => Ok(u32::from_le_bytes(
                element[..4].try_into().expect("4 bytes"),
            )),
            other => Err(format!("index component type {other}")),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The fetched kit loads whole: every piece, both LODs, one atlas with
    /// its mips. Skipped where the kit was not fetched.
    #[test]
    fn the_fetched_kit_loads() {
        let dir = default_dir();
        if !dir.join("scenes").exists() {
            eprintln!("greyhaven-meadow kit not fetched: skipped");
            return;
        }
        let kit = load(&dir).expect("kit");
        assert_eq!(kit.meshes.len(), Species::ALL.len());
        for [full, lod1] in &kit.meshes {
            assert!(lod1.indices.len() < full.indices.len());
            for mesh in [full, lod1] {
                assert!(
                    mesh.indices
                        .iter()
                        .all(|&i| (i as usize) < mesh.positions.len())
                );
                // Feet a few centimetres below the root, at most 0.9 m tall.
                let low = mesh.positions.iter().map(|p| p.y).fold(f32::MAX, f32::min);
                let high = mesh.positions.iter().map(|p| p.y).fold(f32::MIN, f32::max);
                assert!((-0.05..=0.0).contains(&low) && high < 0.9, "{low} {high}");
            }
        }
        assert!(kit.atlas.levels.len() > 1);
        assert_eq!(
            kit.atlas.levels[0].len(),
            (kit.atlas.width * kit.atlas.height * 4) as usize
        );
    }
}
