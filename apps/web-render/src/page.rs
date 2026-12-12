//! The page's WebGPU lane: [`WorldRenderer`] runs render-engine-web's frame
//! loop on the page's canvas around one [`ChunkScene`].
//!
//! The page owns the camera, the light, the chunk lifecycle and when frames
//! happen; this adapter keeps a CPU copy of every shown chunk so a lost
//! device can be rebuilt (render-engine-web creates the new device and calls
//! [`App::init`] again).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use glam::Vec3;
use render_engine::{
    mesh::MeshData,
    quality::{QualityProfile, ResolvedQuality},
    renderer::{EncodeWork, PrepareWork, Viewport, Warmup},
    wgpu,
    wind::Wind,
};
use render_engine_kits::Kit as ReadKit;
use render_engine_web::{App, DeviceLost, Error, FrameInfo, Gpu, Options, Running, now, timing};
use wasm_bindgen::prelude::*;
use worldgen_meadow::Quality as MeadowQuality;
use worldgen_scene::{
    kits::{KitLayer, Kits},
    meadow::{Kit, MeadowWork},
};

use crate::scene::{ChunkPayload, ChunkScene, Layer, PagePayload, View, frame_scene};
use worldgen_light::{AntiAliasing, SceneLight};

/// One kit's files as the page fetches them (#193), until it is whole; then it is read through
/// render-engine's kit reader and kept in [`Page::kits`], so a new device draws it again.
#[derive(Default)]
struct KitStage {
    files: HashMap<String, Vec<u8>>,
    /// Files the page could not fetch.
    missing: BTreeSet<String>,
    done: bool,
}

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

/// Counters of the frames and uploads so far.
#[derive(Default)]
struct Stats {
    frames: u64,
    prepare_ms: f64,
    encode_ms: f64,
    prepared: PrepareWork,
    encoded: EncodeWork,
    uploads: u64,
    upload_bytes: u64,
    last_upload_ms: f64,
    max_upload_ms: f64,
    /// The far terrain's hand-overs (#152): how many, and the total milliseconds
    /// of building its mesh data and of handing it to the `World`, and the most.
    far_uploads: u64,
    far_convert_ms: f64,
    far_set_ms: f64,
    far_max_set_ms: f64,
    /// The last frame's meadow patches and instance edits (#125).
    meadow: MeadowWork,
    /// The last frame's forest instance edits (#155).
    forest_edits: u32,
    /// The last frame's rock instance edits.
    rock_edits: u32,
}

/// The meadow (#125): its kit once read, and the qualities the page set.
#[derive(Default)]
struct MeadowSource {
    kit: Option<Kit>,
    quality: Option<MeadowQuality>,
    /// The grass field's quality (#156), when it draws the grass; the kit
    /// then draws only its flowers.
    field: Option<MeadowQuality>,
}

struct Page {
    payloads: BTreeMap<u32, ChunkPayload>,
    meadow: MeadowSource,
    view: View,
    /// The outdoor light (#128) the page set.
    light: SceneLight,
    time: f32,
    profile: QualityProfile,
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
    /// The far terrain (#150) per part with its grid (#152), kept for a new device like the chunks.
    far: Vec<Option<(MeshData, f32)>>,
    /// The kits' files as they arrive, by release (#193).
    kit_files: BTreeMap<String, KitStage>,
    /// The whole kits, read through render-engine's kit reader; kept for a new device.
    kits: Kits,
    /// The layers the page asked for, and those whose kits are all here (drawn, and drawn
    /// again on a new device).
    kit_layers: BTreeSet<KitLayer>,
    whole_layers: BTreeSet<KitLayer>,
}

struct State {
    scene: ChunkScene,
    viewport: Viewport,
    quality: ResolvedQuality,
    /// The post effects of the outdoor light the device cannot run.
    missing_post: Vec<String>,
}

