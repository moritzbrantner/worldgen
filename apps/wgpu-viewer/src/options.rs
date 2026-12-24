//! The command line: what the viewer is asked to do, validated in one place. A bad argument prints
//! the usage and stops the process.

use std::path::PathBuf;

use render_engine::quality::QualityProfile;
use worldgen_core::ValleyDensityTier;
use worldgen_meadow::Quality as MeadowQuality;

use crate::{
    app::InteractiveOptions,
    kits, landform, river,
    route::{self, Mode, RouteOptions, RouteScene},
    scene::GrassSource,
    scheduler, streaming,
};

/// What one run of the viewer does.
pub enum Command {
    /// `--pool-model`: compares the generation pool's policies on the valley route's requests.
    PoolModel {
        out: PathBuf,
        seed: String,
        tiers: Vec<ValleyDensityTier>,
    },
    /// `--route`: renders a fixed route headless and writes its report.
    Route(Box<RouteOptions>),
    /// The window.
    Interactive(Box<InteractiveOptions>),
}

const DEFAULT_SEED: &str = "green hills";

const USAGE: &str = "usage:
  worldgen-wgpu-viewer [SEED] [--studio RUN_DIR | --landform KIT --at X,Z,SCALE] [--valley 1m|10m|100m [--reference]] [--quality low|medium|high] [--grass off|low|medium|high] [--grass-source field|kit] [--meadow-kit DIR] [--light daylight|golden-hour|overcast] [--hour H] [--no-far] [--no-forest] [--view X,Z,YAW,PITCH[,HEIGHT]] [--aa taa|msaa] [--no-pipeline-cache] [--trample]
  worldgen-wgpu-viewer --route OUT_DIR --valley 1m|10m|100m [--reference | --cut-source | --cut PIXELS] [--capture]
  worldgen-wgpu-viewer --route OUT_DIR --river [--studio RUN_DIR --focus KEY | --landform KIT --at X,Z,SCALE] [--capture] [--building-shots] [--view X,Z,YAW,PITCH[,HEIGHT]] [--trample] [--quality low|medium|high] [--grass off|low|medium|high] [--grass-source field|kit] [--light PRESET [--no-atmosphere]] [--hour H] [--no-far] [--no-forest] [--plain-ground] [--finest] [--aa taa|msaa] [--seed TEXT] [--size WxH] [--pipeline-cache FILE]
                       [--compare REFERENCE_OUT_DIR] [--seed TEXT] [--workers N] [--pool-before] [--no-previews] [--no-prefetch] [--size WxH]
  worldgen-wgpu-viewer --pool-model OUT_DIR [--valley 1m|10m|100m] [--seed TEXT]";

pub fn usage(error: &str) -> ! {
    eprintln!("{error}\n{USAGE}");
    std::process::exit(2);
}

