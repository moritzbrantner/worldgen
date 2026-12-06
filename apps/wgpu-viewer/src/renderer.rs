//! wgpu representation of streamed terrain. Chunk vertex/index buffers are
//! created once when a chunk is accepted by the runtime and dropped when the
//! runtime evicts it. [`Gpu`] owns the device and chunk resources and draws
//! into any colour target: the window's surface ([`Renderer`]) or the
//! headless route harness's offscreen texture.

use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3, Vec4};
use wgpu::util::DeviceExt;
use winit::window::Window;
use worldgen_runtime::ChunkKey;

use crate::mesh::{ChunkIndices, CompactMesh, CompactVertex, GridTopology};

pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
pub const SKY: [f32; 3] = [0.42, 0.62, 0.86];
/// Readback slots for GPU timestamps; a frame without a free slot is untimed.
const TIMER_SLOTS: usize = 4;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct FrameUniform {
    view_proj: [[f32; 4]; 4],
    camera: [f32; 4],
    sun: [f32; 4],
    sky: [f32; 4],
}

struct ChunkMesh {
    vertices: wgpu::Buffer,
    /// The decoding origin and quantum, one instance.
    origin: wgpu::Buffer,
    indices: IndexSource,
    index_count: u32,
    triangles: u64,
    skirt_triangles: u64,
    bytes: u64,
    min: Vec3,
    max: Vec3,
}

/// A chunk's indices: its own buffer or its grid topology's shared one.
enum IndexSource {
    Own(wgpu::Buffer),
    Grid(GridTopology),
}

/// One grid topology's index buffer and the chunks using it.
struct SharedIndices {
    buffer: wgpu::Buffer,
    users: usize,
}

pub struct FrameView {
    pub view_proj: Mat4,
    pub camera: Vec3,
    pub far: f32,
}

/// What one frame submitted.
#[derive(Debug, Clone, Copy, Default)]
pub struct FrameStats {
    pub triangles: u64,
    pub skirt_triangles: u64,
    pub drawn_chunks: u32,
    pub culled_chunks: u32,
}

/// One chunk's buffer creation.
#[derive(Debug, Clone, Copy)]
pub struct UploadStats {
    pub ms: f64,
    pub bytes: u64,
}

struct TimerSlot {
    buffer: wgpu::Buffer,
    frame: Option<u64>,
    mapped: Arc<AtomicBool>,
    submitted: bool,
}

/// Render-pass GPU time through timestamp queries, read back asynchronously.
struct GpuTimer {
    queries: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    slots: Vec<TimerSlot>,
    period_ns: f64,
}

pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    frame_buffer: wgpu::Buffer,
    frame_bind_group: wgpu::BindGroup,
    chunks: HashMap<ChunkKey, ChunkMesh>,
    grid_indices: HashMap<GridTopology, SharedIndices>,
    timer: Option<GpuTimer>,
    frame_index: u64,
    pending_slot: Option<usize>,
}

