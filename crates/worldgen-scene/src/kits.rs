//! The kits the scene draws, read through render-engine's kit reader (`render-engine-kits`):
//! asset-tooling's rolling releases (`docs/ownership.md`), each opened once over its files,
//! wherever the consumer has them (a directory natively, [`Kits::dir`]; the page's fetched
//! bytes in the browser, [`Kits::insert`]). worldgen parses no glTF or KTX2 itself.
//!
//! [`reads`] says which entries and variants each layer draws, so the page fetches exactly the
//! files the layers read ([`wanted`]) and the native viewer reads the same.

use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use render_engine_kits::{
    Dir, Error, Files, Kit,
    texture::{Decoded, Encoding},
};
use serde_json::Value as Json;
use worldgen_forest::{BUSH_SWITCH, KitName as ForestKitName, Model, Role, TREE_SWITCH};
use worldgen_meadow::{Species, VARIANTS};
use worldgen_outpost::Compositions;
use worldgen_rocks::{KitName as RockKitName, PIECES};

use crate::layers::{DETAIL_MAPS, GROUND_ENCODING};

/// A kit's files, from wherever the consumer reads them.
pub struct KitFiles(Box<dyn Files>);

impl Files for KitFiles {
    fn read(&self, path: &str) -> Result<Cow<'_, [u8]>, Error> {
        self.0.read(path)
    }

    fn decoded(&self, path: &str, encoding: Encoding) -> Option<Decoded> {
        self.0.decoded(path, encoding)
    }
}

/// One kit as the scene reads it.
pub type SceneKit = Kit<KitFiles>;

/// asset-tooling's surface-detail set (#127): the tiling detail normals.
pub const SURFACE_DETAIL: &str = "surface-detail";
/// asset-tooling's greyhaven-terrain set (#127): the textured ground's layers.
pub const TERRAIN: &str = "greyhaven-terrain";
/// Grass Lab's meadow (#125).
pub const MEADOW: &str = "greyhaven-meadow";
/// The buildings (#126).
pub const OUTPOST: &str = "outpost";

/// The terrain kit's layers the ground blends, in blend order: grass everywhere, then the
/// forests' litter, the banks' gravel and exposed rock over it ([`crate::layers::GroundLayers`]).
pub const TERRAIN_LAYERS: [&str; 4] = ["grass", "forest", "gravel", "rock"];

/// Where `apps/web-three/scripts/fetch-*.sh` put the kits in this checkout, one directory per
/// release (docs/configuration.md): the page serves it, and the native viewer, the examples and
/// the tests read it.
pub fn fetched_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/web-three/public/kits")
}

/// What the scene draws from the kits; each layer reads its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum KitLayer {
    Forest,
    Rocks,
    Meadow,
    Buildings,
    Ground,
    SurfaceDetail,
    /// The people ([`crate::figure`]).
    Figures,
}

impl KitLayer {
    pub const ALL: [Self; 7] = [
        Self::Forest,
        Self::Rocks,
        Self::Meadow,
        Self::Buildings,
        Self::Ground,
        Self::SurfaceDetail,
        Self::Figures,
    ];

    /// The releases it reads.
    pub fn releases(self) -> Vec<&'static str> {
        match self {
            Self::Forest => ForestKitName::ALL.iter().map(|k| k.release()).collect(),
            Self::Rocks => RockKitName::ALL.iter().map(|k| k.release()).collect(),
            Self::Meadow => vec![MEADOW],
            Self::Buildings => vec![OUTPOST],
            Self::Ground => vec![TERRAIN],
            Self::SurfaceDetail => vec![SURFACE_DETAIL],
            Self::Figures => vec![crate::figure::BODY, crate::figure::CLOTHING],
        }
    }

    /// Where to fetch it from, for the warning a kit that is not there gives.
    pub fn fetch_script(self) -> &'static str {
        match self {
            Self::Forest => "fetch-forest-kits.sh",
            Self::Rocks => "fetch-rock-kits.sh",
            Self::Meadow => "fetch-meadow-kit.sh",
            Self::Buildings => "fetch-outpost-kit.sh",
            Self::Ground => "fetch-terrain-kit.sh",
            Self::SurfaceDetail => "fetch-surface-detail.sh",
            Self::Figures => "fetch-figure-kits.sh",
        }
    }
}

