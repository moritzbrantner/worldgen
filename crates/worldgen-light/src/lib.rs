//! The outdoor light both viewers draw (#128): the native viewer through
//! render-engine, the browser's WebGPU lane through render-engine and its
//! WebGL 2 lane through three-lighting. One function, [`scene_light`], turns a
//! [`Preset`], the consumer's clock and the streaming ring's reach into plain
//! values in render-engine's units (Bevy's: lux, cd/m², EV100, linear RGB);
//! each lane only binds them to its renderer. Presentation only: nothing here
//! feeds generation or collision.
//!
//! The light is physical first:
//!
//! - **Clear presets** (daylight, golden hour) draw render-engine's
//!   atmosphere (Hillaire's sky, Bevy's Earth): the sun is raw sunlight above
//!   the atmosphere, which the engine filters through its transmittance, and
//!   the sky, rendered into an environment map, is the ambient light. Nothing
//!   is tinted by hand: the low sun turns warm because its light crosses more
//!   air.
//! - **Overcast** has no direct sun. A thick cloud deck is close to a uniform
//!   sky, so its light is a uniform ambient of the cloud's luminance and the
//!   frame's clear colour is that sky. render-engine's atmosphere has no cloud
//!   layer, so overcast cannot draw its sky through it.
//! - **Exposure** is a reflected-light meter's reading of a 12 % reflective
//!   horizontal surface, an outdoor scene's mean, under the preset's horizontal illuminance (ISO 2720,
//!   K = 12.5): sunny-16 by day, about 12 at golden hour and under overcast.
//!   There is no colour grading: white balance stays at daylight (D65), as a
//!   camera on daylight balance records it.
//!
//! The ordinary world is a ring of 7 × 7 chunks of 64 m. Real daylight
//! visibility is tens of kilometres, so the ring's last 45 % fade
//! ([`EdgeFade`]) into what lies beyond it: under the atmosphere its planet's
//! sunlit ground, under overcast and without the atmosphere the sky. A fog
//! thick enough to hide the edge would not be daylight.

use serde::{Deserialize, Serialize};

#[cfg(feature = "render")]
pub mod render;

/// Bevy `lux::RAW_SUNLIGHT`: sunlight above the atmosphere (render-engine
/// `RAW_SUNLIGHT`), the sun's illuminance under the atmosphere.
pub const RAW_SUNLIGHT: f32 = 130_000.0;
/// The sun's path: 60° above the southern horizon at noon (render-engine's
/// `DayCycle::default()`).
pub const NOON_ELEVATION_DEGREES: f32 = 60.0;
/// The golden hour's sun: 6° above the horizon, in the afternoon.
pub const GOLDEN_HOUR_ELEVATION_DEGREES: f32 = 6.0;
/// The hour of the daylight and overcast presets: mid-morning.
pub const DAYLIGHT_HOUR: f32 = 10.5;
/// The share of the ring's reach where its edge fade starts.
pub const EDGE_FADE_START: f32 = 0.55;
/// How far the sun casts shadows at most (m).
pub const SHADOW_DISTANCE: f32 = 200.0;
/// The meadow and soil the ring stands on, as seen from afar: the planet's
/// ground under the atmosphere (linear RGB albedo, grassland about 0.2).
pub const GROUND_ALBEDO: [f32; 3] = [0.22, 0.26, 0.15];
/// The mean reflectance of an outdoor scene, sunlit and shaded parts
/// together, that a reflected-light meter (K = 12.5) places at middle grey:
/// the sunny-16 rule, EV100 15 in bright sun, follows.
pub const SCENE_REFLECTANCE: f32 = 0.12;
/// ISO 2720's reflected-light calibration constant with ISO 100: EV100 =
/// log2(L · 100 / 12.5).
const METER: f32 = 100.0 / 12.5;

/// The outdoor light presets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Preset {
    /// A clear morning, the sun high.
    #[default]
    Daylight,
    /// A clear afternoon, the sun 6° above the horizon.
    GoldenHour,
    /// A thick, even cloud deck.
    Overcast,
}

impl Preset {
    pub const ALL: [Self; 3] = [Self::Daylight, Self::GoldenHour, Self::Overcast];

