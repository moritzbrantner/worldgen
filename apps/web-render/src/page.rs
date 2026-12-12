//! The page's WebGPU lane: [`WorldRenderer`] runs render-engine-web's frame
//! loop on the page's canvas around one [`ChunkScene`].
//!
//! The page owns the camera, the light, the chunk lifecycle and when frames
//! happen; this adapter keeps a CPU copy of every shown chunk so a lost
//! device can be rebuilt (render-engine-web creates the new device and calls
//! [`App::init`] again).

use std::collections::BTreeMap;

use glam::Vec3;
use render_engine::{
    quality::{QualityProfile, ResolvedQuality},
    renderer::{EncodeWork, PrepareWork, Viewport, Warmup},
    wgpu,
    wind::Wind,
};
use render_engine_web::{App, DeviceLost, Error, FrameInfo, Gpu, Options, Running, now, timing};
use wasm_bindgen::prelude::*;

use glam::{Vec2, Vec4};
use render_engine::{
    material::{Sampler, TextureData},
    mesh::MeshData,
};
use worldgen_meadow::{Quality as MeadowQuality, Species};
use worldgen_outpost::Compositions;
use worldgen_scene::{
    forest::{Crown, ForestKit, KitMaterial as ForestMaterial, KitModel, KitPart},
    meadow::{Kit, MeadowWork},
    outpost::{Kit as OutpostKit, KitMaterial, KitPrimitive},
    rocks::{KitPart as RockPart, RockKit, RockMaterial},
};

use crate::scene::{
    ChunkPayload, ChunkScene, DetailMaps, Layer, PagePayload, TerrainLayerData, View, frame_scene,
};
use worldgen_forest::Model;
use worldgen_light::{AntiAliasing, SceneLight};
use worldgen_rocks::KitName;

/// The outpost kit (#126) as the page hands it over, piece by piece, then
/// whole; kept on the CPU like the chunks, so a new device gets it again.
#[derive(Default)]
struct OutpostSource {
    compositions: Option<Compositions>,
    textures: Vec<TextureData>,
    materials: Vec<KitMaterial>,
    modules: BTreeMap<(String, String), Vec<KitPrimitive>>,
    /// The whole kit, once [`WorldRenderer::finish_outpost_kit`] ran.
    kit: Option<OutpostKit>,
}

/// The forests' kits (#155) as the page hands them over, piece by piece, then
/// whole; kept on the CPU like the chunks, so a new device gets them again.
#[derive(Default)]
struct ForestSource {
    kit: ForestKit,
    /// Whether [`WorldRenderer::finish_forest_kit`] ran: the scene draws it.
    finished: bool,
}

/// The rock kits (`docs/rocks.md`) as the page hands them over, piece by piece,
/// then whole; kept on the CPU like the chunks, so a new device gets them again.
#[derive(Default)]
struct RockSource {
    kit: RockKit,
    /// Whether [`WorldRenderer::finish_rock_kit`] ran: the scene draws it.
    finished: bool,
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

/// The meadow kit as the page hands it over, piece by piece (#125): kept on
/// the CPU like the chunks, so a new device gets it again.
#[derive(Default)]
struct MeadowSource {
    pieces: Vec<[Option<MeshData>; 2]>,
    atlas: Option<TextureData>,
    quality: Option<MeadowQuality>,
    /// The grass field's quality (#156), when it draws the grass; the kit
    /// then draws only its flowers.
    field: Option<MeadowQuality>,
}

impl MeadowSource {
    /// The whole kit and the quality, once every piece and the atlas are here
    /// and grass is on.
    fn kit(&self) -> Option<(Kit, MeadowQuality)> {
        let quality = self.quality?;
        let meshes = self
            .pieces
            .iter()
            .map(|[full, lod1]| Some([full.clone()?, lod1.clone()?]))
            .collect::<Option<Vec<_>>>()?;
        (meshes.len() == Species::ALL.len()).then_some(())?;
        Some((
            Kit {
                meshes,
                atlas: self.atlas.clone()?,
            },
            quality,
        ))
    }
}

struct Page {
    payloads: BTreeMap<u32, ChunkPayload>,
    meadow: MeadowSource,
    outpost: OutpostSource,
    forest: ForestSource,
    rocks: RockSource,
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
    /// The surface-detail maps (#127) by name, with tile size and strength, and
    /// their fade; kept for a new device like the chunks.
    surface: (DetailMaps, [f32; 2]),
    /// The terrain kit's layers (#127), in `terrainKit.ts`'s order, as they
    /// arrive; drawn once all four are here, and kept for a new device.
    terrain: Vec<Option<TerrainLayerData>>,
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
    /// whole).
    fn apply_meadow(&self, state: &mut State) {
        let kit = self.meadow.kit();
        state
            .scene
            .set_meadow(kit.as_ref().map(|(kit, quality)| (kit, *quality)));
    }

