//! Headless, reproducible fly-through of the geological valley (#76).
//!
//! A fixed camera route (close-up cliff rocks, a fast flight down the valley
//! floor across chunk borders, a rise to look down-valley at the mountains)
//! is rendered offscreen through render-engine ([`crate::scene`]), in one of
//! two modes:
//!
//! - `lod`: `worldgen-runtime` plans the ring and LOD bands
//!   ([`valley_lod_profile`]); the viewer generates and uploads what it asks.
//! - `reference`: every scene chunk at the tier's full source density,
//!   generated once and kept.
//!
//! A timed run paces frames at the route's rate and records CPU and GPU frame
//! times, triangle counts, generation and upload latency and memory. A
//! capture run instead waits for streaming to settle before each frame,
//! writes stills, comparison frames and an MP4, and compares against a
//! reference capture.
//!
//! The river route (`--river`, [`crate::river`], #123) flies the ordinary world
//! the same way, streamed as the interactive viewer streams it, with every
//! chunk resource drawn and the viewer's lit scene ([`world_scene`]).

use std::{
    fs,
    io::{BufReader, BufWriter, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use glam::Vec3;
use serde_json::{Value, json};
use worldgen_core::{FarTerrain, TerrainSurface, ValleyDensityTier, WorldConfig};
use worldgen_runtime::{FAR_RING, StreamingProfile, WORLD_HORIZON};

use render_engine::{
    headless::Headless,
    quality::QualityProfile,
    renderer::{GrassCounts, Viewport, Warmup},
};
use worldgen_meadow::Quality as MeadowQuality;
use worldgen_scene::kits::KitLayer;

use crate::{
    gpu_timer::GpuTimer,
    quality::{self, FrameQuality},
    scene::{ChunkScene, GrassSource, plain_scene, world_scene},
    scheduler::PoolPolicy,
    streaming::{
        ChunkSource, ChunkStreamer, StreamEvent, in_valley_scene, valley_lod_profile,
        valley_reference_plan,
    },
};

pub const DEFAULT_SEED: &str = "geological valley";
pub(crate) const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
/// Route frame rate: frame `i` shows route time `i / FPS`.
pub(crate) const FPS: u32 = 60;
const ROUTE_SECONDS: f32 = 30.0;
/// Every second route frame goes into the MP4 (30 fps).
pub(crate) const VIDEO_STRIDE: u32 = 2;
/// Every 30th frame is compared with the reference.
pub(crate) const QUALITY_STRIDE: u32 = 30;
/// Timed frames at each acceptance view (#129).
const VIEW_FRAMES: u32 = 120;
/// The ball `--trample` rolls across the review view's grass (#254), as render-engine's
/// `grass_field --trample` does: 1.2 m wide at 4 m/s, 7 m ahead of the eye from 6 m left to
/// 6 m right (3 s), kept at these seconds after its start: rolling, just gone, recovering and
/// stood up again (the plains' 4 s and the dry stalks' 9 s after it passed).
const TRAMPLE_RADIUS: f32 = 0.6;
const TRAMPLE_SPEED: f32 = 4.0;
const TRAMPLE_AHEAD: f32 = 7.0;
const TRAMPLE_HALF_WIDTH: f32 = 6.0;
pub const TRAMPLE_STILLS: [f32; 4] = [1.5, 3.0, 5.0, 12.0];
/// Far plane and fog distance of both modes, metres.
pub const VALLEY_FAR: f32 = 2600.0;
/// Ring radius in 240 m chunks: covers [`VALLEY_FAR`].
pub const VALLEY_RING: i32 = 12;
pub(crate) const STILLS: [(&str, u32); 4] = [
    ("closeup", 150),
    ("transition", 660),
    ("rise", 1380),
    ("mountains", 1740),
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    Lod,
    Reference,
    /// Every scene chunk's `from_grid` cluster hierarchy, drawn through
    /// render-engine with its virtual geometry off: the full source, the
    /// image reference of [`Mode::Cut`] ([`crate::cut`]).
    CutSource,
    /// The same hierarchies through render-engine's virtual geometry cut at
    /// `pixels` of projected error ([`crate::cut`]).
    Cut {
        pixels: f32,
    },
}

impl Mode {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Lod => "lod",
            Self::Reference => "reference",
            Self::CutSource => "cut-source",
            Self::Cut { .. } => "cut",
        }
    }
}

/// Which scene a route flies through.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RouteScene {
    /// The geological valley's detail meshes at a density tier (#76).
    Valley(ValleyDensityTier),
    /// The ordinary world along its river ([`crate::river`], #123).
    River,
}

pub struct RouteOptions {
    pub placement: Option<crate::landform::Placement>,
    pub studio: Option<(PathBuf, String)>,
    pub scene: RouteScene,
    pub mode: Mode,
    pub seed: String,
    pub out: PathBuf,
    pub width: u32,
    pub height: u32,
    pub workers: usize,
    /// The generation pool's policy (#37).
    pub policy: PoolPolicy,
    pub capture: bool,
    pub compare: Option<PathBuf>,
    /// The river route's render-engine quality profile, and its outdoor light
    /// (#128): a preset at an hour of the day.
    pub quality: QualityProfile,
    pub light: worldgen_light::Preset,
    pub hour: f32,
    /// Draws the clear presets without render-engine's atmosphere, as a device
    /// without it does (`SceneLight::without_atmosphere`): the fallback's evidence.
    pub no_atmosphere: bool,
    /// Draws the simplified far terrain beyond the streamed chunks (#150);
    /// without it the light fades the ring's edge as before.
    pub far: bool,
    /// The river route's meadow quality (#125); `None` draws no grass.
    pub grass: Option<MeadowQuality>,
    /// What draws the river route's grass (#142).
    pub grass_source: GrassSource,
    /// Where the meadow kit was fetched to.
    pub meadow_kit: PathBuf,
    /// Adds building close-ups and distance shots to the river route's
    /// views (#146, `worldgen_core::building_views`).
    pub building_shots: bool,
    /// Draws the river route's trees and shrubs from the Greyhaven kits
    /// (#155); without it (`--no-forest`), none (#194).
    pub forest: bool,
    /// Keeps the river route's ground in its vertex colours (`--plain-ground`):
    /// without the terrain kit's textures (#127).
    pub plain_ground: bool,
    /// Streams every river route chunk at the finest level (`--finest`, #158): the image
    /// reference for the coarse rings and their normal maps.
    pub finest: bool,
    /// A review view flown after the river route's views (#168, `--view`).
    pub view: Option<ReviewView>,
    /// Rolls a ball across the review view's grass after its still and keeps stills of its
    /// trail as it recovers (#254, `--trample`, [`TRAMPLE_STILLS`]).
    pub trample: bool,
    /// How the river route's edges are smoothed (#172, `--aa`).
    pub anti_aliasing: worldgen_light::AntiAliasing,
    /// A pipeline cache file (`--pipeline-cache FILE`, render-engine #391): read before the
    /// warm-up if it exists, written after it. Without one every pipeline compiles, as on a
    /// first launch, so the warm-up stays comparable between runs.
    pub pipeline_cache: Option<PathBuf>,
}

/// A review view of one spot (#168, `--view X,Z,YAW,PITCH[,HEIGHT]`): where it stands
/// (m) and where it looks (radians, yaw from +x towards +z), at eye height or HEIGHT m up
/// (`worldgen_core::review_view`, `review_view_above`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReviewView {
    pub x: f32,
    pub z: f32,
    pub yaw: f32,
    pub pitch: f32,
    /// The eye's height above the ground (m, the optional fifth value); `None` stands.
    pub height: Option<f32>,
}

impl ReviewView {
    pub fn of(self, world: WorldConfig) -> worldgen_core::AcceptanceView {
        match self.height {
            Some(height) => worldgen_core::review_view_above(
                world, self.x, self.z, self.yaw, self.pitch, height,
            ),
            None => worldgen_core::review_view(world, self.x, self.z, self.yaw, self.pitch),
        }
    }
}

impl RouteOptions {
    /// The valley's density tier; only valley routes have one.
    pub fn tier(&self) -> ValleyDensityTier {
        match self.scene {
            RouteScene::Valley(tier) => tier,
            RouteScene::River => panic!("the river route has no valley tier"),
        }
    }
}

/// The streamed ring's reach: the fog distance without the far terrain
/// (`--no-far`, #150).
pub const WORLD_FAR: f32 = worldgen_runtime::WORLD_FAR;

#[derive(Debug, Clone, Copy)]
pub struct Pose {
    pub position: Vec3,
    pub yaw: f32,
    pub pitch: f32,
}

impl Pose {
    pub fn forward(&self) -> Vec3 {
        Vec3::new(
            self.yaw.cos() * self.pitch.cos(),
            self.pitch.sin(),
            self.yaw.sin() * self.pitch.cos(),
        )
    }
}

