//! The valley route through render-engine's virtual geometry cut (#76).
//!
//! The viewer's own modes ([`crate::route`]) draw the valley with its own
//! pipeline. These two draw it with render-engine's `World` and `Viewport`
//! instead, so the cut runs on worldgen's scene, route and report:
//!
//! - `cut-source` (`--cut-source`): every scene chunk's cluster hierarchy
//!   with virtual geometry off. That draws each chunk's source grid as
//!   worldgen triangulates it, the tier's full density: the image reference
//!   of the cut, in the same renderer and lighting.
//! - `cut` (`--cut PIXELS`): the same hierarchies through the cut at PIXELS of
//!   projected error, selected on the GPU where the device can
//!   (`CutSelection::Gpu`), otherwise on the CPU.
//!
//! Each of the 64 scene chunks is generated at the tier's detail resolution
//! (`generate_valley_detail`, the reference mode's mesh), built into a
//! crack-free quadtree hierarchy with `ClusterMeshData::from_grid` on the
//! generation threads, and uploaded as a compact cluster mesh: 16 bytes a
//! vertex on the viewer's position quantum, so neighbouring chunks keep
//! identical borders. The queue is submitted after each chunk, so staged
//! uploads do not pile up. Like the reference mode, every chunk is resident
//! before the route starts; the cut keeps every level of every hierarchy.
//!
//! The scene is lit by one sun without shadows and no fog, as close to the
//! viewer's own shading as render-engine's standard material comes, but not
//! the same: compare images only within one renderer (`cut` against
//! `cut-source`, `lod` against `reference`).

