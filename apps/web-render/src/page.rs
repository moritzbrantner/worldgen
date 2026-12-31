//! The page's WebGPU lane: [`WorldRenderer`] runs render-engine-web's frame
//! loop on the page's canvas around the page's [`Composition`].
//!
//! The page owns the camera, the light, the chunk lifecycle and when frames
//! happen; the composition keeps a CPU copy of every shown chunk so a lost
//! device can be rebuilt (render-engine-web creates the new device and calls
//! [`App::init`] again). The WebGL 2 lane draws the same composition through
//! a mirrored `World` (`mirror.rs`).

use glam::Vec3;
use render_engine::{
    quality::{QualityProfile, ResolvedQuality},
    renderer::{EncodeWork, PrepareWork, ViewSettings, Viewport, Warmup},
    wgpu,
};
use render_engine_web::{App, DeviceLost, Error, FrameInfo, Gpu, Options, Running, now, timing};
use wasm_bindgen::prelude::*;

use crate::{
    compose::{Composition, view},
    scene::{ChunkScene, NormalMap, Payload, View, frame_scene},
};
use worldgen_light::{AntiAliasing, SceneLight};

/// What [`WorldRenderer::frame`] reports.
#[wasm_bindgen]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LaneState {
    Drawing = 1,
    /// The device is lost and the next one is being created.
    Recovering = 2,
    /// No further device could be created: the page must fall back.
    Failed = 3,
}

/// Counters of the frames so far.
#[derive(Default)]
struct Stats {
    frames: u64,
    compose_ms: f64,
    prepare_ms: f64,
    encode_ms: f64,
    prepared: PrepareWork,
    encoded: EncodeWork,
}

struct Page {
    composition: Composition,
    view: View,
    time: f32,
    /// How edges are smoothed (#172): temporal anti-aliasing unless the page
    /// asks for 4× MSAA.
    anti_aliasing: AntiAliasing,
    /// Where the last frame drew from: a jump from there is a camera cut.
    drawn_eye: Option<Vec3>,
    stats: Stats,
    lost: Option<String>,
    failed: Option<String>,
    /// The adapter, device features and capabilities, as JSON.
    device: serde_json::Value,
}

struct State {
    scene: ChunkScene,
    viewport: Viewport,
    quality: ResolvedQuality,
    /// The view settings on the viewport (#193): the scene's, set when they change.
    view: Option<ViewSettings>,
    /// The post effects of the outdoor light the device cannot run.
    missing_post: Vec<String>,
}

impl App for Page {
    type State = State;

    fn init(&mut self, gpu: &Gpu, (width, height): (u32, u32)) -> State {
        // Material pipelines compile in the background (#157): a draw whose
        // variant is not ready is skipped, not stalled on.
        gpu.renderer.set_async_pipelines(true);
        let quality = self
            .composition
            .profile
            .resolve(&gpu.renderer.capabilities());
        let mut viewport = Viewport::new(&gpu.renderer, width.max(1), height.max(1));
        crate::scene::apply_water_reflections(&gpu.renderer, &mut viewport, &quality);
        let missing_post = worldgen_light::render::apply_post(
            &gpu.renderer,
            &mut viewport,
            &quality,
            self.anti_aliasing,
        );
        let mut state = State {
            scene: ChunkScene::new(&gpu.renderer),
            viewport,
            quality,
            view: None,
            missing_post,
        };
        // The layers whose kits are here, the meadow, the far terrain and the chunks, again on
        // a new device.
        self.composition.fill(&mut state.scene);
        apply_view(&mut state);
        warm_up(gpu, &state, &self.composition.light);
        state
    }