/// Route key: time, distance along the valley (world z), offset across it
/// from the valley axis, height above the ground, yaw and pitch.
struct Key {
    t: f32,
    z: f32,
    across: f32,
    above: f32,
    yaw: f32,
    pitch: f32,
}

const KEYS: [Key; 6] = [
    // Close-up: slowly along the foot of the east cliff, looking at it.
    Key {
        t: 0.0,
        z: -1720.0,
        across: 22.0,
        above: 3.0,
        yaw: 0.35,
        pitch: 0.12,
    },
    Key {
        t: 6.0,
        z: -1660.0,
        across: 22.0,
        above: 3.0,
        yaw: 0.35,
        pitch: 0.12,
    },
    // Turn down the valley and fly fast over the floor across chunk borders.
    Key {
        t: 7.5,
        z: -1630.0,
        across: 0.0,
        above: 12.0,
        yaw: std::f32::consts::FRAC_PI_2,
        pitch: -0.05,
    },
    Key {
        t: 18.0,
        z: -220.0,
        across: 0.0,
        above: 14.0,
        yaw: std::f32::consts::FRAC_PI_2,
        pitch: -0.05,
    },
    // Rise above the rims and look down the valley at the mountains.
    Key {
        t: 26.0,
        z: 80.0,
        across: -30.0,
        above: 320.0,
        yaw: std::f32::consts::FRAC_PI_2 + 0.15,
        pitch: -0.22,
    },
    Key {
        t: 30.0,
        z: 140.0,
        across: -40.0,
        above: 360.0,
        yaw: std::f32::consts::FRAC_PI_2 - 0.25,
        pitch: -0.25,
    },
];

/// The route's camera pose at every frame. A pure function of the seed.
pub fn valley_route(world: WorldConfig) -> Vec<Pose> {
    let surface = TerrainSurface::new(world).geological_valley();
    let frames = (ROUTE_SECONDS * FPS as f32) as usize;

    // Valley axis: the lowest point across the valley, every 20 m, smoothed.
    let axis_z: Vec<f32> = (0..=120).map(|i| -1900.0 + i as f32 * 20.0).collect();
    let raw: Vec<f32> = axis_z
        .iter()
        .map(|&z| {
            (0..=80)
                .map(|i| -200.0 + i as f32 * 2.0)
                .min_by(|a, b| surface.height(*a, z).total_cmp(&surface.height(*b, z)))
                .expect("samples")
        })
        .collect();
    let axis: Vec<f32> = (0..raw.len())
        .map(|i| {
            let window = &raw[i.saturating_sub(4)..(i + 5).min(raw.len())];
            window.iter().sum::<f32>() / window.len() as f32
        })
        .collect();
    let axis_at = |z: f32| {
        let position = ((z - axis_z[0]) / 20.0).clamp(0.0, (axis.len() - 1) as f32);
        let index = (position.floor() as usize).min(axis.len() - 2);
        let fraction = position - index as f32;
        axis[index] + (axis[index + 1] - axis[index]) * fraction
    };
    // Highest ground around a point: the detail mesh rises up to 2.2 m above
    // the surface and leans up to 4.4 m out of it.
    let ground_max = |x: f32, z: f32| {
        [(0.0, 0.0), (6.0, 0.0), (-6.0, 0.0), (0.0, 6.0), (0.0, -6.0)]
            .iter()
            .map(|(dx, dz)| surface.height(x + dx, z + dz))
            .fold(f32::MIN, f32::max)
            + 2.2
    };

    let mut poses: Vec<Pose> = (0..frames)
        .map(|frame| {
            let t = frame as f32 / FPS as f32;
            let segment = KEYS
                .windows(2)
                .find(|pair| t <= pair[1].t)
                .unwrap_or(&KEYS[KEYS.len() - 2..]);
            let (a, b) = (&segment[0], &segment[1]);
            let s = ((t - a.t) / (b.t - a.t)).clamp(0.0, 1.0);
            let lerp = |p: f32, q: f32| p + (q - p) * s;
            let z = lerp(a.z, b.z);
            let x = axis_at(z) + lerp(a.across, b.across);
            Pose {
                position: Vec3::new(x, ground_max(x, z) + lerp(a.above, b.above), z),
                yaw: lerp(a.yaw, b.yaw),
                pitch: lerp(a.pitch, b.pitch),
            }
        })
        .collect();
    // Smooth the height so the camera does not bob over rubble, then keep
    // it clear of the ground.
    let heights: Vec<f32> = poses.iter().map(|pose| pose.position.y).collect();
    for (index, pose) in poses.iter_mut().enumerate() {
        let window = &heights[index.saturating_sub(15)..(index + 16).min(heights.len())];
        let smoothed = window.iter().sum::<f32>() / window.len() as f32;
        let floor = ground_max(pose.position.x, pose.position.z) + 1.0;
        pose.position.y = smoothed.max(floor);
    }
    poses
}

pub(crate) struct Offscreen {
    color: wgpu::Texture,
    pub(crate) color_view: wgpu::TextureView,
    readback: wgpu::Buffer,
    padded_row: u32,
}

impl Offscreen {
    pub(crate) fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let color = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("route frame"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: COLOR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let padded_row = (width * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("route readback"),
            size: u64::from(padded_row) * u64::from(height),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            color_view: color.create_view(&wgpu::TextureViewDescriptor::default()),
            color,
            readback,
            padded_row,
        }
    }

    pub(crate) fn copy_out(&self, encoder: &mut wgpu::CommandEncoder) {
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.color,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &self.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.padded_row),
                    rows_per_image: None,
                },
            },
            self.color.size(),
        );
    }

    /// Tightly packed RGBA8 of the last copied frame.
    pub(crate) fn read(&self, device: &wgpu::Device) -> Vec<u8> {
        let size = self.color.size();
        self.readback.map_async(wgpu::MapMode::Read, .., |result| {
            result.expect("map route frame");
        });
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("poll route frame");
        let mut pixels = Vec::with_capacity((size.width * size.height * 4) as usize);
        {
            let view = self.readback.get_mapped_range(..).expect("mapped frame");
            for row in view.chunks(self.padded_row as usize) {
                pixels.extend_from_slice(&row[..(size.width * 4) as usize]);
            }
        }
        self.readback.unmap();
        pixels
    }
}

/// Running statistics of the streamed chunks.
#[derive(Default)]
struct StreamStats {
    generate_ms: Vec<f64>,
    upload_ms: Vec<f64>,
    /// Request to resident (generated and uploaded) per chunk.
    latency_ms: Vec<f64>,
    uploaded_bytes: u64,
    uploaded_chunks: u64,
    evicted_chunks: u64,
}

impl StreamStats {
    fn apply(&mut self, chunks: &mut ChunkScene, streamer: &mut ChunkStreamer) {
        for event in streamer.poll() {
            match event {
                StreamEvent::Loaded {
                    key,
                    payload,
                    generate_ms,
                    requested,
                } => {
                    if payload.is_empty() {
                        continue;
                    }
                    let upload = chunks.accept(key, &payload);
                    self.generate_ms.push(generate_ms);
                    self.upload_ms.push(upload.ms);
                    self.latency_ms
                        .push(requested.elapsed().as_secs_f64() * 1000.0);
                    self.uploaded_bytes += upload.bytes;
                    self.uploaded_chunks += 1;
                }
                StreamEvent::Evicted(key) => {
                    chunks.evict(key);
                    self.evicted_chunks += 1;
                }
            }
        }
    }
}

struct FrameRecord {
    frame: u32,
    cpu_ms: f64,
    gpu_ms: Option<f64>,
    gpu_geometry_ms: Option<f64>,
    /// GPU ms per pass label (#155).
    gpu_passes: Vec<(String, f64)>,
    /// Main-view triangles after render-engine's culling.
    triangles: u64,
    shadow_triangles: u64,
    skirt_triangles: u64,
    shown_chunks: u32,
    visible_instances: u32,
    draws: u32,
    instance_edits: u32,
    /// Meadow patches shown (before culling) and their instance edits.
    meadow_patches: u32,
    meadow_edits: u32,
    /// Main-thread milliseconds of the meadow update and of render-engine's
    /// `prepare`.
    meadow_ms: f64,
    /// Grass field tiles in view and the candidate blades its placement
    /// tested (#142).
    grass_tiles: u32,
    grass_candidates: u64,
    prepare_ms: f64,
    resident_triangles: u64,
    resident_bytes: u64,
    missing_chunks: u32,
    fallback_chunks: u32,
    absent_chunks: usize,
    uncovered_chunks: u32,
    resident_chunks: usize,
    in_flight: usize,
    /// Generation jobs waiting for a worker and running.
    pending: usize,
    running: usize,
}

