//! A local Studio run on the generated ground. These are inspection instances only.
//! The kit and its placements live for the lifetime of the preview world.

use glam::{Mat4, Vec3};
use render_engine::world::{InstanceId, World};
use render_engine_kits::{
    Files, Kit, Loader, Model,
    lod::{LodView, Tier},
};
use worldgen_core::TerrainSurface;
use worldgen_forest::{LevelState, levels_at};

pub struct Preview {
    pub eye: Vec3,
    pub target: Vec3,
    pieces: Vec<Piece>,
}

struct Piece {
    key: String,
    levels: Vec<Model>,
    switches: Vec<f32>,
    center: Vec3,
    transform: Mat4,
    shown: Option<LevelState>,
    handles: Vec<InstanceId>,
}

impl Preview {
    /// Focus a repeatable camera sweep on the same centre and tier-filtered
    /// thresholds that drive the live preview.
    pub fn focus(&self, key: &str) -> Option<(Vec3, &[f32])> {
        self.pieces
            .iter()
            .find(|p| p.key == key)
            .map(|p| (p.center, p.switches.as_slice()))
    }

    /// Whether this piece is drawing two levels on the current frame.
    pub fn fading(&self, key: &str) -> bool {
        self.pieces
            .iter()
            .any(|p| p.key == key && p.shown.is_some_and(|s| s.step > 0))
    }

    /// All eligible models are resident. A stationary camera does no instance edits.
    pub fn update(&mut self, world: &mut World, eye: Vec3) -> u32 {
        let mut edits = 0;
        for piece in &mut self.pieces {
            let state = levels_at(
                &piece.switches,
                piece.levels.len(),
                eye.distance(piece.center),
            );
            if piece.shown == Some(state) {
                continue;
            }
            edits += crate::transition::show(world, &mut piece.handles, Some(state), |index| {
                piece.levels[index].instances(piece.transform)
            });
            piece.shown = Some(state);
        }
        edits
    }
}

/// Keep each source's placement fixed across levels. Low quality never reads LOD0
/// when the descriptor excludes it. Raw Studio runs still have one mesh per key.
pub fn preview<F: Files>(
    world: &mut World,
    surface: &TerrainSurface,
    kit: &Kit<F>,
    tier: Tier,
    fov_y: f32,
) -> Result<Preview, String> {
    let mut loader = Loader::default();
    let mut pieces = Vec::new();
    let mut width = 0.0;
    for key in kit.keys() {
        let mut switches = Vec::new();
        let mut levels = Vec::new();
        if let Some(chain) = kit.lod_chain(key) {
            for (index, end) in chain.switches(LodView {
                tier,
                fov_y,
                scale: 1.0,
            }) {
                let level = &chain.levels[index];
                let model = loader
                    .model(world, kit, key, &level.variant)
                    .map_err(|e| e.to_string())?;
                if level
                    .triangles
                    .is_some_and(|count| count as usize != model.triangles)
                {
                    return Err(format!(
                        "{key}/{} triangle count differs from descriptor",
                        level.variant
                    ));
                }
                levels.push(model);
                switches.push(end);
            }
            switches.pop();
        } else {
            for variant in kit.variants(key) {
                if !levels.is_empty() {
                    return Err(format!(
                        "{key} has multiple variants without a valid LOD chain"
                    ));
                }
                levels.push(
                    loader
                        .model(world, kit, key, variant)
                        .map_err(|e| e.to_string())?,
                );
            }
        }
        if levels.is_empty()
            || levels
                .iter()
                .any(|m| m.triangles == 0 || !m.min.is_finite() || !m.max.is_finite())
            || switches.iter().any(|s| !s.is_finite() || *s <= 0.)
            || switches.windows(2).any(|s| s[0] >= s[1])
        {
            return Err(format!("invalid Studio levels for {key}"));
        }
        width += levels[0].max.x - levels[0].min.x + 1.0;
        pieces.push(Piece {
            key: key.to_owned(),
            levels,
            switches,
            center: Vec3::ZERO,
            transform: Mat4::IDENTITY,
            shown: None,
            handles: vec![],
        });
    }
    if pieces.is_empty() {
        return Err("Studio run has no triangle meshes".into());
    }
    let mut left = -width * 0.5;
    let (mut bottom, mut top, mut depth) = (f32::MAX, f32::MIN, 0.0_f32);
    for piece in &mut pieces {
        let model = &piece.levels[0];
        let size = model.max - model.min;
        let x = left + (size.x + 1.0) * 0.5;
        let y = surface.height(x, 0.0);
        piece.center = Vec3::new(x, y + size.y * 0.5, 0.0);
        piece.transform = Mat4::from_translation(piece.center - (model.min + model.max) * 0.5);
        left += size.x + 1.0;
        bottom = bottom.min(y);
        top = top.max(y + size.y);
        depth = depth.max(size.z);
    }
    let target = Vec3::new(0.0, (top + bottom) * 0.5, 0.0);
    let distance = width.max(top - bottom) + depth * 0.5;
    let eye = target + Vec3::new(distance * 0.25, distance * 0.25, distance);
    let mut preview = Preview {
        target,
        eye,
        pieces,
    };
    preview.update(world, eye);
    Ok(preview)
}

