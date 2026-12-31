//! The page's WebGL 2 lane (#193, render-engine#551): [`MirroredWorld`] is the page's
//! [`Composition`] on a mirrored render-engine `World`, the same calls as the WebGPU lane's
//! `WorldRenderer`. Each frame it hands three-lighting's `WorldMirror` what changed
//! (`render_engine_web::mirror::frame`: the world's changes, the frame's `Scene` and the scene's
//! `ViewSettings`), which `WorldMirror.prepare` sets on `Lighting`. It needs no window, so the
//! page runs it in a worker (`composition.worker.ts`): kits are read and transcoded, chunks built
//! and the mirror's changes made off the main thread.

use render_engine::quality::{QualityProfile, ResolvedQuality};
use wasm_bindgen::prelude::*;
use worldgen_light::SceneLight;

use crate::{
    compose::{Composition, view},
    scene::{ChunkScene, NormalMap, Payload, View, frame_scene},
};

/// `performance.now()` on the page or in a worker (render-engine-web's `now` reads the window's).
fn now() -> f64 {
    js_sys::Reflect::get(&js_sys::global(), &"performance".into())
        .ok()
        .and_then(|performance| performance.dyn_into::<web_sys::Performance>().ok())
        .map_or(0.0, |performance| performance.now())
}

fn js_error(error: impl std::fmt::Display) -> JsValue {
    js_sys::Error::new(&error.to_string()).into()
}

/// The page's world, mirrored for three-lighting on WebGL 2.
#[wasm_bindgen]
pub struct MirroredWorld {
    composition: Composition,
    scene: ChunkScene,
    /// The quality profile resolved against three-lighting's `webgl2Capabilities` (render-engine
    /// resolves it in Rust for both lanes).
    capabilities: render_engine::quality::Capabilities,
    quality: ResolvedQuality,
    view: View,
    frames: u64,
    /// The last frame's milliseconds in the composition's updates and in `mirror_frame`.
    update_ms: f64,
    changes_ms: f64,
    max_changes_ms: f64,
    /// The last frame's changes (`MirrorWork`), for the report.
    work: serde_json::Value,
}

#[wasm_bindgen]
impl MirroredWorld {
    /// An empty world under the high profile resolved against `capabilities` (three-lighting's
    /// `webgl2Capabilities(gl)`), whose forests, rocks and buildings take `lod_profile`'s levels
    /// of detail (`low`, `medium` or `high`), its instances batched per `cell` metres
    /// (`World::set_mirror_cell`; infinite: by mesh and material alone), the kits' KTX2 maps
    /// transcoded to `encoding` (`rgba8`, or `bc7` where the context has
    /// `EXT_texture_compression_bptc`).
    #[wasm_bindgen(constructor)]
    pub fn new(
        capabilities: JsValue,
        lod_profile: &str,
        cell: f32,
        encoding: &str,
    ) -> Result<MirroredWorld, JsValue> {
        crate::panic_to_console();
        let lod_profile = QualityProfile::from_name(lod_profile)
            .ok_or_else(|| js_error(format!("unknown quality profile {lod_profile}")))?;
        let capabilities = render_engine_web::mirror::capabilities(&capabilities);
        let profile = QualityProfile::High;
        let mut composition = Composition::new(profile, lod_profile, now);
        let encoding = render_engine_kits::texture::Encoding::from_name(encoding)
            .ok_or_else(|| js_error(format!("unknown texture encoding {encoding}")))?;
        let mut scene = ChunkScene::mirrored();
        scene.world_mut().set_mirror_cell(cell);
        scene.set_kit_encoding(encoding);
        composition.fill(&mut scene);
        Ok(Self {
            composition,
            scene,
            quality: profile.resolve(&capabilities),
            capabilities,
            view: view([0.0, 40.0, 0.0], [0.0, 0.0, -1.0], 72f32.to_radians(), 0.1),
            frames: 0,
            update_ms: 0.0,
            changes_ms: 0.0,
            max_changes_ms: 0.0,
            work: serde_json::Value::Null,
        })
    }

    /// Shows `payload` under `id`, replacing what `id` showed.
    #[wasm_bindgen(js_name = addChunk)]
    pub fn add_chunk(&mut self, id: u32, payload: Payload) {
        self.composition
            .add_chunk(id, payload.into_inner(), Some(&mut self.scene));
    }

    /// Stops showing a chunk and drops its meshes and instances.
    #[wasm_bindgen(js_name = removeChunk)]
    pub fn remove_chunk(&mut self, id: u32) -> bool {
        self.composition.remove_chunk(id, Some(&mut self.scene))
    }