/// Pull back and return at constant relative speed. Climb above the focus
/// rather than flying outside the streamed ring and unloading its ground.
fn studio_flight(route: &mut [Pose], center: Vec3, first: f32, last: f32) {
    let near = first * 0.21;
    let far = last * 1.1;
    let end = (route.len() - 1) as f32;
    for (i, pose) in route.iter_mut().enumerate() {
        let progress = i as f32 / end;
        let t = 1.0 - (2.0 * progress - 1.0).abs();
        let distance = near * (far / near).powf(t);
        let azimuth = (progress - 0.5) * 1.5;
        let horizontal = 1.5 * worldgen_runtime::CHUNK_SIZE;
        let slope = (0.65_f32.powi(2) + (distance / horizontal).powi(2)).sqrt();
        let direction = -Vec3::new(azimuth.sin(), slope, azimuth.cos()).normalize();
        *pose = Pose {
            position: center - direction * distance,
            yaw: direction.z.atan2(direction.x),
            pitch: direction.y.asin(),
        };
    }
}

pub fn landform_pose(
    surface: &TerrainSurface,
    placement: &crate::landform::Placement,
    t: f32,
) -> Pose {
    let [x, z] = placement.center;
    let target = Vec3::new(x, surface.height(x, z), z);
    let angle = -0.8 + 3.2 * t;
    let radius = placement.scale * (24. + 15. * (t * std::f32::consts::PI).sin());
    let position = target + Vec3::new(angle.sin() * radius, radius * 0.56, angle.cos() * radius);
    let forward = (target - position).normalize();
    Pose {
        position,
        yaw: forward.z.atan2(forward.x),
        pitch: forward.y.asin(),
    }
}