    /// The terrain kit's four layers (#127), once all have arrived.
    fn terrain_layers(&self) -> Option<[&TerrainLayerData; 4]> {
        match self.terrain.as_slice() {
            [Some(a), Some(b), Some(c), Some(d)] => Some([a, b, c, d]),
            _ => None,
        }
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
        if self.forest.finished {
            state.scene.set_forest(
                &self.forest.kit,
                worldgen_forest::lod_scale(self.profile.name()),
            );
        }
        if self.rocks.finished {
            state.scene.set_rocks(
                &self.rocks.kit,
                worldgen_forest::lod_scale(self.profile.name()),
            );
        }
        self.apply_field(&mut state);
        self.apply_meadow(&mut state);
        if let Some(kit) = &self.outpost.kit
            && let Err(error) = state.scene.set_buildings(kit)
        {
            self.failed = Some(format!("outpost kit: {error}"));
        }
        for (index, part) in self.far.iter().enumerate() {
            let (mesh, quantum) = part
                .as_ref()
                .map_or((None, 1.0), |(mesh, q)| (Some(mesh), *q));
            state.scene.set_far_part(index, mesh, quantum);
        }
        if !self.surface.0.is_empty() {
            state
                .scene
                .set_surface_detail(&self.surface.0, self.surface.1);
        }
        if let Some(layers) = self.terrain_layers() {
            state.scene.set_terrain_layers(layers);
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
            outpost: OutpostSource::default(),
            forest: ForestSource::default(),
            rocks: RockSource::default(),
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
            surface: (BTreeMap::new(), [8.0, 24.0]),
            terrain: Vec::new(),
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

    /// One piece of the meadow kit (#125): `species` in
    /// `worldgen_meadow::Species` order, `variant` 0 for full detail and 1
    /// for `lod1`, with its glTF arrays (colours RGBA).
    #[wasm_bindgen(js_name = setMeadowPiece)]
    #[allow(clippy::too_many_arguments)]
    pub fn set_meadow_piece(
        &self,
        species: u8,
        variant: u8,
        positions: &[f32],
        normals: &[f32],
        uvs: &[f32],
        colors: &[f32],
        indices: Vec<u32>,
    ) -> Result<(), JsValue> {
        let (species, variant) = (usize::from(species), usize::from(variant));
        if species >= Species::ALL.len() || variant > 1 {
            return Err(js_error(format!("no meadow piece {species}/{variant}")));
        }
        let vec3 = |values: &[f32]| {
            values
                .as_chunks::<3>()
                .0
                .iter()
                .map(|v| Vec3::from_array(*v))
                .collect()
        };
        let mesh = MeshData {
            positions: vec3(positions),
            normals: vec3(normals),
            uvs: uvs
                .as_chunks::<2>()
                .0
                .iter()
                .map(|v| Vec2::from_array(*v))
                .collect(),
            colors: colors
                .as_chunks::<4>()
                .0
                .iter()
                .map(|v| Vec4::from_array(*v))
                .collect(),
            indices,
            ..MeshData::default()
        };
        self.running.with(|page, _| {
            let pieces = &mut page.meadow.pieces;
            if pieces.len() < Species::ALL.len() {
                pieces.resize_with(Species::ALL.len(), Default::default);
            }
            pieces[species][variant] = Some(mesh);
        });
        Ok(())
    }

    /// The outpost kit's descriptor (#126): its compositions, as JSON.
    #[wasm_bindgen(js_name = setOutpostDescriptor)]
    pub fn set_outpost_descriptor(&self, json: &str) -> Result<(), JsValue> {
        let descriptor: serde_json::Value = serde_json::from_str(json).map_err(js_error)?;
        let compositions = Compositions::from_descriptor(&descriptor).map_err(js_error)?;
        self.running
            .with(|page, _| page.outpost.compositions = Some(compositions));
        Ok(())
    }

    /// The next texture of the outpost kit: its RGBA8 mip chain, level 0
    /// first, levels concatenated; sRGB for colour, linear for data maps.
    /// Returns its index.
    /// One map of asset-tooling's surface-detail set (#127), as data RGBA8
    /// with its mip chain packed level after level, with the descriptor's tile
    /// size, strength and fade; the ground, rocks and trunks take it.
    #[wasm_bindgen(js_name = setSurfaceDetail)]
    #[allow(clippy::too_many_arguments)]
    pub fn set_surface_detail(
        &self,
        name: &str,
        width: u32,
        height: u32,
        texels: &[u8],
        tile_metres: f32,
        strength: f32,
        fade_start: f32,
        fade_end: f32,
    ) -> Result<(), JsValue> {
        let levels = mip_levels(width, height, texels).ok_or_else(|| js_error("short levels"))?;
        let texture = TextureData {
            width,
            height,
            format: wgpu::TextureFormat::Rgba8Unorm,
            levels,
            sampler: Sampler::default(),
        };
        self.running.with(|page, live| {
            page.surface
                .0
                .insert(name.to_owned(), (texture, tile_metres, strength));
            page.surface.1 = [fade_start, fade_end];
            if let Some((_, state)) = live {
                state
                    .scene
                    .set_surface_detail(&page.surface.0, page.surface.1);
            }
        });
        Ok(())
    }

    /// Hands over layer `index` of the terrain kit (#127, `terrainKit.ts`'s
    /// `TERRAIN_LAYERS`): its colour (sRGB) and normal map, each RGBA8 with
    /// its mip chain level 0 first, metres per repeat, roughness and mean
    /// colour (linear). Once all four are here the ground is textured, and
    /// the shown chunks are added again with their masks.
    #[wasm_bindgen(js_name = setTerrainLayer)]
    #[allow(clippy::too_many_arguments)]
    pub fn set_terrain_layer(
        &self,
        index: u32,
        color_width: u32,
        color_height: u32,
        color: &[u8],
        normal_width: u32,
        normal_height: u32,
        normal: &[u8],
        tile_metres: f32,
        roughness: f32,
        mean: &[f32],
    ) -> Result<(), JsValue> {
        let texture = |width, height, texels, format| {
            Ok::<_, JsValue>(TextureData {
                width,
                height,
                format,
                levels: mip_levels(width, height, texels)
                    .ok_or_else(|| js_error("short levels"))?,
                sampler: Sampler::default(),
            })
        };
        let [r, g, b] = mean else {
            return Err(js_error("a mean colour is three values"));
        };
        let layer = (
            texture(
                color_width,
                color_height,
                color,
                wgpu::TextureFormat::Rgba8UnormSrgb,
            )?,
            texture(
                normal_width,
                normal_height,
                normal,
                wgpu::TextureFormat::Rgba8Unorm,
            )?,
            tile_metres,
            roughness,
            Vec3::new(*r, *g, *b),
        );
        self.running.with(|page, live| {
            let index = index as usize;
            if page.terrain.len() <= index {
                page.terrain.resize_with(index + 1, || None);
            }
            page.terrain[index] = Some(layer);
            if let Some((_, state)) = live
                && let Some(layers) = page.terrain_layers()
            {
                state.scene.set_terrain_layers(layers);
                let ids: Vec<u32> = page.payloads.keys().copied().collect();
                for id in ids {
                    page.upload(state, id);
                }
            }
        });
        Ok(())
    }

    #[wasm_bindgen(js_name = addOutpostTexture)]
    pub fn add_outpost_texture(
        &self,
        width: u32,
        height: u32,
        srgb: bool,
        texels: &[u8],
    ) -> Result<u32, JsValue> {
        let levels = mip_levels(width, height, texels).ok_or_else(|| js_error("short levels"))?;
        let format = if srgb {
            wgpu::TextureFormat::Rgba8UnormSrgb
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        };
        Ok(self.running.with(|page, _| {
            page.outpost.textures.push(TextureData {
                width,
                height,
                format,
                levels,
                sampler: Sampler::default(),
            });
            page.outpost.textures.len() as u32 - 1
        }))
    }

    /// The next material of the outpost kit; textures by the indices
    /// [`Self::add_outpost_texture`] returned, -1 for none. Returns its index.
    #[wasm_bindgen(js_name = addOutpostMaterial)]
    #[allow(clippy::too_many_arguments)]
    pub fn add_outpost_material(
        &self,
        name: &str,
        base_color: &[f32],
        base_color_texture: i32,
        normal_texture: i32,
        metallic_roughness_texture: i32,
        metallic: f32,
        roughness: f32,
    ) -> u32 {
        let index = |i: i32| usize::try_from(i).ok();
        let color = |c: usize| base_color.get(c).copied().unwrap_or(1.0);
        let material = KitMaterial {
            name: name.to_owned(),
            base_color: Vec4::new(color(0), color(1), color(2), color(3)),
            base_color_texture: index(base_color_texture),
            normal_texture: index(normal_texture),
            metallic_roughness_texture: index(metallic_roughness_texture),
            metallic,
            roughness,
        };
        self.running.with(|page, _| {
            page.outpost.materials.push(material);
            page.outpost.materials.len() as u32 - 1
        })
    }

    /// One primitive of an outpost kit module (`key`, `variant`), in the
    /// module's frame, with tangents.
    #[wasm_bindgen(js_name = addOutpostPrimitive)]
    #[allow(clippy::too_many_arguments)]
    pub fn add_outpost_primitive(
        &self,
        key: &str,
        variant: &str,
        material: u32,
        positions: &[f32],
        normals: &[f32],
        uvs: &[f32],
        tangents: &[f32],
        indices: Vec<u32>,
    ) {
        let vec3 = |values: &[f32]| {
            values
                .as_chunks::<3>()
                .0
                .iter()
                .map(|v| Vec3::from_array(*v))
                .collect()
        };
        let mesh = MeshData {
            positions: vec3(positions),
            normals: vec3(normals),
            uvs: uvs
                .as_chunks::<2>()
                .0
                .iter()
                .map(|v| Vec2::from_array(*v))
                .collect(),
            tangents: tangents
                .as_chunks::<4>()
                .0
                .iter()
                .map(|v| Vec4::from_array(*v))
                .collect(),
            indices,
            ..MeshData::default()
        };
        self.running.with(|page, _| {
            page.outpost
                .modules
                .entry((key.to_owned(), variant.to_owned()))
                .or_default()
                .push(KitPrimitive {
                    mesh,
                    material: material as usize,
                });
        });
    }

    /// Draws the buildings from the outpost kit handed over so far, and adds
    /// the chunks shown before again so they draw them too.
    #[wasm_bindgen(js_name = finishOutpostKit)]
    pub fn finish_outpost_kit(&self) -> Result<(), JsValue> {
        self.running.with(|page, live| {
            let source = std::mem::take(&mut page.outpost);
            let kit = OutpostKit {
                compositions: source
                    .compositions
                    .ok_or_else(|| js_error("no outpost descriptor"))?,
                modules: source.modules,
                materials: source.materials,
                textures: source.textures,
            };
            if let Some((gpu, state)) = live {
                state.scene.set_buildings(&kit).map_err(js_error)?;
                let ids: Vec<u32> = page.payloads.keys().copied().collect();
                for id in ids {
                    page.upload(state, id);
                }
                warm_up(gpu, state, &page.light);
            }
            page.outpost.kit = Some(kit);
            Ok(())
        })
    }

    /// The next texture of the forests' kits (#155): its sRGB RGBA8 mip chain,
    /// level 0 first, levels concatenated. Returns its index.
    #[wasm_bindgen(js_name = addForestTexture)]
    pub fn add_forest_texture(
        &self,
        width: u32,
        height: u32,
        texels: &[u8],
    ) -> Result<u32, JsValue> {
        let levels = mip_levels(width, height, texels)
            .ok_or_else(|| js_error("forest texture levels are short"))?;
        Ok(self.running.with(|page, _| {
            page.forest.kit.textures.push(TextureData {
                width,
                height,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                levels,
                sampler: Sampler::default(),
            });
            page.forest.kit.textures.len() as u32 - 1
        }))
    }

    /// The next material of the forests' kits: linear RGBA, its texture by
    /// the index [`Self::add_forest_texture`] returned (-1 for none), and the
    /// glTF mask's cutoff (negative for an opaque material). Returns its index.
    #[wasm_bindgen(js_name = addForestMaterial)]
    pub fn add_forest_material(
        &self,
        base_color: &[f32],
        base_color_texture: i32,
        metallic: f32,
        roughness: f32,
        alpha_cutoff: f32,
        double_sided: bool,
    ) -> u32 {
        let color = |i: usize| base_color.get(i).copied().unwrap_or(1.0);
        let material = ForestMaterial {
            base_color: Vec4::new(color(0), color(1), color(2), color(3)),
            base_color_texture: usize::try_from(base_color_texture).ok(),
            metallic,
            roughness,
            alpha_cutoff: (alpha_cutoff >= 0.0).then_some(alpha_cutoff),
            double_sided,
        };
        self.running.with(|page, _| {
            page.forest.kit.materials.push(material);
            page.forest.kit.materials.len() as u32 - 1
        })
    }

    /// The switch distances (m, for an unscaled instance) of model `entry`,
    /// `individual` of the forests' kits (`worldgen_forest::ENTRIES`). The
    /// model has one level more than distances: a scatter piece's last is
    /// empty (`KitModel::end_at`), and no part arrives for it.
    #[wasm_bindgen(js_name = setForestSwitch)]
    pub fn set_forest_switch(&self, entry: u8, individual: u8, switch: Vec<f32>) {
        let model = Model { entry, individual };
        self.running.with(|page, _| {
            let model = page
                .forest
                .kit
                .models
                .entry(model)
                .or_insert_with(KitModel::default);
            if model.levels.len() <= switch.len() {
                model.levels.resize_with(switch.len() + 1, Vec::new);
            }
            model.switch = switch;
        });
    }

    /// The crown (an ellipsoid's centre and half-axes, m, in the entry's
    /// frame) the kit's descriptor declares for model `entry`, `individual`
    /// (asset-tooling#1023); without one the layer fits one to its cards.
    #[wasm_bindgen(js_name = setForestCrown)]
    pub fn set_forest_crown(&self, entry: u8, individual: u8, center: &[f32], radii: &[f32]) {
        let (Ok(center), Ok(radii)) = (<[f32; 3]>::try_from(center), <[f32; 3]>::try_from(radii))
        else {
            return;
        };
        let model = Model { entry, individual };
        self.running.with(|page, _| {
            page.forest
                .kit
                .models
                .entry(model)
                .or_insert_with(KitModel::default)
                .crown = Some(Crown {
                center: Vec3::from_array(center),
                radii: Vec3::from_array(radii),
            });
        });
    }

    /// One part of level `level` of model `entry`, `individual`, in the
    /// entry's frame: positions, normals and UVs, its tint as RGBA (`COLOR_0`;
    /// empty for none) and its `_WIND` weights, four bytes a vertex (empty for
    /// none), in the material [`Self::add_forest_material`] returned.
    #[wasm_bindgen(js_name = addForestPart)]
    #[allow(clippy::too_many_arguments)]
    pub fn add_forest_part(
        &self,
        entry: u8,
        individual: u8,
        level: u32,
        material: u32,
        positions: &[f32],
        normals: &[f32],
        uvs: &[f32],
        colors: &[f32],
        wind: &[u8],
        indices: Vec<u32>,
    ) {
        let mesh = MeshData {
            positions: positions
                .as_chunks::<3>()
                .0
                .iter()
                .map(|p| Vec3::from_array(*p))
                .collect(),
            normals: normals
                .as_chunks::<3>()
                .0
                .iter()
                .map(|n| Vec3::from_array(*n))
                .collect(),
            uvs: uvs
                .as_chunks::<2>()
                .0
                .iter()
                .map(|uv| Vec2::from_array(*uv))
                .collect(),
            colors: colors
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| Vec4::from_array(*c))
                .collect(),
            wind: wind.as_chunks::<4>().0.to_vec(),
            indices,
            ..MeshData::default()
        };
        let model = Model { entry, individual };
        self.running.with(|page, _| {
            let levels = &mut page
                .forest
                .kit
                .models
                .entry(model)
                .or_insert_with(KitModel::default)
                .levels;
            let level = level as usize;
            if levels.len() <= level {
                levels.resize_with(level + 1, Vec::new);
            }
            levels[level].push(KitPart {
                mesh,
                material: material as usize,
            });
        });
    }

    /// Draws the trees and shrubs from the forests' kits handed over so far
    /// (#155), and adds the chunks shown before again so they draw them too.
    #[wasm_bindgen(js_name = finishForestKit)]
    pub fn finish_forest_kit(&self) {
        self.running.with(|page, live| {
            page.forest.finished = true;
            if let Some((gpu, state)) = live {
                state.scene.set_forest(
                    &page.forest.kit,
                    worldgen_forest::lod_scale(page.profile.name()),
                );
                page.apply_field(state);
                let ids: Vec<u32> = page.payloads.keys().copied().collect();
                for id in ids {
                    page.upload(state, id);
                }
                warm_up(gpu, state, &page.light);
            }
        });
    }

    /// The next texture of the rock kits (`docs/rocks.md`): its RGBA8 mip
    /// chain, level 0 first, levels concatenated, colour (`srgb`) or data.
    /// Returns its index.
    #[wasm_bindgen(js_name = addRockTexture)]
    pub fn add_rock_texture(
        &self,
        width: u32,
        height: u32,
        srgb: bool,
        texels: &[u8],
    ) -> Result<u32, JsValue> {
        let levels = mip_levels(width, height, texels)
            .ok_or_else(|| js_error("rock texture levels are short"))?;
        let format = if srgb {
            wgpu::TextureFormat::Rgba8UnormSrgb
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        };
        Ok(self.running.with(|page, _| {
            page.rocks.kit.textures.push(TextureData {
                width,
                height,
                format,
                levels,
                sampler: Sampler::default(),
            });
            page.rocks.kit.textures.len() as u32 - 1
        }))
    }

    /// The next material of the rock kits, of the kit `release` names: linear
    /// RGBA, its maps by the indices [`Self::add_rock_texture`] returned (-1
    /// for none), whether its normal map is in object space. Returns its index.
    #[wasm_bindgen(js_name = addRockMaterial)]
    #[allow(clippy::too_many_arguments)]
    pub fn add_rock_material(
        &self,
        release: &str,
        base_color: &[f32],
        base_color_texture: i32,
        metallic_roughness_texture: i32,
        normal_texture: i32,
        object_space: bool,
        metallic: f32,
        roughness: f32,
        double_sided: bool,
    ) -> Result<u32, JsValue> {
        let kit = KitName::ALL
            .into_iter()
            .find(|k| k.release() == release)
            .ok_or_else(|| js_error(&format!("no rock kit {release}")))?;
        let color = |i: usize| base_color.get(i).copied().unwrap_or(1.0);
        let index = |i: i32| usize::try_from(i).ok();
        let material = RockMaterial {
            kit,
            base_color: Vec4::new(color(0), color(1), color(2), color(3)),
            base_color_texture: index(base_color_texture),
            metallic_roughness_texture: index(metallic_roughness_texture),
            normal_texture: index(normal_texture),
            object_space,
            metallic,
            roughness,
            double_sided,
        };
        Ok(self.running.with(|page, _| {
            page.rocks.kit.materials.push(material);
            page.rocks.kit.materials.len() as u32 - 1
        }))
    }

    /// The switch distances (m, for an unscaled piece) of rock piece `piece`
    /// (`worldgen_rocks::PIECES`) and the distance beyond which it is not
    /// drawn (non-finite for none).
    #[wasm_bindgen(js_name = setRockSwitch)]
    pub fn set_rock_switch(&self, piece: u32, switch: Vec<f32>, max_distance: f32) {
        self.running.with(|page, _| {
            let piece = page.rocks.kit.pieces.entry(piece as usize).or_default();
            piece.switch = switch;
            piece.max_distance = max_distance.is_finite().then_some(max_distance);
        });
    }

    /// One part of level `level` of rock piece `piece`, in the piece's frame:
    /// positions, normals, UVs, tangents (four floats a vertex; empty for
    /// none) and colours as RGBA (`COLOR_0`; empty for none), in the material
    /// [`Self::add_rock_material`] returned.
    #[wasm_bindgen(js_name = addRockPart)]
    #[allow(clippy::too_many_arguments)]
    pub fn add_rock_part(
        &self,
        piece: u32,
        level: u32,
        material: u32,
        positions: &[f32],
        normals: &[f32],
        uvs: &[f32],
        tangents: &[f32],
        colors: &[f32],
        indices: Vec<u32>,
    ) {
        let mesh = MeshData {
            positions: positions
                .as_chunks::<3>()
                .0
                .iter()
                .map(|p| Vec3::from_array(*p))
                .collect(),
            normals: normals
                .as_chunks::<3>()
                .0
                .iter()
                .map(|n| Vec3::from_array(*n))
                .collect(),
            uvs: uvs
                .as_chunks::<2>()
                .0
                .iter()
                .map(|uv| Vec2::from_array(*uv))
                .collect(),
            tangents: tangents
                .as_chunks::<4>()
                .0
                .iter()
                .map(|t| Vec4::from_array(*t))
                .collect(),
            colors: colors
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| Vec4::from_array(*c))
                .collect(),
            indices,
            ..MeshData::default()
        };
        self.running.with(|page, _| {
            let levels = &mut page
                .rocks
                .kit
                .pieces
                .entry(piece as usize)
                .or_default()
                .levels;
            let level = level as usize;
            if levels.len() <= level {
                levels.resize_with(level + 1, Vec::new);
            }
            levels[level].push(RockPart {
                mesh,
                material: material as usize,
            });
        });
    }