    pub fn name(self) -> &'static str {
        match self {
            Self::Daylight => "daylight",
            Self::GoldenHour => "golden-hour",
            Self::Overcast => "overcast",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|preset| preset.name() == name)
    }

    /// The clock's hour the preset is drawn at unless the consumer sets one.
    pub fn default_hour(self) -> f32 {
        match self {
            Self::Daylight | Self::Overcast => DAYLIGHT_HOUR,
            Self::GoldenHour => afternoon_hour(GOLDEN_HOUR_ELEVATION_DEGREES.to_radians()),
        }
    }

    /// Whether the sky is clear (render-engine's atmosphere) or overcast.
    pub fn clear(self) -> bool {
        !matches!(self, Self::Overcast)
    }
}

/// How the native viewer and the browser's WebGPU lane smooth edges (#172).
/// The WebGL 2 lane keeps three-lighting's 4× MSAA target: three-lighting has
/// no temporal anti-aliasing (render-engine#360).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AntiAliasing {
    /// render-engine's temporal anti-aliasing (render-engine#356, Bevy's) on a
    /// single-sampled main pass: grass, leaf cards and dithered cross-fades
    /// stop shimmering in motion.
    #[default]
    Temporal,
    /// render-engine's default 4× MSAA, as before #172.
    Msaa,
}

impl AntiAliasing {
    pub const ALL: [Self; 2] = [Self::Temporal, Self::Msaa];

    pub fn name(self) -> &'static str {
        match self {
            Self::Temporal => "taa",
            Self::Msaa => "msaa",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|aa| aa.name() == name)
    }
}

/// The sun as a directional light.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sunlight {
    /// Lux. Under the atmosphere this is [`RAW_SUNLIGHT`]: the renderer
    /// filters it through the air.
    pub illuminance: f32,
    pub color: [f32; 3],
}

/// render-engine's atmosphere (`Sky`), its environment map the sky's light.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Atmosphere {
    pub ground_albedo: [f32; 3],
    pub environment_intensity: f32,
}

/// A uniform ambient light (render-engine `Ambient`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ambient {
    pub color: [f32; 3],
    /// cd/m².
    pub brightness: f32,
}

/// The streaming ring's edge fading into the horizon: render-engine's linear
/// distance fog from `start` to `end` metres in `color` (linear, exposed, as
/// the fog blends it).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EdgeFade {
    pub color: [f32; 3],
    pub start: f32,
    pub end: f32,
}

/// One frame's outdoor light.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneLight {
    pub preset: Preset,
    pub hour: f32,
    /// Unit direction towards the sun.
    pub to_sun: [f32; 3],
    /// The sun's light; `None` when it is below the horizon or behind cloud.
    pub sun: Option<Sunlight>,
    /// The atmosphere; `None` under overcast.
    pub sky: Option<Atmosphere>,
    pub ambient: Ambient,
    /// Linear, exposed: what the frame shows where nothing is drawn and no
    /// sky is.
    pub clear_color: [f32; 3],
    pub ev100: f32,
    pub edge_fade: EdgeFade,
    /// How far the sun casts shadows (m).
    pub shadow_distance: f32,
    /// The horizontal illuminance the exposure is metered for (lux).
    pub horizontal_illuminance: f32,
}

/// Unit direction towards the sun at `hours`: render-engine's
/// `DayCycle::default().to_sun`. It rises in the east (+X) at 06:00,
/// culminates towards the south (+Z) at [`NOON_ELEVATION_DEGREES`] and sets
/// in the west at 18:00.
pub fn to_sun(hours: f32) -> [f32; 3] {
    let angle = (hours - 6.0) / 12.0 * std::f32::consts::PI;
    let noon = NOON_ELEVATION_DEGREES.to_radians();
    let (sin, cos) = angle.sin_cos();
    [cos, sin * noon.sin(), sin * noon.cos()]
}

/// The afternoon hour at which the sun stands `elevation` radians above the
/// horizon (render-engine `DayCycle::afternoon_hour`).
pub fn afternoon_hour(elevation: f32) -> f32 {
    let s = (elevation.sin() / NOON_ELEVATION_DEGREES.to_radians().sin()).clamp(-1.0, 1.0);
    6.0 + 12.0 * (std::f32::consts::PI - s.asin()) / std::f32::consts::PI
}