pub fn run(options: &RouteOptions) -> Result<Value, &'static str> {
    if matches!(options.mode, Mode::Cut { .. } | Mode::CutSource) {
        return Ok(crate::cut::run(options));
    }
    fs::create_dir_all(&options.out).expect("create route output directory");
    let world = WorldConfig::from_seed_text(&options.seed);
    let river = options.scene == RouteScene::River;
    // Fail before flying when a required subject cannot be inspected.
    let views = if river && options.studio.is_none() && options.placement.is_none() {
        let mut views = worldgen_core::acceptance_views(world, worldgen_runtime::CHUNK_SIZE)?;
        if options.building_shots {
            // Building close-ups and distance shots after them (#146).
            views.extend(worldgen_core::building_views(
                world,
                worldgen_runtime::CHUNK_SIZE,
                6,
            ));
        }
        // A review view of one spot last (#168).
        views.extend(options.view.map(|view| view.of(world)));
        views
    } else {
        Vec::new()
    };
    let (mut route, far, stills) = if river {
        (
            crate::river::river_route(world),
            if options.far {
                WORLD_HORIZON
            } else {
                WORLD_FAR
            },
            if options.studio.is_some() {
                [
                    ("near", 0),
                    ("pullback", 450),
                    ("far", 900),
                    ("return", 1350),
                ]
            } else {
                crate::river::STILLS
            },
        )
    } else {
        (valley_route(world), VALLEY_FAR, STILLS)
    };
    let surface = crate::landform::surface(world, options.placement.as_ref());
    if let Some(placement) = &options.placement {
        let last = (route.len() - 1) as f32;
        for (i, pose) in route.iter_mut().enumerate() {
            *pose = landform_pose(&surface, placement, i as f32 / last);
        }
    }
    let in_scene = |coord| river || in_valley_scene(coord);

    let (headless, cache_read) = match &options.pipeline_cache {
        Some(path) => crate::pipeline_cache::headless(path),
        None => (
            Headless::new().expect("a wgpu adapter for render-engine"),
            false,
        ),
    };
    let renderer = headless.renderer();
    let (device, queue) = (renderer.device(), renderer.queue());
    let mut chunks = ChunkScene::new(renderer);
    // The simplified far terrain beyond the streamed chunks (#150).
    if river && options.far {
        chunks.set_far_terrain(FarTerrain::new(
            surface.clone(),
            FAR_RING,
            worldgen_runtime::CHUNK_SIZE,
        ));
    }
    // The kits, through render-engine's kit reader (docs/ownership.md).
    let kits = crate::kits::open(&options.meadow_kit);
    if river {
        // The ordinary world's buildings (#126), the ground, rocks and trunks' detail normals
        // and the textured ground (#127).
        let mut layers = vec![KitLayer::Buildings, KitLayer::SurfaceDetail];
        if !options.plain_ground {
            layers.push(KitLayer::Ground);
        }
        crate::kits::load(&mut chunks, &kits, &layers, options.quality);
    }
    // The trees and shrubs from the Greyhaven kits (#155).
    let forest_start_bytes = chunks.world().work().upload_bytes;
    let forest_started = Instant::now();
    if river && options.forest {
        crate::kits::load(&mut chunks, &kits, &[KitLayer::Forest], options.quality);
    }
    let forest_load_ms = forest_started.elapsed().as_secs_f64() * 1000.0;
    let forest_bytes = chunks.world().work().upload_bytes - forest_start_bytes;
    // The rocks from asset-tooling's rock kits (docs/rocks.md).
    let rocks_started = Instant::now();
    if river {
        crate::kits::load(&mut chunks, &kits, &[KitLayer::Rocks], options.quality);
    }
    let rocks_load_ms = rocks_started.elapsed().as_secs_f64() * 1000.0;
    let meadow_started = Instant::now();
    let meadow_kit = river
        .then(|| crate::kits::meadow(&kits, options.grass, chunks.kit_encoding()))
        .flatten();
    if river && options.grass_source == GrassSource::Field {
        chunks.set_grass_field(options.grass);
    }
    if let Some(kit) = &meadow_kit {
        chunks.set_meadow(options.grass.map(|quality| (kit, quality)));
    }
    let meadow_load_ms = meadow_started.elapsed().as_secs_f64() * 1000.0;
    let mut preview = options.studio.as_ref().map(|(dir, key)| {
        let preview = crate::studio_preview(
            dir,
            &TerrainSurface::new(world),
            &mut chunks,
            options.quality,
        );
        let Some((center, switches @ [first, ..])) = preview.focus(key) else {
            crate::usage("--focus needs a model with at least two eligible levels");
        };
        studio_flight(&mut route, center, *first, switches[switches.len() - 1]);
        preview
    });
    let mut fading = Vec::new();
    let mut viewport = Viewport::new(renderer, options.width, options.height);
    let quality = options.quality.resolve(&renderer.capabilities());
    // The scene's view settings, as both browser lanes take them (#193): the grass field and
    // the forests' foliage in a light breeze (#155), the profile's water effects and, outdoors,
    // the debanding.
    viewport.set_view_settings(&chunks.view_settings(&quality, river));
    crate::scene::apply_water_reflections(renderer, &mut viewport, &quality);
    let light = worldgen_light::scene_light(options.light, options.hour, far);
    let light = if options.no_atmosphere {
        light.without_atmosphere()
    } else {
        light
    };
    let missing_post = if river {
        worldgen_light::render::apply_post(renderer, &mut viewport, &quality, options.anti_aliasing)
    } else {
        Vec::new()
    };
    // Every pipeline the route draws, compiled before its first frame (#157).
    let warm_up_started = Instant::now();
    let warm_up_pipelines = renderer.warm_up(
        &viewport,
        &Warmup {
            sky: river && light.sky.is_some() && quality.capabilities.sky,
            ..chunks.warmup()
        },
    );
    let warm_up_ms = warm_up_started.elapsed().as_secs_f64() * 1000.0;
    // What the warm-up compiled, for the next run's (render-engine #391).
    let cache_stored = match (&options.pipeline_cache, renderer.pipeline_cache()) {
        (Some(path), Some(cache)) => crate::pipeline_cache::store(cache, path),
        _ => None,
    };
    let pipeline_cache = match (&options.pipeline_cache, renderer.pipeline_cache()) {
        (None, _) => "none",
        (Some(_), None) => "unsupported",
        (Some(_), Some(_)) if cache_read => "read",
        (Some(_), Some(_)) => "empty",
    };
    let target = Offscreen::new(device, options.width, options.height);
    // The passes that draw the scene's geometry: shadows, the lit parts and water.
    let mut timer = GpuTimer::new(device, queue, |label| {
        label == "shadow" || label.starts_with("lit") || label == "water" || label == "grass"
    });
    let frame_scene = |pose: &Pose, time: f32| {
        if river {
            world_scene(pose.position, pose.forward(), &light, time, &quality)
        } else {
            plain_scene(pose.position, pose.forward())
        }
    };

    let mut streamer = match (options.scene, options.mode) {
        (RouteScene::River, Mode::Lod) => ChunkStreamer::new(
            ChunkSource::World(
                surface.clone(),
                crate::kits::plant_fit(&kits, options.forest),
            ),
            if options.finest {
                StreamingProfile::WORLD.finest()
            } else {
                StreamingProfile::WORLD
            },
            options.workers,
            options.policy,
        ),
        (RouteScene::Valley(tier), Mode::Lod) => ChunkStreamer::new(
            ChunkSource::Valley {
                world,
                skirts: true,
            },
            valley_lod_profile(tier, VALLEY_RING),
            options.workers,
            options.policy,
        ),
        (RouteScene::Valley(tier), Mode::Reference) => ChunkStreamer::fixed(
            ChunkSource::Valley {
                world,
                skirts: false,
            },
            valley_reference_plan(tier),
            options.workers,
        ),
        (RouteScene::River, _) => unreachable!("the river route streams the runtime's LOD"),
        (_, Mode::CutSource | Mode::Cut { .. }) => unreachable!("cut modes run in crate::cut"),
    };
    let mut stats = StreamStats::default();

    // Initial load: everything the first pose needs.
    let load_started = Instant::now();
    streamer.update_view(route[0].position.x, route[0].position.z);
    // Coverage (#38): until every desired in-scene chunk shows some LOD.
    let mut coverage_ms = None;
    loop {
        stats.apply(&mut chunks, &mut streamer);
        if coverage_ms.is_none() && missing_in_scene(&chunks, &streamer, in_scene) == 0 {
            coverage_ms = Some(load_started.elapsed().as_secs_f64() * 1000.0);
        }
        if streamer.diagnostics().in_flight_chunks == 0 {
            break;
        }
        thread::sleep(Duration::from_millis(1));
    }
    let initial_load_ms = load_started.elapsed().as_secs_f64() * 1000.0;
    let initial = (
        stats.generate_ms.len(),
        chunks.resident_triangles_and_bytes(),
        rss_kib(),
        stats.uploaded_bytes,
    );
    let mut peak_vram_mib = gpu_memory_mib();

    // The sky's colour in a frame of the plain scene: what hole detection
    // takes for "no terrain" (the river's sky has no single colour).
    let sky = {
        let mut up = plain_scene(Vec3::new(0.0, 5000.0, 0.0), Vec3::Y);
        up.camera.target = up.camera.eye + Vec3::new(1.0, 1.0, 0.0);
        renderer.prepare(&mut viewport, chunks.world(), &up, &[]);
        let mut encoder = device.create_command_encoder(&Default::default());
        renderer.encode(
            &mut encoder,
            &viewport,
            chunks.world(),
            &target.color_view,
            None,
        );
        target.copy_out(&mut encoder);
        queue.submit([encoder.finish()]);
        let pixels = target.read(device);
        [pixels[0], pixels[1], pixels[2]]
    };
    let mut video = options.capture.then(|| {
        spawn_video(
            &options.out.join("route.mp4"),
            options.width,
            options.height,
        )
    });
    let frames_dir = options.out.join("frames");
    let stills_dir = options.out.join("stills");
    if options.capture {
        fs::create_dir_all(&frames_dir).expect("create frames directory");
        fs::create_dir_all(&stills_dir).expect("create stills directory");
    }

    let mut records = Vec::with_capacity(route.len());
    let mut qualities: Vec<(u32, FrameQuality)> = Vec::new();
    let mut peak_resident_bytes = 0;
    let mut peak_rss_kib = 0;
    let mut peak_viewport = viewport.memory();
    let route_started = Instant::now();
    for (index, pose) in route.iter().enumerate() {
        let frame = index as u32;
        if !options.capture {
            let deadline =
                route_started + Duration::from_secs_f64(f64::from(frame) / f64::from(FPS));
            if let Some(wait) = deadline.checked_duration_since(Instant::now()) {
                thread::sleep(wait);
            }
        }
        let video_frame = frame.is_multiple_of(VIDEO_STRIDE);
        let quality_frame = frame.is_multiple_of(QUALITY_STRIDE);
        let still = stills
            .iter()
            .find(|(_, at)| *at == frame)
            .map(|(name, _)| *name);
        let read_frame = options.capture && (video_frame || quality_frame || still.is_some());

        let started = Instant::now();
        streamer.update_view(pose.position.x, pose.position.z);
        if read_frame {
            settle(&mut chunks, &mut streamer, &mut stats);
        } else {
            stats.apply(&mut chunks, &mut streamer);
        }
        let (selection, shown) = chunks.present(
            streamer.center(),
            streamer
                .desired()
                .iter()
                .filter(|planned| in_scene(planned.coord)),
            read_frame,
        );
        let meadow_started = Instant::now();
        let meadow = chunks.update_meadow(pose.position);
        let building_edits = chunks.update_buildings(pose.position);
        let forest = chunks.update_forest(pose.position);
        let studio_edits = preview.as_mut().map_or(0, |preview| {
            let edits = preview.update(chunks.world_mut(), pose.position);
            let (_, key) = options.studio.as_ref().expect("preview has a focus");
            if preview.fading(key) {
                fading.push(index);
            }
            edits
        });
        let rocks = chunks.update_rocks(pose.position);
        let meadow_ms = meadow_started.elapsed().as_secs_f64() * 1000.0;
        let scene = frame_scene(pose, frame as f32 / FPS as f32);
        let prepare_started = Instant::now();
        renderer.prepare(&mut viewport, chunks.world(), &scene, &[]);
        let prepare_ms = prepare_started.elapsed().as_secs_f64() * 1000.0;
        let work = viewport.work();
        let grass = viewport.grass_work();
        let mut encoder = device.create_command_encoder(&Default::default());
        renderer.encode(
            &mut encoder,
            &viewport,
            chunks.world(),
            &target.color_view,
            timer.as_ref().map(GpuTimer::stamps),
        );
        if let Some(timer) = timer.as_mut() {
            timer.resolve(device, &mut encoder, &viewport, frame);
        }
        if read_frame {
            target.copy_out(&mut encoder);
        }
        queue.submit([encoder.finish()]);
        if let Some(timer) = timer.as_mut() {
            timer.after_submit();
        }
        let cpu_ms = started.elapsed().as_secs_f64() * 1000.0;
        device.poll(wgpu::PollType::Poll).expect("device poll");
        if let Some(timer) = timer.as_mut() {
            timer.collect();
        }

        let (resident_triangles, resident_bytes) = chunks.resident_triangles_and_bytes();
        let pool = streamer.pool();
        peak_resident_bytes = peak_resident_bytes.max(resident_bytes);
        if frame.is_multiple_of(60) {
            peak_rss_kib = peak_rss_kib.max(rss_kib().0);
            peak_vram_mib = peak_vram_mib.max(gpu_memory_mib());
            let memory = viewport.memory();
            let bytes = |m: &render_engine::renderer::ViewportMemory| {
                m.gpu_buffer_bytes
                    + m.water_texture_bytes
                    + m.water_reflection_texture_bytes
                    + m.grass_bytes
            };
            if bytes(&memory) > bytes(&peak_viewport) {
                peak_viewport = memory;
            }
        }
        records.push(FrameRecord {
            frame,
            cpu_ms,
            gpu_ms: None,
            gpu_geometry_ms: None,
            gpu_passes: Vec::new(),
            triangles: work.cpu_triangles,
            shadow_triangles: work.cpu_shadow_triangles,
            skirt_triangles: shown.skirt_triangles,
            shown_chunks: selection.keys.len() as u32,
            visible_instances: work.visible,
            draws: work.draws,
            instance_edits: studio_edits
                + shown.instance_edits
                + building_edits
                + forest.edits
                + rocks.edits,
            meadow_patches: meadow.patches,
            meadow_edits: meadow.edits,
            meadow_ms,
            grass_tiles: grass.tiles,
            grass_candidates: grass.candidates,
            prepare_ms,
            resident_triangles,
            resident_bytes,
            missing_chunks: selection.missing,
            fallback_chunks: selection.fallback,
            absent_chunks: selection.absent.len(),
            uncovered_chunks: chunks.uncovered(&selection),
            resident_chunks: chunks.resident_chunks(),
            in_flight: streamer.diagnostics().in_flight_chunks,
            pending: pool.pending,
            running: pool.running,
        });

        if read_frame {
            let pixels = target.read(device);
            if video_frame && let Some((_, stdin)) = video.as_mut() {
                stdin.write_all(&pixels).expect("write video frame");
            }
            if let Some(name) = still {
                write_png(&stills_dir.join(format!("{name}.png")), &pixels, options);
            }
            if quality_frame {
                let path = frames_dir.join(format!("{frame:04}.png"));
                if let Some(reference) = &options.compare {
                    let (reference, width, height) =
                        read_png(&reference.join("frames").join(format!("{frame:04}.png")));
                    assert_eq!((width, height), (options.width, options.height));
                    qualities.push((
                        frame,
                        quality::compare(&reference, &pixels, width as usize, height as usize, sky),
                    ));
                }
                write_png(&path, &pixels, options);
            }
        }
    }
    let route_wall_ms = route_started.elapsed().as_secs_f64() * 1000.0;

    // The scene acceptance views (#129): after the flight, settle at each
    // close view, time VIEW_FRAMES frames of it and, in a capture run, keep
    // its last frame as a still.
    let mut view_records: Vec<Vec<FrameRecord>> = Vec::with_capacity(views.len());
    // How many buildings each view drew at each level of detail (#146).
    let mut view_levels = Vec::with_capacity(views.len());
    // How many plants each view drew at each level, and how many cross-faded (#155).
    let mut view_forest = Vec::with_capacity(views.len());
    // How many kit rocks each view drew at each level, how many it left out, and its
    // instances by layer (docs/rocks.md).
    let mut view_rocks = Vec::with_capacity(views.len());
    // The grass field's blades at each view's last frame, and the share each list kept (#172).
    let mut view_blades: Vec<Option<GrassCounts>> = Vec::with_capacity(views.len());
    let view_time = route.len() as f32 / FPS as f32;
    for (index, view) in views.iter().enumerate() {
        let pose = Pose {
            position: Vec3::from(view.pose.position),
            yaw: view.pose.yaw,
            pitch: view.pose.pitch,
        };
        streamer.update_view(pose.position.x, pose.position.z);
        let settle_started = Instant::now();
        settle(&mut chunks, &mut streamer, &mut stats);
        let settle_ms = settle_started.elapsed().as_secs_f64() * 1000.0;
        // A cut to another spot: temporal anti-aliasing's history starts over.
        viewport.reset_temporal_history();
        let mut blades = None;
        let mut frames = Vec::with_capacity(VIEW_FRAMES as usize);
        for step in 0..VIEW_FRAMES {
            let frame = route.len() as u32 + index as u32 * VIEW_FRAMES + step;
            let last = step + 1 == VIEW_FRAMES;
            let started = Instant::now();
            stats.apply(&mut chunks, &mut streamer);
            let (selection, shown) = chunks.present(streamer.center(), streamer.desired(), true);
            let meadow = chunks.update_meadow(pose.position);
            chunks.update_buildings(pose.position);
            let forest = chunks.update_forest(pose.position);
            let rocks = chunks.update_rocks(pose.position);
            let scene = frame_scene(&pose, view_time);
            renderer.prepare(&mut viewport, chunks.world(), &scene, &[]);
            let work = viewport.work();
            let grass = viewport.grass_work();
            let mut encoder = device.create_command_encoder(&Default::default());
            renderer.encode(
                &mut encoder,
                &viewport,
                chunks.world(),
                &target.color_view,
                timer.as_ref().map(GpuTimer::stamps),
            );
            if let Some(timer) = timer.as_mut() {
                timer.resolve(device, &mut encoder, &viewport, frame);
            }
            let read = options.capture && last;
            if read {
                target.copy_out(&mut encoder);
            }
            queue.submit([encoder.finish()]);
            if let Some(timer) = timer.as_mut() {
                timer.after_submit();
            }
            let cpu_ms = started.elapsed().as_secs_f64() * 1000.0;
            device.poll(wgpu::PollType::Poll).expect("device poll");
            if let Some(timer) = timer.as_mut() {
                timer.collect();
            }
            let (resident_triangles, resident_bytes) = chunks.resident_triangles_and_bytes();
            frames.push(FrameRecord {
                frame,
                cpu_ms,
                gpu_ms: None,
                gpu_geometry_ms: None,
                gpu_passes: Vec::new(),
                triangles: work.cpu_triangles,
                shadow_triangles: work.cpu_shadow_triangles,
                skirt_triangles: shown.skirt_triangles,
                shown_chunks: selection.keys.len() as u32,
                visible_instances: work.visible,
                draws: work.draws,
                instance_edits: shown.instance_edits + forest.edits + rocks.edits,
                meadow_patches: meadow.patches,
                meadow_edits: meadow.edits,
                meadow_ms: 0.0,
                grass_tiles: grass.tiles,
                grass_candidates: grass.candidates,
                prepare_ms: settle_ms,
                resident_triangles,
                resident_bytes,
                missing_chunks: selection.missing,
                fallback_chunks: selection.fallback,
                absent_chunks: selection.absent.len(),
                uncovered_chunks: chunks.uncovered(&selection),
                resident_chunks: chunks.resident_chunks(),
                in_flight: streamer.diagnostics().in_flight_chunks,
                pending: 0,
                running: 0,
            });
            if read {
                let pixels = target.read(device);
                write_png(
                    &stills_dir.join(format!("{}.png", view.name)),
                    &pixels,
                    options,
                );
            }
            if last {
                blades = pollster::block_on(renderer.read_grass_counts(&viewport));
            }
        }
        view_records.push(frames);
        view_blades.push(blades);
        view_levels.push(chunks.building_levels());
        view_forest.push(chunks.forest_levels());
        view_rocks.push((chunks.rock_levels(), chunks.shown_instances()));
    }

    // The trail a ball leaves through the review view's grass (#254, `--trample`): rolled across
    // the view from its still on, the scene's clock running, its stills kept as it recovers.
    // Untimed: no frame record, no GPU timer.
    let review = options.view.and(views.last());
    if let (true, Some(view)) = (options.trample, review) {
        let pose = Pose {
            position: Vec3::from(view.pose.position),
            yaw: view.pose.yaw,
            pitch: view.pose.pitch,
        };
        let ball = worldgen_scene::trample::RollingBall::across(
            pose.position,
            pose.forward(),
            TRAMPLE_AHEAD,
            TRAMPLE_HALF_WIDTH,
            TRAMPLE_SPEED,
            TRAMPLE_RADIUS,
        );
        let last = TRAMPLE_STILLS[TRAMPLE_STILLS.len() - 1];
        let mut kept = 0;
        for step in 0..=(last * FPS as f32).round() as u32 {
            let seconds = step as f32 / FPS as f32;
            let rolling = ball.interactor(seconds, |x, z| chunks.grass_ground_at(x, z));
            chunks.set_grass_interactors(rolling.as_slice());
            stats.apply(&mut chunks, &mut streamer);
            chunks.present(streamer.center(), streamer.desired(), true);
            chunks.update_meadow(pose.position);
            chunks.update_buildings(pose.position);
            chunks.update_forest(pose.position);
            chunks.update_rocks(pose.position);
            let scene = frame_scene(&pose, view_time + seconds);
            renderer.prepare(&mut viewport, chunks.world(), &scene, &[]);
            let mut encoder = device.create_command_encoder(&Default::default());
            renderer.encode(
                &mut encoder,
                &viewport,
                chunks.world(),
                &target.color_view,
                None,
            );
            let still = TRAMPLE_STILLS
                .get(kept)
                .filter(|&&at| seconds + 0.5 / FPS as f32 >= at)
                .copied();
            if options.capture && still.is_some() {
                target.copy_out(&mut encoder);
            }
            queue.submit([encoder.finish()]);
            device.poll(wgpu::PollType::Poll).expect("device poll");
            if let Some(at) = still {
                kept += 1;
                if options.capture {
                    let pixels = target.read(device);
                    write_png(
                        &stills_dir.join(format!("{}.trample.t{at}.png", view.name)),
                        &pixels,
                        options,
                    );
                }
            }
        }
        chunks.set_grass_interactors(&[]);
    }

    if let Some(timer) = timer.as_mut() {
        timer.finish(device);
        let passes: std::collections::HashMap<u32, Vec<(String, f64)>> =
            std::mem::take(&mut timer.passes).into_iter().collect();
        for &(frame, total, geometry) in &timer.times {
            let frame_passes = passes.get(&frame).cloned().unwrap_or_default();
            let frame = frame as usize;
            let record = if frame < records.len() {
                records.get_mut(frame)
            } else {
                let at = frame - records.len();
                view_records
                    .get_mut(at / VIEW_FRAMES as usize)
                    .and_then(|frames| frames.get_mut(at % VIEW_FRAMES as usize))
            };
            if let Some(record) = record {
                record.gpu_ms = Some(total);
                record.gpu_geometry_ms = Some(geometry);
                record.gpu_passes = frame_passes;
            }
        }
    }
    if let Some((mut child, stdin)) = video.take() {
        drop(stdin);
        let status = child.wait().expect("wait for ffmpeg");
        assert!(status.success(), "ffmpeg failed: {status}");
    }
    let (rss_end, hwm) = rss_kib();
    peak_rss_kib = peak_rss_kib.max(rss_end);

    write_frames_csv(&options.out.join("frames.csv"), &records);
    // After the timed route, so it does not compete with it for the CPU.
    let same_seed = river.then(|| crate::river::same_seed_digest(&surface, &route));
    let world_work = chunks.world().work();
    let frame_report = json!({
        "routeWallMs": round(route_wall_ms),
        "cpuMs": summary(&records.iter().map(|r| r.cpu_ms).collect::<Vec<_>>()),
        "gpuMs": summary(&records.iter().filter_map(|r| r.gpu_ms).collect::<Vec<_>>()),
        "gpuGeometryMs": summary(&records.iter().filter_map(|r| r.gpu_geometry_ms).collect::<Vec<_>>()),
        "gpuPassMs": pass_medians(&records),
        "gpuTimedFrames": records.iter().filter(|r| r.gpu_ms.is_some()).count(),
        "submittedTriangles": summary_u64(records.iter().map(|r| r.triangles)),
        "shadowTriangles": summary_u64(records.iter().map(|r| r.shadow_triangles)),
        "skirtTrianglesShown": summary_u64(records.iter().map(|r| r.skirt_triangles)),
        "shownChunks": summary_u64(records.iter().map(|r| u64::from(r.shown_chunks))),
        "visibleInstances": summary_u64(records.iter().map(|r| u64::from(r.visible_instances))),
        "draws": summary_u64(records.iter().map(|r| u64::from(r.draws))),
        "instanceEdits": summary_u64(records.iter().map(|r| u64::from(r.instance_edits))),
        "residentTriangles": summary_u64(records.iter().map(|r| r.resident_triangles)),
        "framesWithMissingChunks": records.iter().filter(|r| r.missing_chunks > 0).count(),
        "framesWithFallbackChunks": records.iter().filter(|r| r.fallback_chunks > 0).count(),
        "framesWithoutNearChunks": records.iter().filter(|r| r.absent_chunks > 0).count(),
        "framesWithUncoveredChunks": records.iter().filter(|r| r.uncovered_chunks > 0).count(),
        "maxResidentChunks": records.iter().map(|r| r.resident_chunks).max(),
        "maxMissingChunks": records.iter().map(|r| r.missing_chunks).max(),
        "maxInFlight": records.iter().map(|r| r.in_flight).max(),
    });
    let report = json!({
        "studio": options.studio.as_ref().map(|(dir, key)| json!({
            "directory": dir, "focus": key, "fadeFrames": fading.len(),
            "fadeFramesOverBudget": fading.iter().filter(|&&i| records[i].cpu_ms > 1000.0 / f64::from(FPS)
                || records[i].gpu_ms.is_some_and(|ms| ms > 1000.0 / f64::from(FPS))).count(),
            "fadeGpuMs": summary(&fading.iter().filter_map(|&i| records[i].gpu_ms).collect::<Vec<_>>()),
            "fadeCpuMs": summary(&fading.iter().map(|&i| records[i].cpu_ms).collect::<Vec<_>>()),
        })),
        "landform": options.placement.as_ref().map(|p|json!({"kit":p.kit,"center":p.center,"scale":p.scale})),
        "source": if options.placement.is_some() { "landform" } else if preview.is_some() { "studioFlight" } else if river { "riverWorld" } else { "geologicalValley" },
        "tier": (!river).then(|| options.tier().name()),
        "mode": options.mode.name(),
        "run": if options.capture { "capture" } else { "timed" },
        "seed": options.seed,
        "resolution": [options.width, options.height],
        "renderer": "render-engine (one World, retained instances per chunk)",
        "scene": if river {
            json!({
                "lighting": "outdoor light preset (#128): sun, sky or overcast, metered exposure, the ring's edge fading into the horizon",
                "light": options.light.name(),
                "hour": options.hour,
                "ev100": light.ev100,
                "horizontalLux": light.horizontal_illuminance,
                "atmosphere": light.sky.is_some() && quality.capabilities.sky,
                "post": format!("{:?}", worldgen_light::render::Post::of(options.quality, options.anti_aliasing)),
                "antiAliasing": options.anti_aliasing.name(),
                "missingPost": missing_post,
                "quality": options.quality.name(),
                "degradations": format!("{:?}", quality.degradations),
            })
        } else {
            json!({"lighting": "plain: one sun, no shadows, sky or fog"})
        },
        "adapter": {
            "name": headless.adapter.name,
            "backend": format!("{:?}", headless.adapter.backend),
            "driver": headless.adapter.driver,
            "driverInfo": headless.adapter.driver_info,
            "timestampQueries": timer.is_some(),
        },
        "workers": options.workers,
        "routeFrames": route.len(),
        "routeFps": FPS,
        "farPlane": far,
        "farTerrain": chunks.far_stats().map(|far| json!({
            "builds": far.builds,
            "buildMs": {
                "first": round(far.first_ms),
                "mean": round(far.total_ms / f64::from(far.builds.max(1))),
                "max": round(far.max_ms),
            },
            "uploadMs": {
                "mean": round(far.upload_total_ms / f64::from(far.builds.max(1))),
                "max": round(far.upload_max_ms),
            },
            "sampled": far.sampled,
            "triangles": far.triangles,
            "vertices": far.vertices,
            "uploadedBytes": far.bytes,
            "partsUploaded": far.parts_uploaded,
        })),
        "ringRadius": if options.mode == Mode::Lod { Some(VALLEY_RING) } else { None },
        "detailResolution": (!river).then(|| options.tier().detail_resolution()),
        "sourceTriangles": (!river).then(|| options.tier().source_triangles()),
        "warmUp": {
            "ms": round(warm_up_ms),
            "pipelines": warm_up_pipelines,
            "pipelineCache": pipeline_cache,
            "pipelineCacheStoredBytes": cache_stored,
        },
        "initialLoad": {
            "wallMs": round(initial_load_ms),
            "coverageMs": coverage_ms.map(round),
            "chunks": initial.0,
            "residentTriangles": initial.1.0,
            "residentBytes": initial.1.1,
            "rssKiB": initial.2.0,
            "uploadedBytes": initial.3,
        },
        "streaming": {
            "uploadedChunks": stats.uploaded_chunks,
            "evictedChunks": stats.evicted_chunks,
            "uploadedBytes": stats.uploaded_bytes,
            "generateChunkMs": summary(&stats.generate_ms),
            "uploadChunkMs": summary(&stats.upload_ms),
            "requestToResidentMs": summary(&stats.latency_ms),
            "worldWork": {
                "meshBuilds": world_work.mesh_builds,
                "meshBufferGrowths": world_work.mesh_buffer_growths,
                "instanceEdits": world_work.instance_edits,
                "uploadBytes": world_work.upload_bytes,
            },
        },
        "frames": frame_report,
        "pool": pool_report(&streamer, &records, options.policy),
        "memory": {
            "terrainVertexBytes": render_engine::compact::COMPACT_VERTEX_BYTES,
            "positionQuantumM": crate::mesh::POSITION_QUANTUM,
            "peakResidentUploadBytes": peak_resident_bytes,
            "shownInstancesAtEnd": chunks
                .shown_instances()
                .into_iter()
                .map(|(layer, count)| (format!("{layer:?}"), count))
                .collect::<std::collections::BTreeMap<_, _>>(),
            "viewport": {
                "gpuBufferBytes": peak_viewport.gpu_buffer_bytes,
                "clusteredLightingBytes": peak_viewport.clustered_lighting_bytes,
                "waterTextureBytes": peak_viewport.water_texture_bytes,
                "waterReflectionTextureBytes": peak_viewport.water_reflection_texture_bytes,
                "grassBytes": peak_viewport.grass_bytes,
                "grassWorldBytes": chunks.world().grass_memory(),
            },
            "rssEndKiB": rss_end,
            "rssPeakSampledKiB": peak_rss_kib,
            "rssHighWaterKiB": hwm,
            "processVramPeakMiB": peak_vram_mib,
        },
        "meadow": meadow_report(options, meadow_kit.as_ref(), meadow_load_ms, &records, &stills),
        // The trees and shrubs (#155): from the kits, or none with `--no-forest` (#194).
        "forest": json!({
            "source": if chunks.has_forest() { "kits" } else { "none" },
            "loadMs": round(forest_load_ms),
            "uploadBytes": forest_bytes,
            "kitEncoding": chunks.kit_encoding().name(),
            "lodScale": worldgen_forest::lod_scale(options.quality.name()),
            "views": views.iter().zip(&view_forest).map(|(view, (levels, fading))| {
                (view.name.to_string(), json!({ "levels": levels, "crossFading": fading }))
            }).collect::<serde_json::Map<_, _>>(),
        }),
        // The rocks (docs/rocks.md): the kits' pieces, which the route requires
        // (#194).
        "rocks": json!({
            "source": if chunks.rock_pieces() > 0 { "kits" } else { "none" },
            "pieces": chunks.rock_pieces(),
            "loadMs": round(rocks_load_ms),
            "lodScale": worldgen_forest::lod_scale(options.quality.name()),
            "views": views.iter().zip(&view_rocks).map(|(view, ((levels, hidden), instances))| {
                (view.name.to_string(), json!({
                    "levels": levels,
                    "beyondMaxDistance": hidden,
                    "kitInstances": instances.get(&crate::scene::Layer::Rocks).copied().unwrap_or(0),
                }))
            }).collect::<serde_json::Map<_, _>>(),
        }),
        "acceptance": river.then(|| views_report(&views, &view_records, &view_levels, &view_blades)),
        "sameSeed": same_seed,
        "quality": quality_summary(&qualities, options.compare.as_deref()),
        "unavailable": [
            "per-draw GPU counters (primitives, overdraw): wgpu exposes no pipeline statistics query on this path",
            "GPU upload completion: upload latency is CPU-side (render-engine's compaction and buffer writes); request-to-resident includes it",
            "render targets and shadow maps: inside render-engine; the process VRAM from nvidia-smi includes them",
        ],
    });
    fs::write(
        options.out.join("report.json"),
        serde_json::to_string_pretty(&report).expect("serialize report"),
    )
    .expect("write report");
    Ok(report)
}

