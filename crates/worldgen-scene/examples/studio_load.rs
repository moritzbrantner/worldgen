//! Measure native Studio kit loading and composition into a fresh CPU mirror.
//! This excludes GPU upload, shader compilation, terrain generation and drawing.
use render_engine::world::World;
use render_engine_kits::{Dir, Files, Kit, lod::Tier};
use std::{borrow::Cow, cell::Cell, path::PathBuf, time::Instant};
use worldgen_core::{TerrainSurface, WorldConfig};
use worldgen_scene::studio::preview;

struct MeasuredDir {
    directory: Dir,
    bytes: Cell<usize>,
}

impl Files for MeasuredDir {
    fn read(&self, path: &str) -> Result<Cow<'_, [u8]>, render_engine_kits::Error> {
        let data = self.directory.read(path)?;
        self.bytes.set(self.bytes.get() + data.len());
        Ok(data)
    }
}

fn main() -> Result<(), String> {
    let paths: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    if paths.is_empty() {
        return Err("pass one or more Studio run or kit directories".into());
    }
    let surface = TerrainSurface::new(WorldConfig::from_seed_text("green hills"));
    for path in paths {
        let files = MeasuredDir {
            directory: Dir(path.clone()),
            bytes: Cell::new(0),
        };
        let mut times = [Vec::new(), Vec::new()];
        let mut bytes = [0; 2];
        // Alternate the order and discard one warm-up per tier.
        for round in 0..8 {
            for n in 0..2 {
                let i = (n + round) % 2;
                let tier = [Tier::High, Tier::Low][i];
                files.bytes.set(0);
                let mut world = World::mirrored();
                let start = Instant::now();
                let kit = Kit::open(&files).map_err(|e| e.to_string())?;
                let frame = preview(&mut world, &surface, &kit, tier, 60f32.to_radians())?;
                let elapsed = start.elapsed().as_micros();
                std::hint::black_box((&world, &frame));
                if round > 0 {
                    times[i].push(elapsed);
                }
                bytes[i] = files.bytes.get();
            }
        }
        for (i, label) in ["high", "low"].iter().enumerate() {
            times[i].sort_unstable();
            println!(
                "{} {label} bytes={} load_us min={} median={} max={}",
                path.display(),
                bytes[i],
                times[i][0],
                times[i][3],
                times[i][6]
            );
        }
    }
    Ok(())
}
