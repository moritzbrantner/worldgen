//! asset-tooling's rock kits (`docs/rocks.md`), read from the directories
//! `apps/web-three/scripts/fetch-rock-kits.sh` fills, through render-engine-kits (the one kit
//! reader every render-engine consumer shares): every piece of `worldgen_rocks::PIECES` its kit
//! ships, each level the glTF scene its LOD chain names (the crag kit's baked, object-space
//! levels), with the kits' materials and their KTX2 maps transcoded to RGBA8 with their mip
//! chains, capped at [`MAX_EDGE`]. The kits become `worldgen_rocks`' [`RockKit`], which the
//! browser's WebGPU lane reads from the page's fetch instead.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use render_engine::material::{NormalMapSpace, TextureData};
use render_engine_kits::{
    Dir, Kit,
    scene::{KitMaterial, TextureRef},
    texture::{self, Encoding},
};
use worldgen_rocks::{KitName, PIECES, ROCK_SWITCH};
use worldgen_scene::rocks::{KitPart, KitPiece, RockKit, RockMaterial};

/// The largest texture edge the rocks upload: the crag outcrops' 4096 px atlas is drawn from
/// its 2048 px level.
pub const MAX_EDGE: u32 = 2048;

/// Where the fetch script puts the kits: one directory per release.
pub fn default_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../web-three/public/kits")
}

/// The fetched kits, or `None` with a warning that says how to fetch them when none is there.
/// A missing kit leaves its rocks to the stand-ins, with a warning; a piece that cannot be read
/// is named and left to its stand-in.
pub fn load_or_warn() -> Option<RockKit> {
    let root = default_root();
    let mut loader = Loader::default();
    for name in KitName::ALL {
        let dir = root.join(name.release());
        if !dir.join("manifest.json").exists() {
            eprintln!(
                "{}: stand-ins (not fetched); fetch it with apps/web-three/scripts/fetch-rock-kits.sh",
                name.release()
            );
            continue;
        }
        for (key, error) in loader.kit(name, &dir) {
            eprintln!("{}: {key} drawn as its stand-in ({error})", name.release());
        }
    }
    let kit = loader.finish();
    (!kit.pieces.is_empty()).then_some(kit)
}

/// The kits under `root`, or why one of their pieces cannot be read.
#[cfg(test)]
pub fn load(root: &Path) -> Result<RockKit, String> {
    let mut loader = Loader::default();
    for name in KitName::ALL {
        if let Some((key, error)) = loader.kit(name, &root.join(name.release())).pop() {
            return Err(format!("{}: {key}: {error}", name.release()));
        }
    }
    Ok(loader.finish())
}

/// Shares textures and materials across pieces: a kit's pieces share its atlas.
#[derive(Default)]
struct Loader {
    kit: RockKit,
    texture_paths: BTreeMap<(KitName, String, bool), usize>,
}

impl Loader {
    fn finish(self) -> RockKit {
        self.kit
    }

    /// Adds every piece of kit `name` in `dir`; returns the pieces it could not read and why.
    fn kit(&mut self, name: KitName, dir: &Path) -> Vec<(&'static str, String)> {
        let kit = match Kit::open(Dir(dir.to_path_buf())) {
            Ok(kit) => kit,
            Err(error) => {
                return PIECES
                    .iter()
                    .filter(|p| p.kit == name)
                    .map(|p| (p.key, error.to_string()))
                    .collect();
            }
        };
        let mut failed = Vec::new();
        for (index, piece) in PIECES.iter().enumerate().filter(|(_, p)| p.kit == name) {
            match self.piece(&kit, name, piece.key) {
                Ok(piece) => {
                    self.kit.pieces.insert(index, piece);
                }
                Err(error) => failed.push((piece.key, error)),
            }
        }
        failed
    }