/// Bevy's Earth atmosphere at the zenith: Rayleigh, Mie and ozone optical
/// depths per linear RGB channel.
const ZENITH_OPTICAL_DEPTH: [f32; 3] = [0.0663, 0.1468, 0.2762];
/// Rec. 709 luminance weights.
const LUMINANCE: [f32; 3] = [0.2126, 0.7152, 0.0722];

fn luminance(rgb: [f32; 3]) -> f32 {
    rgb.iter().zip(LUMINANCE).map(|(c, w)| c * w).sum()
}

/// The share of raw sunlight reaching the ground per channel at `elevation`
/// radians: Bevy's Earth along the Kasten–Young air mass.
pub fn sun_transmittance(elevation: f32) -> [f32; 3] {
    if elevation <= 0.0 {
        return [0.0; 3];
    }
    let degrees = elevation.to_degrees();
    let air_mass = 1.0 / (elevation.sin() + 0.50572 * (degrees + 6.07995).powf(-1.6364));
    ZENITH_OPTICAL_DEPTH.map(|depth| (-depth * air_mass).exp())
}

/// The clear sky's diffuse illuminance on a horizontal surface (lux) at
/// `elevation` radians: about 16 klx with the sun high, 5 klx at 5°.
fn clear_sky_illuminance(elevation: f32) -> f32 {
    17_000.0 * elevation.max(0.0).sin().sqrt()
}

/// A thick overcast's illuminance on a horizontal surface (lux): Krochmann's
/// CIE overcast sky, `300 + 21 000 · sin(elevation)`.
fn overcast_illuminance(elevation: f32) -> f32 {
    300.0 + 21_000.0 * elevation.max(0.0).sin()
}

/// EV100 a reflected-light meter reads off a surface of [`SCENE_REFLECTANCE`]
/// under `illuminance` lux.
pub fn metered_ev100(illuminance: f32) -> f32 {
    (illuminance.max(1.0) * SCENE_REFLECTANCE / std::f32::consts::PI * METER).log2()
}

/// Bevy's exposure for an EV100: the factor scene luminance is multiplied by.
pub fn exposure(ev100: f32) -> f32 {
    1.0 / (1.2 * ev100.exp2())
}

/// The light of `preset` at `hour` for a ring reaching `far` metres.
pub fn scene_light(preset: Preset, hour: f32, far: f32) -> SceneLight {
    let to_sun = to_sun(hour);
    let elevation = to_sun[1].clamp(-1.0, 1.0).asin();
    let edge = |color: [f32; 3]| EdgeFade {
        color,
        start: far * EDGE_FADE_START,
        end: far,
    };
    let shadow_distance = far.min(SHADOW_DISTANCE);
    if preset.clear() {
        let transmittance = sun_transmittance(elevation);
        let direct = RAW_SUNLIGHT * luminance(transmittance) * elevation.max(0.0).sin();
        let illuminance = direct + clear_sky_illuminance(elevation);
        let ev100 = metered_ev100(illuminance);
        // Beyond the ring the atmosphere draws its planet's ground, lit by
        // the filtered sun with GROUND_ALBEDO; the ring's edge fades into
        // that same ground.
        let ground = std::array::from_fn(|i| {
            GROUND_ALBEDO[i] / std::f32::consts::PI
                * RAW_SUNLIGHT
                * transmittance[i]
                * elevation.max(0.0).sin()
                * exposure(ev100)
        });
        SceneLight {
            preset,
            hour,
            to_sun,
            sun: (elevation > 0.0).then_some(Sunlight {
                illuminance: RAW_SUNLIGHT,
                color: [1.0; 3],
            }),
            sky: Some(Atmosphere {
                ground_albedo: GROUND_ALBEDO,
                environment_intensity: 1.0,
            }),
            ambient: Ambient {
                color: [1.0; 3],
                brightness: 0.0,
            },
            clear_color: [0.0; 3],
            ev100,
            edge_fade: edge(ground),
            shadow_distance,
            horizontal_illuminance: illuminance,
        }
    } else {
        let illuminance = overcast_illuminance(elevation);
        let ev100 = metered_ev100(illuminance);
        // A uniform sky of luminance L lights a horizontal surface with π·L.
        let sky_luminance = illuminance / std::f32::consts::PI;
        let cloud = OVERCAST_COLOR;
        let clear = cloud.map(|c| c * sky_luminance * exposure(ev100));
        SceneLight {
            preset,
            hour,
            to_sun,
            sun: None,
            sky: None,
            ambient: Ambient {
                color: cloud,
                brightness: sky_luminance,
            },
            clear_color: clear,
            ev100,
            edge_fade: edge(clear),
            shadow_distance,
            horizontal_illuminance: illuminance,
        }
    }
}