impl Page {
    /// Hands the grass field's quality to the scene and the viewport, which
    /// draws it in a light breeze, as the native viewer does (#142, #156).
    /// The scene's warm-up then declares the field's pipelines.
    fn apply_field(&self, state: &mut State) {
        state.scene.set_grass_field(self.meadow.field);
        let view = state.scene.grass_view();
        state.viewport.set_grass(view);
        // The grass and the forests' foliage in a light breeze (#155).
        let wind = view.is_some() || state.scene.has_forest();
        state.viewport.set_wind(wind.then(Wind::default));
    }

    /// Hands the kit and quality to the scene (no grass until the kit is
    /// here).
    fn apply_meadow(&self, state: &mut State) {
        state
            .scene
            .set_meadow(self.meadow.kit.as_ref().zip(self.meadow.quality));
    }

    /// Draws `layers` from the whole kits in `state`'s scene, and says what could not be read.
    fn load_kits(&self, state: &mut State, layers: &[KitLayer]) {
        let failed = state.scene.load_kits(
            &self.kits,
            layers,
            worldgen_forest::lod_scale(self.profile.name()),
            worldgen_outpost::Tier::of_quality(self.profile.name()),
        );
        for failed in failed {
            web_sys::console::warn_1(&JsValue::from_str(&format!("kits: {failed}")));
        }
    }

    /// The files of `release` still to fetch; none once it is whole (then read into
    /// [`Self::kits`]) or not there.
    fn kit_stage(&mut self, release: &str) -> Vec<String> {
        let layers: Vec<KitLayer> = self.kit_layers.iter().copied().collect();
        let stage = self.kit_files.entry(release.to_owned()).or_default();
        if stage.done {
            return Vec::new();
        }
        let pending = |paths: Vec<String>, stage: &KitStage| -> Vec<String> {
            paths
                .into_iter()
                .filter(|p| !stage.files.contains_key(p) && !stage.missing.contains(p))
                .collect()
        };
        let warn = |error: String| {
            web_sys::console::warn_1(&JsValue::from_str(&format!("{release}: {error}")));
        };
        let Some(manifest) = stage.files.get("manifest.json") else {
            if stage.missing.contains("manifest.json") {
                stage.done = true;
                warn("not fetched; its layers draw without it".into());
                return Vec::new();
            }
            return vec!["manifest.json".to_owned()];
        };
        let next = match ReadKit::<HashMap<String, Vec<u8>>>::descriptor_paths(manifest) {
            Ok(paths) => pending(paths, stage),
            Err(error) => {
                stage.done = true;
                warn(error.to_string());
                return Vec::new();
            }
        };
        if !next.is_empty() {
            return next;
        }
        let next = match ReadKit::open(&stage.files) {
            Ok(kit) => pending(worldgen_scene::kits::wanted(release, &kit, &layers), stage),
            Err(error) => {
                stage.done = true;
                warn(error.to_string());
                return Vec::new();
            }
        };
        if !next.is_empty() {
            return next;
        }
        stage.done = true;
        let files = std::mem::take(&mut stage.files);
        if let Err(error) = self.kits.insert(release, files) {
            warn(error.to_string());
        }
        Vec::new()
    }

    /// Draws each layer the page asked for once all its kits are here (or known not to be),
    /// and adds the shown chunks again so they draw it too.
    fn draw_whole_layers(&mut self, live: Option<(&Gpu, &mut State)>) {
        let whole: Vec<KitLayer> = self
            .kit_layers
            .iter()
            .copied()
            .filter(|layer| !self.whole_layers.contains(layer))
            .filter(|layer| {
                layer
                    .releases()
                    .iter()
                    .all(|r| self.kit_files.get(*r).is_some_and(|s| s.done))
            })
            .collect();
        if whole.is_empty() {
            return;
        }
        self.whole_layers.extend(whole.iter().copied());
        if whole.contains(&KitLayer::Meadow) {
            self.meadow.kit = self.kits.get(worldgen_scene::kits::MEADOW).and_then(|kit| {
                Kit::read(kit)
                    .inspect_err(|error| {
                        web_sys::console::warn_1(&JsValue::from_str(&format!(
                            "meadow: no kit ({error})"
                        )))
                    })
                    .ok()
            });
        }
        let Some((gpu, state)) = live else {
            return;
        };
        let layers: Vec<KitLayer> = whole
            .iter()
            .copied()
            .filter(|l| *l != KitLayer::Meadow)
            .collect();
        self.load_kits(state, &layers);
        self.apply_field(state);
        self.apply_meadow(state);
        let ids: Vec<u32> = self.payloads.keys().copied().collect();
        for id in ids {
            self.upload(state, id);
        }
        warm_up(gpu, state, &self.light);
    }