impl Gpu {
    /// Requests a device on `adapter` (with timestamp queries when offered)
    /// and builds the terrain pipeline for `color_format`.
    pub fn new(adapter: &wgpu::Adapter, color_format: wgpu::TextureFormat) -> Self {
        let timestamps = adapter.features().contains(wgpu::Features::TIMESTAMP_QUERY);
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("worldgen-viewer"),
            required_features: if timestamps {
                wgpu::Features::TIMESTAMP_QUERY
            } else {
                wgpu::Features::empty()
            },
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        }))
        .expect("request wgpu device");

        let shader = device.create_shader_module(wgpu::include_wgsl!("terrain.wgsl"));
        let frame_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame uniform"),
            size: size_of::<FrameUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("frame layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let frame_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("frame bind group"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: frame_buffer.as_entire_binding(),
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("terrain layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("terrain"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[
                    Some(wgpu::VertexBufferLayout {
                        array_stride: size_of::<CompactVertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &wgpu::vertex_attr_array![0 => Uint16x4, 1 => Snorm16x2, 2 => Unorm8x4],
                    }),
                    Some(wgpu::VertexBufferLayout {
                        array_stride: 16,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &wgpu::vertex_attr_array![3 => Float32x4],
                    }),
                ],
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(color_format.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let timer = timestamps.then(|| GpuTimer::new(&device, &queue));

        Self {
            device,
            queue,
            pipeline,
            frame_buffer,
            frame_bind_group,
            chunks: HashMap::new(),
            grid_indices: HashMap::new(),
            timer,
            frame_index: 0,
            pending_slot: None,
        }
    }

    pub fn has_timestamps(&self) -> bool {
        self.timer.is_some()
    }

    pub fn upload(&mut self, key: ChunkKey, mesh: &CompactMesh) -> UploadStats {
        let started = Instant::now();
        self.release(key);
        if mesh.is_empty() {
            return UploadStats { ms: 0.0, bytes: 0 };
        }
        let vertices = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("chunk vertices"),
                contents: bytemuck::cast_slice(&mesh.vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });
        let origin = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("chunk origin"),
                contents: bytemuck::cast_slice(&[
                    mesh.origin.x,
                    mesh.origin.y,
                    mesh.origin.z,
                    mesh.quantum,
                ]),
                usage: wgpu::BufferUsages::VERTEX,
            });
        let mut bytes = vertices.size() + origin.size();
        let indices = match &mesh.indices {
            ChunkIndices::Own(indices) => {
                let buffer = self
                    .device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("chunk indices"),
                        contents: bytemuck::cast_slice(indices),
                        usage: wgpu::BufferUsages::INDEX,
                    });
                bytes += buffer.size();
                IndexSource::Own(buffer)
            }
            ChunkIndices::Grid(grid) => {
                let device = &self.device;
                let shared = self.grid_indices.entry(*grid).or_insert_with(|| {
                    let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("grid indices"),
                        contents: bytemuck::cast_slice(&grid.indices()),
                        usage: wgpu::BufferUsages::INDEX,
                    });
                    bytes += buffer.size();
                    SharedIndices { buffer, users: 0 }
                });
                shared.users += 1;
                IndexSource::Grid(*grid)
            }
        };
        self.chunks.insert(
            key,
            ChunkMesh {
                vertices,
                origin,
                indices,
                index_count: mesh.index_count,
                triangles: mesh.triangles(),
                skirt_triangles: u64::from(mesh.skirt_triangles),
                bytes: mesh.own_bytes(),
                min: mesh.min,
                max: mesh.max,
            },
        );
        UploadStats {
            ms: started.elapsed().as_secs_f64() * 1000.0,
            bytes,
        }
    }

    pub fn release(&mut self, key: ChunkKey) {
        let Some(mesh) = self.chunks.remove(&key) else {
            return;
        };
        if let IndexSource::Grid(grid) = mesh.indices
            && let Some(shared) = self.grid_indices.get_mut(&grid)
        {
            shared.users -= 1;
            if shared.users == 0 {
                self.grid_indices.remove(&grid);
            }
        }
    }

    /// Returns the resident mesh for a chunk coordinate, preferring `key` and
    /// otherwise any other resident LOD of the same chunk so the terrain has no
    /// holes while a new LOD is generated.
    pub fn resident_for(&self, key: ChunkKey) -> Option<ChunkKey> {
        if self.chunks.contains_key(&key) {
            return Some(key);
        }
        self.chunks
            .keys()
            .filter(|candidate| candidate.x == key.x && candidate.z == key.z)
            .max_by_key(|candidate| candidate.resolution)
            .copied()
    }

    pub fn resident_chunks(&self) -> usize {
        self.chunks.len()
    }

    /// Triangles held in GPU buffers (skirts included) and their bytes, the
    /// shared grid indices counted once.
    pub fn resident_triangles_and_bytes(&self) -> (u64, u64) {
        let shared: u64 = self
            .grid_indices
            .values()
            .map(|shared| shared.buffer.size())
            .sum();
        self.chunks
            .values()
            .fold((0, shared), |(triangles, bytes), mesh| {
                (triangles + mesh.triangles, bytes + mesh.bytes)
            })
    }

    /// Records the terrain pass for `visible` chunks into `encoder`, culling
    /// chunks outside the view frustum.
    pub fn encode(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        view: &FrameView,
        visible: &[ChunkKey],
    ) -> FrameStats {
        let uniform = FrameUniform {
            view_proj: view.view_proj.to_cols_array_2d(),
            camera: view.camera.extend(1.0).to_array(),
            sun: Vec3::new(0.45, 0.8, 0.35)
                .normalize()
                .extend(0.0)
                .to_array(),
            sky: [SKY[0], SKY[1], SKY[2], view.far],
        };
        self.queue
            .write_buffer(&self.frame_buffer, 0, bytemuck::bytes_of(&uniform));

        let frustum = Frustum::new(view.view_proj);
        let slot = self.timer.as_ref().and_then(GpuTimer::free_slot);
        let timestamp_writes = match (&self.timer, slot) {
            (Some(timer), Some(_)) => Some(wgpu::RenderPassTimestampWrites {
                query_set: &timer.queries,
                beginning_of_pass_write_index: Some(0),
                end_of_pass_write_index: Some(1),
            }),
            _ => None,
        };
        let mut stats = FrameStats::default();
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("terrain pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: SKY[0] as f64,
                            g: SKY[1] as f64,
                            b: SKY[2] as f64,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.frame_bind_group, &[]);
            for key in visible {
                let Some(mesh) = self.chunks.get(key) else {
                    continue;
                };
                if !frustum.intersects(mesh.min, mesh.max) {
                    stats.culled_chunks += 1;
                    continue;
                }
                let indices = match &mesh.indices {
                    IndexSource::Own(buffer) => buffer,
                    IndexSource::Grid(grid) => &self.grid_indices[grid].buffer,
                };
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                pass.set_vertex_buffer(1, mesh.origin.slice(..));
                pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..mesh.index_count, 0, 0..1);
                stats.triangles += mesh.triangles;
                stats.skirt_triangles += mesh.skirt_triangles;
                stats.drawn_chunks += 1;
            }
        }
        if let (Some(timer), Some(slot)) = (&mut self.timer, slot) {
            timer.record(encoder, slot, self.frame_index);
            self.pending_slot = Some(slot);
        }
        self.frame_index += 1;
        stats
    }

    /// Call after submitting the encoder passed to [`Self::encode`].
    pub fn after_submit(&mut self) {
        if let (Some(timer), Some(slot)) = (&mut self.timer, self.pending_slot.take()) {
            timer.map(slot);
        }
        let _ = self.device.poll(wgpu::PollType::Poll);
    }

    /// GPU times (frame index, milliseconds) of frames whose timestamps have
    /// been read back since the last call. `wait` blocks for every frame in
    /// flight.
    pub fn take_gpu_times(&mut self, wait: bool) -> Vec<(u64, f64)> {
        if wait {
            let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        }
        self.timer
            .as_mut()
            .map(GpuTimer::collect)
            .unwrap_or_default()
    }
}