impl SceneLight {
    /// The clear presets without render-engine's atmosphere, for a device
    /// that cannot draw it (no filterable 32-bit float textures): the sun
    /// filtered by the same air mass on the CPU, the clear sky's diffuse light
    /// as a uniform ambient in its colour and the horizon as the clear colour.
    /// Overcast is returned as it is.
    pub fn without_atmosphere(&self) -> Self {
        if self.sky.is_none() {
            return *self;
        }
        let elevation = self.to_sun[1].clamp(-1.0, 1.0).asin();
        let transmittance = sun_transmittance(elevation);
        let share = luminance(transmittance);
        // The horizon's luminance away from the sun, about twice the clear
        // sky's mean (its diffuse illuminance over π): a clear sky brightens
        // towards the horizon. In the air's colour: blue by day, warmer as the
        // light crosses more air. Without the atmosphere's ground the ring fades
        // into it, as into the sky.
        let at_horizon = HORIZON_BRIGHTENING * clear_sky_illuminance(elevation)
            / std::f32::consts::PI
            * exposure(self.ev100);
        let horizon = horizon_tint(transmittance).map(|c| c * at_horizon);
        Self {
            sun: self.sun.filter(|_| share > 0.0).map(|sun| Sunlight {
                illuminance: sun.illuminance * share,
                color: transmittance.map(|c| c / share),
            }),
            sky: None,
            ambient: Ambient {
                color: CLEAR_SKY_COLOR,
                brightness: clear_sky_illuminance(elevation) / std::f32::consts::PI,
            },
            clear_color: horizon,
            edge_fade: EdgeFade {
                color: horizon,
                ..self.edge_fade
            },
            ..*self
        }
    }
}

/// A clear horizon's luminance over the clear sky's mean.
const HORIZON_BRIGHTENING: f32 = 2.0;

/// The clear sky's diffuse light, luminance 1: sky blue.
const CLEAR_SKY_COLOR: [f32; 3] = [0.83, 1.0, 1.4];

/// The colour of an overcast sky: daylight through cloud, a touch cooler
/// than white (about 6 500–7 000 K), luminance 1.
const OVERCAST_COLOR: [f32; 3] = [0.95, 1.0, 1.08];