    /// Draws part `index` of the far terrain (#150, #152) over its normal map and frame (#158;
    /// empty bytes for none); empty `indices` draw nothing there.
    #[wasm_bindgen(js_name = setFarPart)]
    pub fn set_far_part(
        &mut self,
        index: u32,
        positions: &[f32],
        normals: &[f32],
        colors: &[f32],
        indices: Vec<u32>,
        quantum: f32,
        normal_map: &[u8],
        normal_map_frame: &[f32],
    ) -> f64 {
        self.composition.set_far_part(
            index as usize,
            (positions, normals, colors, indices),
            quantum,
            NormalMap::from_frame(normal_map_frame, normal_map.to_vec()),
            Some(&mut self.scene),
        )
    }

    /// Draws no far terrain.
    #[wasm_bindgen(js_name = clearFarTerrain)]
    pub fn clear_far_terrain(&mut self) -> f64 {
        self.composition.clear_far(Some(&mut self.scene));
        0.0
    }

    /// The kit releases the scene reads ([`Composition::kit_releases`]).
    #[wasm_bindgen(js_name = kitReleases)]
    pub fn kit_releases(&mut self, forest: bool, rocks: bool, ground: bool) -> Vec<String> {
        self.composition.kit_releases(forest, rocks, ground)
    }

    /// The kit-relative files of `release` to fetch next ([`Composition::kit_needs`]).
    #[wasm_bindgen(js_name = kitNeeds)]
    pub fn kit_needs(&mut self, release: &str) -> Vec<String> {
        self.composition.kit_needs(release, Some(&mut self.scene)).0
    }

    /// The releases of the plants the chunks grow that are not drawn yet
    /// ([`Composition::plant_releases`]).
    #[wasm_bindgen(js_name = plantReleases)]
    pub fn plant_releases(&self) -> Vec<String> {
        self.composition.plant_releases()
    }

    /// A file of `release` the page fetched.
    #[wasm_bindgen(js_name = addKitFile)]
    pub fn add_kit_file(&mut self, release: &str, path: &str, bytes: Vec<u8>) {
        self.composition.add_kit_file(release, path, bytes);
    }

    /// A file of `release` the page could not fetch.
    #[wasm_bindgen(js_name = kitFileMissing)]
    pub fn kit_file_missing(&mut self, release: &str, path: &str) {
        self.composition.kit_file_missing(release, path);
    }

    /// Whether the trees and shrubs are drawn from their kits (#155).
    #[wasm_bindgen(js_name = hasForest)]
    pub fn has_forest(&self) -> bool {
        self.composition.has_forest(Some(&self.scene))
    }

    /// The kits that could not be read, each naming its fetch script ([`Composition::kit_errors`]).
    #[wasm_bindgen(js_name = kitErrors)]
    pub fn kit_errors(&self) -> Vec<String> {
        self.composition.kit_errors()
    }

    /// The plants' fit the forests' kits declare (#205), for the page's generation worker:
    /// `undefined` until it is known ([`Composition::plant_fit`]).
    #[wasm_bindgen(js_name = plantFit)]
    pub fn plant_fit(&mut self) -> Option<Vec<f32>> {
        self.composition.plant_fit()
    }

    /// The scenery kits' collision meshes as JSON ([`Composition::scenery_collisions`]).
    #[wasm_bindgen(js_name = sceneryCollisions)]
    pub fn scenery_collisions(&self) -> String {
        self.composition.scenery_collisions()
    }

    /// Draws the meadow kit at `quality` and the grass field at `field` (#156), each `low`,
    /// `medium`, `high` or `off`.
    #[wasm_bindgen(js_name = setMeadow)]
    pub fn set_meadow(&mut self, quality: &str, field: &str) -> Result<(), JsValue> {
        self.composition
            .set_meadow(quality, field, Some(&mut self.scene))
            .map_err(js_error)
    }

    /// The frame's outdoor light (#128): `worldgen_light::SceneLight` as JSON.
    #[wasm_bindgen(js_name = setLighting)]
    pub fn set_lighting(&mut self, json: &str) -> Result<(), JsValue> {
        let light: SceneLight = serde_json::from_str(json)
            .map_err(|error| js_error(format!("bad scene light: {error}")))?;
        self.composition.light = light;
        Ok(())
    }

