//! Native winit + wgpu viewer for the procedural world.
//!
//! Generation comes from `worldgen-core`, chunk/LOD lifecycle from
//! `worldgen-runtime`, and render-engine owns the GPU resources and drawing
//! (#123). This application owns the window, input, camera and day clock
//! ([`app`]), the quality profile and the chunk streaming; `worldgen-scene`
//! composes what it draws ([`scene`]). `--valley TIER` shows the geological
//! valley's detail meshes (#76) and `--route OUT` renders its fixed benchmark
//! route headless ([`route`]), also through render-engine's virtual geometry cut
//! (`--cut PIXELS`, `cut.rs`). [`options`] has the command line.

mod app;
mod cut;
mod gpu_timer;
mod kits;
mod landform;
mod mesh;
mod options;
mod pipeline_cache;
mod pool_model;
mod quality;
mod river;
mod route;
mod scene;
mod scheduler;
mod streaming;
mod studio;
mod window;

use options::Command;
use worldgen_core::WorldConfig;

fn main() {
    match options::parse(std::env::args().skip(1)) {
        Command::PoolModel { out, seed, tiers } => {
            pool_model::write_comparison(&out, WorldConfig::from_seed_text(&seed), &tiers);
        }
        Command::Route(options) => {
            let report = route::run(&options).unwrap_or_else(|reason| {
                eprintln!("{reason}");
                std::process::exit(1)
            });
            println!(
                "{}",
                serde_json::to_string(&report).expect("serialize report")
            );
        }
        Command::Interactive(options) => app::run(*options),
    }
}