    fn frame(
        &mut self,
        state: &mut State,
        gpu: &Gpu,
        target: &wgpu::TextureView,
        info: &FrameInfo,
    ) {
        if info.resized {
            state
                .viewport
                .resize(&gpu.renderer, info.width.max(1), info.height.max(1));
        }
        // A jump to another spot (a route's still, a review view) is a camera
        // cut: temporal anti-aliasing's history starts over (#172).
        if self.drawn_eye.is_some_and(|eye| {
            eye.distance(self.view.eye) > worldgen_light::render::CAMERA_CUT_METRES
        }) {
            state.viewport.reset_temporal_history();
        }
        self.drawn_eye = Some(self.view.eye);
        let scene = frame_scene(
            self.view,
            &self.composition.light,
            self.time,
            &state.quality,
        );
        let started = now();
        self.composition
            .update(&mut state.scene, &self.view, self.time);
        apply_view(state);
        state
            .viewport
            .set_water_volume(state.scene.water_volume(self.view.eye));
        let composed = now();
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        state.scene.record_particles(&mut encoder);
        gpu.renderer
            .prepare(&mut state.viewport, state.scene.world(), &scene, &[]);
        let prepared = now();
        let encoded = gpu.renderer.encode(
            &mut encoder,
            &state.viewport,
            state.scene.world(),
            target,
            None,
        );
        gpu.queue.submit([encoder.finish()]);
        self.stats.frames += 1;
        self.stats.compose_ms = composed - started;
        self.stats.prepare_ms = prepared - started;
        self.stats.encode_ms = now() - prepared;
        self.stats.prepared = state.viewport.work();
        self.stats.encoded = encoded;
    }

    fn device_lost(&mut self, lost: &DeviceLost) {
        self.lost = Some(format!("{:?}: {}", lost.reason, lost.message));
    }

    fn ready(&mut self, gpu: &Gpu, generation: u32) {
        self.lost = None;
        let info = gpu.adapter.get_info();
        let features = gpu.device.features();
        let capabilities = gpu.renderer.capabilities();
        self.device = serde_json::json!({
            "generation": generation,
            "adapter": info.name,
            "vendor": info.vendor,
            "deviceType": format!("{:?}", info.device_type),
            "backend": format!("{:?}", info.backend),
            "driver": info.driver,
            "driverInfo": info.driver_info,
            "colorFormat": format!("{:?}", gpu.color_format),
            "features": {
                "timestampQuery": features.contains(wgpu::Features::TIMESTAMP_QUERY),
                "depthClipControl": features.contains(wgpu::Features::DEPTH_CLIP_CONTROL),
                "dualSourceBlending": features.contains(wgpu::Features::DUAL_SOURCE_BLENDING),
                "float32Filterable": features.contains(wgpu::Features::FLOAT32_FILTERABLE),
                "indirectFirstInstance": features.contains(wgpu::Features::INDIRECT_FIRST_INSTANCE),
            },
            "capabilities": format!("{capabilities:?}"),
            "startupMs": {
                "adapter": gpu.startup.adapter_ms,
                "device": gpu.startup.device_ms,
                "renderer": gpu.startup.renderer_ms,
            },
        });
    }

    fn failed(&mut self, error: &Error) {
        self.failed = Some(error.to_string());
    }
}

/// The scene's view settings on the viewport (#193: the grass field, the breeze, the profile's
/// water effects and the debanding, as the WebGL 2 lane's frames carry them), when they changed.
fn apply_view(state: &mut State) {
    let view = state.scene.view_settings(&state.quality, true);
    if state.view.as_ref() != Some(&view) {
        state.viewport.set_view_settings(&view);
        state.view = Some(view);
    }
}

/// Starts compiling every pipeline the scene will draw (#157): its materials,
/// the water, the dressed ground, rocks and trunks before their maps arrive,
/// and the sky. With async pipelines the material variants compile in the
/// background; [`WorldRenderer::pipelines_compiling`] counts them. Variants
/// already compiled cost nothing, so a kit, light or quality change calls it
/// again.
fn warm_up(gpu: &Gpu, state: &State, light: &SceneLight) {
    let warmup = Warmup {
        sky: light.sky.is_some() && state.quality.capabilities.sky,
        ..state.scene.warmup()
    };
    gpu.renderer.warm_up(&state.viewport, &warmup);
}

