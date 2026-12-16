//! The kits the viewer draws, where `apps/web-three/scripts/fetch-*.sh` put them (the page
//! serves the same directories), opened through `worldgen-scene`'s [`Kits`]: render-engine's
//! kit reader reads every one of them (`docs/ownership.md`).
//!
//! The kits are required (#194): a kit a drawn layer reads that is not there, or cannot be
//! read, stops the viewer with an error naming the script that fetches it. Nothing stands in
//! for it.

use std::path::{Path, PathBuf};

use render_engine::quality::QualityProfile;
use render_engine_kits::Dir;
use worldgen_forest::PlantFit;
use worldgen_meadow::Quality as MeadowQuality;
use worldgen_scene::{
    chunks::missing_kit,
    kits::{KitLayer, Kits, MEADOW},
    meadow::Kit as MeadowKit,
};

use crate::scene::ChunkScene;

/// A complete candidate kit set for comparison, or the fetched releases.
pub fn root() -> PathBuf {
    std::env::var_os("WORLDGEN_KIT_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../web-three/public/kits"))
}

/// The meadow kit's directory unless `--meadow-kit` names another.
pub fn meadow_dir() -> PathBuf {
    root().join(MEADOW)
}

/// Every kit the scene reads that is under [`root`], the meadow's from `meadow`. Those that
/// are not there are reported by the layers that read them ([`load`], [`meadow`]).
pub fn open(meadow: &Path) -> Kits {
    let others = KitLayer::ALL.into_iter().filter(|l| *l != KitLayer::Meadow);
    let (mut kits, _) = Kits::dir(&root(), others);
    if meadow.join("manifest.json").exists() {
        // An unreadable kit is reported by [`meadow`] as not there.
        let _ = kits.insert(MEADOW, Dir(meadow.to_path_buf()));
    }
    kits
}

/// Stops the viewer with `errors`, each naming the kit and its fetch script, unless there are
/// none.
fn require(errors: Vec<String>) {
    if errors.is_empty() {
        return;
    }
    for error in &errors {
        eprintln!("error: kits: {error}");
    }
    eprintln!("error: the viewer draws its kits and has no stand-ins for them (#194)");
    std::process::exit(1);
}

/// The meadow kit when grass is drawn at all; without it the viewer stops ([`require`]).
pub fn meadow(
    kits: &Kits,
    grass: Option<MeadowQuality>,
    encoding: render_engine_kits::texture::Encoding,
) -> Option<MeadowKit> {
    grass?;
    let read = match kits.get(MEADOW) {
        Some(kit) => MeadowKit::read_with_encoding(kit, encoding),
        None => Err("not fetched".to_owned()),
    };
    match read {
        Ok(kit) => Some(kit),
        Err(error) => {
            require(vec![missing_kit(KitLayer::Meadow, &error)]);
            None
        }
    }
}

/// The plants' fit the forests' kits declare (#205), read once and handed to the generation
/// pool as plain numbers, when the forests are drawn (`forest`); a forest kit that is not there
/// or declares none stops the viewer ([`require`]). Without the forests, none: nothing is planted.
pub fn plant_fit(kits: &Kits, forest: bool) -> Option<&'static PlantFit> {
    if !forest {
        return None;
    }
    match worldgen_scene::forest::plant_fit(kits) {
        Ok(fit) => Some(Box::leak(Box::new(fit))),
        Err(errors) => {
            require(errors);
            None
        }
    }
}

/// Draws `layers` of `kits` in `chunks` at `profile`'s levels of detail; a kit that could not
/// be read stops the viewer ([`require`]).
pub fn load(chunks: &mut ChunkScene, kits: &Kits, layers: &[KitLayer], profile: QualityProfile) {
    require(chunks.load_kits(
        kits,
        layers,
        worldgen_forest::lod_scale(profile.name()),
        worldgen_outpost::Tier::of_quality(profile.name()),
    ));
}
