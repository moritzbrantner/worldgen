//! Native winit + wgpu viewer for the procedural world.
//!
//! Generation comes from `worldgen-core`, chunk/LOD lifecycle from
//! `worldgen-runtime`; this application owns only windowing, input, camera,
//! and GPU resources.

mod renderer;
mod streaming;

use std::{
    collections::HashSet,
    sync::Arc,
    time::{Duration, Instant},
};

use glam::{Mat4, Vec3};
use renderer::{FrameView, Renderer};
use streaming::{ChunkStreamer, StreamEvent};
use winit::{
    application::ApplicationHandler,
    event::{DeviceEvent, DeviceId, ElementState, MouseButton, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{Window, WindowId},
};
use worldgen_core::{ChunkConfig, ChunkCoord, WorldConfig, generate_chunk};
use worldgen_runtime::{ACTIVE_RADIUS, CHUNK_SIZE};

const DEFAULT_SEED: &str = "green hills";
const BASE_SPEED: f32 = 24.0;
const LOOK_SENSITIVITY: f32 = 0.0025;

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
    seed: String,
    instance: Option<wgpu::Instance>,
    renderer: Option<Renderer>,
    streamer: ChunkStreamer,
    camera: Camera,
    pressed: HashSet<KeyCode>,
    looking: bool,
    last_frame: Instant,
    diagnostics: Diagnostics,
}

impl App {
    fn new(seed: String) -> Self {
        let streamer = ChunkStreamer::new(&seed);
        let spawn_height = spawn_height(&seed);
        Self {
            seed,
            instance: None,
            renderer: None,
            streamer,
            camera: Camera {
                position: Vec3::new(0.0, spawn_height + 24.0, 0.0),
                yaw: std::f32::consts::FRAC_PI_4,
                pitch: -0.25,
            },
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
                StreamEvent::Loaded(key, chunk) => renderer.upload(key, &chunk),
                StreamEvent::Evicted(key) => renderer.release(key),
            }
        }

        let visible: Vec<_> = self
            .streamer
            .desired()
            .iter()
            .filter_map(|planned| renderer.resident_for(planned.key))
            .collect();

        let far = (ACTIVE_RADIUS as f32 + 1.5) * CHUNK_SIZE;
        let projection = glam::camera::rh::proj::directx::perspective(
            60f32.to_radians(),
            renderer.aspect(),
            0.5,
            far,
        );
        let triangles = renderer.render(
            &FrameView {
                view_proj: projection * self.camera.view(),
                camera: self.camera.position,
                far,
            },
            &visible,
        );

        self.diagnostics.frames += 1;
        self.diagnostics.triangles = triangles;
        let elapsed = self.diagnostics.since.elapsed();
        if elapsed >= Duration::from_millis(500) {
            let fps = self.diagnostics.frames as f32 / elapsed.as_secs_f32();
            let runtime = self.streamer.diagnostics();
            let center: ChunkCoord = self.streamer.center();
            renderer.window().set_title(&format!(
                "worldgen | {seed} | {fps:.0} fps {ms:.1} ms | chunk ({cx}, {cz}) | desired {desired} cached {cached} in-flight {in_flight} gpu {gpu} | {tris} tris",
                seed = self.seed,
                ms = 1000.0 / fps.max(f32::EPSILON),
                cx = center.x,
                cz = center.z,
                desired = runtime.desired_chunks,
                cached = runtime.cached_chunks,
                in_flight = runtime.in_flight_chunks,
                gpu = renderer.resident_chunks(),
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

fn main() {
    let seed = std::env::args()
        .nth(1)
        .unwrap_or_else(|| DEFAULT_SEED.to_owned());
    let event_loop = EventLoop::new().expect("create event loop");
    let mut app = App::new(seed);
    event_loop.run_app(&mut app).expect("run event loop");
}