fn js_error(error: impl std::fmt::Display) -> JsValue {
    js_sys::Error::new(&error.to_string()).into()
}

/// The page's world on one canvas.
#[wasm_bindgen]
pub struct WorldRenderer {
    running: Running<Page>,
}

#[wasm_bindgen]
impl WorldRenderer {
    /// Creates the WebGPU device on `canvas` and starts the frame loop,
    /// drawing an empty world. Rejects when the browser has no usable
    /// adapter, device or canvas surface, so the page's backend selection
    /// falls through to WebGL 2.
    pub async fn start(canvas: web_sys::HtmlCanvasElement) -> Result<WorldRenderer, JsValue> {
        crate::panic_to_console();
        let page = Page {
            composition: Composition::new(QualityProfile::High, QualityProfile::High, now),
            view: crate::compose::view([0.0, 40.0, 0.0], [0.0, 0.0, -1.0], 72f32.to_radians(), 0.1),
            time: 0.0,
            anti_aliasing: AntiAliasing::default(),
            drawn_eye: None,
            stats: Stats::default(),
            lost: None,
            failed: None,
            device: serde_json::Value::Null,
        };
        let mut options = Options::default();
        options.optional_features |= wgpu::Features::TEXTURE_COMPRESSION_BC;
        let running = render_engine_web::start(canvas, options, page)
            .await
            .map_err(JsValue::from)?;
        Ok(Self { running })
    }

    /// Shows `payload` under `id`, replacing what `id` showed (uploaded at once, or with the
    /// next device after a loss).
    #[wasm_bindgen(js_name = addChunk)]
    pub fn add_chunk(&self, id: u32, payload: Payload) {
        self.running.with(|page, live| {
            page.composition.add_chunk(
                id,
                payload.into_inner(),
                live.map(|(_, state)| &mut state.scene),
            );
        });
    }

    /// Draws part `index` of the simplified far terrain beyond the shown
    /// chunks (#150, #152) from `worldgen-wasm`'s `FarTerrainBuilder` arrays,
    /// in compact vertices on a grid of `quantum` metres, replacing what that
    /// part drew, over its normal map and frame (#158; empty bytes for none);
    /// empty `indices` draw nothing there. Returns the main thread's milliseconds.
    #[wasm_bindgen(js_name = setFarPart)]
    pub fn set_far_part(
        &self,
        index: u32,
        positions: &[f32],
        normals: &[f32],
        colors: &[f32],
        indices: Vec<u32>,
        quantum: f32,
        normal_map: &[u8],
        normal_map_frame: &[f32],
    ) -> f64 {
        self.running.with(|page, live| {
            page.composition.set_far_part(
                index as usize,
                (positions, normals, colors, indices),
                quantum,
                NormalMap::from_frame(normal_map_frame, normal_map.to_vec()),
                live.map(|(_, state)| &mut state.scene),
            )
        })
    }

    /// Draws no far terrain. Returns the main thread's milliseconds.
    #[wasm_bindgen(js_name = clearFarTerrain)]
    pub fn clear_far_terrain(&self) -> f64 {
        let entered = now();
        self.running.with(|page, live| {
            page.composition
                .clear_far(live.map(|(_, state)| &mut state.scene));
        });
        now() - entered
    }

    /// Stops showing a chunk and drops its meshes and instances.
    #[wasm_bindgen(js_name = removeChunk)]
    pub fn remove_chunk(&self, id: u32) -> bool {
        self.running.with(|page, live| {
            page.composition
                .remove_chunk(id, live.map(|(_, state)| &mut state.scene))
        })
    }