/// Every release the scene reads, each once (`greyhaven-old-growth` has trees and rocks).
pub fn releases(layers: impl IntoIterator<Item = KitLayer>) -> Vec<&'static str> {
    let set: BTreeSet<&'static str> = layers.into_iter().flat_map(KitLayer::releases).collect();
    set.into_iter().collect()
}

/// What the KTX2 maps of `release` are transcoded to in a scene whose kits are in `encoding`, for
/// a page that transcodes them ahead of its layers.
pub fn map_encoding(release: &str, encoding: Encoding) -> Encoding {
    if release == TERRAIN {
        GROUND_ENCODING
    } else {
        encoding
    }
}

/// The kits the scene reads, by release.
#[derive(Default)]
pub struct Kits {
    kits: BTreeMap<String, SceneKit>,
}

impl Kits {
    /// Opens `release` over `files` (its manifest and descriptor), replacing the one before.
    pub fn insert(&mut self, release: &str, files: impl Files + 'static) -> Result<(), Error> {
        let kit = Kit::open(KitFiles(Box::new(files)))?;
        self.kits.insert(release.to_owned(), kit);
        Ok(())
    }

    /// Every release of `layers` under `root` (one directory per release, as asset-tooling's
    /// release tars unpack and `apps/web-three/scripts/fetch-*.sh` fill), and those not there,
    /// with why.
    pub fn dir(root: &Path, layers: impl IntoIterator<Item = KitLayer>) -> (Self, Vec<String>) {
        let mut kits = Self::default();
        let mut missing = Vec::new();
        for release in releases(layers) {
            let dir = root.join(release);
            if !dir.join("manifest.json").exists() {
                missing.push(format!("{release}: not fetched"));
                continue;
            }
            if let Err(error) = kits.insert(release, Dir(dir)) {
                missing.push(format!("{release}: {error}"));
            }
        }
        (kits, missing)
    }

    pub fn get(&self, release: &str) -> Option<&SceneKit> {
        self.kits.get(release)
    }

    /// Whether any release of `layer` is here.
    pub fn has(&self, layer: KitLayer) -> bool {
        layer.releases().iter().any(|r| self.kits.contains_key(*r))
    }
}

/// A forest model's levels as its kit declares them: the variants drawn (finest first, without
/// an impostor), the switch distances (`referenceMaxDistance`, one fewer than levels) and the
/// distance beyond which a scatter piece is not drawn (`maxDistance`).
#[derive(Clone, Debug, PartialEq)]
pub struct ForestLevels {
    pub variants: Vec<String>,
    pub switch: Vec<f32>,
    pub max_distance: Option<f32>,
}

/// `model`'s levels in `kit` ([`ForestLevels`]), `None` where the kit does not ship it. A kit
/// without switch distances (`lods`/`lodChain`) switches at `worldgen_forest`'s defaults.
pub fn forest_levels<F: Files>(kit: &Kit<F>, model: Model) -> Option<ForestLevels> {
    let key = model.key();
    if !kit.has(&key, "default") {
        return None;
    }
    let chain = kit.lod_chain(&key);
    let drawn = |variant: &str, level: &str| variant != "impostor" && level != "impostor";
    let mut switch: Vec<f32> = chain
        .as_ref()
        .map(|chain| {
            chain
                .levels
                .iter()
                .take_while(|l| drawn(&l.variant, &l.level))
                .map_while(|l| l.reference_max_distance)
                .collect()
        })
        .unwrap_or_default();
    if switch.is_empty() {
        switch = match model.entry().kit {
            ForestKitName::Nature => BUSH_SWITCH,
            _ => TREE_SWITCH,
        }
        .to_vec();
    }
    let listed: Vec<String> = match &chain {
        Some(chain) => chain
            .levels
            .iter()
            .filter(|l| drawn(&l.variant, &l.level))
            .map(|l| l.variant.clone())
            .collect(),
        None => kit
            .lod_variants(&key)
            .into_iter()
            .filter(|v| *v != "impostor")
            .map(str::to_owned)
            .collect(),
    };
    // The levels the kit ships, up to one past the last switch.
    let variants: Vec<String> = listed
        .into_iter()
        .take_while(|v| kit.has(&key, v))
        .take(switch.len() + 1)
        .collect();
    switch.truncate(variants.len().saturating_sub(1));
    let max_distance = kit
        .piece(&key)
        .and_then(|p| p.max_distance())
        .filter(|d| *d > 0.0);
    Some(ForestLevels {
        variants,
        switch,
        max_distance,
    })
}

