//! The interactive window through render-engine (#123): the viewer owns the
//! window, surface, device and frame loop; render-engine draws the
//! [`ChunkScene`]'s `World` into the surface.

use std::sync::Arc;

use render_engine::{
    grass::GrassView,
    quality::{QualityProfile, ResolvedQuality},
    renderer::{PrepareWork, Renderer, Viewport, Warmup, renderer_limits},
    scene::Scene,
    wind::Wind,
};
use winit::window::Window;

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
}

impl Display {
    /// `outdoor` sets the outdoor light's post effects (#128); the valley
    /// benchmark draws without them.
    pub fn new(
        instance: &wgpu::Instance,
        window: Arc<Window>,
        profile: QualityProfile,
        outdoor: bool,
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
        // depth, the sky's dual-source blend and its filterable float LUTs.
        let features = adapter.features()
            & (wgpu::Features::DEPTH_CLIP_CONTROL
                | wgpu::Features::DUAL_SOURCE_BLENDING
                | wgpu::Features::FLOAT32_FILTERABLE);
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

        let renderer = Renderer::new(&device, &queue, config.format);
        let quality = profile.resolve(&renderer.capabilities());
        let mut viewport = Viewport::new(&renderer, config.width, config.height);
        crate::scene::apply_water(&renderer, &mut viewport, &quality);
        if outdoor {
            for missing in worldgen_light::render::apply_post(&renderer, &mut viewport, &quality) {
                eprintln!("worldgen: {missing}");
            }
        }
        let mut chunks = ChunkScene::new(&renderer);
        if let Some(kit) = crate::outpost_kit::load_or_warn() {
            chunks.set_buildings(&kit, worldgen_outpost::Tier::of_quality(profile.name()));
        }
        // The ground, rocks and trunks' detail normals (#127).
        if let Some(set) = outdoor.then(crate::surface_detail::load_or_warn).flatten() {
            chunks.set_surface_detail(&set);
        }
        Self {
            window,
            surface,
            config,
            device,
            queue,
            renderer,
            viewport,
            chunks,
            quality,
        }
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

    /// Compiles every pipeline the scene draws before the first frame (#157):
    /// its materials, water, grass field and dressed layers, and the sky
    /// where `sky`.
    pub fn warm_up(&self, sky: bool) {
        let warmup = Warmup {
            sky: sky && self.quality.capabilities.sky,
            ..self.chunks.warmup()
        };
        self.renderer.warm_up(&self.viewport, &warmup);
    }

    /// Draws the grass field (#142) at `view`, in a light breeze, or no
    /// field for `None`.
    pub fn set_grass(&mut self, view: Option<GrassView>) {
        self.viewport.set_grass(view);
        self.viewport.set_wind(view.map(|_| Wind::default()));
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