    /// One piece's levels, switch distances and maximum distance.
    fn piece(&mut self, kit: &Kit<Dir>, name: KitName, key: &str) -> Result<KitPiece, String> {
        let chain = kit.lod_chain(key);
        let variants: Vec<String> = match &chain {
            Some(chain) => chain
                .levels
                .iter()
                .filter(|level| level.level != "impostor")
                .map(|level| {
                    level
                        .baked
                        .clone()
                        .filter(|baked| name.baked() && kit.has(key, baked))
                        .unwrap_or_else(|| level.variant.clone())
                })
                .collect(),
            None => kit
                .lod_variants(key)
                .into_iter()
                .filter(|v| *v != "impostor")
                .map(str::to_owned)
                .collect(),
        };
        if variants.is_empty() {
            return Err("not in the kit's manifest".into());
        }
        let mut levels = Vec::with_capacity(variants.len());
        for variant in &variants {
            let scene = kit.scene(key, variant).map_err(|e| e.to_string())?;
            let mut parts = Vec::with_capacity(scene.parts.len());
            for part in scene.parts {
                let material = self.material(kit, name, &part.material)?;
                parts.push(KitPart {
                    mesh: part.mesh,
                    material,
                });
            }
            if parts.is_empty() {
                return Err(format!("{variant} has no triangles"));
            }
            levels.push(parts);
        }
        let switch = chain
            .as_ref()
            .map(|chain| {
                chain
                    .levels
                    .iter()
                    .take(levels.len().saturating_sub(1))
                    .map_while(|level| level.reference_max_distance)
                    .collect::<Vec<_>>()
            })
            .filter(|switch| switch.len() + 1 == levels.len())
            .unwrap_or_else(|| ROCK_SWITCH[..levels.len().saturating_sub(1).min(2)].to_vec());
        let max_distance = chain
            .as_ref()
            .and_then(|chain| chain.max_distance)
            .or_else(|| kit.piece(key).and_then(|p| p.max_distance()));
        Ok(KitPiece {
            levels,
            switch,
            max_distance,
        })
    }

    fn texture(
        &mut self,
        kit: &Kit<Dir>,
        name: KitName,
        t: &Option<TextureRef>,
    ) -> Result<Option<usize>, String> {
        let Some(t) = t else {
            return Ok(None);
        };
        let key = (name, t.path.clone(), t.srgb);
        if let Some(&index) = self.texture_paths.get(&key) {
            return Ok(Some(index));
        }
        let bytes = kit.read(&t.path).map_err(|e| e.to_string())?;
        let data = texture::decode(&bytes, t.srgb, t.sampler, Encoding::Rgba8)
            .map_err(|e| format!("{}: {e}", t.path))?;
        self.kit.textures.push(cap(data, MAX_EDGE));
        let index = self.kit.textures.len() - 1;
        self.texture_paths.insert(key, index);
        Ok(Some(index))
    }

    fn material(
        &mut self,
        kit: &Kit<Dir>,
        name: KitName,
        m: &KitMaterial,
    ) -> Result<usize, String> {
        let source = &m.material;
        let loaded = RockMaterial {
            kit: name,
            base_color: source.base_color,
            base_color_texture: self.texture(kit, name, &m.base_color_texture)?,
            metallic_roughness_texture: self.texture(kit, name, &m.metallic_roughness_texture)?,
            normal_texture: self.texture(kit, name, &m.normal_map_texture)?,
            object_space: source.normal_map_space == NormalMapSpace::Object,
            metallic: source.metallic,
            roughness: source.perceptual_roughness,
            double_sided: source.double_sided,
        };
        if let Some(existing) = self.kit.materials.iter().position(|m| *m == loaded) {
            return Ok(existing);
        }
        self.kit.materials.push(loaded);
        Ok(self.kit.materials.len() - 1)
    }
}