/// A rock piece's levels as its kit declares them: the variants drawn (finest first, the
/// baked ones where its kit draws them, without an impostor), the switch distances and the
/// scatter distance.
#[derive(Clone, Debug, PartialEq)]
pub struct RockLevels {
    pub variants: Vec<String>,
    pub switch: Vec<f32>,
    pub max_distance: Option<f32>,
}

/// `key`'s levels in `kit` ([`RockLevels`]), `None` where the kit does not ship it.
pub fn rock_levels<F: Files>(kit: &Kit<F>, name: RockKitName, key: &str) -> Option<RockLevels> {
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
    if variants.is_empty() || !variants.iter().all(|v| kit.has(key, v)) {
        return None;
    }
    let switch = chain
        .as_ref()
        .map(|chain| {
            chain
                .levels
                .iter()
                .take(variants.len().saturating_sub(1))
                .map_while(|level| level.reference_max_distance)
                .collect::<Vec<_>>()
        })
        .filter(|switch| switch.len() + 1 == variants.len())
        .unwrap_or_else(|| {
            worldgen_rocks::ROCK_SWITCH[..variants.len().saturating_sub(1).min(2)].to_vec()
        });
    let max_distance = chain
        .as_ref()
        .and_then(|chain| chain.max_distance)
        .or_else(|| kit.piece(key).and_then(|p| p.max_distance()));
    Some(RockLevels {
        variants,
        switch,
        max_distance,
    })
}

/// A descriptor's rows of three numbers, flat.
fn rows_of_three(rows: &Json) -> Option<Vec<f64>> {
    let rows = rows.as_array()?;
    let mut flat = Vec::with_capacity(rows.len() * 3);
    for row in rows {
        let row = row.as_array().filter(|row| row.len() == 3)?;
        for value in row {
            flat.push(value.as_f64()?);
        }
    }
    Some(flat)
}

/// The closed collision mesh a kit declares for `key` (its descriptor entry's
/// `collisionMesh`: `vertices` as `[x, y, z]` rows, `triangles` as `[a, b, c]` rows), flat, in
/// the piece's frame; `None` without one or with an index past its vertices.
pub fn piece_collision<F: Files>(kit: &Kit<F>, key: &str) -> Option<(Vec<f32>, Vec<u32>)> {
    let mesh = &kit.piece(key)?.json["collisionMesh"];
    let vertices: Vec<f32> = rows_of_three(&mesh["vertices"])?
        .into_iter()
        .map(|v| v as f32)
        .collect();
    let triangles: Vec<u32> = rows_of_three(&mesh["triangles"])?
        .into_iter()
        .map(|i| i as u32)
        .collect();
    let count = (vertices.len() / 3) as u32;
    (!vertices.is_empty() && !triangles.is_empty() && triangles.iter().all(|&i| i < count))
        .then_some((vertices, triangles))
}

/// The convex solids a kit declares for `key` (its descriptor entry's `collisionPieces`: shared
/// `vertices` as `[x, y, z]` rows, and `pieces`, each the convex hull of the vertices it names),
/// in the piece's frame; `None` without any or with an index past the vertices.
pub fn collision_pieces<F: Files>(kit: &Kit<F>, key: &str) -> Option<(Vec<f32>, Vec<Vec<u32>>)> {
    read_pieces(&kit.piece(key)?.json["collisionPieces"])
}

