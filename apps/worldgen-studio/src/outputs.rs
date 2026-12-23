//! The files the producer makes of a world. To add one, write its function and
//! list it in [`OUTPUTS`]; the manifest follows (`docs/studio-producer.md`).

use std::error::Error;

use serde::Serialize;
use serde_json::{Value, json};
use worldgen_core::{
    RIVER_ROUTE_FPS, RIVER_ROUTE_SECONDS, RIVER_ROUTE_STILLS, RoutePose, SettlementPlan,
    river_route_over,
    settlements::{Site, Way, WayKind, WaySurface},
};

use crate::request::World;

/// One file's content.
pub struct Content {
    pub bytes: Vec<u8>,
    /// What a reader needs besides the bytes: fields of the file's manifest
    /// entry.
    pub facts: Value,
}

pub struct Output {
    /// Its key in the manifest's `files`.
    pub key: &'static str,
    pub path: &'static str,
    pub make: fn(&World) -> Result<Content, Box<dyn Error>>,
}

pub const OUTPUTS: [Output; 3] = [
    Output {
        key: "minimap",
        path: "minimap.png",
        make: minimap,
    },
    Output {
        key: "heightfield",
        path: "heightfield.png",
        make: heightfield,
    },
    Output {
        key: "routes",
        path: "routes.json",
        make: routes,
    },
];

fn minimap(world: &World) -> Result<Content, Box<dyn Error>> {
    let image = world.surface.map_image(&world.rules, &world.grid);
    Ok(Content {
        bytes: png(world, png::ColorType::Rgb, png::BitDepth::Eight, &image)?,
        facts: json!({}),
    })
}

/// The final ground's height at every pixel's centre, `0` the lowest and
/// `65535` the highest of them.
fn heightfield(world: &World) -> Result<Content, Box<dyn Error>> {
    let heights: Vec<f32> = world
        .grid
        .pixel_centres()
        .map(|[x, z]| world.surface.height(x, z))
        .collect();
    let lowest = heights.iter().copied().fold(f32::INFINITY, f32::min);
    let highest = heights.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let scale = f64::from(u16::MAX) / f64::from(highest - lowest).max(f64::MIN_POSITIVE);
    // PNG holds 16-bit samples high byte first.
    let samples: Vec<u8> = heights
        .iter()
        .flat_map(|height| ((f64::from(height - lowest) * scale).round() as u16).to_be_bytes())
        .collect();
    Ok(Content {
        bytes: png(
            world,
            png::ColorType::Grayscale,
            png::BitDepth::Sixteen,
            &samples,
        )?,
        facts: json!({ "minMetres": lowest, "maxMetres": highest }),
    })
}

fn png(
    world: &World,
    color: png::ColorType,
    depth: png::BitDepth,
    data: &[u8],
) -> Result<Vec<u8>, png::EncodingError> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, world.grid.width(), world.grid.height());
    encoder.set_color(color);
    encoder.set_depth(depth);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(data)?;
    writer.finish()?;
    Ok(bytes)
}

/// `routes.json`. Types of its own, not `json!`, which would write every `f32`
/// with the digits of an `f64`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Routes<'a> {
    version: u32,
    settlements: Vec<Site>,
    ways: Vec<WayLine<'a>>,
    river_route: RiverRoute,
}

#[derive(Serialize)]
struct WayLine<'a> {
    kind: WayKind,
    width: f32,
    points: &'a [[f32; 2]],
    surfaces: Vec<SurfaceSpan>,
    fords: &'a [[f32; 2]],
}

/// A way's surface from and to so many metres from its start.
#[derive(Serialize)]
struct SurfaceSpan {
    from: f32,
    to: f32,
    surface: WaySurface,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RiverRoute {
    frames_per_second: u32,
    seconds: f32,
    stills: Vec<Still>,
    poses: Vec<RoutePose>,
}

#[derive(Serialize)]
struct Still {
    name: &'static str,
    frame: u32,
}

/// The settlements and ways that reach the grid's ground, each whole, and the
/// river route, which is the world's and does not depend on the area.
fn routes(world: &World) -> Result<Content, Box<dyn Error>> {
    let plan = SettlementPlan::of_area(&world.surface, &world.rules, world.grid.bounds());
    let spans = |way: &Way| {
        way.surfaces
            .iter()
            .map(|&([from, to], surface)| SurfaceSpan { from, to, surface })
            .collect()
    };
    let document = Routes {
        version: 1,
        settlements: plan.settlements.iter().map(|s| s.site).collect(),
        ways: plan
            .ways()
            .map(|way| WayLine {
                kind: way.kind,
                width: way.width,
                points: &way.points,
                surfaces: spans(way),
                fords: &way.fords,
            })
            .collect(),
        river_route: RiverRoute {
            frames_per_second: RIVER_ROUTE_FPS,
            seconds: RIVER_ROUTE_SECONDS,
            stills: RIVER_ROUTE_STILLS
                .map(|(name, frame)| Still { name, frame })
                .into(),
            poses: river_route_over(&world.surface),
        },
    };
    Ok(Content {
        bytes: serde_json::to_vec(&document)?,
        facts: json!({}),
    })
}
