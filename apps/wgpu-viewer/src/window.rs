//! The interactive window through render-engine (#123): the viewer owns the
//! window, surface, device and frame loop; render-engine draws the
//! [`ChunkScene`]'s `World` into the surface.

use std::{path::PathBuf, sync::Arc};

use render_engine::{
    quality::{QualityProfile, ResolvedQuality},
    renderer::{PrepareWork, Renderer, Viewport, Warmup, renderer_limits},
    scene::Scene,
};
use winit::window::Window;
use worldgen_meadow::Quality as MeadowQuality;

use worldgen_scene::kits::{KitLayer, Kits};

use crate::scene::ChunkScene;

pub struct Display {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: Renderer,
    viewport: Viewport,
    pub chunks: ChunkScene,
    pub quality: ResolvedQuality,
    /// Whether the outdoor light's debanding draws (#128).
    dither: bool,
    /// Where the pipeline cache's bytes go (`crate::pipeline_cache`), and whether this run
    /// stored them once its warm-up finished compiling.
    pipeline_cache: Option<PathBuf>,
    pipelines_stored: bool,
}

impl Display {
    /// `outdoor` sets the outdoor light's post effects (#128) with its
    /// anti-aliasing (#172); the valley benchmark draws without them.
    pub fn new(
        instance: &wgpu::Instance,
        window: Arc<Window>,
        profile: QualityProfile,
        outdoor: Option<worldgen_light::AntiAliasing>,
        kits: &Kits,
        pipeline_cache: bool,
    ) -> Self {
        let surface = instance
            .create_surface(Arc::clone(&window))
            .expect("create wgpu surface");
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .expect("no compatible wgpu adapter");
        // What render-engine uses where the adapter has it: unclipped shadow
        // depth, the sky's dual-source blend and its filterable float LUTs, and the
        // persistent pipeline cache (Vulkan) unless `pipeline_cache` is off.
        let cache_feature = match pipeline_cache {
            true => crate::pipeline_cache::FEATURE,
            false => wgpu::Features::empty(),
        };
        let features = adapter.features()
            & (wgpu::Features::DEPTH_CLIP_CONTROL
                | wgpu::Features::TEXTURE_COMPRESSION_BC
                | wgpu::Features::DUAL_SOURCE_BLENDING
                | wgpu::Features::FLOAT32_FILTERABLE
                | cache_feature);
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("worldgen-viewer"),
            required_features: features,
            required_limits: renderer_limits(&adapter.limits()),
            ..Default::default()
        }))
        .expect("request wgpu device");

        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .expect("surface unsupported by adapter");
        let capabilities = surface.get_capabilities(&adapter);
        if let Some(format) = capabilities.formats.iter().find(|format| format.is_srgb()) {
            config.format = *format;
        }
        config.present_mode = wgpu::PresentMode::AutoVsync;
        surface.configure(&device, &config);

        // A second launch builds its pipelines from the first one's (render-engine #391).
        let cache_path = features
            .contains(crate::pipeline_cache::FEATURE)
            .then(|| crate::pipeline_cache::path(&adapter.get_info()))
            .flatten();
        let cache = cache_path
            .as_deref()
            .and_then(|path| crate::pipeline_cache::open(&device, path));
        let renderer = Renderer::with_pipeline_cache(&device, &queue, config.format, cache);
        // Material pipelines compile in the background (render-engine #339): the window
        // draws from its first frame, each kind of draw once its variant is ready, the
        // forests' kit materials (#155) among them. The route keeps compiling them ahead.
        renderer.set_async_pipelines(true);
        let quality = profile.resolve(&renderer.capabilities());
        let mut viewport = Viewport::new(&renderer, config.width, config.height);
        crate::scene::apply_water_reflections(&renderer, &mut viewport, &quality);
        if let Some(anti_aliasing) = outdoor {
            for missing in worldgen_light::render::apply_post(
                &renderer,
                &mut viewport,
                &quality,
                anti_aliasing,
            ) {
                eprintln!("worldgen: {missing}");
            }
        }
        let mut chunks = ChunkScene::new(&renderer);
        // The buildings (#126); outdoors the ground, rocks and trunks' detail normals and the
        // textured ground (#127).
        let layers: &[KitLayer] = match outdoor {
            Some(_) => &[
                KitLayer::Buildings,
                KitLayer::SurfaceDetail,
                KitLayer::Ground,
            ],
            None => &[KitLayer::Buildings],
        };
        crate::kits::load(&mut chunks, kits, layers, profile);
        let mut display = Self {
            window,
            surface,
            config,
            device,
            queue,
            renderer,
            viewport,
            chunks,
            quality,
            dither: outdoor.is_some(),
            pipeline_cache: cache_path,
            pipelines_stored: false,
        };
        display.apply_view();
        display
    }

    /// The scene's view settings on the viewport (#193): the grass field, the breeze, the
    /// profile's water effects and, outdoors, the debanding, as both browser lanes take them.
    /// Again after the grass field or the kits changed.
    pub fn apply_view(&mut self) {
        let view = self.chunks.view_settings(&self.quality, self.dither);
        self.viewport.set_view_settings(&view);
    }

    /// The view from inside the water `eye` is in, if it is in any.
    pub fn set_water_volume(&mut self, eye: glam::Vec3) {
        self.viewport
            .set_water_volume(self.chunks.water_volume(eye));
    }

    pub fn window(&self) -> &Window {
        &self.window
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
        self.viewport.resize(&self.renderer, width, height);
    }

    /// Starts compiling every pipeline the scene draws (#157): its materials,
    /// water, grass field, dressed layers and the forests' foliage (#155), and
    /// the sky where `sky`; in the background, so the first frame does not
    /// wait for them.
    pub fn warm_up(&self, sky: bool) {
        let warmup = Warmup {
            sky: sky && self.quality.capabilities.sky,
            ..self.chunks.warmup()
        };
        self.renderer.warm_up(&self.viewport, &warmup);
    }

    /// Stores the pipeline cache once the warm-up's background compiles are done, so a later
    /// launch starts from them even if this one does not exit cleanly. Call each frame.
    pub fn store_pipelines_when_compiled(&mut self) {
        if !self.pipelines_stored && self.renderer.pipelines_compiling() == 0 {
            self.pipelines_stored = true;
            self.store_pipelines();
        }
    }

    /// Stores the pipeline cache with every pipeline compiled so far: on exit too, for the
    /// variants that first appeared mid-flight.
    pub fn store_pipelines(&self) {
        if let (Some(cache), Some(path)) = (self.renderer.pipeline_cache(), &self.pipeline_cache) {
            crate::pipeline_cache::store(cache, path);
        }
    }

    /// Draws the grass field (#142) at `quality`, in a light breeze, or no
    /// field for `None`.
    pub fn set_grass_field(&mut self, quality: Option<MeadowQuality>) {
        self.chunks.set_grass_field(quality);
        self.apply_view();
    }

    /// Draws the trees and shrubs (with `forest`; none without, #194) and the rocks from their
    /// kits (#155, `docs/rocks.md`) at the profile's levels of detail, the foliage in the
    /// breeze. Set it before the first chunk arrives.
    pub fn set_plants_and_rocks(&mut self, kits: &Kits, forest: bool, profile: QualityProfile) {
        let layers: &[KitLayer] = match forest {
            true => &[KitLayer::Forest, KitLayer::Rocks],
            false => &[KitLayer::Rocks],
        };
        crate::kits::load(&mut self.chunks, kits, layers, profile);
        self.apply_view();
    }

    /// Draws the shown chunks under `scene` and returns render-engine's
    /// per-frame work.
    pub fn render(&mut self, scene: &Scene) -> PrepareWork {
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                return PrepareWork::default();
            }
            _ => return PrepareWork::default(),
        };
        let target = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        self.renderer
            .prepare(&mut self.viewport, self.chunks.world(), scene, &[]);
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        self.renderer.encode(
            &mut encoder,
            &self.viewport,
            self.chunks.world(),
            &target,
            None,
        );
        self.queue.submit([encoder.finish()]);
        self.window.pre_present_notify();
        self.queue.present(frame);
        self.viewport.work()
    }
}
