//! Native winit + wgpu viewer for the procedural world.
//!
//! Generation comes from `worldgen-core`, chunk/LOD lifecycle from
//! `worldgen-runtime`, and render-engine owns the GPU resources and drawing
//! (#123). This application owns the window, input, camera, day clock, scene
//! composition and the chunks' render-engine handles ([`scene`]). `--valley TIER` shows the geological valley's detail
//! meshes (#76) and `--route OUT` renders its fixed benchmark route headless,
//! also through render-engine's virtual geometry cut (`--cut PIXELS`, `cut.rs`).

mod cut;
mod gpu_timer;
mod kits;
mod landform;
mod mesh;
mod pipeline_cache;
mod pool_model;
mod quality;
mod river;
mod route;
mod scene;
mod scheduler;
mod streaming;
mod window;

use std::{
    collections::HashSet,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use glam::Vec3;
use render_engine::quality::QualityProfile;
use route::{Mode, RouteOptions, RouteScene};
use scene::GrassSource;
use streaming::{ChunkSource, ChunkStreamer, StreamEvent};
use window::Display;
use winit::{
    application::ApplicationHandler,
    event::{DeviceEvent, DeviceId, ElementState, MouseButton, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{Window, WindowId},
};
use worldgen_core::{
    ChunkConfig, ChunkCoord, FarTerrain, TerrainSurface, ValleyDensityTier, WorldConfig,
    generate_chunk,
};
use worldgen_meadow::Quality as MeadowQuality;
use worldgen_runtime::{CHUNK_SIZE, FAR_RING, StreamingProfile, WORLD_HORIZON};

const DEFAULT_SEED: &str = "green hills";
const BASE_SPEED: f32 = 24.0;
const LOOK_SENSITIVITY: f32 = 0.0025;
/// The radius (m) of the ball at the camera's ground point that pushes the grass aside (#254,
/// `--trample`, T): about a walker's width.
const CAMERA_BALL_RADIUS: f32 = 0.4;
const USAGE: &str = "usage:
  worldgen-wgpu-viewer [SEED] [--studio RUN_DIR | --landform KIT --at X,Z,SCALE] [--valley 1m|10m|100m [--reference]] [--quality low|medium|high] [--grass off|low|medium|high] [--grass-source field|kit] [--meadow-kit DIR] [--light daylight|golden-hour|overcast] [--hour H] [--no-far] [--no-forest] [--view X,Z,YAW,PITCH[,HEIGHT]] [--aa taa|msaa] [--no-pipeline-cache] [--trample]
  worldgen-wgpu-viewer --route OUT_DIR --valley 1m|10m|100m [--reference | --cut-source | --cut PIXELS] [--capture]
  worldgen-wgpu-viewer --route OUT_DIR --river [--studio RUN_DIR --focus KEY | --landform KIT --at X,Z,SCALE] [--capture] [--building-shots] [--view X,Z,YAW,PITCH[,HEIGHT]] [--trample] [--quality low|medium|high] [--grass off|low|medium|high] [--grass-source field|kit] [--light PRESET [--no-atmosphere]] [--hour H] [--no-far] [--no-forest] [--plain-ground] [--finest] [--aa taa|msaa] [--seed TEXT] [--size WxH] [--pipeline-cache FILE]
                       [--compare REFERENCE_OUT_DIR] [--seed TEXT] [--workers N] [--pool-before] [--no-previews] [--no-prefetch] [--size WxH]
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
}

struct Diagnostics {
    since: Instant,
    frames: u32,
    triangles: u64,
}

struct App {
    studio: Option<(PathBuf, TerrainSurface)>,
    preview: Option<worldgen_scene::studio::Preview>,
    title: String,
    instance: Option<wgpu::Instance>,
    display: Option<Display>,
    streamer: ChunkStreamer,
    /// The render-engine quality profile and the outdoor light (#128): its
    /// preset at the day clock's hour.
    quality: QualityProfile,
    light: worldgen_light::SceneLight,
    /// The meadow's quality (#125) and its kit, when grass is drawn.
    grass: Option<MeadowQuality>,
    /// What draws the grass (#142): render-engine's field or the kit.
    grass_source: GrassSource,
    /// The kits, read through render-engine's kit reader.
    kits: worldgen_scene::kits::Kits,
    started: Instant,
    /// Restricts drawing to the valley scene (valley modes).
    valley: bool,
    /// The simplified far terrain (#150), for the ordinary world unless
    /// `--no-far`.
    far: Option<FarTerrain>,
    /// Draws the trees and shrubs from the Greyhaven kits (#155) unless
    /// `--no-forest`, which draws none (#194).
    forest: bool,
    /// How the ordinary world's edges are smoothed (#172): temporal
    /// anti-aliasing unless `--aa msaa`.
    anti_aliasing: worldgen_light::AntiAliasing,
    /// Builds the pipelines from the last launch's (render-engine #391) unless
    /// `--no-pipeline-cache`.
    pipeline_cache: bool,
    /// Whether a ball at the camera's ground point pushes the grass field aside (#254): `--trample`,
    /// toggled with T.
    trample: bool,
    camera: Camera,
    pressed: HashSet<KeyCode>,
    looking: bool,
    last_frame: Instant,
    diagnostics: Diagnostics,
}

impl App {
    #[allow(clippy::too_many_arguments)]
    fn new(
        seed: String,
        valley: Option<(ValleyDensityTier, Mode)>,
        quality: QualityProfile,
        light: (worldgen_light::Preset, f32),
        grass: Option<MeadowQuality>,
        grass_source: GrassSource,
        meadow_kit: &std::path::Path,
        far: bool,
        forest: bool,
        placement: Option<&landform::Placement>,
        view: Option<route::ReviewView>,
        anti_aliasing: worldgen_light::AntiAliasing,
    ) -> Self {
        let kits = kits::open(meadow_kit);
        let (streamer, camera, reach, title, far_terrain) = match valley {
            None => {
                let world = WorldConfig::from_seed_text(&seed);
                let surface = landform::surface(world, placement);
                let streamer = ChunkStreamer::new(
                    ChunkSource::World(surface.clone(), kits::plant_fit(&kits, forest)),
                    StreamingProfile::WORLD,
                    streaming::default_worker_count(),
                    scheduler::PoolPolicy::CURRENT,
                );
                // A review view (#168) starts at its spot, else above the origin.
                let camera = match view {
                    Some(view) => {
                        let pose = view.of(world).pose;
                        Camera {
                            position: Vec3::from(pose.position),
                            yaw: pose.yaw,
                            pitch: pose.pitch,
                        }
                    }
                    None if placement.is_some() => {
                        let pose = route::landform_pose(
                            &surface,
                            placement.expect("landform placement"),
                            0.,
                        );
                        Camera {
                            position: pose.position,
                            yaw: pose.yaw,
                            pitch: pose.pitch,
                        }
                    }
                    None => Camera {
                        position: Vec3::new(0.0, spawn_height(&seed) + 24.0, 0.0),
                        yaw: std::f32::consts::FRAC_PI_4,
                        pitch: -0.25,
                    },
                };
                let far_terrain = far.then(|| FarTerrain::new(surface, FAR_RING, CHUNK_SIZE));
                let reach = if far { WORLD_HORIZON } else { route::WORLD_FAR };
                (streamer, camera, reach, seed, far_terrain)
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
                (streamer, camera, route::VALLEY_FAR, title, None)
            }
        };
        Self {
            studio: None,
            preview: None,
            title,
            instance: None,
            display: None,
            streamer,
            quality,
            light: worldgen_light::scene_light(light.0, light.1, reach),
            grass,
            grass_source,
            kits,
            started: Instant::now(),
            valley: valley.is_some(),
            far: far_terrain,
            forest,
            anti_aliasing,
            pipeline_cache: true,
            trample: false,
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
        let Some(display) = self.display.as_mut() else {
            return;
        };
        for event in self.streamer.poll() {
            match event {
                StreamEvent::Loaded { key, payload, .. } => {
                    display.chunks.accept(key, &payload);
                }
                StreamEvent::Evicted(key) => {
                    display.chunks.evict(key);
                }
            }
        }

        let valley = self.valley;
        display.chunks.present(
            self.streamer.center(),
            self.streamer
                .desired()
                .iter()
                .filter(|planned| !valley || streaming::in_valley_scene(planned.coord)),
            false,
        );
        display.store_pipelines_when_compiled();
        let (eye, forward) = (self.camera.position, self.camera.forward());
        if let Some(preview) = &mut self.preview {
            preview.update(display.chunks.world_mut(), eye);
        }
        let meadow = display.chunks.update_meadow(eye);
        display.chunks.update_buildings(eye);
        display.chunks.update_forest(eye);
        display.chunks.update_rocks(eye);
        // A ball at the camera's ground point pushes the grass field aside (#254): fly low to
        // walk a trail through it.
        let ball = self
            .trample
            .then(|| display.chunks.grass_ground_at(eye.x, eye.z))
            .flatten()
            .map(|ground| {
                worldgen_scene::trample::ball_on_ground(
                    Vec3::new(eye.x, ground, eye.z),
                    CAMERA_BALL_RADIUS,
                )
            });
        display.chunks.set_grass_interactors(ball.as_slice());
        let scene = if valley {
            scene::plain_scene(eye, forward)
        } else {
            scene::world_scene(
                eye,
                forward,
                &self.light,
                self.started.elapsed().as_secs_f32(),
                &display.quality,
            )
        };
        let work = display.render(&scene);

        self.diagnostics.frames += 1;
        self.diagnostics.triangles = work.cpu_triangles;
        let elapsed = self.diagnostics.since.elapsed();
        if elapsed >= Duration::from_millis(500) {
            let fps = self.diagnostics.frames as f32 / elapsed.as_secs_f32();
            let runtime = self.streamer.diagnostics();
            let center: ChunkCoord = self.streamer.center();
            display.window().set_title(&format!(
                "worldgen | {title} | {fps:.0} fps {ms:.1} ms | chunk ({cx}, {cz}) | desired {desired} cached {cached} in-flight {in_flight} resident {resident} shown {shown} | {instances} instances {draws} draws {tris} tris | grass {grass} {source} {tiles} tiles {patches} patches",
                title = self.title,
                ms = 1000.0 / fps.max(f32::EPSILON),
                cx = center.x,
                cz = center.z,
                desired = runtime.desired_chunks,
                cached = runtime.cached_chunks,
                in_flight = runtime.in_flight_chunks,
                resident = display.chunks.resident_chunks(),
                shown = display.chunks.shown_chunks(),
                instances = work.visible,
                draws = work.draws,
                tris = self.diagnostics.triangles,
                grass = display
                    .chunks
                    .meadow_quality()
                    .map_or("off", |quality| quality.name()),
                source = self.grass_source.name(),
                tiles = display.chunks.grass_tiles(),
                patches = meadow.patches,
            ));
            self.diagnostics.since = Instant::now();
            self.diagnostics.frames = 0;
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.display.is_some() {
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
        let mut display = Display::new(
            instance,
            Arc::new(window),
            self.quality,
            (!self.valley).then_some(self.anti_aliasing),
            &self.kits,
            self.pipeline_cache,
        );
        if !self.valley {
            // Before the grass: its wind blows through the foliage too. The rocks at the
            // forests' level-of-detail scale for the profile (docs/rocks.md).
            display.set_plants_and_rocks(&self.kits, self.forest, self.quality);
            if self.grass_source == GrassSource::Field {
                display.set_grass_field(self.grass);
            }
            if let Some(kit) = kits::meadow(&self.kits, self.grass, display.chunks.kit_encoding()) {
                display
                    .chunks
                    .set_meadow(self.grass.map(|quality| (&kit, quality)));
            }
        }
        if let Some(far) = &self.far {
            display.chunks.set_far_terrain(far.clone());
        }
        if let Some((directory, surface)) = &self.studio {
            let frame = studio_preview(directory, surface, &mut display.chunks, self.quality);
            let direction = (frame.target - frame.eye).normalize();
            self.camera = Camera {
                position: frame.eye,
                yaw: direction.z.atan2(direction.x),
                pitch: direction.y.asin(),
            };
            self.preview = Some(frame);
        }
        display.warm_up(!self.valley && self.light.sky.is_some());
        self.display = Some(display);
        self.last_frame = Instant::now();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(display) = self.display.as_mut() {
                    display.resize(size.width, size.height);
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    if code == KeyCode::Escape {
                        event_loop.exit();
                    }
                    if code == KeyCode::KeyT && event.state.is_pressed() && !event.repeat {
                        self.trample = !self.trample;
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

    fn exiting(&mut self, _: &ActiveEventLoop) {
        if let Some(display) = self.display.as_ref() {
            display.store_pipelines();
        }
    }

    fn about_to_wait(&mut self, _: &ActiveEventLoop) {
        if let Some(display) = self.display.as_ref() {
            display.window().request_redraw();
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

fn studio_preview(
    directory: &std::path::Path,
    surface: &TerrainSurface,
    chunks: &mut scene::ChunkScene,
    quality: QualityProfile,
) -> worldgen_scene::studio::Preview {
    use render_engine_kits::lod::Tier;
    let kit = render_engine_kits::Kit::open(render_engine_kits::Dir(directory.to_owned()))
        .unwrap_or_else(|e| {
            usage(&format!(
                "--studio needs a baked Geometry run directory: {e}"
            ))
        });
    let tier = match quality {
        QualityProfile::Low => Tier::Low,
        QualityProfile::Medium => Tier::Mid,
        QualityProfile::High => Tier::High,
    };
    worldgen_scene::studio::preview(
        chunks.world_mut(),
        surface,
        &kit,
        tier,
        scene::FOV_Y_DEGREES.to_radians(),
    )
    .unwrap_or_else(|e| usage(&format!("cannot display Studio run: {e}")))
}

fn main() {
    let mut seed = None;
    let mut tier = None;
    let mut mode = Mode::Lod;
    let mut route_out = None;
    let mut capture = false;
    let mut building_shots = false;
    let mut river = false;
    let mut compare = None;
    let mut workers = streaming::default_worker_count();
    let mut policy = scheduler::PoolPolicy::CURRENT;
    let mut pool_model_out = None;
    let mut size = (1280, 720);
    let mut quality = QualityProfile::High;
    let mut light = worldgen_light::Preset::default();
    let mut hour = None;
    let mut no_atmosphere = false;
    // The simplified far terrain beyond the streamed chunks (#150).
    let mut far = true;
    // The trees and shrubs from the Greyhaven kits (#155); `--no-forest` draws none (#194).
    let mut forest = true;
    let mut pipeline_cache = true;
    let mut route_pipeline_cache = None;
    let mut plain_ground = false;
    // Every chunk at the finest level (#158): the coarse rings' image reference.
    let mut finest = false;
    // A body pushing the grass field aside (#254): the camera's ground point interactively, a ball
    // rolled across the review view on the river route.
    let mut trample = false;
    // Temporal anti-aliasing in place of 4× MSAA (#172).
    let mut anti_aliasing = worldgen_light::AntiAliasing::default();
    // The meadow follows the quality profile unless `--grass` says otherwise.
    let mut grass: Option<Option<MeadowQuality>> = None;
    let mut grass_source = GrassSource::default();
    let mut meadow_kit = kits::meadow_dir();
    // A review view of one spot (#168): x, z, yaw and pitch (degrees).
    let mut view = None;
    let mut studio = None;
    let mut focus = None;
    let mut relief = None;
    let mut at = None;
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
            "--building-shots" => building_shots = true,
            "--river" => river = true,
            "--pool-before" => policy = scheduler::PoolPolicy::BEFORE,
            "--no-prefetch" => policy.prefetch = false,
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
            "--quality" => {
                let name = value("--quality");
                quality = QualityProfile::from_name(&name)
                    .unwrap_or_else(|| usage(&format!("unknown quality {name}")));
            }
            "--grass" => {
                let name = value("--grass");
                grass = Some(if name == "off" {
                    None
                } else {
                    Some(
                        MeadowQuality::from_name(&name)
                            .unwrap_or_else(|| usage(&format!("unknown grass quality {name}"))),
                    )
                });
            }
            "--grass-source" => {
                let name = value("--grass-source");
                grass_source = GrassSource::from_name(&name)
                    .unwrap_or_else(|| usage(&format!("unknown grass source {name}")));
            }
            "--meadow-kit" => meadow_kit = PathBuf::from(value("--meadow-kit")),
            "--light" => {
                let name = value("--light");
                light = worldgen_light::Preset::from_name(&name)
                    .unwrap_or_else(|| usage(&format!("unknown light preset {name}")));
            }
            "--no-atmosphere" => no_atmosphere = true,
            "--no-far" => far = false,
            "--landform" => relief = Some(PathBuf::from(value("--landform"))),
            "--at" => {
                let xyz: Vec<f32> = value("--at")
                    .split(',')
                    .map(|s| s.parse().unwrap_or_else(|_| usage("--at X,Z,SCALE")))
                    .collect();
                match xyz.as_slice() {
                    &[x, z, scale]
                        if x.is_finite() && z.is_finite() && scale.is_finite() && scale > 0. =>
                    {
                        at = Some(([x, z], scale))
                    }
                    _ => usage("--at X,Z,SCALE needs finite coordinates and positive scale"),
                }
            }
            "--focus" => focus = Some(value("--focus")),
            "--studio" => studio = Some(PathBuf::from(value("--studio"))),
            "--no-forest" => forest = false,
            "--no-pipeline-cache" => pipeline_cache = false,
            "--pipeline-cache" => {
                route_pipeline_cache = Some(PathBuf::from(value("--pipeline-cache")))
            }
            "--plain-ground" => plain_ground = true,
            "--finest" => finest = true,
            "--trample" => trample = true,
            "--aa" => {
                let name = value("--aa");
                anti_aliasing = worldgen_light::AntiAliasing::from_name(&name)
                    .unwrap_or_else(|| usage(&format!("unknown anti-aliasing {name}")));
            }
            "--hour" => {
                hour = Some(
                    value("--hour")
                        .parse()
                        .ok()
                        .filter(|hour: &f32| hour.is_finite())
                        .unwrap_or_else(|| usage("--hour needs a number of hours")),
                );
            }
            "--size" => {
                let text = value("--size");
                size = text
                    .split_once('x')
                    .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
                    .filter(|&(w, h): &(u32, u32)| w > 0 && h > 0)
                    .unwrap_or_else(|| usage("--size needs WxH"));
            }
            "--view" => {
                let text = value("--view");
                let values: Vec<f32> = text
                    .split(',')
                    .map(|v| v.trim().parse::<f32>())
                    .collect::<Result<_, _>>()
                    .unwrap_or_default();
                let (&[x, z, yaw, pitch], height) = match values[..] {
                    [ref view @ .., height] if view.len() == 4 && height > 0.0 => {
                        (view.try_into().unwrap(), Some(height))
                    }
                    ref view if view.len() == 4 => (view.try_into().unwrap(), None),
                    _ => usage("--view needs X,Z,YAW,PITCH[,HEIGHT] (metres, degrees)"),
                };
                view = Some(route::ReviewView {
                    x,
                    z,
                    yaw: yaw.to_radians(),
                    pitch: pitch.to_radians(),
                    height,
                });
            }
            "--help" | "-h" => usage(""),
            text if !text.starts_with("--") && seed.is_none() => seed = Some(text.to_owned()),
            other => usage(&format!("unknown argument {other}")),
        }
    }

    if at.is_some() && relief.is_none()
        || relief.is_some()
            && (studio.is_some() || tier.is_some() || pool_model_out.is_some() || view.is_some())
    {
        usage("--landform KIT [--at X,Z,SCALE] uses the ordinary world and its own camera");
    }
    let placement = relief.map(|kit| {
        let (center, scale) = at.unwrap_or(([0., 0.], 4.));
        landform::Placement { kit, center, scale }
    });
    if focus.is_some() != (studio.is_some() && route_out.is_some()) || (focus.is_some() && !river) {
        usage("a Studio flight requires --route OUT --river --studio RUN_DIR --focus KEY");
    }
    if studio.is_some() && (tier.is_some() || view.is_some() || pool_model_out.is_some()) {
        usage("--studio frames the local kit in the interactive world and requires its own view");
    }
    // The grass follows the profile, at most medium: high's longer, denser field cost 1–2 ms a
    // view more and looked the same (measured after #206). `--grass high` still draws it.
    let grass = grass.unwrap_or(match MeadowQuality::from_name(quality.name()) {
        Some(MeadowQuality::High) => Some(MeadowQuality::Medium),
        other => other,
    });
    // The clock is the viewer's; each preset has its own hour unless `--hour` sets one.
    let hour = hour.unwrap_or_else(|| light.default_hour());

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
            quality,
            light,
            hour,
            no_atmosphere,
            far,
            grass,
            grass_source,
            meadow_kit,
            building_shots,
            forest,
            plain_ground,
            finest,
            view,
            trample,
            anti_aliasing,
            pipeline_cache: route_pipeline_cache,
            studio: studio.zip(focus),
            placement,
        })
        .unwrap_or_else(|reason| {
            eprintln!("{reason}");
            std::process::exit(1)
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
    let studio = studio.map(|dir| (dir, TerrainSurface::new(WorldConfig::from_seed_text(&seed))));
    let mut app = App::new(
        seed,
        tier.map(|tier| (tier, mode)),
        quality,
        (light, hour),
        grass,
        grass_source,
        &meadow_kit,
        far,
        forest,
        placement.as_ref(),
        view,
        anti_aliasing,
    );
    app.studio = studio;
    app.pipeline_cache = pipeline_cache;
    app.trample = trample;
    event_loop.run_app(&mut app).expect("run event loop");
}