/// The median GPU ms of each pass label over `frames` (#155): where the
/// frame goes. A label a frame lacks counts as 0 there.
fn pass_medians(frames: &[FrameRecord]) -> Value {
    let timed: Vec<&FrameRecord> = frames.iter().filter(|r| r.gpu_ms.is_some()).collect();
    let mut labels: Vec<&str> = timed
        .iter()
        .flat_map(|r| r.gpu_passes.iter().map(|(label, _)| label.as_str()))
        .collect();
    labels.sort_unstable();
    labels.dedup();
    labels
        .into_iter()
        .map(|label| {
            let values: Vec<f64> = timed
                .iter()
                .map(|r| {
                    r.gpu_passes
                        .iter()
                        .find(|(l, _)| l == label)
                        .map_or(0.0, |(_, ms)| *ms)
                })
                .collect();
            (label.to_owned(), summary(&values)["median"].clone())
        })
        .collect::<serde_json::Map<_, _>>()
        .into()
}

/// The acceptance views' timing and what each showed (#129).
fn views_report(
    views: &[worldgen_core::AcceptanceView],
    records: &[Vec<FrameRecord>],
    levels: &[[u32; worldgen_outpost::LEVELS.len()]],
    blades: &[Option<GrassCounts>],
) -> Value {
    let shown = views
        .iter()
        .zip(records)
        .zip(levels)
        .zip(blades)
        .map(|(((view, frames), levels), blades)| {
            let median = |pick: fn(&FrameRecord) -> u64| summary_u64(frames.iter().map(pick))["median"].clone();
            json!({
                "name": view.name,
                "pose": view.pose,
                "subject": view.subject,
                "nearby": { "trees": view.nearby[0], "shrubs": view.nearby[1], "rocks": view.nearby[2] },
                "settleMs": frames.first().map(|r| round(r.prepare_ms)),
                "frames": frames.len(),
                "cpuMs": summary(&frames.iter().map(|r| r.cpu_ms).collect::<Vec<_>>()),
                "gpuMs": summary(&frames.iter().filter_map(|r| r.gpu_ms).collect::<Vec<_>>()),
                "gpuGeometryMs": summary(&frames.iter().filter_map(|r| r.gpu_geometry_ms).collect::<Vec<_>>()),
                "gpuPassMs": pass_medians(frames),
                "draws": median(|r| u64::from(r.draws)),
                "visibleInstances": median(|r| u64::from(r.visible_instances)),
                "triangles": median(|r| r.triangles),
                "shadowTriangles": median(|r| r.shadow_triangles),
                "shownChunks": median(|r| u64::from(r.shown_chunks)),
                "meadowPatches": median(|r| u64::from(r.meadow_patches)),
                "maxMissingChunks": frames.iter().map(|r| r.missing_chunks).max(),
                "buildingLevels": worldgen_outpost::LEVELS.iter().zip(levels).map(|(name, n)| (name.to_string(), json!(n))).collect::<serde_json::Map<_, _>>(),
                "grassBlades": blades.map(|b| json!({
                    "near": b.near,
                    "far": b.far,
                    "nearShare": round(f64::from(b.near_share)),
                    "farShare": round(f64::from(b.far_share)),
                })),
            })
        })
        .collect::<Vec<_>>();
    json!({
        "framesPerView": VIEW_FRAMES,
        "views": shown,
    })
}