fn read_pieces(declared: &Json) -> Option<(Vec<f32>, Vec<Vec<u32>>)> {
    let vertices: Vec<f32> = rows_of_three(&declared["vertices"])?
        .into_iter()
        .map(|v| v as f32)
        .collect();
    let count = (vertices.len() / 3) as u64;
    let index = |i: &Json| i.as_u64().filter(|&i| i < count).map(|i| i as u32);
    let pieces = declared["pieces"]
        .as_array()?
        .iter()
        .map(|piece| piece.as_array()?.iter().map(index).collect())
        .collect::<Option<Vec<Vec<u32>>>>()?;
    (!pieces.is_empty() && pieces.iter().all(|piece| piece.len() >= 4))
        .then_some((vertices, pieces))
}

/// What a kit piece collides as in the browser's Rapier world (`docs/terrain-collision.md`), in the
/// piece's frame.
#[derive(Debug, Clone, PartialEq)]
pub enum Collision {
    /// Convex solids fitted to the drawn model ([`collision_pieces`]).
    Pieces {
        vertices: Vec<f32>,
        pieces: Vec<Vec<u32>>,
    },
    /// The one closed mesh of a piece without those ([`piece_collision`]), and whether the kit calls
    /// it convex.
    Mesh {
        vertices: Vec<f32>,
        triangles: Vec<u32>,
        convex: bool,
    },
}

impl Collision {
    /// What `key` of `kit` declares: its convex pieces, or else its mesh.
    pub fn read<F: Files>(kit: &Kit<F>, key: &str) -> Option<Self> {
        if let Some((vertices, pieces)) = collision_pieces(kit, key) {
            return Some(Self::Pieces { vertices, pieces });
        }
        let (vertices, triangles) = piece_collision(kit, key)?;
        let convex = kit.piece(key)?.json["collisionMesh"]["convex"].as_bool();
        Some(Self::Mesh {
            vertices,
            triangles,
            convex: convex.unwrap_or(false),
        })
    }
}

/// What the rocks of the kits in `kits` collide as, by index into [`PIECES`], read from the same
/// kits the rock layer draws.
pub fn rock_collisions(kits: &Kits) -> Vec<(usize, Collision)> {
    PIECES
        .iter()
        .enumerate()
        .filter_map(|(index, piece)| {
            let kit = kits.get(piece.kit.release())?;
            Some((index, Collision::read(kit, piece.key)?))
        })
        .collect()
}

/// The kit entry the renderer draws `model` from.
fn drawn_key(kit: &Kit<KitFiles>, model: Model) -> String {
    if kit.has(&model.key(), "default") {
        model.key()
    } else {
        model.first().key()
    }
}

/// What each forest tree collides as, from the same kit entry as the renderer's.
pub fn tree_collisions(kits: &Kits) -> Vec<(Model, Collision)> {
    Model::all()
        .filter(|model| model.is_tree())
        .filter_map(|model| {
            let kit = kits.get(model.entry().kit.release())?;
            Some((model, Collision::read(kit, &drawn_key(kit, model))?))
        })
        .collect()
}

/// What the fallen logs, stumps and root plates collide as: their convex pieces only. A body gets
/// into the hollow `collisionMesh` of a kit from before those and stays there, so its dead wood is
/// walk-through, as branch piles are.
pub fn wood_collisions(kits: &Kits) -> Vec<(Model, Collision)> {
    Model::all()
        .filter(|model| model.role() == Role::Wood)
        .filter_map(|model| {
            let kit = kits.get(model.entry().kit.release())?;
            let (vertices, pieces) = collision_pieces(kit, &drawn_key(kit, model))?;
            Some((model, Collision::Pieces { vertices, pieces }))
        })
        .collect()
}

/// The descriptor's entry of terrain layer `name` (`layers`: `layer`, `key`, `tileMetres`,
/// `meanColor`).
pub fn terrain_entry<'a>(descriptor: &'a Json, name: &str) -> Option<&'a Json> {
    descriptor["layers"]
        .as_array()?
        .iter()
        .find(|entry| entry["layer"] == name)
}