    fn upload(&mut self, state: &mut State, id: u32) {
        let Some(payload) = self.payloads.get(&id) else {
            return;
        };
        let started = now();
        let upload = state.scene.add(id, payload);
        let ms = now() - started;
        self.stats.uploads += 1;
        self.stats.upload_bytes += upload.bytes;
        self.stats.last_upload_ms = ms;
        self.stats.max_upload_ms = self.stats.max_upload_ms.max(ms);
    }
}

impl App for Page {
    type State = State;

    fn init(&mut self, gpu: &Gpu, (width, height): (u32, u32)) -> State {
        // Material pipelines compile in the background (#157): a draw whose
        // variant is not ready is skipped, not stalled on.
        gpu.renderer.set_async_pipelines(true);
        let quality = self.profile.resolve(&gpu.renderer.capabilities());
        let mut viewport = Viewport::new(&gpu.renderer, width.max(1), height.max(1));
        crate::scene::apply_water(&gpu.renderer, &mut viewport, &quality);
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
            missing_post,
        };
        state.scene.building_tier = worldgen_outpost::Tier::of_quality(self.profile.name());
        // The layers whose kits are here, again on a new device.
        let layers: Vec<KitLayer> = self
            .whole_layers
            .iter()
            .copied()
            .filter(|l| *l != KitLayer::Meadow)
            .collect();
        self.load_kits(&mut state, &layers);
        self.apply_field(&mut state);
        self.apply_meadow(&mut state);
        for (index, part) in self.far.iter().enumerate() {
            let (mesh, quantum) = part
                .as_ref()
                .map_or((None, 1.0), |(mesh, q)| (Some(mesh), *q));
            state.scene.set_far_part(index, mesh, quantum);
        }
        let ids: Vec<u32> = self.payloads.keys().copied().collect();
        for id in ids {
            self.upload(&mut state, id);
        }
        warm_up(gpu, &state, &self.light);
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
        let scene = frame_scene(self.view, &self.light, self.time, &state.quality);
        let started = now();
        self.stats.meadow = state.scene.update_meadow(self.view.eye);
        state.scene.update_buildings(self.view.eye, self.view.fov_y);
        self.stats.forest_edits = state.scene.update_forest(self.view.eye).edits;
        self.stats.rock_edits = state.scene.update_rocks(self.view.eye).edits;
        gpu.renderer
            .prepare(&mut state.viewport, state.scene.world(), &scene, &[]);
        let prepared = now();
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let encoded = gpu.renderer.encode(
            &mut encoder,
            &state.viewport,
            state.scene.world(),
            target,
            None,
        );
        gpu.queue.submit([encoder.finish()]);
        self.stats.frames += 1;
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
        std::panic::set_hook(Box::new(|info| {
            web_sys::console::error_1(&JsValue::from_str(&info.to_string()));
        }));
        let page = Page {
            payloads: BTreeMap::new(),
            meadow: MeadowSource::default(),
            view: View {
                eye: Vec3::new(0.0, 40.0, 0.0),
                forward: Vec3::NEG_Z,
                fov_y: 72f32.to_radians(),
                near: 0.1,
            },
            light: worldgen_light::scene_light(
                worldgen_light::Preset::Daylight,
                worldgen_light::DAYLIGHT_HOUR,
                worldgen_runtime::WORLD_HORIZON,
            ),
            time: 0.0,
            profile: QualityProfile::High,
            anti_aliasing: AntiAliasing::default(),
            drawn_eye: None,
            stats: Stats::default(),
            lost: None,
            failed: None,
            device: serde_json::Value::Null,
            far: Vec::new(),
            kit_files: BTreeMap::new(),
            kits: Kits::default(),
            kit_layers: BTreeSet::new(),
            whole_layers: BTreeSet::new(),
        };
        let running = render_engine_web::start(canvas, Options::default(), page)
            .await
            .map_err(JsValue::from)?;
        Ok(Self { running })
    }

    /// Shows a chunk under `id`, replacing what `id` showed: the page's
    /// terrain mesh, the snapshot's water (with its #124 attributes) and overhang, its trees, shrubs
    /// and rocks packed `x, y, z, rotation, scale`, and its meadow patches
    /// packed by `worldgen-meadow` (#125), and its building packed
    /// `worldgen_outpost::BUILDING_FLOATS` floats (#126). `grass` is the
    /// cover of the grass field it grows (#156, `worldgen-wasm`'s
    /// `meadow_grass`, four bytes a lattice vertex; empty for none) on the
    /// lattice of the chunk at `x`, `z`, `size` metres across at `resolution`,
    /// whose vertices lead `positions`. Returns the upload's milliseconds
    /// (0 between a device loss and the next device).
    #[wasm_bindgen(js_name = addChunk)]
    #[allow(clippy::too_many_arguments)]
    pub fn add_chunk(
        &self,
        id: u32,
        positions: &[f32],
        normals: &[f32],
        colors: &[f32],
        indices: Vec<u32>,
        water_positions: &[f32],
        water_depths: &[f32],
        water_attributes: &[f32],
        water_indices: &[u32],
        cave_positions: &[f32],
        cave_indices: &[u32],
        trees: Vec<f32>,
        shrubs: Vec<f32>,
        rocks: Vec<f32>,
        meadow: &[f32],
        buildings: &[f32],
        plants: &[f32],
        grass: &[u8],
        surface_mask: &[u8],
        x: i32,
        z: i32,
        size: f32,
        resolution: u32,
    ) -> f64 {
        let payload = ChunkPayload::from_arrays(
            positions,
            normals,
            colors,
            indices,
            water_positions,
            water_depths,
            water_attributes,
            water_indices,
            cave_positions,
            cave_indices,
            &trees,
            &shrubs,
            &rocks,
            meadow,
            buildings,
        )
        .with_grass(positions, grass, [x, z], size, resolution)
        .with_plants(plants)
        .with_surface_mask(surface_mask);
        self.running.with(|page, live| {
            page.payloads.insert(id, payload);
            match live {
                Some((_, state)) => {
                    page.upload(state, id);
                    page.stats.last_upload_ms
                }
                None => 0.0,
            }
        })
    }

    /// Draws part `index` of the simplified far terrain beyond the shown
    /// chunks (#150, #152) from `worldgen-wasm`'s `FarTerrainBuilder` arrays,
    /// in compact vertices on a grid of `quantum` metres, replacing what that
    /// part drew; empty `indices` draw nothing there. Returns the main thread's
    /// milliseconds.
    #[wasm_bindgen(js_name = setFarPart)]
    pub fn set_far_part(
        &self,
        index: u32,
        positions: &[f32],
        normals: &[f32],
        colors: &[f32],
        indices: Vec<u32>,
        quantum: f32,
    ) -> f64 {
        let entered = now();
        let index = index as usize;
        let mesh = (!indices.is_empty())
            .then(|| crate::scene::channels(positions, normals, colors, indices));
        let converted = now();
        self.running.with(|page, live| {
            if page.far.len() <= index {
                page.far.resize(index + 1, None);
            }
            page.far[index] = mesh.map(|mesh| (mesh, quantum));
            page.stats.far_uploads += 1;
            page.stats.far_convert_ms += converted - entered;
            match live {
                Some((_, state)) => {
                    let started = now();
                    let part = page.far[index].as_ref();
                    let bytes =
                        state
                            .scene
                            .set_far_part(index, part.map(|(mesh, _)| mesh), quantum);
                    page.stats.upload_bytes += bytes;
                    let ms = now() - started;
                    page.stats.far_set_ms += ms;
                    page.stats.far_max_set_ms = page.stats.far_max_set_ms.max(ms);
                    now() - entered
                }
                None => 0.0,
            }
        })
    }

    /// Draws no far terrain. Returns the main thread's milliseconds.
    #[wasm_bindgen(js_name = clearFarTerrain)]
    pub fn clear_far_terrain(&self) -> f64 {
        let entered = now();
        self.running.with(|page, live| {
            page.far.clear();
            if let Some((_, state)) = live {
                state.scene.clear_far();
            }
        });
        now() - entered
    }

    /// Stops showing a chunk and drops its meshes and instances.
    #[wasm_bindgen(js_name = removeChunk)]
    pub fn remove_chunk(&self, id: u32) -> bool {
        self.running.with(|page, live| {
            if let Some((_, state)) = live {
                state.scene.remove(id);
            }
            page.payloads.remove(&id).is_some()
        })
    }

    /// The kit releases the scene reads (`docs/ownership.md`: render-engine's kit reader reads
    /// them here, in the wasm): the buildings, surface detail, meadow and, as asked, the forests
    /// (`?forest=off` keeps the primitives), the rocks and the textured ground (`?ground=plain`
    /// keeps the vertex colours). The page fetches each one's files as [`Self::kit_needs`] asks.
    #[wasm_bindgen(js_name = kitReleases)]
    pub fn kit_releases(&self, forest: bool, rocks: bool, ground: bool) -> Vec<String> {
        let mut layers = vec![
            KitLayer::Buildings,
            KitLayer::SurfaceDetail,
            KitLayer::Meadow,
        ];
        layers.extend(forest.then_some(KitLayer::Forest));
        layers.extend(rocks.then_some(KitLayer::Rocks));
        layers.extend(ground.then_some(KitLayer::Ground));
        self.running
            .with(|page, _| page.kit_layers = layers.iter().copied().collect());
        worldgen_scene::kits::releases(layers)
            .into_iter()
            .map(str::to_owned)
            .collect()
    }

    /// The kit-relative files of `release` to fetch next (from the kit's directory beside the
    /// page): its `manifest.json`, then its descriptor, then every file the scene's layers read
    /// of it (`worldgen_scene::kits::wanted`); none once it is whole, when the layers that read
    /// it are drawn as soon as all their kits are here.
    #[wasm_bindgen(js_name = kitNeeds)]
    pub fn kit_needs(&self, release: &str) -> Vec<String> {
        self.running.with(|page, live| {
            let needs = page.kit_stage(release);
            if needs.is_empty() {
                page.draw_whole_layers(live);
            }
            needs
        })
    }

    /// Whether the trees and shrubs are drawn from their kits (#155): the page then tints the
    /// ground under them with their litter.
    #[wasm_bindgen(js_name = hasForest)]
    pub fn has_forest(&self) -> bool {
        self.running.with(|page, live| match live {
            Some((_, state)) => state.scene.has_forest(),
            None => page.whole_layers.contains(&KitLayer::Forest),
        })
    }

    /// A file of `release` the page fetched.
    #[wasm_bindgen(js_name = addKitFile)]
    pub fn add_kit_file(&self, release: &str, path: &str, bytes: Vec<u8>) {
        self.running.with(|page, _| {
            let stage = page.kit_files.entry(release.to_owned()).or_default();
            stage.files.insert(path.to_owned(), bytes);
        });
    }

    /// A file of `release` the page could not fetch: without its manifest the kit is not
    /// there, and its layers draw without it.
    #[wasm_bindgen(js_name = kitFileMissing)]
    pub fn kit_file_missing(&self, release: &str, path: &str) {
        self.running.with(|page, _| {
            let stage = page.kit_files.entry(release.to_owned()).or_default();
            stage.missing.insert(path.to_owned());
        });
    }

    /// Draws the meadow at `low`, `medium` or `high`, or no grass for `off`,
    /// once the kit is whole.
    #[wasm_bindgen(js_name = setMeadowQuality)]
    pub fn set_meadow_quality(&self, name: &str) -> Result<(), JsValue> {
        let quality = match name {
            "off" => None,
            name => Some(
                MeadowQuality::from_name(name)
                    .ok_or_else(|| js_error(format!("unknown grass quality {name}")))?,
            ),
        };
        self.running.with(|page, live| {
            page.meadow.quality = quality;
            if let Some((gpu, state)) = live {
                page.apply_meadow(state);
                warm_up(gpu, state, &page.light);
            }
        });
        Ok(())
    }

    /// Draws the meadow's grass as render-engine's grass field at `low`,
    /// `medium` or `high` (#156), the kit keeping only its flowers, or leaves
    /// the grass to the kit for `off`. The page tints the terrain it hands
    /// over under the grass.
    #[wasm_bindgen(js_name = setGrassField)]
    pub fn set_grass_field(&self, name: &str) -> Result<(), JsValue> {
        let quality = match name {
            "off" => None,
            name => Some(
                MeadowQuality::from_name(name)
                    .ok_or_else(|| js_error(format!("unknown grass quality {name}")))?,
            ),
        };
        self.running.with(|page, live| {
            page.meadow.field = quality;
            if let Some((gpu, state)) = live {
                page.apply_field(state);
                warm_up(gpu, state, &page.light);
            }
        });
        Ok(())
    }

    /// The frame's outdoor light (#128): `worldgen_light::SceneLight` as JSON,
    /// the values the WebGL 2 lane takes too (`worldgen-wasm`'s `scene_light`).
    #[wasm_bindgen(js_name = setLighting)]
    pub fn set_lighting(&self, json: &str) -> Result<(), JsValue> {
        let light: SceneLight = serde_json::from_str(json)
            .map_err(|error| js_error(format!("bad scene light: {error}")))?;
        self.running.with(|page, live| {
            page.light = light;
            if let Some((gpu, state)) = live {
                warm_up(gpu, state, &page.light);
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
            }
        });
        Ok(())
    }

    /// render-engine's quality profile: `low`, `medium` or `high`.
    #[wasm_bindgen(js_name = setQuality)]
    pub fn set_quality(&self, name: &str) -> Result<(), JsValue> {
        let profile = QualityProfile::from_name(name)
            .ok_or_else(|| js_error(format!("unknown quality profile {name}")))?;
        self.running.with(|page, live| {
            page.profile = profile;
            if let Some((gpu, state)) = live {
                state.quality = profile.resolve(&gpu.renderer.capabilities());
                state.scene.building_tier = worldgen_outpost::Tier::of_quality(profile.name());
                state
                    .scene
                    .set_forest_lod_scale(worldgen_forest::lod_scale(profile.name()));
                crate::scene::apply_water(&gpu.renderer, &mut state.viewport, &state.quality);
                state.missing_post = worldgen_light::render::apply_post(
                    &gpu.renderer,
                    &mut state.viewport,
                    &state.quality,
                    page.anti_aliasing,
                );
                warm_up(gpu, state, &page.light);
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

    /// The next frame's camera (metres, radians) and presentation time (s).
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
    ) -> LaneState {
        self.running.with(|page, _| {
            page.view = View {
                eye: Vec3::new(eye_x, eye_y, eye_z),
                forward: Vec3::new(forward_x, forward_y, forward_z).normalize_or(Vec3::NEG_Z),
                fov_y,
                near,
            };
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
        self.running.with(|page, _| page.stats.upload_bytes as f64)
    }

    /// The last frame's drawn work: `[draws, main triangles, shadow
    /// triangles, drawn instances]`. Cheap enough to read every frame.
    #[wasm_bindgen(js_name = frameWork)]
    pub fn frame_work(&self) -> Vec<f64> {
        self.running.with(|page, _| {
            let stats = &page.stats;
            vec![
                f64::from(stats.encoded.draws),
                stats.prepared.cpu_triangles as f64,
                stats.prepared.cpu_shadow_triangles as f64,
                f64::from(stats.prepared.instances),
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
            let meadow_quality = live
                .as_ref()
                .and_then(|(_, state)| state.scene.meadow_quality())
                .map(MeadowQuality::name);
            // The grass field (#156): its quality and the last frame's placement.
            let grass = live.as_ref().map(|(_, state)| {
                let work = state.viewport.grass_work();
                serde_json::json!({
                    "quality": state.scene.grass_field().map(MeadowQuality::name),
                    "tiles": state.scene.grass_tiles(),
                    "tilesInView": work.tiles,
                    "jobs": work.jobs,
                    "candidates": work.candidates,
                })
            });
            let scene = live.map(|(_, state)| {
                let (triangles, bytes) = state.scene.triangles_and_bytes();
                let instances: serde_json::Map<String, serde_json::Value> = state
                    .scene
                    .instances()
                    .into_iter()
                    .map(|(layer, count)| (layer.name().to_owned(), count.into()))
                    .collect();
                serde_json::json!({
                    "chunks": state.scene.chunks(),
                    "triangles": triangles,
                    "residentBytes": bytes,
                    "instances": instances,
                    "layers": Layer::ALL.iter().map(|layer| layer.name()).collect::<Vec<_>>(),
                    "farTriangles": state.scene.far_triangles(),
                    // The trees and shrubs (#155): from the kits or the primitives, the plants
                    // per level of detail and how many cross-fade.
                    "forest": {
                        "source": if state.scene.has_forest() { "kits" } else { "primitives" },
                        "levels": state.scene.forest_levels().0,
                        "crossFading": state.scene.forest_levels().1,
                        "edits": page.stats.forest_edits,
                    },
                    // The rocks (`docs/rocks.md`): from the kits or the stand-ins, the
                    // kit pieces read and the shown rocks per level of detail.
                    "rocks": {
                        "source": if state.scene.has_rocks() { "kits" } else { "primitives" },
                        "pieces": state.scene.rock_pieces(),
                        "levels": state.scene.rock_levels().0,
                        "hidden": state.scene.rock_levels().1,
                        "edits": page.stats.rock_edits,
                    },
                    "quality": state.quality.profile.name(),
                    "degradations": state.quality.degradations.iter().map(|d| format!("{d:?}")).collect::<Vec<_>>(),
                    "light": {
                        "preset": page.light.preset.name(),
                        "hour": page.light.hour,
                        "ev100": page.light.ev100,
                        "atmosphere": page.light.sky.is_some() && state.quality.capabilities.sky,
                        "post": format!("{:?}", worldgen_light::render::Post::of(state.quality.profile, page.anti_aliasing)),
                        "antiAliasing": page.anti_aliasing.name(),
                        "missingPost": state.missing_post,
                    },
                })
            });
            let stats = &page.stats;
            serde_json::json!({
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
                "uploads": stats.uploads,
                "uploadBytes": stats.upload_bytes,
                "lastUploadMs": stats.last_upload_ms,
                "maxUploadMs": stats.max_upload_ms,
                "farUploads": {
                    "count": stats.far_uploads,
                    "convertMs": stats.far_convert_ms,
                    "setMs": stats.far_set_ms,
                    "maxSetMs": stats.far_max_set_ms,
                },
                "shownChunks": page.payloads.len(),
                "meadow": {
                    "quality": meadow_quality,
                    "patches": stats.meadow.patches,
                    "edits": stats.meadow.edits,
                    "field": grass,
                },
                "scene": scene,
                "device": page.device,
                "gpuErrors": gpu_errors,
                "lastGpuError": last_gpu_error,
                "lost": page.lost,
                "failed": page.failed,
            })
            .to_string()
        })
    }

    /// Times `frames` frames of the current view off screen with GPU
    /// timestamps where the device has them (render-engine-web's
    /// `timing::frame_times`): resolves to JSON medians in milliseconds.
    pub fn measure(&self, frames: u32) -> js_sys::Promise {
        let running = self.running.clone();
        wasm_bindgen_futures::future_to_promise(async move {
            let (view, light, time) = running.with(|page, _| (page.view, page.light, page.time));
            let timed = running
                .suspend(async |gpu: &Gpu, state: &mut State| {
                    let scene = frame_scene(view, &light, time, &state.quality);
                    timing::frame_times(
                        gpu,
                        &mut state.viewport,
                        state.scene.world_mut(),
                        &scene,
                        &[],
                        frames,
                        None,
                    )
                    .await
                })
                .await
                .ok_or_else(|| js_error("no live device"))??;
            Ok(JsValue::from_str(
                &serde_json::json!({
                    "frames": timed.frames,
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