/// The meadow's quality, source and kit, the patches it showed and edited
/// per frame, the grass field's tiles and candidate blades (#142), and the
/// frame cost at each still (#125).
fn meadow_report(
    options: &RouteOptions,
    kit: Option<&worldgen_scene::meadow::Kit>,
    load_ms: f64,
    records: &[FrameRecord],
    stills: &[(&str, u32)],
) -> Value {
    let field = options.grass_source == GrassSource::Field;
    if options.grass.is_none() || (kit.is_none() && !field) {
        return json!({ "grass": "off" });
    }
    let stills: serde_json::Map<String, Value> = stills
        .iter()
        .filter_map(|&(name, frame)| {
            let record = records.get(frame as usize)?;
            Some((
                name.to_owned(),
                json!({
                    "gpuMs": record.gpu_ms.map(round),
                    "cpuMs": round(record.cpu_ms),
                    "meadowPatches": record.meadow_patches,
                    "grassTiles": record.grass_tiles,
                    "grassCandidates": record.grass_candidates,
                    "triangles": record.triangles,
                    "shadowTriangles": record.shadow_triangles,
                }),
            ))
        })
        .collect();
    json!({
        "loadMs": round(load_ms),
        "atlasBytes": kit.map(|k| k.atlas.levels.iter().map(Vec::len).sum::<usize>()),
        "grass": options.grass.map(MeadowQuality::name),
        "source": options.grass_source.name(),
        "ladder": format!("{:?}", options.grass.map(MeadowQuality::ladder)),
        "fieldView": field.then(|| format!("{:?}", options.grass.map(worldgen_scene::meadow::field_view))),
        "kitTriangles": kit.map(|kit| worldgen_meadow::Species::ALL
            .iter()
            .zip(kit.triangles())
            .map(|(species, triangles)| (species.key().to_owned(), json!(triangles)))
            .collect::<serde_json::Map<_, _>>()),
        "grassTiles": summary_u64(records.iter().map(|r| u64::from(r.grass_tiles))),
        "grassCandidates": summary_u64(records.iter().map(|r| r.grass_candidates)),
        "patches": summary_u64(records.iter().map(|r| u64::from(r.meadow_patches))),
        "edits": summary_u64(records.iter().map(|r| u64::from(r.meadow_edits))),
        "updateMs": summary(&records.iter().map(|r| r.meadow_ms).collect::<Vec<_>>()),
        "prepareMs": summary(&records.iter().map(|r| r.prepare_ms).collect::<Vec<_>>()),
        "stills": stills,
    })
}

