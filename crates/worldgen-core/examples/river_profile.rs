//! Export a longitudinal survey using the same samples as terrain and water meshes.
use worldgen_core::{TerrainSurface, WorldConfig};

fn main() {
    let mut args = std::env::args().skip(1);
    let seed = args.next().unwrap_or_else(|| "green hills".into());
    let world = TerrainSurface::new(WorldConfig::from_seed_text(&seed));
    let surface = match args.next().as_deref() {
        Some("valley") => world.geological_valley(),
        None | Some("plain") => world,
        _ => panic!("expected plain or valley"),
    };
    println!("z,x,level,bed,current,west,east");
    for row in -1344..=1344 {
        let z = row as f32;
        let x = surface.river_axis_x(z);
        let sample = surface.sample(x, z);
        if sample.water.is_wet() {
            let level = sample.water.surface;
            let bank = |sign: f32| {
                (1..=64)
                    .find_map(|d| {
                        let p = surface.sample(x + sign * d as f32, z);
                        (!p.water.is_wet()).then_some(p.x)
                    })
                    .expect("bank within survey transect")
            };
            println!(
                "{row},{x},{level},{},{},{},{}",
                sample.height,
                surface.shore(x, z).current,
                bank(-1.),
                bank(1.)
            );
        }
    }
}