    /// The kit releases the scene reads ([`Composition::kit_releases`]).
    #[wasm_bindgen(js_name = kitReleases)]
    pub fn kit_releases(&self, forest: bool, rocks: bool, ground: bool) -> Vec<String> {
        self.running
            .with(|page, _| page.composition.kit_releases(forest, rocks, ground))
    }

    /// The kit-relative files of `release` to fetch next ([`Composition::kit_needs`]); none
    /// once it is whole, when the layers that read it are drawn as soon as all their kits are
    /// here (their pipelines warmed up).
    #[wasm_bindgen(js_name = kitNeeds)]
    pub fn kit_needs(&self, release: &str) -> Vec<String> {
        self.running.with(|page, live| match live {
            Some((gpu, state)) => {
                let (needs, drew) = page.composition.kit_needs(release, Some(&mut state.scene));
                if drew {
                    warm_up(gpu, state, &page.composition.light);
                }
                needs
            }
            None => page.composition.kit_needs(release, None).0,
        })
    }

    /// The releases of the plants the chunks grow that are not drawn yet
    /// ([`Composition::plant_releases`]).
    #[wasm_bindgen(js_name = plantReleases)]
    pub fn plant_releases(&self) -> Vec<String> {
        self.running
            .with(|page, _| page.composition.plant_releases())
    }

    /// Whether the trees and shrubs are drawn from their kits (#155): the page then tints the
    /// ground under them with their litter.
    #[wasm_bindgen(js_name = hasForest)]
    pub fn has_forest(&self) -> bool {
        self.running.with(|page, live| {
            page.composition
                .has_forest(live.map(|(_, state)| &state.scene))
        })
    }

    /// The kits that could not be read, each naming its fetch script (#194,
    /// `Composition::kit_errors`).
    #[wasm_bindgen(js_name = kitErrors)]
    pub fn kit_errors(&self) -> Vec<String> {
        self.running.with(|page, _| page.composition.kit_errors())
    }

    /// The plants' fit the forests' kits declare (#205), for the page's generation worker:
    /// `undefined` until it is known ([`Composition::plant_fit`]).
    #[wasm_bindgen(js_name = plantFit)]
    pub fn plant_fit(&self) -> Option<Vec<f32>> {
        self.running.with(|page, _| page.composition.plant_fit())
    }

    /// A file of `release` the page fetched.
    #[wasm_bindgen(js_name = addKitFile)]
    pub fn add_kit_file(&self, release: &str, path: &str, bytes: Vec<u8>) {
        self.running
            .with(|page, _| page.composition.add_kit_file(release, path, bytes));
    }

    /// What `release`'s KTX2 maps are transcoded to on this device, for `transcodeKitMap` in a
    /// worker; `undefined` while there is no device.
    #[wasm_bindgen(js_name = kitEncoding)]
    pub fn kit_encoding(&self, release: &str) -> Option<String> {
        self.running.with(|_, live| {
            let (_, state) = live?;
            let encoding = worldgen_scene::kits::map_encoding(release, state.scene.kit_encoding());
            Some(encoding.name().to_owned())
        })
    }

    /// The map `path` of `release` as `transcodeKitMap` made it, beside its file
    /// (`addKitFile`): the main thread then does not transcode it.
    #[wasm_bindgen(js_name = addKitMap)]
    pub fn add_kit_map(
        &self,
        release: &str,
        path: &str,
        encoding: &str,
        width: u32,
        height: u32,
        levels: &[u8],
    ) -> Result<(), JsValue> {
        let map = crate::maps::decoded(encoding, width, height, levels)?;
        self.running
            .with(|page, _| page.composition.add_kit_map(release, path, map));
        Ok(())
    }

    /// A file of `release` the page could not fetch: without its manifest the kit is not
    /// there, and its layers draw without it.
    #[wasm_bindgen(js_name = kitFileMissing)]
    pub fn kit_file_missing(&self, release: &str, path: &str) {
        self.running
            .with(|page, _| page.composition.kit_file_missing(release, path));
    }

