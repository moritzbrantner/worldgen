//! [`SceneLight`] bound to render-engine (`render` feature): the frame's
//! [`Scene`] and the viewport's post effects, for the native viewer and
//! both browser lanes.

use glam::Vec3;
use render_engine::{
    quality::{QualityProfile, ResolvedQuality},
    renderer::{
        AmbientOcclusion, AmbientOcclusionDepth, AmbientOcclusionQuality, Bloom, Msaa, Renderer,
        TemporalAntiAliasing, Viewport,
    },
    scene::{
        Ambient, Camera, Fog, FogFalloff, Scene, ShadowMapSizes, Sky, Sun, SunDisk, SunShadows,
    },
};

use crate::{AntiAliasing, SceneLight};

/// The frame's scene: `light` seen through `camera` at `time` seconds (the
/// water's clock), within `quality`. A device without render-engine's
/// atmosphere draws the clear presets' analytic fallback
/// ([`SceneLight::without_atmosphere`]).
pub fn scene(
    light: &SceneLight,
    mut camera: Camera,
    time: f32,
    quality: &ResolvedQuality,
) -> Scene {
    let fallback;
    let light = if light.sky.is_some() && !quality.capabilities.sky {
        fallback = light.without_atmosphere();
        &fallback
    } else {
        light
    };
    // render-engine staggers by cascade index. Keep the nearest map live
    // and share one update per frame among all active outer maps. Quality
    // can still require longer intervals (the second map on Low).
    let outer = quality.settings.sun_cascades.saturating_sub(1).max(1) as u32;
    camera.ev100 = light.ev100;
    let fade = light.edge_fade;
    let mut scene = Scene {
        camera,
        clear_color: Vec3::from_array(light.clear_color),
        sun: light.sun.map(|sun| Sun {
            direction: -Vec3::from_array(light.to_sun),
            color: Vec3::from_array(sun.color),
            illuminance: sun.illuminance,
            shadows: Some(SunShadows {
                max_distance: light.shadow_distance,
                cascade_update_intervals: [1, outer, outer, outer],
                ..SunShadows::DEFAULT
            }),
        }),
        moon: None,
        sky: light.sky.map(|sky| Sky {
            ground_albedo: Vec3::from_array(sky.ground_albedo),
            sun_disk: SunDisk::EARTH,
            moon_disk: SunDisk::OFF,
            environment_intensity: Some(sky.environment_intensity),
        }),
        point_lights: Vec::new(),
        spot_lights: Vec::new(),
        shadow_maps: ShadowMapSizes::default(),
        ambient: Ambient {
            color: Vec3::from_array(light.ambient.color),
            brightness: light.ambient.brightness,
        },
        environment: None,
        fog: Some(Fog {
            color: Vec3::from_array(fade.color).extend(1.0),
            falloff: FogFalloff::Linear {
                start: fade.start,
                end: fade.end,
            },
            ..Fog::default()
        }),
        overlay: Vec::new(),
        time,
    };
    quality.apply(&mut scene);
    scene
}

/// The post effects of the outdoor light per quality profile: ambient
/// occlusion from the main pass's depth (medium and high), a restrained bloom
/// of what is brighter than white, the sun's disc and its glints on the water
/// (medium and high), and the edges' anti-aliasing (every profile).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Post {
    pub ambient_occlusion: Option<AmbientOcclusion>,
    pub bloom: Option<Bloom>,
    /// render-engine's temporal anti-aliasing in place of 4× MSAA (#172):
    /// `None` keeps the main pass multisampled.
    pub temporal_anti_aliasing: Option<TemporalAntiAliasing>,
}

/// How far the eye may move between two frames before temporal
/// anti-aliasing's history starts over (`Viewport::reset_temporal_history`):
/// a jump to another spot, not a flight (the river route flies under 2 m a
/// frame).
pub const CAMERA_CUT_METRES: f32 = 25.0;

/// [`Bloom::EMISSIVE`] at half its strength: only exposed light above 1
/// blooms, added, so lit ground, foliage and sky neither glow nor dim.
pub const RESTRAINED_BLOOM: Bloom = Bloom {
    intensity: 0.08,
    ..Bloom::EMISSIVE
};