/// The generation pool after the route: queue depth per frame and where the
/// worker time went (#37).
fn pool_report(streamer: &ChunkStreamer, records: &[FrameRecord], policy: PoolPolicy) -> Value {
    let counters = streamer.pool().counters;
    let worker_ms = counters.accepted_ms + counters.stale_ms + counters.aborted_ms;
    json!({
        "policy": policy,
        "pendingJobs": summary_u64(records.iter().map(|r| r.pending as u64)),
        "runningJobs": summary_u64(records.iter().map(|r| r.running as u64)),
        "counters": counters,
        "wastedWorkerShare": if worker_ms > 0.0 {
            round((counters.stale_ms + counters.aborted_ms) / worker_ms)
        } else {
            0.0
        },
    })
}

/// Desired in-scene chunks with no resident LOD at all.
fn missing_in_scene(
    chunks: &ChunkScene,
    streamer: &ChunkStreamer,
    in_scene: impl Fn(worldgen_core::ChunkCoord) -> bool,
) -> usize {
    streamer
        .desired()
        .iter()
        .filter(|planned| in_scene(planned.coord) && chunks.resident_for(planned.key).is_none())
        .count()
}

/// Polls and uploads until no requested chunk is in flight.
fn settle(chunks: &mut ChunkScene, streamer: &mut ChunkStreamer, stats: &mut StreamStats) {
    loop {
        stats.apply(chunks, streamer);
        if streamer.diagnostics().in_flight_chunks == 0 {
            return;
        }
        thread::sleep(Duration::from_millis(1));
    }
}

pub(crate) fn quality_summary(
    qualities: &[(u32, FrameQuality)],
    reference: Option<&Path>,
) -> Value {
    let Some(reference) = reference else {
        return Value::Null;
    };
    let off: Vec<f64> = qualities.iter().map(|(_, q)| q.off * 100.0).collect();
    json!({
        "reference": reference.display().to_string(),
        "comparedFrames": qualities.len(),
        "offPercent": summary(&off),
        "offThreshold": quality::OFF_THRESHOLD,
        "holePixels": qualities.iter().map(|(_, q)| q.holes).sum::<u64>(),
        "framesWithHoles": qualities.iter().filter(|(_, q)| q.holes > 0).count(),
        "perFrame": qualities
            .iter()
            .map(|(frame, q)| json!({"frame": frame, "offPercent": round(q.off * 100.0), "holes": q.holes}))
            .collect::<Vec<_>>(),
    })
}