    /// The scenery kits' collision meshes as JSON ([`Composition::scenery_collisions`]).
    #[wasm_bindgen(js_name = sceneryCollisions)]
    pub fn scenery_collisions(&self) -> String {
        self.running
            .with(|page, _| page.composition.scenery_collisions())
    }

    /// Draws the meadow kit at `quality` and its grass as render-engine's grass field at
    /// `field` (#156), each `low`, `medium`, `high` or `off`; with the field on, the kit keeps
    /// only its flowers. The page tints the terrain it hands over under the grass.
    #[wasm_bindgen(js_name = setMeadow)]
    pub fn set_meadow(&self, quality: &str, field: &str) -> Result<(), JsValue> {
        self.running.with(|page, live| {
            match live {
                Some((gpu, state)) => {
                    let result =
                        page.composition
                            .set_meadow(quality, field, Some(&mut state.scene));
                    apply_view(state);
                    warm_up(gpu, state, &page.composition.light);
                    result
                }
                None => page.composition.set_meadow(quality, field, None),
            }
            .map_err(js_error)
        })
    }

    /// The frame's outdoor light (#128): `worldgen_light::SceneLight` as JSON,
    /// the values the WebGL 2 lane takes too (`worldgen-wasm`'s `scene_light`).
    #[wasm_bindgen(js_name = setLighting)]
    pub fn set_lighting(&self, json: &str) -> Result<(), JsValue> {
        let light: SceneLight = serde_json::from_str(json)
            .map_err(|error| js_error(format!("bad scene light: {error}")))?;
        self.running.with(|page, live| {
            page.composition.light = light;
            if let Some((gpu, state)) = live {
                warm_up(gpu, state, &page.composition.light);
            }
        });
        Ok(())
    }

    /// How the lane smooths edges (#172): `taa` (render-engine's temporal
    /// anti-aliasing, the default) or `msaa` (4×).
    #[wasm_bindgen(js_name = setAntiAliasing)]
    pub fn set_anti_aliasing(&self, name: &str) -> Result<(), JsValue> {
        let anti_aliasing = AntiAliasing::from_name(name)
            .ok_or_else(|| js_error(format!("unknown anti-aliasing {name}")))?;
        self.running.with(|page, live| {
            page.anti_aliasing = anti_aliasing;
            if let Some((gpu, state)) = live {
                state.missing_post = worldgen_light::render::apply_post(
                    &gpu.renderer,
                    &mut state.viewport,
                    &state.quality,
                    anti_aliasing,
                );
                // `apply_post` sets the debanding too: the view settings again.
                state.view = None;
                apply_view(state);
            }
        });
        Ok(())
    }

    /// render-engine's quality profile: `low`, `medium` or `high`; the levels of detail follow.
    #[wasm_bindgen(js_name = setQuality)]
    pub fn set_quality(&self, name: &str) -> Result<(), JsValue> {
        let profile = QualityProfile::from_name(name)
            .ok_or_else(|| js_error(format!("unknown quality profile {name}")))?;
        self.running.with(|page, live| {
            page.composition.profile = profile;
            page.composition.lod_profile = profile;
            if let Some((gpu, state)) = live {
                state.quality = profile.resolve(&gpu.renderer.capabilities());
                state.scene.building_tier = worldgen_outpost::Tier::of_quality(profile.name());
                state
                    .scene
                    .set_forest_lod_scale(worldgen_forest::lod_scale(profile.name()));
                crate::scene::apply_water_reflections(
                    &gpu.renderer,
                    &mut state.viewport,
                    &state.quality,
                );
                state.missing_post = worldgen_light::render::apply_post(
                    &gpu.renderer,
                    &mut state.viewport,
                    &state.quality,
                    page.anti_aliasing,
                );
                state.view = None;
                apply_view(state);
                warm_up(gpu, state, &page.composition.light);
            }
        });
        Ok(())
    }