use std::{
    fs,
    io::{BufWriter, Write},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use glam::{Mat4, Vec3, Vec4};
use render_engine::{
    headless::Headless,
    material::StandardMaterial,
    mesh::MeshData,
    renderer::{FrameTimestamps, Viewport},
    scene::{Ambient, Camera, Scene, ShadowFilter, ShadowMapSizes, Sun, Tonemapping},
    virtual_geometry::{ClusterMeshData, CutSelection, Diagonal, GridClusters, VirtualGeometry},
    world::{Instance, ShadowCasting, World},
};
use serde_json::{Value, json};
use worldgen_core::{
    ChunkConfig, ValleyDetailMesh, WorldConfig, generate_valley_detail, valley_scene_coords,
};

use crate::{
    mesh::POSITION_QUANTUM,
    quality::{self, FrameQuality},
    route::{
        self, FOV_Y_DEGREES, FPS, Mode, Offscreen, Pose, QUALITY_STRIDE, RouteOptions, STILLS,
        VIDEO_STRIDE,
    },
};

/// Bytes a compact vertex takes in render-engine (`World::add_compact_cluster_mesh`).
const COMPACT_VERTEX_BYTES: u64 = 16;
/// Timestamp queries reserved per frame: a begin and an end for each pass.
const QUERIES: u32 = 64;
/// Timestamp readbacks in flight at once.
const READBACKS: usize = 8;

/// A chunk generated and built into its hierarchy on a worker, before upload.
struct Built {
    index: usize,
    cluster: ClusterMeshData,
    generate_ms: f64,
    build_ms: f64,
}

/// A detail mesh as render-engine mesh data: the grid's vertices, no indices
/// (`from_grid` makes them).
fn grid_mesh(detail: &ValleyDetailMesh) -> MeshData {
    let vectors = |values: &[f32]| {
        values
            .as_chunks::<3>()
            .0
            .iter()
            .map(|c| Vec3::from_array(*c))
            .collect::<Vec<_>>()
    };
    MeshData {
        positions: vectors(&detail.positions),
        normals: vectors(&detail.normals),
        colors: detail
            .colors
            .as_chunks::<3>()
            .0
            .iter()
            .map(|c| Vec4::new(c[0], c[1], c[2], 1.0))
            .collect(),
        ..MeshData::default()
    }
}

/// About 8 cells a cluster side: the cluster size whose quadtree splits
/// `cells` evenly nearest to 8 (88 → 11, 280 → 9, 884 → 7), as render-engine's
/// valley harness picks it.
fn cluster_cells(cells: u32) -> u32 {
    let depth = (cells as f32 / 8.0).log2().round().max(0.0) as u32;
    cells.div_ceil(1 << depth).max(2)
}

fn build_chunk(world: WorldConfig, options: &RouteOptions, index: usize) -> Built {
    let coord = valley_scene_coords()[index];
    let resolution = options.tier().detail_resolution();
    let started = Instant::now();
    let config =
        ChunkConfig::new(ChunkConfig::DEMO.size, resolution).expect("tier detail config is valid");
    let detail = generate_valley_detail(world, coord, config).expect("valley detail mesh");
    let generate_ms = started.elapsed().as_secs_f64() * 1000.0;
    let started = Instant::now();
    let cluster = ClusterMeshData::from_grid(
        grid_mesh(&detail),
        detail.resolution,
        GridClusters {
            cluster_cells: cluster_cells(detail.resolution),
            // The detail mesh's triangles are [a, c, b, b, c, d].
            diagonal: Diagonal::Anti,
            drop_levels: 0,
        },
    )
    .expect("a valley chunk is a regular grid");
    Built {
        index,
        cluster,
        generate_ms,
        build_ms: started.elapsed().as_secs_f64() * 1000.0,
    }
}

/// The route's scene at `pose`: the viewer's camera, one sun, no shadows or fog.
fn scene(pose: &Pose) -> Scene {
    Scene {
        camera: Camera {
            eye: pose.position,
            target: pose.position + pose.forward(),
            fov_y: FOV_Y_DEGREES.to_radians(),
            near: 0.5,
            ev100: 14.5,
            shadow_filter: ShadowFilter::Gaussian,
            tonemapping: Tonemapping::TonyMcMapface,
        },
        clear_color: Vec3::from_array(crate::renderer::SKY),
        sun: Some(Sun {
            direction: Vec3::new(0.6, -0.55, -0.4).normalize(),
            color: Vec3::ONE,
            illuminance: 80_000.0,
            shadows: None,
        }),
        moon: None,
        sky: None,
        ambient: Ambient {
            color: Vec3::new(0.6, 0.7, 1.0),
            brightness: 3_000.0,
        },
        point_lights: Vec::new(),
        spot_lights: Vec::new(),
        shadow_maps: ShadowMapSizes::default(),
        environment: None,
        fog: None,
        overlay: Vec::new(),
        time: 0.0,
    }
}

/// GPU time per frame from the passes' timestamps, read back asynchronously
/// through a ring of buffers.
struct GpuTimer {
    query_set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    slots: Vec<(wgpu::Buffer, Option<(u32, u32)>)>,
    done: (mpsc::Sender<usize>, mpsc::Receiver<usize>),
    next: usize,
    period_ms: f64,
    /// Per pass label, whether it draws the terrain (the cut's pass and the lit passes).
    geometry: Vec<bool>,
    /// (frame, all passes, geometry passes) in ms.
    times: Vec<(u32, f64, f64)>,
}

impl GpuTimer {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Self> {
        if !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return None;
        }
        let size = u64::from(QUERIES) * 8;
        let buffer = |label, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        Some(Self {
            query_set: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("cut route timestamps"),
                ty: wgpu::QueryType::Timestamp,
                count: QUERIES,
            }),
            resolve: buffer(
                "cut route timestamp resolve",
                wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            ),
            slots: (0..READBACKS)
                .map(|_| {
                    (
                        buffer(
                            "cut route timestamp readback",
                            wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                        ),
                        None,
                    )
                })
                .collect(),
            done: mpsc::channel(),
            next: 0,
            period_ms: f64::from(queue.get_timestamp_period()) / 1e6,
            geometry: Vec::new(),
            times: Vec::new(),
        })
    }

    /// Resolves this frame's `queries` into the next free readback slot.
    fn resolve(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        viewport: &Viewport,
        frame: u32,
    ) {
        let queries = viewport.timestamp_queries().min(QUERIES);
        self.geometry = viewport
            .pass_labels()
            .iter()
            .map(|label| *label == "gpu cut" || label.starts_with("lit"))
            .collect();
        while self.slots[self.next].1.is_some() {
            device
                .poll(wgpu::PollType::wait_indefinitely())
                .expect("poll timestamps");
            self.collect();
        }
        encoder.resolve_query_set(&self.query_set, 0..queries, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(
            &self.resolve,
            0,
            &self.slots[self.next].0,
            0,
            u64::from(queries) * 8,
        );
        self.slots[self.next].1 = Some((frame, queries));
    }

    /// Maps the slot just resolved, once its frame is submitted.
    fn after_submit(&mut self) {
        let slot = self.next;
        let sender = self.done.0.clone();
        self.slots[slot]
            .0
            .map_async(wgpu::MapMode::Read, .., move |result| {
                result.expect("map timestamps");
                let _ = sender.send(slot);
            });
        self.next = (self.next + 1) % self.slots.len();
    }

    /// Reads every slot whose mapping has completed.
    fn collect(&mut self) {
        while let Ok(slot) = self.done.1.try_recv() {
            let (buffer, pending) = &mut self.slots[slot];
            let Some((frame, queries)) = pending.take() else {
                continue;
            };
            let (mut total, mut geometry) = (0.0, 0.0);
            {
                let bytes = buffer
                    .get_mapped_range(..u64::from(queries) * 8)
                    .expect("mapped timestamps");
                let ticks: &[u64] = bytemuck::cast_slice(&bytes);
                for (pass, [begin, end]) in ticks.as_chunks::<2>().0.iter().enumerate() {
                    let ms = end.wrapping_sub(*begin) as f64 * self.period_ms;
                    total += ms;
                    if self.geometry.get(pass).copied().unwrap_or(false) {
                        geometry += ms;
                    }
                }
            }
            buffer.unmap();
            self.times.push((frame, total, geometry));
        }
    }

    fn finish(&mut self, device: &wgpu::Device) {
        while self.slots.iter().any(|(_, pending)| pending.is_some()) {
            device
                .poll(wgpu::PollType::wait_indefinitely())
                .expect("poll timestamps");
            self.collect();
        }
    }
}