    /// Draws the rocks from the kits handed over so far (`docs/rocks.md`),
    /// and adds the chunks shown before again so they draw them too.
    #[wasm_bindgen(js_name = finishRockKit)]
    pub fn finish_rock_kit(&self) {
        self.running.with(|page, live| {
            page.rocks.finished = true;
            if let Some((gpu, state)) = live {
                state.scene.set_rocks(
                    &page.rocks.kit,
                    worldgen_forest::lod_scale(page.profile.name()),
                );
                let ids: Vec<u32> = page.payloads.keys().copied().collect();
                for id in ids {
                    page.upload(state, id);
                }
                warm_up(gpu, state, &page.light);
            }
        });
    }

    /// The meadow kit's atlas: its sRGB RGBA8 mip chain, level 0 first,
    /// levels concatenated.
    #[wasm_bindgen(js_name = setMeadowAtlas)]
    pub fn set_meadow_atlas(&self, width: u32, height: u32, texels: &[u8]) -> Result<(), JsValue> {
        let levels = mip_levels(width, height, texels)
            .ok_or_else(|| js_error("meadow atlas levels are short"))?;
        self.running.with(|page, _| {
            page.meadow.atlas = Some(TextureData {
                width,
                height,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                levels,
                sampler: Sampler::default(),
            });
        });
        Ok(())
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

/// RGBA8 mip levels, level 0 first, from their concatenation; `None` when
/// the texels end inside a level.
fn mip_levels(width: u32, height: u32, texels: &[u8]) -> Option<Vec<Vec<u8>>> {
    let mut levels = Vec::new();
    let (mut w, mut h, mut at) = (width, height, 0usize);
    while at < texels.len() {
        let size = (w * h * 4) as usize;
        levels.push(texels.get(at..at + size)?.to_vec());
        at += size;
        (w, h) = ((w / 2).max(1), (h / 2).max(1));
    }
    Some(levels)
}