impl GpuTimer {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let queries = device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("pass timestamps"),
            ty: wgpu::QueryType::Timestamp,
            count: 2,
        });
        let resolve = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("timestamp resolve"),
            size: 16,
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let slots = (0..TIMER_SLOTS)
            .map(|_| TimerSlot {
                buffer: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("timestamp readback"),
                    size: 16,
                    usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }),
                frame: None,
                mapped: Arc::new(AtomicBool::new(false)),
                submitted: false,
            })
            .collect();
        Self {
            queries,
            resolve,
            slots,
            period_ns: f64::from(queue.get_timestamp_period()),
        }
    }

    fn free_slot(&self) -> Option<usize> {
        self.slots.iter().position(|slot| slot.frame.is_none())
    }

    fn record(&mut self, encoder: &mut wgpu::CommandEncoder, slot: usize, frame: u64) {
        encoder.resolve_query_set(&self.queries, 0..2, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.slots[slot].buffer, 0, 16);
        self.slots[slot].frame = Some(frame);
    }

    fn map(&mut self, slot: usize) {
        let slot = &mut self.slots[slot];
        let mapped = Arc::clone(&slot.mapped);
        slot.submitted = true;
        slot.buffer
            .map_async(wgpu::MapMode::Read, .., move |result| {
                if result.is_ok() {
                    mapped.store(true, Ordering::Release);
                }
            });
    }

    fn collect(&mut self) -> Vec<(u64, f64)> {
        let mut times = Vec::new();
        for slot in &mut self.slots {
            if !slot.submitted || !slot.mapped.load(Ordering::Acquire) {
                continue;
            }
            let stamps: [u64; 2] = {
                let view = slot.buffer.get_mapped_range(..).expect("mapped timestamps");
                bytemuck::pod_read_unaligned(&view[..16])
            };
            slot.buffer.unmap();
            slot.mapped.store(false, Ordering::Release);
            slot.submitted = false;
            if let Some(frame) = slot.frame.take()
                && stamps[1] > stamps[0]
            {
                times.push((
                    frame,
                    (stamps[1] - stamps[0]) as f64 * self.period_ns / 1.0e6,
                ));
            }
        }
        times
    }
}

