//! Native winit + wgpu viewer for the procedural world.
//!
//! Generation comes from `worldgen-core`, chunk/LOD lifecycle from
//! `worldgen-runtime`; this application owns only windowing, input, camera,
//! and GPU resources. `--valley TIER` shows the geological valley's detail
//! meshes (#76) and `--route OUT` renders its fixed benchmark route headless,
//! also through render-engine's virtual geometry cut (`--cut PIXELS`, `cut.rs`).

mod cut;
mod mesh;
mod pool_model;
mod quality;
mod renderer;
mod river;
mod route;
mod scheduler;
mod streaming;

use std::{
    collections::HashSet,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use glam::{Mat4, Vec3};
use renderer::{FrameView, Renderer};
use route::{Mode, RouteOptions, RouteScene};
use streaming::{ChunkSource, ChunkStreamer, StreamEvent};
use winit::{
    application::ApplicationHandler,
    event::{DeviceEvent, DeviceId, ElementState, MouseButton, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{Window, WindowId},
};
use worldgen_core::{ChunkConfig, ChunkCoord, ValleyDensityTier, WorldConfig, generate_chunk};
use worldgen_runtime::{ACTIVE_RADIUS, CHUNK_SIZE, StreamingProfile};

const DEFAULT_SEED: &str = "green hills";
const BASE_SPEED: f32 = 24.0;
const LOOK_SENSITIVITY: f32 = 0.0025;
const USAGE: &str = "usage:
  worldgen-wgpu-viewer [SEED] [--valley 1m|10m|100m [--reference]]
  worldgen-wgpu-viewer --route OUT_DIR --valley 1m|10m|100m [--reference | --cut-source | --cut PIXELS] [--capture]
  worldgen-wgpu-viewer --route OUT_DIR --river [--capture] [--compare REFERENCE_OUT_DIR] [--seed TEXT] [--size WxH]
                       [--compare REFERENCE_OUT_DIR] [--seed TEXT] [--workers N] [--pool-before] [--no-previews] [--size WxH]
  worldgen-wgpu-viewer --pool-model OUT_DIR [--valley 1m|10m|100m] [--seed TEXT]";

struct Camera {
    position: Vec3,
    yaw: f32,
    pitch: f32,
}

impl Camera {
    fn forward(&self) -> Vec3 {
        Vec3::new(
            self.yaw.cos() * self.pitch.cos(),
            self.pitch.sin(),
            self.yaw.sin() * self.pitch.cos(),
        )
    }

    fn view(&self) -> Mat4 {
        glam::camera::rh::view::look_to_mat4(self.position, self.forward(), Vec3::Y)
    }
}

struct Diagnostics {
    since: Instant,
    frames: u32,
    triangles: u64,
}

struct App {
    title: String,
    instance: Option<wgpu::Instance>,
    renderer: Option<Renderer>,
    streamer: ChunkStreamer,
    /// Restricts drawing to the valley scene (valley modes).
    valley: bool,
    far: f32,
    camera: Camera,
    pressed: HashSet<KeyCode>,
    looking: bool,
    last_frame: Instant,
    diagnostics: Diagnostics,
}

impl App {
    fn new(seed: String, valley: Option<(ValleyDensityTier, Mode)>) -> Self {
        let (streamer, camera, far, title) = match valley {
            None => {
                let world = WorldConfig::from_seed_text(&seed);
                let streamer = ChunkStreamer::new(
                    ChunkSource::World(world),
                    StreamingProfile::WORLD,
                    streaming::default_worker_count(),
                    scheduler::PoolPolicy::CURRENT,
                );
                let camera = Camera {
                    position: Vec3::new(0.0, spawn_height(&seed) + 24.0, 0.0),
                    yaw: std::f32::consts::FRAC_PI_4,
                    pitch: -0.25,
                };
                let far = (ACTIVE_RADIUS as f32 + 1.5) * CHUNK_SIZE;
                (streamer, camera, far, seed)
            }
            Some((tier, mode)) => {
                let world = WorldConfig::from_seed_text(&seed);
                let start = route::valley_route(world)[0];
                let streamer = match mode {
                    Mode::Lod => ChunkStreamer::new(
                        ChunkSource::Valley {
                            world,
                            skirts: true,
                        },
                        streaming::valley_lod_profile(tier, route::VALLEY_RING),
                        streaming::default_worker_count(),
                        scheduler::PoolPolicy::CURRENT,
                    ),
                    Mode::Reference => ChunkStreamer::fixed(
                        ChunkSource::Valley {
                            world,
                            skirts: false,
                        },
                        streaming::valley_reference_plan(tier),
                        streaming::default_worker_count(),
                    ),
                    Mode::CutSource | Mode::Cut { .. } => {
                        usage("--cut and --cut-source run only with --route")
                    }
                };
                let camera = Camera {
                    position: start.position,
                    yaw: start.yaw,
                    pitch: start.pitch,
                };
                let mode = if mode == Mode::Lod {
                    "lod"
                } else {
                    "reference"
                };
                let title = format!("{seed} | valley {} {mode}", tier.name());
                (streamer, camera, route::VALLEY_FAR, title)
            }
        };
        Self {
            title,
            instance: None,
            renderer: None,
            streamer,
            valley: valley.is_some(),
            far,
            camera,
            pressed: HashSet::new(),
            looking: false,
            last_frame: Instant::now(),
            diagnostics: Diagnostics {
                since: Instant::now(),
                frames: 0,
                triangles: 0,
            },
        }
    }

    fn update_camera(&mut self, dt: f32) {
        let forward = self.camera.forward();
        let flat = Vec3::new(forward.x, 0.0, forward.z).normalize_or_zero();
        let right = flat.cross(Vec3::Y);
        let mut motion = Vec3::ZERO;
        let held = |key| self.pressed.contains(&key);
        if held(KeyCode::KeyW) {
            motion += flat;
        }
        if held(KeyCode::KeyS) {
            motion -= flat;
        }
        if held(KeyCode::KeyD) {
            motion += right;
        }
        if held(KeyCode::KeyA) {
            motion -= right;
        }
        if held(KeyCode::KeyE) || held(KeyCode::Space) {
            motion += Vec3::Y;
        }
        if held(KeyCode::KeyQ) || held(KeyCode::ControlLeft) {
            motion -= Vec3::Y;
        }
        let speed = if held(KeyCode::ShiftLeft) {
            BASE_SPEED * 6.0
        } else {
            BASE_SPEED
        };
        self.camera.position += motion.normalize_or_zero() * speed * dt;
    }

    fn frame(&mut self) {
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f32().min(0.1);
        self.last_frame = now;
        self.update_camera(dt);

        self.streamer
            .update_view(self.camera.position.x, self.camera.position.z);
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        for event in self.streamer.poll() {
            match event {
                StreamEvent::Loaded { key, mesh, .. } => {
                    renderer.gpu.upload(key, &mesh);
                }
                StreamEvent::Evicted(key) => renderer.gpu.release(key),
            }
        }

        let valley = self.valley;
        let visible: Vec<_> = self
            .streamer
            .desired()
            .iter()
            .filter(|planned| !valley || streaming::in_valley_scene(planned.coord))
            .filter_map(|planned| renderer.gpu.resident_for(planned.key))
            .collect();

        let projection = glam::camera::rh::proj::directx::perspective(
            60f32.to_radians(),
            renderer.aspect(),
            0.5,
            self.far,
        );
        let stats = renderer.render(
            &FrameView {
                view_proj: projection * self.camera.view(),
                camera: self.camera.position,
                far: self.far,
            },
            &visible,
        );

        self.diagnostics.frames += 1;
        self.diagnostics.triangles = stats.triangles;
        let elapsed = self.diagnostics.since.elapsed();
        if elapsed >= Duration::from_millis(500) {
            let fps = self.diagnostics.frames as f32 / elapsed.as_secs_f32();
            let runtime = self.streamer.diagnostics();
            let center: ChunkCoord = self.streamer.center();
            renderer.window().set_title(&format!(
                "worldgen | {title} | {fps:.0} fps {ms:.1} ms | chunk ({cx}, {cz}) | desired {desired} cached {cached} in-flight {in_flight} gpu {gpu} | {tris} tris",
                title = self.title,
                ms = 1000.0 / fps.max(f32::EPSILON),
                cx = center.x,
                cz = center.z,
                desired = runtime.desired_chunks,
                cached = runtime.cached_chunks,
                in_flight = runtime.in_flight_chunks,
                gpu = renderer.gpu.resident_chunks(),
                tris = self.diagnostics.triangles,
            ));
            self.diagnostics.since = Instant::now();
            self.diagnostics.frames = 0;
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.renderer.is_some() {
            return;
        }
        let instance = self.instance.get_or_insert_with(|| {
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_with_display_handle_from_env(
                Box::new(event_loop.owned_display_handle()),
            ))
        });
        let window = event_loop
            .create_window(Window::default_attributes().with_title("worldgen"))
            .expect("create window");
        self.renderer = Some(Renderer::new(instance, Arc::new(window)));
        self.last_frame = Instant::now();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(renderer) = self.renderer.as_mut() {
                    renderer.resize(size.width, size.height);
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    if code == KeyCode::Escape {
                        event_loop.exit();
                    }
                    match event.state {
                        ElementState::Pressed => self.pressed.insert(code),
                        ElementState::Released => self.pressed.remove(&code),
                    };
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if matches!(button, MouseButton::Left | MouseButton::Right) {
                    self.looking = state == ElementState::Pressed;
                }
            }
            WindowEvent::Focused(false) => {
                self.pressed.clear();
                self.looking = false;
            }
            WindowEvent::RedrawRequested => self.frame(),
            _ => {}
        }
    }

    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta } = event
            && self.looking
        {
            self.camera.yaw += delta.0 as f32 * LOOK_SENSITIVITY;
            self.camera.pitch =
                (self.camera.pitch - delta.1 as f32 * LOOK_SENSITIVITY).clamp(-1.5, 1.5);
        }
    }

    fn about_to_wait(&mut self, _: &ActiveEventLoop) {
        if let Some(renderer) = self.renderer.as_ref() {
            renderer.window().request_redraw();
        }
    }
}

