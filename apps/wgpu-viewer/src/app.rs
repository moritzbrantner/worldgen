//! The interactive viewer: the window's events, the camera and its input, and one frame of the
//! streamed world.

use std::{
    collections::HashSet,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use glam::Vec3;
use render_engine::quality::QualityProfile;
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

use crate::{
    kits, landform,
    options::usage,
    route::{self, Mode},
    scene::{self, GrassSource},
    scheduler,
    streaming::{self, ChunkSource, ChunkStreamer, StreamEvent},
    studio,
    window::Display,
};

const BASE_SPEED: f32 = 24.0;

const LOOK_SENSITIVITY: f32 = 0.0025;

/// The radius (m) of the ball at the camera's ground point that pushes the grass aside (#254,
/// `--trample`, T): about a walker's width.
const CAMERA_BALL_RADIUS: f32 = 0.4;

/// What the window shows and how, from the command line ([`crate::options`]).
pub struct InteractiveOptions {
    pub seed: String,
    /// The geological valley at a density tier, streamed or in full (#76); `None` is the
    /// ordinary world.
    pub valley: Option<(ValleyDensityTier, Mode)>,
    pub quality: QualityProfile,
    /// The outdoor light's preset and the day clock's hour (#128).
    pub light: (worldgen_light::Preset, f32),
    pub grass: Option<MeadowQuality>,
    pub grass_source: GrassSource,
    pub meadow_kit: PathBuf,
    pub far: bool,
    pub forest: bool,
    pub placement: Option<landform::Placement>,
    pub view: Option<route::ReviewView>,
    pub anti_aliasing: worldgen_light::AntiAliasing,
    /// A Studio run to frame instead of flying free (`--studio`).
    pub studio: Option<PathBuf>,
    pub pipeline_cache: bool,
    pub trample: bool,
}

/// Opens the window and runs until it closes.
pub fn run(options: InteractiveOptions) {
    let event_loop = EventLoop::new().expect("create event loop");
    event_loop
        .run_app(&mut App::new(options))
        .expect("run event loop");
}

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
    fn new(options: InteractiveOptions) -> Self {
        let InteractiveOptions {
            seed,
            valley,
            quality,
            light,
            grass,
            grass_source,
            meadow_kit,
            far,
            forest,
            placement,
            view,
            anti_aliasing,
            studio,
            pipeline_cache,
            trample,
        } = options;
        let studio = studio.map(|dir| {
            let world = WorldConfig::from_seed_text(&seed);
            (dir, TerrainSurface::new(world))
        });
        let kits = kits::open(&meadow_kit);
        let (streamer, camera, reach, title, far_terrain) = match valley {
            None => {
                let world = WorldConfig::from_seed_text(&seed);
                let surface = landform::surface(world, placement.as_ref());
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
                    None => match &placement {
                        Some(placement) => {
                            let pose = route::landform_pose(&surface, placement, 0.);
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
            studio,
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
            pipeline_cache,
            trample,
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
        display.set_water_volume(eye);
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
            let frame = studio::preview(directory, surface, &mut display.chunks, self.quality);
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