pub(crate) fn summary(values: &[f64]) -> Value {
    if values.is_empty() {
        return Value::Null;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let percentile = |p: f64| sorted[((sorted.len() - 1) as f64 * p).round() as usize];
    json!({
        "count": sorted.len(),
        "median": round(percentile(0.5)),
        "p95": round(percentile(0.95)),
        "max": round(percentile(1.0)),
        "total": round(sorted.iter().sum::<f64>()),
    })
}

pub(crate) fn summary_u64(values: impl Iterator<Item = u64>) -> Value {
    let mut sorted: Vec<u64> = values.collect();
    if sorted.is_empty() {
        return Value::Null;
    }
    sorted.sort_unstable();
    let percentile = |p: f64| sorted[((sorted.len() - 1) as f64 * p).round() as usize];
    json!({
        "median": percentile(0.5),
        "p95": percentile(0.95),
        "max": percentile(1.0),
    })
}

pub(crate) fn round(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

/// This process's device memory in MiB as `nvidia-smi` reports it; `None`
/// without an NVIDIA driver.
pub(crate) fn gpu_memory_mib() -> Option<u64> {
    let output = Command::new("nvidia-smi")
        .args([
            "--query-compute-apps=pid,used_memory",
            "--format=csv,noheader,nounits",
        ])
        .output()
        .ok()?;
    let pid = std::process::id().to_string();
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.split_once(','))
        .find(|(process, _)| process.trim() == pid)
        .and_then(|(_, used)| used.trim().parse().ok())
}

/// Resident set size and its high-water mark in KiB (Linux; zero elsewhere).
pub(crate) fn rss_kib() -> (u64, u64) {
    let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
    let field = |name: &str| {
        status
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .and_then(|rest| rest.split_whitespace().next())
            .and_then(|value| value.parse().ok())
            .unwrap_or(0)
    };
    (field("VmRSS:"), field("VmHWM:"))
}

fn write_frames_csv(path: &Path, records: &[FrameRecord]) {
    let mut out = BufWriter::new(fs::File::create(path).expect("create frames.csv"));
    writeln!(
        out,
        "frame,cpu_ms,gpu_ms,gpu_geometry_ms,triangles,shadow_triangles,skirt_triangles,shown_chunks,visible_instances,draws,instance_edits,meadow_patches,meadow_edits,meadow_ms,grass_tiles,grass_candidates,prepare_ms,resident_triangles,resident_bytes,missing_chunks,fallback_chunks,in_flight,pending,running,absent_chunks,uncovered_chunks,resident_chunks"
    )
    .expect("write frames.csv");
    let ms = |value: Option<f64>| value.map_or(String::new(), |ms| format!("{ms:.3}"));
    for r in records {
        writeln!(
            out,
            "{},{:.3},{},{},{},{},{},{},{},{},{},{},{},{:.3},{},{},{:.3},{},{},{},{},{},{},{},{},{},{}",
            r.frame,
            r.cpu_ms,
            ms(r.gpu_ms),
            ms(r.gpu_geometry_ms),
            r.triangles,
            r.shadow_triangles,
            r.skirt_triangles,
            r.shown_chunks,
            r.visible_instances,
            r.draws,
            r.instance_edits,
            r.meadow_patches,
            r.meadow_edits,
            r.meadow_ms,
            r.grass_tiles,
            r.grass_candidates,
            r.prepare_ms,
            r.resident_triangles,
            r.resident_bytes,
            r.missing_chunks,
            r.fallback_chunks,
            r.in_flight,
            r.pending,
            r.running,
            r.absent_chunks,
            r.uncovered_chunks,
            r.resident_chunks,
        )
        .expect("write frames.csv");
    }
}

pub(crate) fn spawn_video(
    path: &Path,
    width: u32,
    height: u32,
) -> (Child, std::process::ChildStdin) {
    let mut child = Command::new("ffmpeg")
        .args([
            "-y",
            "-loglevel",
            "error",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-s",
        ])
        .arg(format!("{width}x{height}"))
        .args(["-r", &(FPS / VIDEO_STRIDE).to_string(), "-i", "-"])
        .args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "18"])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .expect("spawn ffmpeg (needed for --capture)");
    let stdin = child.stdin.take().expect("ffmpeg stdin");
    (child, stdin)
}

pub(crate) fn write_png(path: &Path, pixels: &[u8], options: &RouteOptions) {
    let file = BufWriter::new(fs::File::create(path).expect("create png"));
    let mut encoder = png::Encoder::new(file, options.width, options.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("png header");
    writer.write_image_data(pixels).expect("png data");
}

pub(crate) fn read_png(path: &Path) -> (Vec<u8>, u32, u32) {
    let file = BufReader::new(
        fs::File::open(path).unwrap_or_else(|error| panic!("open {}: {error}", path.display())),
    );
    let mut reader = png::Decoder::new(file).read_info().expect("png info");
    let mut pixels = vec![0; reader.output_buffer_size().expect("png size")];
    let info = reader.next_frame(&mut pixels).expect("png frame");
    assert_eq!(info.color_type, png::ColorType::Rgba);
    pixels.truncate(info.buffer_size());
    (pixels, info.width, info.height)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studio_sweep_crosses_every_band_in_both_directions() {
        let center = Vec3::new(32., 12., -51.);
        let mut route = vec![
            Pose {
                position: center,
                yaw: 0.,
                pitch: 0.
            };
            1800
        ];
        studio_flight(&mut route, center, 160., 960.);
        for leg in route.chunks(900) {
            for threshold in [160., 320., 960.] {
                let samples = leg
                    .iter()
                    .filter(|pose| {
                        let distance = pose.position.distance(center);
                        (threshold * 0.92..threshold).contains(&distance)
                    })
                    .count();
                assert!(samples >= 16);
                assert!(leg.iter().all(|p| {
                    let offset = p.position - center;
                    offset.x.hypot(offset.z) < 1.5 * worldgen_runtime::CHUNK_SIZE
                }));
            }
            assert!(
                leg.iter()
                    .all(|p| p.forward().dot((center - p.position).normalize()) > 0.99999)
            );
        }
    }

    /// Freeze lighting and the actual camera. Move just the selection eye so the
    /// measured image change excludes camera motion, streaming and animation.
    #[test]
    #[ignore = "requires WORLDGEN_STUDIO_LODS and WORLDGEN_FOCUS plus a GPU"]
    fn rendered_lod_steps_are_smaller_than_a_hard_cut() {
        let dir = PathBuf::from(std::env::var_os("WORLDGEN_STUDIO_LODS").unwrap());
        let key = std::env::var("WORLDGEN_FOCUS").unwrap();
        let gpu = Headless::new().unwrap();
        let mut chunks = ChunkScene::new(gpu.renderer());
        let ground = TerrainSurface::new(WorldConfig::from_seed_text(crate::river::DEFAULT_SEED));
        let mut preview = crate::studio_preview(&dir, &ground, &mut chunks, QualityProfile::High);
        let (center, switches) = preview.focus(&key).unwrap();
        assert!(!switches.is_empty());
        let mut viewport = Viewport::new(gpu.renderer(), 960, 540);
        let diff = |a: &[u8], b: &[u8]| -> u64 {
            a.iter()
                .zip(b)
                .map(|(x, y)| u64::from(x.abs_diff(*y)))
                .sum()
        };
        let direction = Vec3::new(0.15, 0.75, 1.).normalize();
        let thresholds = switches.to_vec();
        for distance in thresholds {
            let scene = plain_scene(center + direction * distance, -direction);
            let mut first = None;
            let mut previous = None;
            let mut largest = 0;
            let steps = worldgen_forest::FADE_STEPS;
            for step in 0..=steps {
                let fraction = f32::from(step) / f32::from(steps);
                let eye = center
                    + direction * distance * (1. - (1. - fraction) * worldgen_forest::FADE_BAND);
                preview.update(chunks.world_mut(), eye);
                assert_eq!(preview.fading(&key), step > 0 && step < steps);
                let pixels = gpu
                    .render(&mut viewport, chunks.world(), &scene, &[])
                    .unwrap()
                    .rgba;
                first.get_or_insert_with(|| pixels.clone());
                if let Some(last) = previous.replace(pixels) {
                    largest = largest.max(diff(&last, previous.as_ref().unwrap()));
                }
            }
            let cut = diff(&first.unwrap(), &previous.unwrap());
            eprintln!("{key} at {distance:.1}m: largest step {largest}, direct cut {cut}");
            assert!(
                cut > 0 && largest * 4 < cut,
                "abrupt transition at {distance}m"
            );
        }
    }

    #[test]
    fn route_is_deterministic_and_stays_above_the_ground() {
        let world = WorldConfig::from_seed_text(DEFAULT_SEED);
        let route = valley_route(world);
        assert_eq!(route.len(), (ROUTE_SECONDS * FPS as f32) as usize);
        let again = valley_route(world);
        let surface = TerrainSurface::new(world).geological_valley();
        for (pose, repeat) in route.iter().zip(&again).step_by(37) {
            assert_eq!(pose.position, repeat.position);
            assert!(pose.position.y > surface.height(pose.position.x, pose.position.z) + 2.0);
        }
        // The route stays in the scene and crosses several chunk rows.
        let rows: std::collections::BTreeSet<i32> = route
            .iter()
            .map(|pose| ((pose.position.z + 120.0) / 240.0).floor() as i32)
            .collect();
        assert!(rows.len() >= 7, "{rows:?}");
        assert!(rows.iter().all(|z| (-8..8).contains(z)));
    }
}
