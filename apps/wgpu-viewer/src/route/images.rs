//! A route's frames off the device: the offscreen target and its readback, PNGs and the MP4.

use std::{
    fs,
    io::{BufReader, BufWriter},
    path::Path,
    process::{Child, Command, Stdio},
};

use super::{FPS, RouteOptions, VIDEO_STRIDE};

pub(crate) const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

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