#[cfg(test)]
mod tests {
    use super::*;
    use render_engine_kits::Dir;
    use std::collections::BTreeMap;
    use worldgen_core::WorldConfig;

    fn ground() -> TerrainSurface {
        TerrainSurface::new(WorldConfig::from_seed_text("green hills"))
    }

    #[test]
    fn empty_run_has_no_camera() {
        let kit = Kit::open(BTreeMap::from([(
            "manifest.json".to_owned(),
            br#"{"assets":[]}"#.to_vec(),
        )]))
        .unwrap();
        assert!(
            preview(
                &mut World::mirrored(),
                &ground(),
                &kit,
                Tier::High,
                60f32.to_radians()
            )
            .is_err()
        );
    }

    #[test]
    fn baked_hamlet_adds_each_material_part_once() {
        let Some(path) = std::env::var_os("WORLDGEN_STUDIO_HAMLET") else {
            eprintln!(
                "skipping local preview kit. Set WORLDGEN_STUDIO_HAMLET to a baked hamlet run"
            );
            return;
        };
        let kit = Kit::open(Dir(path.into())).unwrap();
        let mut parts = 0;
        for key in ["french-house", "mtree", "infinigen-boulder"] {
            let scene = kit.scene(key, "mesh").unwrap();
            assert!(scene.triangles() > 0);
            parts += scene.parts.len();
        }
        let mut world = World::mirrored();
        let frame = preview(&mut world, &ground(), &kit, Tier::High, 60f32.to_radians()).unwrap();
        assert_eq!(world.work().instance_edits, parts as u64);
        assert!(frame.eye.is_finite() && frame.eye.z > frame.target.z);
    }

    #[test]
    #[ignore = "requires WORLDGEN_STUDIO_LODS from the optimized Studio hamlet"]
    fn optimized_hamlet_switches_the_live_meshes() {
        let path = std::env::var_os("WORLDGEN_STUDIO_LODS").expect("set WORLDGEN_STUDIO_LODS");
        let kit = Kit::open(Dir(path.into())).unwrap();
        let mut world = World::mirrored();
        let mut frame =
            preview(&mut world, &ground(), &kit, Tier::High, 60f32.to_radians()).unwrap();
        assert_eq!(frame.pieces.len(), 3);
        for i in 0..frame.pieces.len() {
            let piece = &frame.pieces[i];
            assert_eq!(piece.levels.len(), 4);
            let center = piece.center;
            let transform = piece.transform;
            let switches = piece.switches.clone();
            for (index, distance) in [0., switches[0], switches[1], switches[2]]
                .into_iter()
                .enumerate()
            {
                let eye = center + Vec3::Z * distance;
                frame.update(&mut world, eye);
                let edits = world.work().instance_edits;
                frame.update(&mut world, eye);
                assert_eq!(edits, world.work().instance_edits);
                let piece = &frame.pieces[i];
                let model = &piece.levels[index];
                assert_eq!(piece.handles.len(), model.parts.len());
                for (&id, part) in piece.handles.iter().zip(&model.parts) {
                    let instance = world.instance(id);
                    assert_eq!(instance.mesh, part.mesh);
                    assert_eq!(instance.world_from_local, transform);
                    assert_eq!(instance.appearance.fade, 1.);
                }
                if index > 0 {
                    assert!(model.triangles * 2 <= piece.levels[index - 1].triangles);
                    let mid = distance * (1. - worldgen_forest::FADE_BAND / 2.);
                    frame.update(&mut world, center + Vec3::Z * mid);
                    let ids = &frame.pieces[i].handles;
                    let outgoing = world.instance(ids[0]).appearance.fade;
                    let incoming = world.instance(*ids.last().unwrap()).appearance.fade;
                    assert!(outgoing > 0. && incoming < 0.);
                    assert_eq!(outgoing - incoming, 1.);
                }
            }
        }
        let low = preview(
            &mut World::mirrored(),
            &ground(),
            &kit,
            Tier::Low,
            60f32.to_radians(),
        )
        .unwrap();
        for (high, low) in frame.pieces.iter().zip(low.pieces) {
            assert_eq!(low.levels.len(), 3);
            assert_eq!(low.levels[0].triangles, high.levels[1].triangles);
        }
    }
}