/// Clip-space frustum planes (wgpu depth range 0..1) as `n.xyz . p + w >= 0`.
struct Frustum([Vec4; 6]);

impl Frustum {
    fn new(view_proj: Mat4) -> Self {
        let [r0, r1, r2, r3] = [0, 1, 2, 3].map(|row| view_proj.row(row));
        Self([r3 + r0, r3 - r0, r3 + r1, r3 - r1, r2, r3 - r2])
    }

    fn intersects(&self, min: Vec3, max: Vec3) -> bool {
        self.0.iter().all(|plane| {
            let corner = Vec3::new(
                if plane.x >= 0.0 { max.x } else { min.x },
                if plane.y >= 0.0 { max.y } else { min.y },
                if plane.z >= 0.0 { max.z } else { min.z },
            );
            plane.truncate().dot(corner) + plane.w >= 0.0
        })
    }
}

pub fn create_depth(device: &wgpu::Device, width: u32, height: u32) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("depth"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}

/// The interactive window's surface around a [`Gpu`].
pub struct Renderer {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    depth: wgpu::TextureView,
    pub gpu: Gpu,
}

impl Renderer {
    pub fn new(instance: &wgpu::Instance, window: Arc<Window>) -> Self {
        let surface = instance
            .create_surface(Arc::clone(&window))
            .expect("create wgpu surface");
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .expect("no compatible wgpu adapter");

        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .expect("surface unsupported by adapter");
        let capabilities = surface.get_capabilities(&adapter);
        if let Some(format) = capabilities.formats.iter().find(|format| format.is_srgb()) {
            config.format = *format;
        }
        config.present_mode = wgpu::PresentMode::AutoVsync;
        let gpu = Gpu::new(&adapter, config.format);
        surface.configure(&gpu.device, &config);
        let depth = create_depth(&gpu.device, config.width, config.height);

        Self {
            window,
            surface,
            config,
            depth,
            gpu,
        }
    }

    pub fn window(&self) -> &Window {
        &self.window
    }

    pub fn aspect(&self) -> f32 {
        self.config.width as f32 / self.config.height as f32
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.gpu.device, &self.config);
        self.depth = create_depth(&self.gpu.device, width, height);
    }

    /// Draws the given chunks and returns what was submitted.
    pub fn render(&mut self, view: &FrameView, visible: &[ChunkKey]) -> FrameStats {
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.gpu.device, &self.config);
                return FrameStats::default();
            }
            _ => return FrameStats::default(),
        };
        let target = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let stats = self
            .gpu
            .encode(&mut encoder, &target, &self.depth, view, visible);
        self.gpu.queue.submit([encoder.finish()]);
        self.gpu.after_submit();
        // The window shows no GPU times; drain them so slots stay free.
        self.gpu.take_gpu_times(false);
        self.window.pre_present_notify();
        self.gpu.queue.present(frame);
        stats
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frustum_keeps_boxes_in_front_and_culls_boxes_behind() {
        let projection = glam::camera::rh::proj::directx::perspective(1.0, 1.5, 0.5, 1000.0);
        let view = glam::camera::rh::view::look_to_mat4(Vec3::ZERO, Vec3::Z, Vec3::Y);
        let frustum = Frustum::new(projection * view);

        let ahead = Vec3::new(0.0, 0.0, 50.0);
        assert!(frustum.intersects(ahead - 5.0, ahead + 5.0));
        let behind = Vec3::new(0.0, 0.0, -50.0);
        assert!(!frustum.intersects(behind - 5.0, behind + 5.0));
        let beyond_far = Vec3::new(0.0, 0.0, 1200.0);
        assert!(!frustum.intersects(beyond_far - 5.0, beyond_far + 5.0));
        // A box straddling the camera is kept.
        assert!(frustum.intersects(Vec3::splat(-5.0), Vec3::splat(5.0)));
    }
}