    /// Material pipelines still compiling in the background (#157); their
    /// draws are skipped until they are ready. The river route waits for 0
    /// before it flies.
    #[wasm_bindgen(js_name = pipelinesCompiling)]
    pub fn pipelines_compiling(&self) -> u32 {
        self.running
            .with(|_, live| live.map_or(0, |(gpu, _)| gpu.renderer.pipelines_compiling() as u32))
    }

    /// The next frame's camera (metres, radians), presentation time (s) and the bodies moving
    /// through the grass field (#254): packed `worldgen_scene::trample::BODY_FLOATS` floats each,
    /// the player's Rapier capsule. `walkers` are the people walking: packed
    /// `worldgen_scene::figure::WALKER_FLOATS` floats each.
    #[allow(clippy::too_many_arguments)]
    pub fn frame(
        &self,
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
    ) -> LaneState {
        self.running.with(|page, _| {
            page.composition.set_bodies(bodies);
            page.composition.set_walkers(walkers);
            page.view = view(
                [eye_x, eye_y, eye_z],
                [forward_x, forward_y, forward_z],
                fov_y,
                near,
            );
            page.time = time;
            if page.failed.is_some() {
                LaneState::Failed
            } else if page.lost.is_some() {
                LaneState::Recovering
            } else {
                LaneState::Drawing
            }
        })
    }

    /// Draws and presents a frame now, outside the animation frame, so a
    /// capture can read the canvas in the same task.
    #[wasm_bindgen(js_name = renderNow)]
    pub fn render_now(&self) -> bool {
        self.running.render_now()
    }

    /// The last frame's CPU milliseconds in render-engine: `prepare`, then
    /// `encode` with the submit. Cheap enough to read every frame.
    #[wasm_bindgen(js_name = frameCpuMs)]
    pub fn frame_cpu_ms(&self) -> f64 {
        self.running
            .with(|page, _| page.stats.prepare_ms + page.stats.encode_ms)
    }

    /// Bytes every chunk upload so far wrote to the GPU.
    #[wasm_bindgen(js_name = uploadBytes)]
    pub fn upload_bytes(&self) -> f64 {
        self.running
            .with(|page, _| page.composition.stats.upload_bytes as f64)
    }

    /// The last frame's drawn work: `[draws, main triangles, shadow
    /// triangles, drawn instances, composition ms, GPU preparation ms, encode and submit ms,
    /// instance writes to the queue, total upload bytes, draws left out while their pipelines
    /// compile]`. Cheap enough to read every frame.
    #[wasm_bindgen(js_name = frameWork)]
    pub fn frame_work(&self) -> Vec<f64> {
        self.running.with(|page, _| {
            let stats = &page.stats;
            vec![
                f64::from(stats.encoded.draws),
                stats.prepared.cpu_triangles as f64,
                stats.prepared.cpu_shadow_triangles as f64,
                f64::from(stats.prepared.instances),
                stats.compose_ms,
                stats.prepare_ms - stats.compose_ms,
                stats.encode_ms,
                f64::from(stats.prepared.instance_uploads),
                stats.prepared.upload_bytes as f64,
                f64::from(stats.encoded.compiling),
            ]
        })
    }