impl Post {
    /// `profile`'s effects with `anti_aliasing`. Temporal anti-aliasing is
    /// render-engine's `DEFAULT` (Bevy's resolve with a disocclusion test and a
    /// reactive mask for water and particles) on every profile: it costs
    /// about what 4× MSAA did (render-engine#356).
    pub fn of(profile: QualityProfile, anti_aliasing: AntiAliasing) -> Self {
        let occlusion = |quality| AmbientOcclusion {
            quality,
            depth: AmbientOcclusionDepth::MainPass,
            ..AmbientOcclusion::DEFAULT
        };
        let temporal_anti_aliasing =
            (anti_aliasing == AntiAliasing::Temporal).then_some(TemporalAntiAliasing::DEFAULT);
        match profile {
            QualityProfile::Low => Self {
                temporal_anti_aliasing,
                ..Self::default()
            },
            QualityProfile::Medium => Self {
                ambient_occlusion: Some(occlusion(AmbientOcclusionQuality::Medium)),
                bloom: Some(RESTRAINED_BLOOM),
                temporal_anti_aliasing,
            },
            QualityProfile::High => Self {
                ambient_occlusion: Some(occlusion(AmbientOcclusionQuality::High)),
                bloom: Some(RESTRAINED_BLOOM),
                temporal_anti_aliasing,
            },
        }
    }
}

/// Sets `quality`'s [`Post`] effects with `anti_aliasing` and debanding on
/// `viewport`, once or after the profile changes: under temporal
/// anti-aliasing the main pass draws one sample a pixel, as render-engine (and
/// Bevy) run it. Returns what the device could not run.
pub fn apply_post(
    renderer: &Renderer,
    viewport: &mut Viewport,
    quality: &ResolvedQuality,
    anti_aliasing: AntiAliasing,
) -> Vec<String> {
    let post = Post::of(quality.profile, anti_aliasing);
    let mut missing = Vec::new();
    let taa = post.temporal_anti_aliasing;
    viewport.set_msaa(
        renderer,
        if taa.is_some() {
            Msaa::Off
        } else {
            Msaa::Sample4
        },
    );
    viewport.set_temporal_anti_aliasing(renderer, taa);
    if let Err(error) = viewport.set_ambient_occlusion(renderer, post.ambient_occlusion) {
        missing.push(format!("no ambient occlusion ({error:?})"));
    }
    viewport.set_bloom(renderer, post.bloom);
    // The sky's smooth gradients band in 8 bits without it.
    viewport.set_deband_dither(true);
    missing
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Preset, scene_light};
    use render_engine::{
        mirror::scene_json,
        quality::Capabilities,
        scene::{ShadowFilter, Tonemapping},
    };

    #[test]
    fn outdoor_shadow_schedule_reaches_both_lanes_without_changing_coverage() {
        let capabilities = Capabilities {
            max_texture_size: 8192,
            max_texture_array_layers: 256,
            msaa_samples: 4,
            clustered_lighting: true,
            gpu_culling: false,
            gpu_cut: false,
            sky: true,
            unclipped_depth: true,
            timestamps: false,
            max_shadowed_point_lights: 4,
            max_shadowed_spot_lights: 4,
            max_anisotropy: 16,
            light_shafts: true,
            bloom: true,
            ambient_occlusion: true,
            water_reflections: true,
            underwater: true,
            render_scale: true,
            overlay: true,
        };
        let camera = Camera {
            eye: Vec3::Y,
            target: Vec3::ZERO,
            up: Vec3::NEG_Z,
            fov_y: 1.0,
            near: 0.1,
            ev100: 0.0,
            shadow_filter: ShadowFilter::Gaussian,
            tonemapping: Tonemapping::TonyMcMapface,
        };
        for (profile, intervals) in [
            (QualityProfile::High, &[1, 3, 3, 3][..]),
            (QualityProfile::Medium, &[1, 2, 2]),
            (QualityProfile::Low, &[1, 2]),
        ] {
            let quality = profile.resolve(&capabilities);
            for (preset, far) in [(Preset::Daylight, 300.0), (Preset::GoldenHour, 85.0)] {
                let light = scene_light(preset, preset.default_hour(), far);
                let frame = scene(&light, camera, 1.0, &quality);
                let shadows = frame.sun.as_ref().unwrap().shadows.unwrap();
                assert_eq!(shadows.num_cascades, intervals.len());
                assert_eq!(
                    &shadows.cascade_update_intervals[..shadows.num_cascades],
                    intervals
                );
                assert_eq!(shadows.max_distance, light.shadow_distance);
                assert_eq!(
                    shadows.min_caster_texels,
                    profile.settings().min_caster_texels
                );
                let mirror: serde_json::Value = serde_json::from_str(&scene_json(&frame)).unwrap();
                assert_eq!(
                    mirror["cascadeUpdateIntervals"],
                    serde_json::json!(intervals)
                );
            }
            let overcast = scene_light(Preset::Overcast, 12.0, 300.0);
            assert!(scene(&overcast, camera, 1.0, &quality).sun.is_none());
        }
    }
}