/// `data` without its mip levels wider or taller than `edge`: the first level that fits is its
/// new base.
fn cap(mut data: TextureData, edge: u32) -> TextureData {
    while (data.width > edge || data.height > edge) && data.levels.len() > 1 {
        data.levels.remove(0);
        data.width = (data.width / 2).max(1);
        data.height = (data.height / 2).max(1);
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mips_above_the_cap_are_dropped() {
        let data = TextureData {
            width: 8,
            height: 4,
            format: render_engine::wgpu::TextureFormat::Rgba8Unorm,
            levels: vec![vec![0; 128], vec![0; 32], vec![0; 8], vec![0; 4]],
            sampler: Default::default(),
        };
        let capped = cap(data, 2);
        assert_eq!(
            (capped.width, capped.height, capped.levels.len()),
            (2, 1, 2)
        );
        assert_eq!(capped.levels[0].len(), 8);
    }

    /// The fetched kits load whole: every piece the rocks draw, its levels coarser each, indices
    /// in range, tangents wherever a tangent-space normal map is drawn, the descriptors' switch
    /// distances, textures at most 2048 px with their mips. Skipped where they were not fetched.
    #[test]
    fn the_fetched_kits_load() {
        let root = default_root();
        if KitName::ALL
            .iter()
            .any(|kit| !root.join(kit.release()).join("manifest.json").exists())
        {
            eprintln!("rock kits not fetched: skipped");
            return;
        }
        let kit = load(&root).expect("kits");
        assert_eq!(kit.pieces.len(), PIECES.len());
        for (&index, piece) in &kit.pieces {
            let key = PIECES[index].key;
            assert!(piece.levels.len() >= 2, "{key}");
            assert_eq!(piece.levels.len(), piece.switch.len() + 1, "{key}");
            assert!(piece.switch.windows(2).all(|w| w[0] < w[1]), "{key}");
            let triangles: Vec<usize> = piece
                .levels
                .iter()
                .map(|parts| parts.iter().map(|p| p.mesh.indices.len() / 3).sum())
                .collect();
            assert!(
                triangles.windows(2).all(|w| w[1] < w[0]),
                "{key} {triangles:?}"
            );
            for part in piece.levels.iter().flatten() {
                let mesh = &part.mesh;
                assert!(
                    mesh.indices
                        .iter()
                        .all(|&i| (i as usize) < mesh.positions.len())
                );
                let material = &kit.materials[part.material];
                if material.normal_texture.is_some() && !material.object_space {
                    assert_eq!(mesh.tangents.len(), mesh.positions.len(), "{key}");
                }
                assert_eq!(mesh.uvs.len(), mesh.positions.len(), "{key}");
            }
        }
        // The pebbles are scatter: not drawn beyond 60 m.
        let pebbles = PIECES
            .iter()
            .position(|p| p.key.ends_with("pebbles"))
            .unwrap();
        assert_eq!(kit.pieces[&pebbles].max_distance, Some(60.0));
        // The crag outcrops draw their baked, object-space levels.
        assert!(
            kit.materials
                .iter()
                .any(|m| m.kit == KitName::CragKit && m.object_space)
        );
        assert!(
            kit.textures
                .iter()
                .all(|t| { t.width <= MAX_EDGE && t.height <= MAX_EDGE && t.levels.len() > 1 })
        );
        // What each kit costs.
        for name in KitName::ALL {
            let pieces: Vec<_> = kit
                .pieces
                .iter()
                .filter(|(i, _)| PIECES[**i].kit == name)
                .collect();
            let lod0: usize = pieces
                .iter()
                .map(|(_, p)| {
                    p.levels[0]
                        .iter()
                        .map(|p| p.mesh.indices.len() / 3)
                        .sum::<usize>()
                })
                .sum();
            let textures: BTreeMap<usize, u64> = kit
                .materials
                .iter()
                .filter(|m| m.kit == name)
                .flat_map(|m| {
                    [
                        m.base_color_texture,
                        m.metallic_roughness_texture,
                        m.normal_texture,
                    ]
                })
                .flatten()
                .map(|t| {
                    let bytes = kit.textures[t].levels.iter().map(|l| l.len() as u64).sum();
                    (t, bytes)
                })
                .collect();
            eprintln!(
                "{}: {} pieces, {lod0} triangles at LOD0, {} textures, {:.1} MiB",
                name.release(),
                pieces.len(),
                textures.len(),
                textures.values().sum::<u64>() as f64 / (1024.0 * 1024.0)
            );
        }
    }
}
