//! GPU time per frame from render-engine's pass timestamps
//! (`FrameTimestamps`), read back asynchronously through a ring of buffers:
//! the valley cut (#76) and the viewer's routes (#123).

use std::sync::mpsc;

use render_engine::renderer::{FrameTimestamps, Viewport};

/// Timestamp queries reserved per frame: a begin and an end for each pass.
const QUERIES: u32 = 64;
/// Timestamp readbacks in flight at once.
const READBACKS: usize = 8;

/// GPU time per frame from the passes' timestamps, read back asynchronously
/// through a ring of buffers.
pub struct GpuTimer {
    query_set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    /// Per slot: its buffer and, while pending, its frame, query count and
    /// pass labels.
    slots: Vec<(wgpu::Buffer, Option<(u32, u32, Vec<String>)>)>,
    done: (mpsc::Sender<usize>, mpsc::Receiver<usize>),
    next: usize,
    period_ms: f64,
    /// Which pass labels draw the geometry being measured.
    is_geometry: fn(&str) -> bool,
    /// Per pass of the last resolved frame, whether it draws that geometry.
    geometry: Vec<bool>,
    /// (frame, all passes, geometry passes) in ms.
    pub times: Vec<(u32, f64, f64)>,
    /// Per frame, its ms per pass label (passes of one label summed): where
    /// the frame goes (#155).
    pub passes: Vec<(u32, Vec<(String, f64)>)>,
}

impl GpuTimer {
    /// `None` on a device without timestamp queries.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        is_geometry: fn(&str) -> bool,
    ) -> Option<Self> {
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
            is_geometry,
            geometry: Vec::new(),
            times: Vec::new(),
            passes: Vec::new(),
        })
    }

    /// Resolves this frame's `queries` into the next free readback slot.
    /// The timestamps to pass to `Renderer::encode`.
    pub fn stamps(&self) -> FrameTimestamps<'_> {
        FrameTimestamps {
            query_set: &self.query_set,
            first: 0,
        }
    }

    pub fn resolve(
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
            .map(|label| (self.is_geometry)(label))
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
        let labels = viewport
            .pass_labels()
            .iter()
            .map(|label| label.to_string())
            .collect();
        self.slots[self.next].1 = Some((frame, queries, labels));
    }

    /// Maps the slot just resolved, once its frame is submitted.
    pub fn after_submit(&mut self) {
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
    pub fn collect(&mut self) {
        while let Ok(slot) = self.done.1.try_recv() {
            let (buffer, pending) = &mut self.slots[slot];
            let Some((frame, queries, labels)) = pending.take() else {
                continue;
            };
            let (mut total, mut geometry) = (0.0, 0.0);
            let mut passes: Vec<(String, f64)> = Vec::new();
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
                    let label = labels.get(pass).map_or("?", String::as_str);
                    match passes.iter_mut().find(|(l, _)| l == label) {
                        Some((_, sum)) => *sum += ms,
                        None => passes.push((label.to_owned(), ms)),
                    }
                }
            }
            buffer.unmap();
            self.times.push((frame, total, geometry));
            self.passes.push((frame, passes));
        }
    }

    pub fn finish(&mut self, device: &wgpu::Device) {
        while self.slots.iter().any(|(_, pending)| pending.is_some()) {
            device
                .poll(wgpu::PollType::wait_indefinitely())
                .expect("poll timestamps");
            self.collect();
        }
    }
}
