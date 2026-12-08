# Outdoor light (#128)

The native viewer and both browser lanes draw one outdoor light. They take
it from one function, `worldgen_light::scene_light`
(`crates/worldgen-light`). It turns a preset, the consumer's clock and the
streaming ring's reach into values in render-engine's units: lux, cd/m²,
EV100 and linear RGB. `worldgen_light::render` (the `render` feature) binds
the values to render-engine for the native viewer and the WebGPU lane. The
page receives them from `worldgen-wasm`'s `scene_light` and binds them to
three-lighting on WebGL 2. Generation and collision never read them.

## Presets

| Preset | Clock (default) | Sun | Sky and ambient | EV100 | Horizontal illuminance |
| --- | --- | --- | --- | --- | --- |
| `daylight` | 10:30, sun 53° up | Raw sunlight (130 klx), filtered by the atmosphere | render-engine's atmosphere and its generated environment light | 14.9 | 103 klx |
| `golden-hour` | 17:32, sun 6° up in the west | The same | The same | 11.6 | 9.8 klx |
| `overcast` | 10:30 | None: a thick deck passes no direct beam | A uniform sky of the cloud's luminance (CIE overcast, `300 + 21 000 · sin elevation` lux) as the ambient light and clear colour | 12.4 | 17 klx |

Natively, `--light daylight|golden-hour|overcast` picks the preset. In the
browser, the settings menu's Outdoor light or `?light=` picks it. The clock
stays the consumer's: `--hour H` natively, `?hour=H` or `?time=0…1` in the
browser. Otherwise each preset uses its own hour.

- **Nothing is tinted by hand.** The low sun turns warm because its light
  crosses more air (render-engine's transmittance LUT). Shadows turn blue
  because the sky lights them. No colour grading is applied, and white balance
  stays at daylight (D65), as a camera set to daylight records it.
- **Exposure is metered.** It is a reflected-light meter's reading (ISO 2720,
  K = 12.5) of a horizontal surface with an outdoor scene's mean reflectance
  (12 %), under the preset's horizontal illuminance. That gives the sunny-16
  rule (EV100 15 in bright sun). It lies within half a stop of render-engine's
  `sky_day_cycle` curve.
- **Post effects.** On medium and high, ambient occlusion works from the main
  pass's depth (render-engine #301). A restrained bloom (half of
  `Bloom::EMISSIVE`) blooms only exposed light above 1: the sun's disc and its
  glints on the water. Debanding is on.
- **The ring's edge.** The ordinary world is a ring of 7 × 7 chunks of 64 m
  (`worldgen_runtime::WORLD_FAR`, 288 m). Clear daylight sees tens of
  kilometres, and a fog thick enough to hide the edge would not be daylight.
  So the ring's last 45 % fade into what lies beyond it. Under the atmosphere
  that is the planet's ground, sunlit with `GROUND_ALBEDO`. Under overcast, and
  without the atmosphere, it is the sky.

## Capabilities and fallbacks

- **No atmosphere on the device.** This is the case without filterable
  32-bit float textures (render-engine `Degradation::NoSky`), or on WebGL 2
  without `EXT_color_buffer_float` and `OES_texture_float_linear`. The clear
  presets then take `SceneLight::without_atmosphere`: the sun filtered by the
  same air mass on the CPU, the clear sky's diffuse light as a uniform blue
  ambient, and the horizon as the clear colour. `--no-atmosphere` draws it
  natively for evidence (`docs/acceptance/lighting-fallback.jpg`).
