//! Headless, reproducible fly-through of the geological valley (#76).
//!
//! A fixed camera route (close-up cliff rocks, a fast flight down the valley
//! floor across chunk borders, a rise to look down-valley at the mountains)
//! is rendered offscreen through the viewer's own pipeline, in one of two
//! modes:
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
use worldgen_core::{TerrainSurface, ValleyDensityTier, WorldConfig};
use worldgen_runtime::StreamingProfile;

use crate::{
    quality::{self, FrameQuality},
    renderer::{FrameView, Gpu, SKY, create_depth},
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
/// Far plane and fog distance of both modes, metres.
pub const VALLEY_FAR: f32 = 2600.0;
/// Ring radius in 240 m chunks: covers [`VALLEY_FAR`].
pub const VALLEY_RING: i32 = 12;
pub(crate) const FOV_Y_DEGREES: f32 = 60.0;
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

/// The ordinary world's far plane and fog distance: the active ring.
pub const WORLD_FAR: f32 =
    (worldgen_runtime::ACTIVE_RADIUS as f32 + 1.5) * worldgen_runtime::CHUNK_SIZE;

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
    depth: wgpu::TextureView,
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
            depth: create_depth(device, width, height),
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
    fn apply(&mut self, gpu: &mut Gpu, streamer: &mut ChunkStreamer) {
        for event in streamer.poll() {
            match event {
                StreamEvent::Loaded {
                    key,
                    mesh,
                    generate_ms,
                    requested,
                } => {
                    if mesh.is_empty() {
                        continue;
                    }
                    let upload = gpu.upload(key, &mesh);
                    self.generate_ms.push(generate_ms);
                    self.upload_ms.push(upload.ms);
                    self.latency_ms
                        .push(requested.elapsed().as_secs_f64() * 1000.0);
                    self.uploaded_bytes += upload.bytes;
                    self.uploaded_chunks += 1;
                }
                StreamEvent::Evicted(key) => {
                    gpu.release(key);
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
    triangles: u64,
    skirt_triangles: u64,
    drawn_chunks: u32,
    culled_chunks: u32,
    resident_triangles: u64,
    resident_bytes: u64,
    missing_chunks: u32,
    fallback_chunks: u32,
    in_flight: usize,
    /// Generation jobs waiting for a worker and running.
    pending: usize,
    running: usize,
}

pub fn run(options: &RouteOptions) -> Value {
    if matches!(options.mode, Mode::Cut { .. } | Mode::CutSource) {
        return crate::cut::run(options);
    }
    fs::create_dir_all(&options.out).expect("create route output directory");
    let world = WorldConfig::from_seed_text(&options.seed);
    let river = options.scene == RouteScene::River;
    let (route, far, stills) = if river {
        (
            crate::river::river_route(world),
            WORLD_FAR,
            crate::river::STILLS,
        )
    } else {
        (valley_route(world), VALLEY_FAR, STILLS)
    };
    let in_scene = |coord| river || in_valley_scene(coord);

    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        ..Default::default()
    }))
    .expect("no wgpu adapter");
    let info = adapter.get_info();
    let mut gpu = Gpu::new(&adapter, COLOR_FORMAT);
    let target = Offscreen::new(&gpu.device, options.width, options.height);

    let mut streamer = match (options.scene, options.mode) {
        (RouteScene::River, Mode::Lod) => ChunkStreamer::new(
            ChunkSource::World(world),
            StreamingProfile::WORLD,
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
        stats.apply(&mut gpu, &mut streamer);
        if coverage_ms.is_none() && missing_in_scene(&gpu, &streamer, in_scene) == 0 {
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
        gpu.resident_triangles_and_bytes(),
        rss_kib(),
        stats.uploaded_bytes,
    );
    let mut peak_vram_mib = gpu_memory_mib();

    let projection = glam::camera::rh::proj::directx::perspective(
        FOV_Y_DEGREES.to_radians(),
        options.width as f32 / options.height as f32,
        0.5,
        far,
    );
    let sky = quality::sky_srgb(SKY);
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
            settle(&mut gpu, &mut streamer, &mut stats);
        } else {
            stats.apply(&mut gpu, &mut streamer);
        }
        let mut missing_chunks = 0;
        let mut fallback_chunks = 0;
        let visible: Vec<_> = streamer
            .desired()
            .iter()
            .filter(|planned| in_scene(planned.coord))
            .filter_map(|planned| {
                let resident = gpu.resident_for(planned.key);
                match resident {
                    None => missing_chunks += 1,
                    Some(key) if key != planned.key => fallback_chunks += 1,
                    Some(_) => {}
                }
                resident
            })
            .collect();
        let view = FrameView {
            view_proj: projection
                * glam::camera::rh::view::look_to_mat4(pose.position, pose.forward(), Vec3::Y),
            camera: pose.position,
            far,
        };
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let frame_stats = gpu.encode(
            &mut encoder,
            &target.color_view,
            &target.depth,
            &view,
            &visible,
        );
        if read_frame {
            target.copy_out(&mut encoder);
        }
        gpu.queue.submit([encoder.finish()]);
        gpu.after_submit();
        let cpu_ms = started.elapsed().as_secs_f64() * 1000.0;

        let (resident_triangles, resident_bytes) = gpu.resident_triangles_and_bytes();
        let pool = streamer.pool();
        peak_resident_bytes = peak_resident_bytes.max(resident_bytes);
        if frame.is_multiple_of(60) {
            peak_rss_kib = peak_rss_kib.max(rss_kib().0);
            peak_vram_mib = peak_vram_mib.max(gpu_memory_mib());
        }
        records.push(FrameRecord {
            frame,
            cpu_ms,
            gpu_ms: None,
            triangles: frame_stats.triangles,
            skirt_triangles: frame_stats.skirt_triangles,
            drawn_chunks: frame_stats.drawn_chunks,
            culled_chunks: frame_stats.culled_chunks,
            resident_triangles,
            resident_bytes,
            missing_chunks,
            fallback_chunks,
            in_flight: streamer.diagnostics().in_flight_chunks,
            pending: pool.pending,
            running: pool.running,
        });
        for (timed, ms) in gpu.take_gpu_times(false) {
            if let Some(record) = records.get_mut(timed as usize) {
                record.gpu_ms = Some(ms);
            }
        }

        if read_frame {
            let pixels = target.read(&gpu.device);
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
    for (timed, ms) in gpu.take_gpu_times(true) {
        if let Some(record) = records.get_mut(timed as usize) {
            record.gpu_ms = Some(ms);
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
    let same_seed = river.then(|| crate::river::same_seed_digest(world, &route));
    let report = json!({
        "source": if river { "riverWorld" } else { "geologicalValley" },
        "tier": (!river).then(|| options.tier().name()),
        "mode": options.mode.name(),
        "run": if options.capture { "capture" } else { "timed" },
        "seed": options.seed,
        "resolution": [options.width, options.height],
        "adapter": {
            "name": info.name,
            "backend": format!("{:?}", info.backend),
            "driver": info.driver,
            "driverInfo": info.driver_info,
            "timestampQueries": gpu.has_timestamps(),
        },
        "workers": options.workers,
        "routeFrames": route.len(),
        "routeFps": FPS,
        "farPlane": far,
        "ringRadius": if options.mode == Mode::Lod { Some(VALLEY_RING) } else { None },
        "detailResolution": (!river).then(|| options.tier().detail_resolution()),
        "sourceTriangles": (!river).then(|| options.tier().source_triangles()),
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
        },
        "frames": {
            "routeWallMs": round(route_wall_ms),
            "cpuMs": summary(&records.iter().map(|r| r.cpu_ms).collect::<Vec<_>>()),
            "gpuMs": summary(&records.iter().filter_map(|r| r.gpu_ms).collect::<Vec<_>>()),
            "gpuTimedFrames": records.iter().filter(|r| r.gpu_ms.is_some()).count(),
            "submittedTriangles": summary_u64(records.iter().map(|r| r.triangles)),
            "skirtTriangles": summary_u64(records.iter().map(|r| r.skirt_triangles)),
            "drawnChunks": summary_u64(records.iter().map(|r| u64::from(r.drawn_chunks))),
            "culledChunks": summary_u64(records.iter().map(|r| u64::from(r.culled_chunks))),
            "residentTriangles": summary_u64(records.iter().map(|r| r.resident_triangles)),
            "framesWithMissingChunks": records.iter().filter(|r| r.missing_chunks > 0).count(),
            "framesWithFallbackChunks": records.iter().filter(|r| r.fallback_chunks > 0).count(),
            "maxMissingChunks": records.iter().map(|r| r.missing_chunks).max(),
            "maxInFlight": records.iter().map(|r| r.in_flight).max(),
        },
        "pool": pool_report(&streamer, &records, options.policy),
        "memory": {
            "vertexBytes": size_of::<crate::mesh::CompactVertex>(),
            "positionQuantumM": crate::mesh::POSITION_QUANTUM,
            "indices": "one shared buffer per grid topology (#76)",
            "peakResidentGpuBufferBytes": peak_resident_bytes,
            "rssEndKiB": rss_end,
            "rssPeakSampledKiB": peak_rss_kib,
            "rssHighWaterKiB": hwm,
            "deviceMemory": "not reported by wgpu; sampled with nvidia-smi by scripts/valley-route.sh",
            "processVramPeakMiB": peak_vram_mib,
        },
        "sameSeed": same_seed,
        "quality": quality_summary(&qualities, options.compare.as_deref()),
        "unavailable": [
            "per-draw GPU counters (primitives, overdraw): wgpu exposes no pipeline statistics query on this path",
            "GPU upload completion: upload latency is CPU-side buffer creation; request-to-resident includes it",
        ],
    });
    fs::write(
        options.out.join("report.json"),
        serde_json::to_string_pretty(&report).expect("serialize report"),
    )
    .expect("write report");
    report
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
    gpu: &Gpu,
    streamer: &ChunkStreamer,
    in_scene: impl Fn(worldgen_core::ChunkCoord) -> bool,
) -> usize {
    streamer
        .desired()
        .iter()
        .filter(|planned| in_scene(planned.coord) && gpu.resident_for(planned.key).is_none())
        .count()
}

/// Polls and uploads until no requested chunk is in flight.
fn settle(gpu: &mut Gpu, streamer: &mut ChunkStreamer, stats: &mut StreamStats) {
    loop {
        stats.apply(gpu, streamer);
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
        "frame,cpu_ms,gpu_ms,triangles,skirt_triangles,drawn_chunks,culled_chunks,resident_triangles,resident_bytes,missing_chunks,fallback_chunks,in_flight,pending,running"
    )
    .expect("write frames.csv");
    for r in records {
        writeln!(
            out,
            "{},{:.3},{},{},{},{},{},{},{},{},{},{},{},{}",
            r.frame,
            r.cpu_ms,
            r.gpu_ms.map_or(String::new(), |ms| format!("{ms:.3}")),
            r.triangles,
            r.skirt_triangles,
            r.drawn_chunks,
            r.culled_chunks,
            r.resident_triangles,
            r.resident_bytes,
            r.missing_chunks,
            r.fallback_chunks,
            r.in_flight,
            r.pending,
            r.running,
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
