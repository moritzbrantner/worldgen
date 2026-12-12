//! asset-tooling's greyhaven-terrain set (#127): scanned ground materials in
//! KTX2 (colour, normal and ARM per layer) and the terrain descriptor's tile
//! size and mean colour of each. The ground blends four of them as
//! render-engine layers (`scene::ground_surface`). Fetch it with
//! `apps/web-three/scripts/fetch-terrain-kit.sh`; without it the ground keeps
//! its vertex colours.

use std::{
    fs,
    path::{Path, PathBuf},
};

use glam::Vec3;
use render_engine::material::TextureData;
use serde_json::Value;

use crate::meadow_kit::transcode_as;

/// The layers the ground blends, in blend order: grass everywhere, then the
/// forests' litter, the banks' gravel and exposed rock over it
/// (`scene::ground_surface`; the browser's `terrainKit.ts` reads the same).
pub const USED: [&str; 4] = ["grass", "forest", "gravel", "rock"];

/// One ground material.
pub struct TerrainLayer {
    /// sRGB colour (height in alpha, unread), with its mips.
    pub color: TextureData,
    /// Tangent-space normal map (+Y up), as data.
    pub normal: TextureData,
    /// Metres one repeat covers.
    pub tile_metres: f32,
    /// The mean of its ARM map's roughness.
    pub roughness: f32,
    /// Its colour's mean, linear RGB (the descriptor's `meanColor`).
    pub mean: Vec3,
}

/// The layers of [`USED`], in its order.
pub struct TerrainKit {
    pub layers: Vec<TerrainLayer>,
}

pub fn default_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../web-three/public/kits/greyhaven-terrain")
}

/// The fetched set, or `None` with a warning that says how to fetch it.
pub fn load_or_warn() -> Option<TerrainKit> {
    match load(&default_dir()) {
        Ok(kit) => Some(kit),
        Err(error) => {
            eprintln!(
                "textured ground not drawn ({error}); fetch it with apps/web-three/scripts/fetch-terrain-kit.sh"
            );
            None
        }
    }
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn load(dir: &Path) -> Result<TerrainKit, String> {
    let descriptor: Value = serde_json::from_slice(&read(&dir.join("descriptor.json"))?)
        .map_err(|e| format!("descriptor: {e}"))?;
    let entries = descriptor["layers"].as_array().ok_or("no layers")?;
    let layers = USED
        .iter()
        .map(|name| {
            let entry = entries
                .iter()
                .find(|entry| entry["layer"] == *name)
                .ok_or_else(|| format!("no {name} layer"))?;
            layer(dir, entry)
        })
        .collect::<Result<_, String>>()?;
    Ok(TerrainKit { layers })
}

fn layer(dir: &Path, entry: &Value) -> Result<TerrainLayer, String> {
    let name = entry["layer"].as_str().unwrap_or_default();
    let key = entry["key"].as_str().ok_or("a layer without a key")?;
    let scene = dir.join("scenes").join(key).join("default.gltf");
    let gltf: Value =
        serde_json::from_slice(&read(&scene)?).map_err(|e| format!("{}: {e}", scene.display()))?;
    let image = |suffix: &str, format| {
        let uri = gltf["images"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|image| image["name"] == format!("{name}-{suffix}").as_str())
            .and_then(|image| image["uri"].as_str())
            .ok_or_else(|| format!("{key}: no {suffix} image"))?;
        let path = scene.parent().expect("a scene's directory").join(uri);
        transcode_as(&read(&path)?, format)
            .ok_or_else(|| format!("{}: not Basis KTX2", path.display()))
    };
    let arm = image("arm", wgpu::TextureFormat::Rgba8Unorm)?;
    let mean = entry["meanColor"]
        .as_array()
        .filter(|mean| mean.len() == 3)
        .ok_or_else(|| format!("{key}: no meanColor"))?;
    Ok(TerrainLayer {
        color: image("base", wgpu::TextureFormat::Rgba8UnormSrgb)?,
        normal: image("normal", wgpu::TextureFormat::Rgba8Unorm)?,
        tile_metres: entry["tileMetres"].as_f64().ok_or("no tileMetres")? as f32,
        roughness: mean_channel(&arm, 1),
        mean: Vec3::from_array(std::array::from_fn(|i| {
            mean[i].as_f64().unwrap_or(0.0) as f32
        })),
    })
}

/// The mean of channel `channel` of `texture`, from its smallest mip.
fn mean_channel(texture: &TextureData, channel: usize) -> f32 {
    let Some(level) = texture.levels.last() else {
        return 0.95;
    };
    let texels = level.chunks_exact(4);
    let count = texels.len().max(1) as f32;
    texels.map(|texel| f32::from(texel[channel])).sum::<f32>() / count / 255.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With the set fetched, every layer the ground blends loads with its maps.
    #[test]
    fn the_fetched_set_loads() {
        if !default_dir().join("descriptor.json").exists() {
            return;
        }
        let kit = load(&default_dir()).expect("the fetched set loads");
        assert_eq!(kit.layers.len(), USED.len());
        for layer in &kit.layers {
            assert!(layer.tile_metres > 0.0);
            assert!(
                (0.2..=1.0).contains(&layer.roughness),
                "{}",
                layer.roughness
            );
            assert!(layer.mean.min_element() > 0.0 && layer.mean.max_element() < 1.0);
            assert_eq!(layer.color.format, wgpu::TextureFormat::Rgba8UnormSrgb);
        }
    }
}