- **WebGL 2** draws the atmosphere (three-lighting's sky) but has no SSAO or
  bloom (`ambientOcclusionSupport`, `bloomSupport`). Its report lists both
  under `light.missingPost`.
- **Overcast has no cloud layer.** render-engine's atmosphere is a clear sky,
  so overcast draws no atmosphere: a uniform sky is the physical
  approximation of a thick, even deck.
- **Water reflections skip no planes.** render-engine's hidden-water skip
  (`WaterReflections::skip_hidden`, render-engine #307) begins occlusion
  queries in a main-pass part without a query set on WebGPU. That invalidates
  the frame's command buffer, so the frame comes out black: about 1 170
  invalid submits per route, with black stills. Both lanes set
  `skip_hidden: false`, which is how water drew before the render-engine
  update.

## Evidence

The [scene acceptance route](scene-acceptance.md) ran natively and in both
browser lanes at each preset. It used seed `green hills` at 1920 × 1080,
quality high, on an RTX 3060 Ti (NVIDIA 595.112.07) with Chromium. Other
agents shared the machine. The candidates are in
[`acceptance/lighting-daylight/`](acceptance/lighting-daylight/),
[`acceptance/lighting-golden-hour/`](acceptance/lighting-golden-hour/) and
[`acceptance/lighting-overcast/`](acceptance/lighting-overcast/). The
before is [`acceptance/buildings/`](acceptance/buildings/) (main at #126):
the flat ambient, the haze clear colour and the fixed EV100 14.5.

![Daylight: native, WebGPU, WebGL 2](acceptance/lighting-daylight/views.jpg)

![Golden hour: native, WebGPU, WebGL 2](acceptance/lighting-golden-hour/views.jpg)

![Overcast: native, WebGPU, WebGL 2](acceptance/lighting-overcast/views.jpg)

![Daylight without the atmosphere (native fallback)](acceptance/lighting-fallback.jpg)

Native GPU milliseconds at each view (median of 120 frames):

| GPU ms | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| Before (buildings) | 2.96 | 2.76 | 3.05 | 1.60 | 1.81 |
| Daylight | 6.04 | 6.67 | 4.85 | 4.04 | 4.55 |
| Golden hour | 6.41 | 6.95 | 5.07 | 4.13 | 4.62 |
| Overcast | 3.71 | 4.13 | 2.97 | 2.49 | 2.73 |
| Daylight, WebGPU | 6.31 | 6.33 | 4.89 | 4.12 | 4.53 |

Where the daylight frame's time goes, natively. Each variant is one timed run
of the same build with parts switched off:

| GPU ms | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| Without atmosphere and post effects | 3.77 | 4.20 | 2.91 | 2.21 | 2.57 |
| + atmosphere (sky LUTs, environment light) | +1.22 | +1.09 | +0.91 | +0.76 | +0.77 |
| + SSAO (high, main-pass depth) and bloom | +1.12 | +1.38 | +1.21 | +1.07 | +1.20 |

- **Against 1080p at 60 Hz.** Every view stays under 7 ms of the 16.7 ms
  frame on the GPU, natively and on WebGPU. On WebGL 2 the wall time of 120
  frames with a one-pixel read-back is 2–14 ms. Overcast, with no
  atmosphere and no shadows, costs about 1.5–2.3 ms less than daylight.
- **The flight costs more.** The native flight's GPU median went from 1.5 to
  5.6 ms (p95 3.4 → 7.2), and its CPU median from 2.3 to 3.6 ms. During
  the flight the camera's altitude changes every frame. render-engine then
  renders and filters the sky's environment map again each frame, as Bevy
  does. three-lighting has `skyReuse` tolerances; render-engine's native sky
  has none.
- **The rest.** The 0.6–1.4 ms between the before and the stripped variant is
  render-engine's update (#270 → #309) and run-to-run noise on a shared
  machine. It was not separated further.
- **Memory.** Native process VRAM went from 460 to 464 MiB. On WebGPU the
  whole-GPU delta was unchanged (553 → 552 MiB).
- **Same seed.** The light changes drawing only. The snapshot and collision
  digests (`8418bca79ab272e6`, `7af2700d36a7c89f`) equal main's.

## Open question

The atmosphere's planet ground beyond the 288 m ring is flat and uniform,
which shows from the route's `rise` and `overview` stills. Physically
plausible daylight needs the world drawn to the horizon: far-field terrain
LODs or a horizon impostor beyond the ring. That is a streaming and scene
decision, not a lighting one, so it is left to the owner.