/// The entries (key, variant) the scene's `layer` draws of `kit`, which is release `release`.
pub fn reads<F: Files>(layer: KitLayer, release: &str, kit: &Kit<F>) -> Vec<(String, String)> {
    let with = |key: String, variants: Vec<String>| {
        variants
            .into_iter()
            .map(move |variant| (key.clone(), variant))
    };
    match layer {
        KitLayer::Forest => Model::all()
            .filter(|m| m.entry().kit.release() == release)
            .filter_map(|m| Some(with(m.key(), forest_levels(kit, m)?.variants)))
            .flatten()
            .collect(),
        KitLayer::Rocks => PIECES
            .iter()
            .filter(|p| p.kit.release() == release)
            .filter_map(|p| {
                Some(with(
                    p.key.to_owned(),
                    rock_levels(kit, p.kit, p.key)?.variants,
                ))
            })
            .flatten()
            .collect(),
        KitLayer::Meadow if release == MEADOW => Species::ALL
            .iter()
            .flat_map(|s| {
                VARIANTS
                    .iter()
                    .map(|v| (s.key().to_owned(), (*v).to_owned()))
            })
            .collect(),
        KitLayer::Buildings if release == OUTPOST => kit
            .descriptor()
            .and_then(|d| Compositions::from_descriptor(d).ok())
            .map(|c| {
                c.modules()
                    .into_iter()
                    .chain(
                        crate::outpost::interior_assets()
                            .map(|(k, v)| (k.to_owned(), v.to_owned())),
                    )
                    .filter(|(key, variant)| kit.has(key, variant))
                    .collect()
            })
            .unwrap_or_default(),
        KitLayer::Ground if release == TERRAIN => kit
            .descriptor()
            .map(|d| {
                // The ground's layers, then the ways' (#266) the set has.
                let mut names: Vec<&str> = TERRAIN_LAYERS.to_vec();
                for surface in worldgen_core::settlements::WaySurface::ALL {
                    if !names.contains(&surface.layer()) {
                        names.push(surface.layer());
                    }
                }
                names
                    .iter()
                    .filter_map(|name| terrain_entry(d, name)?["key"].as_str())
                    .map(|key| (key.to_owned(), "default".to_owned()))
                    .collect()
            })
            .unwrap_or_default(),
        KitLayer::SurfaceDetail if release == SURFACE_DETAIL => kit
            .descriptor()
            .and_then(|d| d["maps"].as_array())
            .into_iter()
            .flatten()
            .filter(|m| m["map"].as_str().is_some_and(|n| DETAIL_MAPS.contains(&n)))
            .filter_map(|m| Some((m["key"].as_str()?.to_owned(), "default".to_owned())))
            .collect(),
        KitLayer::Figures => crate::figure::reads(release, kit),
        _ => Vec::new(),
    }
}

/// The kit-relative files `layers` read of `kit` (release `release`) beyond its manifest and
/// descriptor, for the page to fetch: every scene they draw ([`reads`]) with its buffers
/// and images, and the surface-detail set's other swatches' glTF, which its reader looks
/// through.
pub fn wanted<F: Files>(release: &str, kit: &Kit<F>, layers: &[KitLayer]) -> Vec<String> {
    let mut files = BTreeSet::new();
    for &layer in layers {
        if !layer.releases().contains(&release) {
            continue;
        }
        for (key, variant) in reads(layer, release, kit) {
            files.extend(kit.files_of(&key, &variant));
        }
        if layer == KitLayer::SurfaceDetail {
            let keys = kit
                .descriptor()
                .and_then(|d| d["maps"].as_array())
                .into_iter()
                .flatten()
                .filter_map(|m| m["key"].as_str());
            files.extend(keys.filter_map(|k| kit.scene_path(k, "default").map(str::to_owned)));
        }
    }
    files.into_iter().collect()
}

#[cfg(test)]
#[path = "kits_tests.rs"]
mod tests;
