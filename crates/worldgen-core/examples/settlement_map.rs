//! A top-down map of a region's settlement plan (#259): the map tiles the
//! page's minimap draws (`map_tile`), stitched into one PNG, with the sites
//! and roads listed.
//!
//! `cargo run --release -p worldgen-core --example settlement_map -- OUT.png
//! [--seed TEXT] [--centre X,Z] [--extent METRES] [--metres-per-pixel M]`

use std::time::Instant;

use worldgen_core::{
    ChunkCoord, SettlementPlan, SettlementRules, TerrainSurface, WorldConfig, settlements::Bounds,
};

const CHUNK: f32 = 64.0;

fn main() {
    let mut args = std::env::args().skip(1);
    let out = args.next().expect("an output PNG path");
    let (mut seed, mut centre, mut extent, mut mpp) =
        ("green hills".to_string(), [0.0f32, 0.0], 1600.0f32, 4.0f32);
    while let Some(flag) = args.next() {
        let value = args.next().expect("a value");
        match flag.as_str() {
            "--seed" => seed = value,
            "--centre" => {
                let v: Vec<f32> = value
                    .split(',')
                    .map(|s| s.trim().parse().unwrap())
                    .collect();
                centre = [v[0], v[1]];
            }
            "--extent" => extent = value.parse().unwrap(),
            "--metres-per-pixel" => mpp = value.parse().unwrap(),
            other => panic!("unknown flag {other}"),
        }
    }
    let surface = TerrainSurface::new(WorldConfig::from_seed_text(&seed));
    let started = Instant::now();
    let area = Bounds {
        min: [centre[0] - extent, centre[1] - extent],
        max: [centre[0] + extent, centre[1] + extent],
    };
    let plan = SettlementPlan::of_area(&surface, &SettlementRules::MEDIEVAL, area);
    eprintln!("plan of the area in {:?}", started.elapsed());
    for settlement in &plan.settlements {
        let site = settlement.site;
        if site.kind != worldgen_core::settlements::SettlementKind::Farm {
            eprintln!(
                "{:?} at ({:.0}, {:.0}) score {:.2}: {} streets, {} plots, {} houses",
                site.kind,
                site.centre[0],
                site.centre[1],
                site.score,
                settlement.streets.len(),
                settlement.plots.len(),
                settlement
                    .plots
                    .iter()
                    .filter(|p| p.house.is_some())
                    .count()
            );
            // The main streets, from the green out to the gates, each with a
            // review view (`--view`) walking in: 20 m inside its gate, at
            // eye height, looking 25 m on along it.
            for street in settlement
                .streets
                .iter()
                .filter(|s| s.kind == worldgen_core::settlements::WayKind::Street)
            {
                let (a, b) = (street.points[0], *street.points.last().unwrap());
                let length = street.length();
                let (eye, ahead) = (street.at(length - 20.0), street.at(length - 45.0));
                let yaw = (ahead[1] - eye[1]).atan2(ahead[0] - eye[0]).to_degrees();
                eprintln!(
                    "  street ({:.0}, {:.0}) to ({:.0}, {:.0}), {length:.0} m: walk in --view {:.1},{:.1},{yaw:.1},-4",
                    a[0], a[1], b[0], b[1], eye[0], eye[1]
                );
            }
            // The back lanes (#266), their kind and surface, each with a view
            // along it from 10 m in.
            for lane in settlement
                .streets
                .iter()
                .filter(|s| s.kind == worldgen_core::settlements::WayKind::Lane)
            {
                let (a, length) = (lane.points[0], lane.length());
                let (eye, ahead) = (lane.at(10.0), lane.at(35.0));
                let yaw = (ahead[1] - eye[1]).atan2(ahead[0] - eye[0]).to_degrees();
                eprintln!(
                    "  lane from ({:.0}, {:.0}), {length:.0} m, {:?} {:.1} m wide: --view {:.1},{:.1},{yaw:.1},-6",
                    a[0], a[1], lane.style.profile, lane.width, eye[0], eye[1]
                );
            }
        }
    }
    let farms = plan
        .settlements
        .iter()
        .filter(|s| s.site.kind == worldgen_core::settlements::SettlementKind::Farm)
        .count();
    eprintln!("{farms} farms, {} roads", plan.roads.len());
    let pixels = (CHUNK / mpp).round() as u32;
    let first = |value: f32| ((value + CHUNK * 0.5) / CHUNK).floor() as i32;
    let (x0, x1) = (first(area.min[0]), first(area.max[0]));
    let (z0, z1) = (first(area.min[1]), first(area.max[1]));
    let width = (x1 - x0 + 1) as u32 * pixels;
    let height = (z1 - z0 + 1) as u32 * pixels;
    let mut image = vec![0u8; (width * height * 3) as usize];
    let started = Instant::now();
    for cz in z0..=z1 {
        for cx in x0..=x1 {
            let tile = surface.map_tile(ChunkCoord::new(cx, cz), CHUNK, pixels);
            for row in 0..pixels {
                for column in 0..pixels {
                    let source = ((row * pixels + column) * 4) as usize;
                    let x = (cx - x0) as u32 * pixels + column;
                    let y = (cz - z0) as u32 * pixels + row;
                    let target = ((y * width + x) * 3) as usize;
                    image[target..target + 3].copy_from_slice(&tile.rgba[source..source + 3]);
                }
            }
        }
    }
    eprintln!("tiles in {:?}", started.elapsed());
    let file = std::fs::File::create(&out).expect("the output file");
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&image)
        .unwrap();
    eprintln!("{out}: {width} x {height}");
}
