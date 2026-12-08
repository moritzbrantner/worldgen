//! asset-tooling's surface-detail set (#127, asset-tooling #1007): tiling
//! detail normal maps per material class, KTX2 (UASTC) transcoded to RGBA8 as
//! data with their mip chains, and the descriptor's tile size and strength.
//! Fetch it with `apps/web-three/scripts/fetch-surface-detail.sh`; without it
//! nothing else changes and the layers draw without detail normals.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use render_engine::material::TextureData;
use serde_json::Value;

use crate::meadow_kit::transcode_as;

/// The maps the scene's layers use (`scene::dressing`).
pub const USED: [&str; 4] = [
    "ground-soil-litter",
    "stone-rough",
    "bark-conifer",
    // The broadleaves' bark (#155).
    "bark-broadleaf",
];

/// One detail map and how the descriptor recommends drawing it.
pub struct DetailMap {
    pub texture: TextureData,
    /// Metres one repeat of the map covers.
    pub tile_metres: f32,
    /// Its recommended strength for its material classes.
    pub strength: f32,
}

/// The maps of [`USED`], by map name, and the descriptor's fade (m).
pub struct SurfaceDetail {
    pub maps: BTreeMap<String, DetailMap>,
    pub fade: [f32; 2],
}

pub fn default_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../web-three/public/kits/surface-detail")
}

/// The fetched set, or `None` with a warning that says how to fetch it.
pub fn load_or_warn() -> Option<SurfaceDetail> {
    let dir = default_dir();
    match load(&dir) {
        Ok(set) => Some(set),
        Err(error) => {
            eprintln!(
                "surface detail not drawn ({error}); fetch it with apps/web-three/scripts/fetch-surface-detail.sh"
            );
            None
        }
    }
}

fn load(dir: &Path) -> Result<SurfaceDetail, String> {
    let read = |path: &Path| fs::read(path).map_err(|e| format!("{}: {e}", path.display()));
    let descriptor: Value = serde_json::from_slice(&read(&dir.join("descriptor.json"))?)
        .map_err(|e| format!("descriptor: {e}"))?;
    let fade = [
        descriptor["fade"]["start"].as_f64().unwrap_or(8.0) as f32,
        descriptor["fade"]["end"].as_f64().unwrap_or(24.0) as f32,
    ];
    let mut maps = BTreeMap::new();
    for entry in descriptor["maps"].as_array().into_iter().flatten() {
        let Some(name) = entry["map"].as_str().filter(|name| USED.contains(name)) else {
            continue;
        };
        let key = entry["key"].as_str().ok_or("a map without a key")?;
        let scene = dir.join("scenes").join(key).join("default.gltf");
        let gltf: Value = serde_json::from_slice(&read(&scene)?)
            .map_err(|e| format!("{}: {e}", scene.display()))?;
        let uri = gltf["images"][0]["uri"]
            .as_str()
            .ok_or_else(|| format!("{}: no image", scene.display()))?;
        let image = scene.parent().expect("a scene's directory").join(uri);
        // Normal maps are data, not colour.
        let texture = transcode_as(&read(&image)?, wgpu::TextureFormat::Rgba8Unorm)
            .ok_or_else(|| format!("{}: not Basis KTX2", image.display()))?;
        maps.insert(
            name.to_owned(),
            DetailMap {
                texture,
                tile_metres: entry["tileMetres"].as_f64().ok_or("no tileMetres")? as f32,
                strength: entry["strength"].as_f64().ok_or("no strength")? as f32,
            },
        );
    }
    if maps.len() != USED.len() {
        return Err(format!("{} of {} maps", maps.len(), USED.len()));
    }
    Ok(SurfaceDetail { maps, fade })
}