    /// render-engine's quality profile: `low`, `medium` or `high`, resolved against the
    /// context's capabilities. The levels of detail keep the lane's profile.
    #[wasm_bindgen(js_name = setQuality)]
    pub fn set_quality(&mut self, name: &str) -> Result<(), JsValue> {
        let profile = QualityProfile::from_name(name)
            .ok_or_else(|| js_error(format!("unknown quality profile {name}")))?;
        self.composition.profile = profile;
        self.quality = profile.resolve(&self.capabilities);
        Ok(())
    }

    /// Bytes every chunk and far part so far handed to the `World`.
    #[wasm_bindgen(js_name = uploadBytes)]
    pub fn upload_bytes(&self) -> f64 {
        self.composition.stats.upload_bytes as f64
    }

    /// The frame from the page's camera (metres, radians) at `time` (s): the composition's
    /// updates for that view (meadow patches, levels of detail), then `{ commands, data, work }`
    /// for `WorldMirror.apply`: the world's changes since the last frame, the scene's
    /// environment, the frame's `Scene` and, when they changed, its view settings.
    /// `bodies` move through the grass field (#254): packed
    /// `worldgen_scene::trample::BODY_FLOATS` floats each, the player's Rapier capsule.
    /// `walkers` are the people walking: packed `worldgen_scene::figure::WALKER_FLOATS` floats
    /// each.
    #[allow(clippy::too_many_arguments)]
    pub fn frame(
        &mut self,
        eye_x: f32,
        eye_y: f32,
        eye_z: f32,
        forward_x: f32,
        forward_y: f32,
        forward_z: f32,
        fov_y: f32,
        near: f32,
        time: f32,
        bodies: &[f32],
        walkers: &[f32],
    ) -> js_sys::Object {
        let started = now();
        self.composition.set_bodies(bodies);
        self.composition.set_walkers(walkers);
        self.view = view(
            [eye_x, eye_y, eye_z],
            [forward_x, forward_y, forward_z],
            fov_y,
            near,
        );
        self.composition.update(&mut self.scene, &self.view, time);
        let updated = now();
        let light = &self.composition.light;
        let mut scene = frame_scene(self.view, light, time, &self.quality);
        // Bridge: three-lighting draws no view from inside water (`underwaterSupport`).
        if let Some(volume) = self.scene.water_volume(self.view.eye) {
            worldgen_scene::water::murk(&mut scene, &volume, light.horizontal_illuminance);
        }
        let settings = self.scene.view_settings(&self.quality, true);
        let changes = self.scene.world_mut().mirror_frame(&scene, &settings, &[]);
        let frame = render_engine_web::mirror::to_js(&changes);
        let done = now();
        let w = &changes.work;
        self.work = serde_json::json!({
            "meshBytes": w.mesh_bytes,
            "textureBytes": w.texture_bytes,
            "grassBytes": w.grass_bytes,
            "rows": w.rows,
            "batchesCreated": w.batches_created,
            "commandBytes": w.command_bytes,
            "dataBytes": w.data_bytes,
        });
        self.frames += 1;
        self.update_ms = updated - started;
        self.changes_ms = done - updated;
        self.max_changes_ms = self.max_changes_ms.max(self.changes_ms);
        frame
    }

    /// The composition's counters as JSON, for the diagnostics overlay and the evidence scripts.
    pub fn report(&self) -> String {
        let composition = &self.composition;
        let mut report = composition.stats_report(Some(&self.scene));
        let mut scene = composition.scene_report(&self.scene);
        scene["quality"] = self.quality.profile.name().into();
        scene["lodQuality"] = composition.lod_profile.name().into();
        scene["degradations"] = self
            .quality
            .degradations
            .iter()
            .map(|d| format!("{d:?}"))
            .collect::<Vec<_>>()
            .into();
        scene["light"] = serde_json::json!({
            "preset": composition.light.preset.name(),
            "hour": composition.light.hour,
            "ev100": composition.light.ev100,
            "atmosphere": composition.light.sky.is_some() && self.quality.capabilities.sky,
            // render-engine's ambient occlusion and bloom (worldgen_light::render::Post).
            "missingPost": ["no ambient occlusion (WebGL 2)", "no bloom (WebGL 2)"],
        });
        report["scene"] = scene;
        report["mirror"] = serde_json::json!({
            "frames": self.frames,
            "updateMs": self.update_ms,
            "changesMs": self.changes_ms,
            "maxChangesMs": self.max_changes_ms,
            "batches": self.scene.world().mirror_batches(),
            "work": self.work,
        });
        report.to_string()
    }
}