/// Height of the authoritative terrain at the origin, used to start the camera
/// above the ground.
fn spawn_height(seed: &str) -> f32 {
    let config = ChunkConfig::new(CHUNK_SIZE, 2).expect("valid spawn probe config");
    generate_chunk(
        WorldConfig::from_seed_text(seed),
        ChunkCoord::ORIGIN,
        config,
    )
    .map(|chunk| {
        chunk
            .positions
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| p[1])
            .fold(f32::MIN, f32::max)
    })
    .unwrap_or(0.0)
}

fn usage(error: &str) -> ! {
    eprintln!("{error}\n{USAGE}");
    std::process::exit(2);
}

fn main() {
    let mut seed = None;
    let mut tier = None;
    let mut mode = Mode::Lod;
    let mut route_out = None;
    let mut capture = false;
    let mut river = false;
    let mut compare = None;
    let mut workers = streaming::default_worker_count();
    let mut policy = scheduler::PoolPolicy::CURRENT;
    let mut pool_model_out = None;
    let mut size = (1280, 720);
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = |name: &str| {
            args.next()
                .unwrap_or_else(|| usage(&format!("{name} needs a value")))
        };
        match arg.as_str() {
            "--valley" => {
                let name = value("--valley");
                tier = Some(
                    ValleyDensityTier::from_name(&name)
                        .unwrap_or_else(|| usage(&format!("unknown tier {name}"))),
                );
            }
            "--reference" => mode = Mode::Reference,
            "--cut-source" => mode = Mode::CutSource,
            "--cut" => {
                let pixels = value("--cut")
                    .parse()
                    .ok()
                    .filter(|&pixels: &f32| pixels > 0.0)
                    .unwrap_or_else(|| usage("--cut needs a positive pixel error"));
                mode = Mode::Cut { pixels };
            }
            "--route" => route_out = Some(PathBuf::from(value("--route"))),
            "--capture" => capture = true,
            "--river" => river = true,
            "--pool-before" => policy = scheduler::PoolPolicy::BEFORE,
            "--no-previews" => policy.previews = false,
            "--pool-model" => pool_model_out = Some(PathBuf::from(value("--pool-model"))),
            "--compare" => compare = Some(PathBuf::from(value("--compare"))),
            "--seed" => seed = Some(value("--seed")),
            "--workers" => {
                workers = value("--workers")
                    .parse()
                    .ok()
                    .filter(|&count| count > 0)
                    .unwrap_or_else(|| usage("--workers needs a positive integer"));
            }
            "--size" => {
                let text = value("--size");
                size = text
                    .split_once('x')
                    .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
                    .filter(|&(w, h): &(u32, u32)| w > 0 && h > 0)
                    .unwrap_or_else(|| usage("--size needs WxH"));
            }
            "--help" | "-h" => usage(""),
            text if !text.starts_with("--") && seed.is_none() => seed = Some(text.to_owned()),
            other => usage(&format!("unknown argument {other}")),
        }
    }

    if let Some(out) = pool_model_out {
        let tiers = tier.map_or_else(|| ValleyDensityTier::ALL.to_vec(), |tier| vec![tier]);
        let seed = seed.unwrap_or_else(|| route::DEFAULT_SEED.to_owned());
        pool_model::write_comparison(&out, WorldConfig::from_seed_text(&seed), &tiers);
        return;
    }

    if let Some(out) = route_out {
        let (scene, default_seed) = match (river, tier) {
            (true, None) if mode == Mode::Lod => (RouteScene::River, river::DEFAULT_SEED),
            (true, _) => usage("--river takes no --valley, --reference or --cut"),
            (false, Some(tier)) => (RouteScene::Valley(tier), route::DEFAULT_SEED),
            (false, None) => usage("--route needs --valley TIER or --river"),
        };
        let report = route::run(&RouteOptions {
            scene,
            mode,
            seed: seed.unwrap_or_else(|| default_seed.to_owned()),
            out,
            width: size.0,
            height: size.1,
            workers,
            policy,
            capture,
            compare,
        });
        println!(
            "{}",
            serde_json::to_string(&report).expect("serialize report")
        );
        return;
    }

    let seed = seed.unwrap_or_else(|| {
        if tier.is_some() {
            route::DEFAULT_SEED
        } else {
            DEFAULT_SEED
        }
        .to_owned()
    });
    let event_loop = EventLoop::new().expect("create event loop");
    let mut app = App::new(seed, tier.map(|tier| (tier, mode)));
    event_loop.run_app(&mut app).expect("run event loop");
}
