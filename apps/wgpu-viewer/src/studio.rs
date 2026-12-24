//! A ProcGen Studio bake (`--studio`) framed on the generated ground, interactively and on a route.

use render_engine::quality::QualityProfile;
use worldgen_core::TerrainSurface;

use crate::{options::usage, scene};

pub fn preview(
    directory: &std::path::Path,
    surface: &TerrainSurface,
    chunks: &mut scene::ChunkScene,
    quality: QualityProfile,
) -> worldgen_scene::studio::Preview {
    use render_engine_kits::lod::Tier;
    let kit = render_engine_kits::Kit::open(render_engine_kits::Dir(directory.to_owned()))
        .unwrap_or_else(|e| {
            usage(&format!(
                "--studio needs a baked Geometry run directory: {e}"
            ))
        });
    let tier = match quality {
        QualityProfile::Low => Tier::Low,
        QualityProfile::Medium => Tier::Mid,
        QualityProfile::High => Tier::High,
    };
    worldgen_scene::studio::preview(
        chunks.world_mut(),
        surface,
        &kit,
        tier,
        scene::FOV_Y_DEGREES.to_radians(),
    )
    .unwrap_or_else(|e| usage(&format!("cannot display Studio run: {e}")))
}