/// The clear horizon's colour, luminance 1: sky blue scattered light,
/// reddened as the sun's light crosses more air.
fn horizon_tint(transmittance: [f32; 3]) -> [f32; 3] {
    const DAY: [f32; 3] = [0.66, 0.88, 1.35];
    let warm = luminance(transmittance).clamp(0.0, 1.0);
    let rgb = std::array::from_fn(|i| DAY[i] * (0.35 + 0.65 * transmittance[i] / warm.max(1e-3)));
    let rgb: [f32; 3] = rgb;
    let l = luminance(rgb).max(1e-6);
    rgb.map(|c| c / l)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAR: f32 = 288.0;

    #[test]
    fn presets_round_trip_their_names() {
        for preset in Preset::ALL {
            assert_eq!(Preset::from_name(preset.name()), Some(preset));
            let json = serde_json::to_string(&preset).unwrap();
            assert_eq!(json, format!("\"{}\"", preset.name()));
        }
        assert_eq!(Preset::from_name("noon"), None);
    }

    #[test]
    fn golden_hour_stands_the_sun_six_degrees_up_in_the_afternoon() {
        let hour = Preset::GoldenHour.default_hour();
        assert!((17.0..18.0).contains(&hour), "{hour}");
        let elevation = to_sun(hour)[1].asin().to_degrees();
        assert!((elevation - 6.0).abs() < 1e-3, "{elevation}");
        // Afternoon: the sun is in the west (−X).
        assert!(to_sun(hour)[0] < 0.0);
    }

    #[test]
    fn exposure_follows_the_sunny_sixteen_rule() {
        let day = scene_light(Preset::Daylight, DAYLIGHT_HOUR, FAR);
        assert!((14.8..16.0).contains(&day.ev100), "{}", day.ev100);
        assert!((80_000.0..130_000.0).contains(&day.horizontal_illuminance));
        let golden = scene_light(Preset::GoldenHour, Preset::GoldenHour.default_hour(), FAR);
        assert!((11.0..13.0).contains(&golden.ev100), "{}", golden.ev100);
        let overcast = scene_light(Preset::Overcast, DAYLIGHT_HOUR, FAR);
        assert!((12.0..13.5).contains(&overcast.ev100), "{}", overcast.ev100);
        // The metered reflectance lands at the same exposed value under every preset.
        for light in [day, golden, overcast] {
            let grey = SCENE_REFLECTANCE * light.horizontal_illuminance / std::f32::consts::PI
                * exposure(light.ev100);
            assert!((grey - 1.0 / 9.6).abs() < 1e-3, "{grey}");
        }
    }

    #[test]
    fn the_low_sun_is_warm_and_dim() {
        let high = sun_transmittance(54f32.to_radians());
        let low = sun_transmittance(6f32.to_radians());
        assert!(luminance(low) < 0.5 * luminance(high));
        assert!(low[0] / low[2] > 1.5 * high[0] / high[2]);
        assert_eq!(sun_transmittance(-0.1), [0.0; 3]);
    }

    #[test]
    fn clear_presets_draw_the_atmosphere_and_overcast_a_uniform_sky() {
        let day = scene_light(Preset::Daylight, DAYLIGHT_HOUR, FAR);
        assert_eq!(day.sun.unwrap().illuminance, RAW_SUNLIGHT);
        assert!(day.sky.is_some());
        assert_eq!(day.ambient.brightness, 0.0);
        let overcast = scene_light(Preset::Overcast, DAYLIGHT_HOUR, FAR);
        assert!(overcast.sun.is_none() && overcast.sky.is_none());
        assert!(overcast.ambient.brightness > 1_000.0);
        assert_eq!(overcast.edge_fade.color, overcast.clear_color);
        // Night under a clear preset: no sunlight, the sky still drawn.
        let night = scene_light(Preset::Daylight, 23.0, FAR);
        assert!(night.sun.is_none() && night.sky.is_some());
    }

    #[test]
    fn without_the_atmosphere_the_air_is_filtered_on_the_cpu() {
        let golden = scene_light(Preset::GoldenHour, Preset::GoldenHour.default_hour(), FAR);
        let fallback = golden.without_atmosphere();
        assert!(fallback.sky.is_none());
        let sun = fallback.sun.unwrap();
        assert!(sun.illuminance < 0.5 * RAW_SUNLIGHT);
        assert!(
            sun.color[0] > sun.color[2],
            "a warm low sun: {:?}",
            sun.color
        );
        assert!((luminance(sun.color) - 1.0).abs() < 1e-3);
        assert!(fallback.ambient.brightness > 0.0);
        assert_eq!(fallback.clear_color, fallback.edge_fade.color);
        assert_eq!(fallback.ev100, golden.ev100);
        let overcast = scene_light(Preset::Overcast, DAYLIGHT_HOUR, FAR);
        assert_eq!(overcast.without_atmosphere(), overcast);
    }

    #[test]
    fn the_edge_fade_covers_the_rings_last_part() {
        let light = scene_light(Preset::Daylight, DAYLIGHT_HOUR, FAR);
        assert_eq!(light.edge_fade.end, FAR);
        assert_eq!(light.edge_fade.start, FAR * EDGE_FADE_START);
        assert_eq!(light.shadow_distance, SHADOW_DISTANCE);
        assert!(light.edge_fade.color.iter().all(|c| (0.0..2.0).contains(c)));
    }
}
