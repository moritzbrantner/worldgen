//! The kits the viewer draws, where `apps/web-three/scripts/fetch-*.sh` put them (the page
//! serves the same directories), opened through `worldgen-scene`'s [`Kits`]: render-engine's
//! kit reader reads every one of them (`docs/ownership.md`).

use std::path::{Path, PathBuf};

use render_engine::quality::QualityProfile;
use render_engine_kits::Dir;
use worldgen_meadow::Quality as MeadowQuality;
use worldgen_scene::{
    kits::{KitLayer, Kits, MEADOW},
    meadow::Kit as MeadowKit,
};

use crate::scene::ChunkScene;

/// Where the fetch scripts put the kits: one directory per release.
pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../web-three/public/kits")
}

/// The meadow kit's directory unless `--meadow-kit` names another.
pub fn meadow_dir() -> PathBuf {
    root().join(MEADOW)
}

/// Every kit the scene reads under [`root`], the meadow's from `meadow`; a kit that is not
/// there is named, with the script that fetches it.
pub fn open(meadow: &Path) -> Kits {
    let others = KitLayer::ALL.into_iter().filter(|l| *l != KitLayer::Meadow);
    let (mut kits, missing) = Kits::dir(&root(), others);
    for missing in missing {
        eprintln!("kits: {missing}");
    }
    match meadow.join("manifest.json").exists() {
        true => {
            if let Err(error) = kits.insert(MEADOW, Dir(meadow.to_path_buf())) {
                eprintln!("meadow: no kit ({error})");
            }
        }
        false => eprintln!(
            "meadow: no grass ({} not fetched); run apps/web-three/scripts/fetch-meadow-kit.sh",
            meadow.display()
        ),
    }
    kits
}

/// The meadow kit when grass is drawn at all; a kit that cannot be read draws no grass, with a
/// warning.
pub fn meadow(kits: &Kits, grass: Option<MeadowQuality>) -> Option<MeadowKit> {
    grass?;
    let kit = kits.get(MEADOW)?;
    MeadowKit::read(kit)
        .inspect_err(|error| {
            eprintln!("meadow: no grass ({error}); run apps/web-three/scripts/fetch-meadow-kit.sh")
        })
        .ok()
}

/// Draws `layers` of `kits` in `chunks` at `profile`'s levels of detail, and says what could
/// not be read.
pub fn load(chunks: &mut ChunkScene, kits: &Kits, layers: &[KitLayer], profile: QualityProfile) {
    for failed in chunks.load_kits(
        kits,
        layers,
        worldgen_forest::lod_scale(profile.name()),
        worldgen_outpost::Tier::of_quality(profile.name()),
    ) {
        eprintln!("kits: {failed}");
    }
}