struct FrameRecord {
    frame: u32,
    cpu_ms: f64,
    gpu_ms: Option<f64>,
    gpu_geometry_ms: Option<f64>,
    /// Triangles drawn in the camera's view; `None` where only a readback
    /// tells (the GPU-selected cut outside capture runs).
    triangles: Option<u64>,
    clusters: Option<u32>,
}

pub fn run(options: &RouteOptions) -> Value {
    fs::create_dir_all(&options.out).expect("create route output directory");
    let world_config = WorldConfig::from_seed_text(&options.seed);
    let route = route::valley_route(world_config);
    let headless = Headless::new().expect("a wgpu adapter for render-engine");
    let renderer = headless.renderer();
    let (device, queue) = (renderer.device(), renderer.queue());

    let mut world = World::new(renderer);
    let material = world.add_material(&StandardMaterial {
        base_color: Vec4::ONE,
        perceptual_roughness: 0.9,
        ..StandardMaterial::default()
    });

    // Load: generate and build on the workers, upload here as chunks arrive.
    let coords = valley_scene_coords();
    let load_started = Instant::now();
    let next = AtomicUsize::new(0);
    let (send, receive) = mpsc::sync_channel::<Built>(options.workers);
    let mut meshes = vec![None; coords.len()];
    let (mut generate_ms, mut build_ms, mut upload_ms) = (Vec::new(), Vec::new(), Vec::new());
    let (mut resident_bytes, mut resident_triangles, mut clusters) = (0u64, 0u64, 0usize);
    let mut peak_rss_kib = 0;
    thread::scope(|scope| {
        for _ in 0..options.workers {
            let (send, next, coords) = (send.clone(), &next, &coords);
            scope.spawn(move || {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    if index >= coords.len() {
                        break;
                    }
                    if send
                        .send(build_chunk(world_config, options, index))
                        .is_err()
                    {
                        break;
                    }
                }
            });
        }
        drop(send);
        for built in receive {
            generate_ms.push(built.generate_ms);
            build_ms.push(built.build_ms);
            let started = Instant::now();
            let mesh = world
                .add_compact_cluster_mesh(&built.cluster, POSITION_QUANTUM)
                .expect("a valid compact hierarchy");
            // Submit per chunk: queued writes stay staged on the CPU until the
            // next submit, which would otherwise hold the whole scene twice.
            queue.submit([]);
            device.poll(wgpu::PollType::Poll).expect("device poll");
            upload_ms.push(started.elapsed().as_secs_f64() * 1000.0);
            let data = &built.cluster;
            resident_bytes += data.mesh.positions.len() as u64 * COMPACT_VERTEX_BYTES
                + data.mesh.indices.len() as u64 * 4;
            resident_triangles += data.mesh.indices.len() as u64 / 3;
            clusters += data.clusters.len();
            meshes[built.index] = Some(mesh);
            peak_rss_kib = peak_rss_kib.max(route::rss_kib().0);
        }
    });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("device poll");
    let load_ms = load_started.elapsed().as_secs_f64() * 1000.0;
    let instances: Vec<Instance> = meshes
        .into_iter()
        .map(|mesh| Instance {
            mesh: mesh.expect("every scene chunk"),
            material,
            world_from_local: Mat4::IDENTITY,
            skin: None,
            shadow: ShadowCasting::ALL,
        })
        .collect();

    let mut viewport = Viewport::new(renderer, options.width, options.height);
    let selection = match options.mode {
        Mode::Cut { pixels } => {
            viewport.set_virtual_geometry(VirtualGeometry::Cut { pixels });
            if renderer.supports_gpu_cut()
                && viewport
                    .set_cut_selection(renderer, CutSelection::Gpu)
                    .is_ok()
            {
                Some("gpu")
            } else {
                Some("cpu")
            }
        }
        _ => None,
    };
    let gpu_cut = selection == Some("gpu");
    let target = Offscreen::new(device, options.width, options.height);
    let mut timer = GpuTimer::new(device, queue);

    // The sky's colour in a frame: what hole detection takes for "no terrain".
    let sky = {
        let mut encoder = device.create_command_encoder(&Default::default());
        let mut up = scene(&route[0]);
        up.camera.eye = Vec3::new(0.0, 5000.0, 0.0);
        up.camera.target = Vec3::new(1.0, 5001.0, 0.0);
        renderer.prepare(&mut viewport, &world, &up, &instances);
        renderer.encode(&mut encoder, &viewport, &world, &target.color_view, None);
        target.copy_out(&mut encoder);
        queue.submit([encoder.finish()]);
        let pixels = target.read(device);
        [pixels[0], pixels[1], pixels[2]]
    };

    let mut video = options.capture.then(|| {
        route::spawn_video(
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
        let still = STILLS
            .iter()
            .find(|(_, at)| *at == frame)
            .map(|(name, _)| *name);
        let read_frame = options.capture && (video_frame || quality_frame || still.is_some());

        let started = Instant::now();
        renderer.prepare(&mut viewport, &world, &scene(pose), &instances);
        let work = viewport.work();
        let mut encoder = device.create_command_encoder(&Default::default());
        let stamps = timer.as_ref().map(|timer| FrameTimestamps {
            query_set: &timer.query_set,
            first: 0,
        });
        renderer.encode(&mut encoder, &viewport, &world, &target.color_view, stamps);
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

        let (triangles, drawn_clusters) = match options.mode {
            Mode::Cut { .. } if gpu_cut => {
                if read_frame {
                    let views =
                        pollster::block_on(renderer.read_gpu_cut(&viewport)).unwrap_or_default();
                    (views.first().map(|view| view.triangles), None)
                } else {
                    (None, None)
                }
            }
            Mode::Cut { .. } => (Some(work.virtual_triangles), Some(work.virtual_clusters)),
            _ => (Some(work.cpu_triangles), None),
        };
        records.push(FrameRecord {
            frame,
            cpu_ms,
            gpu_ms: None,
            gpu_geometry_ms: None,
            triangles,
            clusters: drawn_clusters,
        });
        if frame.is_multiple_of(60) {
            peak_rss_kib = peak_rss_kib.max(route::rss_kib().0);
        }

        if read_frame {
            let pixels = target.read(device);
            if video_frame && let Some((_, stdin)) = video.as_mut() {
                stdin.write_all(&pixels).expect("write video frame");
            }
            if let Some(name) = still {
                route::write_png(&stills_dir.join(format!("{name}.png")), &pixels, options);
            }
            if quality_frame {
                if let Some(reference) = &options.compare {
                    let (reference, width, height) =
                        route::read_png(&reference.join("frames").join(format!("{frame:04}.png")));
                    assert_eq!((width, height), (options.width, options.height));
                    qualities.push((
                        frame,
                        quality::compare(&reference, &pixels, width as usize, height as usize, sky),
                    ));
                }
                route::write_png(
                    &frames_dir.join(format!("{frame:04}.png")),
                    &pixels,
                    options,
                );
            }
        }
    }
    let route_wall_ms = route_started.elapsed().as_secs_f64() * 1000.0;
    if let Some(timer) = timer.as_mut() {
        timer.finish(device);
        for &(frame, total, geometry) in &timer.times {
            if let Some(record) = records.get_mut(frame as usize) {
                record.gpu_ms = Some(total);
                record.gpu_geometry_ms = Some(geometry);
            }
        }
    }
    if let Some((mut child, stdin)) = video.take() {
        drop(stdin);
        let status = child.wait().expect("wait for ffmpeg");
        assert!(status.success(), "ffmpeg failed: {status}");
    }
    let (rss_end, hwm) = route::rss_kib();
    peak_rss_kib = peak_rss_kib.max(rss_end);

    write_frames_csv(&options.out.join("frames.csv"), &records);
    let tier = options.tier();
    let report = json!({
        "source": "geologicalValley",
        "tier": tier.name(),
        "mode": options.mode.name(),
        "run": if options.capture { "capture" } else { "timed" },
        "seed": options.seed,
        "resolution": [options.width, options.height],
        "renderer": "render-engine (World, Viewport)",
        "adapter": {
            "name": headless.adapter.name,
            "backend": format!("{:?}", headless.adapter.backend),
            "driver": headless.adapter.driver,
            "driverInfo": headless.adapter.driver_info,
            "timestampQueries": timer.is_some(),
        },
        "cut": match options.mode {
            Mode::Cut { pixels } => json!({"pixels": pixels, "selection": selection}),
            _ => Value::Null,
        },
        "workers": options.workers,
        "routeFrames": route.len(),
        "routeFps": FPS,
        "detailResolution": tier.detail_resolution(),
        "sourceTriangles": tier.source_triangles(),
        "clusterCells": cluster_cells(tier.detail_resolution()),
        "initialLoad": {
            "wallMs": route::round(load_ms),
            "chunks": coords.len(),
            "clusters": clusters,
            "residentTriangles": resident_triangles,
            "residentBytes": resident_bytes,
        },
        "streaming": {
            "generateChunkMs": route::summary(&generate_ms),
            "buildHierarchyMs": route::summary(&build_ms),
            "uploadChunkMs": route::summary(&upload_ms),
        },
        "frames": {
            "routeWallMs": route::round(route_wall_ms),
            "cpuMs": route::summary(&records.iter().map(|r| r.cpu_ms).collect::<Vec<_>>()),
            "gpuMs": route::summary(&records.iter().filter_map(|r| r.gpu_ms).collect::<Vec<_>>()),
            "gpuGeometryMs": route::summary(&records.iter().filter_map(|r| r.gpu_geometry_ms).collect::<Vec<_>>()),
            "gpuTimedFrames": records.iter().filter(|r| r.gpu_ms.is_some()).count(),
            "submittedTriangles": route::summary_u64(records.iter().filter_map(|r| r.triangles)),
            "submittedTrianglesFrames": records.iter().filter(|r| r.triangles.is_some()).count(),
            "cutClusters": route::summary_u64(records.iter().filter_map(|r| r.clusters.map(u64::from))),
            "residentTriangles": resident_triangles,
        },
        "memory": {
            "vertexBytes": COMPACT_VERTEX_BYTES,
            "positionQuantumM": POSITION_QUANTUM,
            "indices": "32-bit, every level of every hierarchy",
            "peakResidentGpuBufferBytes": resident_bytes,
            "bytesPerSourceTriangle": route::round(resident_bytes as f64 / tier.source_triangles() as f64),
            "rssEndKiB": rss_end,
            "rssPeakSampledKiB": peak_rss_kib,
            "rssHighWaterKiB": hwm,
            "deviceMemory": "not reported by wgpu; sampled with nvidia-smi by scripts/valley-route.sh",
        },
        "quality": route::quality_summary(&qualities, options.compare.as_deref()),
        "unavailable": [
            "per-draw GPU counters (primitives, overdraw): wgpu exposes no pipeline statistics query on this path",
            "submitted triangles of the GPU-selected cut in timed runs: only a readback tells, so capture runs report them",
            "GPU upload completion: upload latency is CPU-side, with a submit per chunk",
        ],
    });
    fs::write(
        options.out.join("report.json"),
        serde_json::to_string_pretty(&report).expect("serialize report"),
    )
    .expect("write report");
    report
}

fn write_frames_csv(path: &std::path::Path, records: &[FrameRecord]) {
    let mut out = BufWriter::new(fs::File::create(path).expect("create frames.csv"));
    writeln!(
        out,
        "frame,cpu_ms,gpu_ms,gpu_geometry_ms,triangles,cut_clusters"
    )
    .expect("write frames.csv");
    let optional = |value: Option<String>| value.unwrap_or_default();
    for r in records {
        writeln!(
            out,
            "{},{:.3},{},{},{},{}",
            r.frame,
            r.cpu_ms,
            optional(r.gpu_ms.map(|ms| format!("{ms:.3}"))),
            optional(r.gpu_geometry_ms.map(|ms| format!("{ms:.3}"))),
            optional(r.triangles.map(|t| t.to_string())),
            optional(r.clusters.map(|c| c.to_string())),
        )
        .expect("write frames.csv");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use worldgen_core::ValleyDensityTier;

    #[test]
    fn cluster_sizes_split_every_tier_evenly() {
        for tier in ValleyDensityTier::ALL {
            let cells = tier.detail_resolution();
            let side = cluster_cells(cells);
            assert!((2..=16).contains(&side), "{cells} → {side}");
        }
        assert_eq!(cluster_cells(88), 11);
        assert_eq!(cluster_cells(280), 9);
    }

    #[test]
    fn chunk_hierarchies_keep_the_source_grid_and_are_deterministic() {
        let world = WorldConfig::from_seed_text(route::DEFAULT_SEED);
        let coord = valley_scene_coords()[27];
        let config = ChunkConfig::new(ChunkConfig::DEMO.size, 32).expect("config");
        let detail = generate_valley_detail(world, coord, config).expect("detail");
        let build = || {
            ClusterMeshData::from_grid(
                grid_mesh(&detail),
                detail.resolution,
                GridClusters {
                    cluster_cells: cluster_cells(detail.resolution),
                    diagonal: Diagonal::Anti,
                    drop_levels: 0,
                },
            )
            .expect("grid")
        };
        let (first, second) = (build(), build());
        assert_eq!(first.mesh.positions, second.mesh.positions);
        assert_eq!(first.mesh.indices, second.mesh.indices);
        // `from_grid` adds indices only: the vertices are the detail mesh's.
        assert_eq!(first.mesh.positions.len(), detail.positions.len() / 3);
        // Every level together holds more than the source's triangles.
        assert!(first.mesh.indices.len() > detail.indices.len());
    }
}