    /// The lane's counters and device as JSON, for the diagnostics overlay
    /// and the evidence scripts; never a frame's hot path.
    pub fn report(&self) -> String {
        self.running.with(|page, live| {
            let (gpu_errors, last_gpu_error) = live
                .as_ref()
                .map_or((0, None), |(gpu, _)| gpu.errors());
            let composition = &page.composition;
            let mut report = composition.stats_report(live.as_ref().map(|(_, state)| &state.scene));
            // The grass field (#156): the last frame's placement.
            if let Some((_, state)) = live.as_ref() {
                let work = state.viewport.grass_work();
                report["meadow"]["field"]["tilesInView"] = work.tiles.into();
                report["meadow"]["field"]["jobs"] = work.jobs.into();
                report["meadow"]["field"]["candidates"] = work.candidates.into();
            }
            let scene = live.map(|(_, state)| {
                let mut scene = composition.scene_report(&state.scene);
                scene["quality"] = state.quality.profile.name().into();
                scene["degradations"] = state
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
                    "atmosphere": composition.light.sky.is_some() && state.quality.capabilities.sky,
                    "post": format!("{:?}", worldgen_light::render::Post::of(state.quality.profile, page.anti_aliasing)),
                    "antiAliasing": page.anti_aliasing.name(),
                    "missingPost": state.missing_post,
                });
                scene
            });
            let stats = &page.stats;
            let extra = serde_json::json!({
                "generation": self.running.generation(),
                "frames": stats.frames,
                "prepareMs": stats.prepare_ms,
                "encodeMs": stats.encode_ms,
                "drawnInstances": stats.prepared.instances,
                "views": stats.prepared.views,
                "mainTriangles": stats.prepared.cpu_triangles,
                "shadowTriangles": stats.prepared.cpu_shadow_triangles,
                "draws": stats.encoded.draws,
                "passes": stats.encoded.passes,
                "scene": scene,
                "device": page.device,
                "gpuErrors": gpu_errors,
                "lastGpuError": last_gpu_error,
                "lost": page.lost,
                "failed": page.failed,
            });
            if let (Some(report), serde_json::Value::Object(extra)) = (report.as_object_mut(), extra) {
                report.extend(extra);
            }
            report.to_string()
        })
    }

    /// Times `frames` frames of the current view off screen with GPU
    /// timestamps where the device has them (render-engine-web's
    /// `timing::frame_times`): resolves to JSON medians in milliseconds.
    pub fn measure(&self, frames: u32, probe_grass: bool) -> js_sys::Promise {
        let running = self.running.clone();
        wasm_bindgen_futures::future_to_promise(async move {
            let (view, light, time) =
                running.with(|page, _| (page.view, page.composition.light, page.time));
            let (timed, grass_roots) = running
                .suspend(async |gpu: &Gpu, state: &mut State| {
                    let scene = frame_scene(view, &light, time, &state.quality);
                    let times = timing::frame_times(
                        gpu,
                        &mut state.viewport,
                        state.scene.world_mut(),
                        &scene,
                        &[],
                        frames,
                        None,
                    )
                    .await?;
                    // Optional 16 MB readback outside every timed interval.
                    let roots = if probe_grass {
                        gpu.renderer
                            .read_grass_blades(&state.viewport)
                            .await
                            .map(|blades| {
                                crate::coverage::grass_roots(view, state.viewport.size(), &blades)
                            })
                    } else {
                        None
                    };
                    Ok::<_, JsValue>((times, roots))
                })
                .await
                .ok_or_else(|| js_error("no live device"))??;
            Ok(JsValue::from_str(
                &serde_json::json!({
                    "frames": timed.frames,
                    "grassRoots": grass_roots,
                    "gpuMs": timed.gpu_ms,
                    "prepareMs": timed.prepare_ms,
                    "encodeMs": timed.encode_ms,
                    "submitMs": timed.submit_ms,
                    "wallMs": timed.wall_ms,
                    "draws": timed.encoded.draws,
                })
                .to_string(),
            ))
        })
    }

    /// Which device the loop is on: 1 for the first, one more after each loss.
    #[must_use]
    pub fn generation(&self) -> u32 {
        self.running.generation()
    }

    /// Loses the device as a GPU reset would, for the recovery smoke.
    #[wasm_bindgen(js_name = loseDevice)]
    pub fn lose_device(&self) {
        self.running.with(|_, live| {
            if let Some((gpu, _)) = live {
                gpu.destroy();
            }
        });
    }

    /// Stops the loop and releases the device.
    pub fn stop(&self) {
        self.running.stop();
    }
}