/// The command the arguments (without the program's name) ask for.
pub fn parse(mut args: impl Iterator<Item = String>) -> Command {
    let mut seed = None;
    let mut tier = None;
    let mut mode = Mode::Lod;
    let mut route_out = None;
    let mut capture = false;
    let mut building_shots = false;
    let mut river = false;
    let mut compare = None;
    let mut workers = streaming::default_worker_count();
    let mut policy = scheduler::PoolPolicy::CURRENT;
    let mut pool_model_out = None;
    let mut size = (1280, 720);
    let mut quality = QualityProfile::High;
    let mut light = worldgen_light::Preset::default();
    let mut hour = None;
    let mut no_atmosphere = false;
    // The simplified far terrain beyond the streamed chunks (#150).
    let mut far = true;
    // The trees and shrubs from the Greyhaven kits (#155); `--no-forest` draws none (#194).
    let mut forest = true;
    let mut pipeline_cache = true;
    let mut route_pipeline_cache = None;
    let mut plain_ground = false;
    // Every chunk at the finest level (#158): the coarse rings' image reference.
    let mut finest = false;
    // A body pushing the grass field aside (#254): the camera's ground point interactively, a ball
    // rolled across the review view on the river route.
    let mut trample = false;
    // Temporal anti-aliasing in place of 4× MSAA (#172).
    let mut anti_aliasing = worldgen_light::AntiAliasing::default();
    // The meadow follows the quality profile unless `--grass` says otherwise.
    let mut grass: Option<Option<MeadowQuality>> = None;
    let mut grass_source = GrassSource::default();
    let mut meadow_kit = kits::meadow_dir();
    // A review view of one spot (#168): x, z, yaw and pitch (degrees).
    let mut view = None;
    let mut studio = None;
    let mut focus = None;
    let mut relief = None;
    let mut at = None;
    while let Some(arg) = args.next() {
        let mut value = |name: &str| {
            args.next()
                .unwrap_or_else(|| usage(&format!("{name} needs a value")))
        };
        match arg.as_str() {
            "--valley" => {
                let name = value("--valley");
                tier = Some(
                    ValleyDensityTier::from_name(&name)
                        .unwrap_or_else(|| usage(&format!("unknown tier {name}"))),
                );
            }
            "--reference" => mode = Mode::Reference,
            "--cut-source" => mode = Mode::CutSource,
            "--cut" => {
                let pixels = value("--cut")
                    .parse()
                    .ok()
                    .filter(|&pixels: &f32| pixels > 0.0)
                    .unwrap_or_else(|| usage("--cut needs a positive pixel error"));
                mode = Mode::Cut { pixels };
            }
            "--route" => route_out = Some(PathBuf::from(value("--route"))),
            "--capture" => capture = true,
            "--building-shots" => building_shots = true,
            "--river" => river = true,
            "--pool-before" => policy = scheduler::PoolPolicy::BEFORE,
            "--no-prefetch" => policy.prefetch = false,
            "--no-previews" => policy.previews = false,
            "--pool-model" => pool_model_out = Some(PathBuf::from(value("--pool-model"))),
            "--compare" => compare = Some(PathBuf::from(value("--compare"))),
            "--seed" => seed = Some(value("--seed")),
            "--workers" => {
                workers = value("--workers")
                    .parse()
                    .ok()
                    .filter(|&count| count > 0)
                    .unwrap_or_else(|| usage("--workers needs a positive integer"));
            }
            "--quality" => {
                let name = value("--quality");
                quality = QualityProfile::from_name(&name)
                    .unwrap_or_else(|| usage(&format!("unknown quality {name}")));
            }
            "--grass" => {
                let name = value("--grass");
                grass = Some(if name == "off" {
                    None
                } else {
                    Some(
                        MeadowQuality::from_name(&name)
                            .unwrap_or_else(|| usage(&format!("unknown grass quality {name}"))),
                    )
                });
            }
            "--grass-source" => {
                let name = value("--grass-source");
                grass_source = GrassSource::from_name(&name)
                    .unwrap_or_else(|| usage(&format!("unknown grass source {name}")));
            }
            "--meadow-kit" => meadow_kit = PathBuf::from(value("--meadow-kit")),
            "--light" => {
                let name = value("--light");
                light = worldgen_light::Preset::from_name(&name)
                    .unwrap_or_else(|| usage(&format!("unknown light preset {name}")));
            }
            "--no-atmosphere" => no_atmosphere = true,
            "--no-far" => far = false,
            "--landform" => relief = Some(PathBuf::from(value("--landform"))),
            "--at" => {
                let xyz: Vec<f32> = value("--at")
                    .split(',')
                    .map(|s| s.parse().unwrap_or_else(|_| usage("--at X,Z,SCALE")))
                    .collect();
                match xyz.as_slice() {
                    &[x, z, scale]
                        if x.is_finite() && z.is_finite() && scale.is_finite() && scale > 0. =>
                    {
                        at = Some(([x, z], scale))
                    }
                    _ => usage("--at X,Z,SCALE needs finite coordinates and positive scale"),
                }
            }
            "--focus" => focus = Some(value("--focus")),
            "--studio" => studio = Some(PathBuf::from(value("--studio"))),
            "--no-forest" => forest = false,
            "--no-pipeline-cache" => pipeline_cache = false,
            "--pipeline-cache" => {
                route_pipeline_cache = Some(PathBuf::from(value("--pipeline-cache")))
            }
            "--plain-ground" => plain_ground = true,
            "--finest" => finest = true,
            "--trample" => trample = true,
            "--aa" => {
                let name = value("--aa");
                anti_aliasing = worldgen_light::AntiAliasing::from_name(&name)
                    .unwrap_or_else(|| usage(&format!("unknown anti-aliasing {name}")));
            }
            "--hour" => {
                hour = Some(
                    value("--hour")
                        .parse()
                        .ok()
                        .filter(|hour: &f32| hour.is_finite())
                        .unwrap_or_else(|| usage("--hour needs a number of hours")),
                );
            }
            "--size" => {
                let text = value("--size");
                size = text
                    .split_once('x')
                    .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
                    .filter(|&(w, h): &(u32, u32)| w > 0 && h > 0)
                    .unwrap_or_else(|| usage("--size needs WxH"));
            }
            "--view" => {
                let text = value("--view");
                let values: Vec<f32> = text
                    .split(',')
                    .map(|v| v.trim().parse::<f32>())
                    .collect::<Result<_, _>>()
                    .unwrap_or_default();
                let (&[x, z, yaw, pitch], height) = match values[..] {
                    [ref view @ .., height] if view.len() == 4 && height > 0.0 => {
                        (view.try_into().unwrap(), Some(height))
                    }
                    ref view if view.len() == 4 => (view.try_into().unwrap(), None),
                    _ => usage("--view needs X,Z,YAW,PITCH[,HEIGHT] (metres, degrees)"),
                };
                view = Some(route::ReviewView {
                    x,
                    z,
                    yaw: yaw.to_radians(),
                    pitch: pitch.to_radians(),
                    height,
                });
            }
            "--help" | "-h" => usage(""),
            text if !text.starts_with("--") && seed.is_none() => seed = Some(text.to_owned()),
            other => usage(&format!("unknown argument {other}")),
        }
    }

    if at.is_some() && relief.is_none()
        || relief.is_some()
            && (studio.is_some() || tier.is_some() || pool_model_out.is_some() || view.is_some())
    {
        usage("--landform KIT [--at X,Z,SCALE] uses the ordinary world and its own camera");
    }
    let placement = relief.map(|kit| {
        let (center, scale) = at.unwrap_or(([0., 0.], 4.));
        landform::Placement { kit, center, scale }
    });
    if focus.is_some() != (studio.is_some() && route_out.is_some()) || (focus.is_some() && !river) {
        usage("a Studio flight requires --route OUT --river --studio RUN_DIR --focus KEY");
    }
    if studio.is_some() && (tier.is_some() || view.is_some() || pool_model_out.is_some()) {
        usage("--studio frames the local kit in the interactive world and requires its own view");
    }
    // The grass follows the profile, at most medium: high's longer, denser field cost 1–2 ms a
    // view more and looked the same (measured after #206). `--grass high` still draws it.
    let grass = grass.unwrap_or(match MeadowQuality::from_name(quality.name()) {
        Some(MeadowQuality::High) => Some(MeadowQuality::Medium),
        other => other,
    });
    // The clock is the viewer's; each preset has its own hour unless `--hour` sets one.
    let hour = hour.unwrap_or_else(|| light.default_hour());

    if let Some(out) = pool_model_out {
        return Command::PoolModel {
            out,
            seed: seed.unwrap_or_else(|| route::DEFAULT_SEED.to_owned()),
            tiers: tier.map_or_else(|| ValleyDensityTier::ALL.to_vec(), |tier| vec![tier]),
        };
    }

    if let Some(out) = route_out {
        let (scene, default_seed) = match (river, tier) {
            (true, None) if mode == Mode::Lod => (RouteScene::River, river::DEFAULT_SEED),
            (true, _) => usage("--river takes no --valley, --reference or --cut"),
            (false, Some(tier)) => (RouteScene::Valley(tier), route::DEFAULT_SEED),
            (false, None) => usage("--route needs --valley TIER or --river"),
        };
        return Command::Route(Box::new(RouteOptions {
            scene,
            mode,
            seed: seed.unwrap_or_else(|| default_seed.to_owned()),
            out,
            width: size.0,
            height: size.1,
            workers,
            policy,
            capture,
            compare,
            quality,
            light,
            hour,
            no_atmosphere,
            far,
            grass,
            grass_source,
            meadow_kit,
            building_shots,
            forest,
            plain_ground,
            finest,
            view,
            trample,
            anti_aliasing,
            pipeline_cache: route_pipeline_cache,
            studio: studio.zip(focus),
            placement,
        }));
    }

    let seed = seed.unwrap_or_else(|| {
        if tier.is_some() {
            route::DEFAULT_SEED
        } else {
            DEFAULT_SEED
        }
        .to_owned()
    });
    Command::Interactive(Box::new(InteractiveOptions {
        seed,
        valley: tier.map(|tier| (tier, mode)),
        quality,
        light: (light, hour),
        grass,
        grass_source,
        meadow_kit,
        far,
        forest,
        placement,
        view,
        anti_aliasing,
        studio,
        pipeline_cache,
        trample,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(line: &str) -> Command {
        parse(line.split_whitespace().map(str::to_owned))
    }

    #[test]
    fn no_arguments_open_the_ordinary_world() {
        let Command::Interactive(options) = parsed("") else {
            panic!("the window by default");
        };
        assert_eq!(options.seed, DEFAULT_SEED);
        assert_eq!(options.valley, None);
        // The grass follows the profile, at most medium; the preset sets the hour.
        assert!(matches!(options.quality, QualityProfile::High));
        assert_eq!(options.grass, Some(MeadowQuality::Medium));
        assert_eq!(options.light.1, options.light.0.default_hour());
        assert!(options.far && options.forest && options.pipeline_cache && !options.trample);
    }

    #[test]
    fn each_scene_has_its_own_default_seed() {
        let Command::Interactive(valley) = parsed("--valley 10m --reference") else {
            panic!("the window");
        };
        assert_eq!(valley.seed, route::DEFAULT_SEED);
        assert_eq!(
            valley.valley,
            ValleyDensityTier::from_name("10m").map(|tier| (tier, Mode::Reference))
        );
        let Command::Route(river) = parsed("--route out --river --seed moor --view 1,2,90,0,3")
        else {
            panic!("a route");
        };
        assert_eq!(river.seed, "moor");
        assert_eq!(river.scene, RouteScene::River);
        let view = river.view.expect("a review view");
        assert_eq!((view.x, view.z, view.height), (1.0, 2.0, Some(3.0)));
        assert_eq!(view.yaw, std::f32::consts::FRAC_PI_2);
        let Command::PoolModel { seed, tiers, .. } = parsed("--pool-model out") else {
            panic!("the pool model");
        };
        assert_eq!(seed, route::DEFAULT_SEED);
        assert_eq!(tiers, ValleyDensityTier::ALL);
    }

    #[test]
    fn a_landform_stands_at_the_origin_at_four_times_its_size_unless_told() {
        let placement = |line| match parsed(line) {
            Command::Interactive(options) => options.placement.expect("a landform"),
            _ => panic!("the window"),
        };
        let default = placement("--landform kit");
        assert_eq!((default.center, default.scale), ([0.0, 0.0], 4.0));
        let moved = placement("--landform kit --at 5,-6,2");
        assert_eq!((moved.center, moved.scale), ([5.0, -6.0], 2.0));
    }
}
