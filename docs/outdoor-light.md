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
- **Anti-aliasing** (#172). On every profile, natively and on WebGPU, the main
  pass draws one sample a pixel under render-engine's temporal anti-aliasing
  (`TemporalAntiAliasing::DEFAULT`, render-engine#356) instead of 4× MSAA, so
  grass, leaf cards and cross-fades stop shimmering in motion. `--aa msaa`
  natively and `?aa=msaa` in the page keep 4× MSAA
  (`worldgen_light::AntiAliasing`). A jump of the eye by more than 25 m between
  two frames starts the history over (`CAMERA_CUT_METRES`); the route does so at
  each view. WebGL 2 keeps three-lighting's 4× MSAA target: three-lighting has
  no temporal anti-aliasing yet (render-engine#360). Evidence:
  [native viewer](native-render-engine.md#anti-aliasing-172).
- **The world's edge.** The ordinary world is a ring of 7 × 7 chunks of 64 m
  (`worldgen_runtime::WORLD_FAR`, 288 m), and beyond it the
  [far terrain](far-terrain.md) out to 10.24 km
  (`worldgen_runtime::WORLD_HORIZON`, #150). Clear daylight sees tens of
  kilometres, and a fog thick enough to hide the edge would not be daylight.
  So the last 45 % of the drawn world fade into what lies beyond it. Under the
  atmosphere that is the planet's ground, sunlit with `GROUND_ALBEDO`, and the
  atmosphere's aerial perspective hazes the distance before it. Under
  overcast, and without the atmosphere, it is the sky. Without the far terrain
  (`--no-far`, `?far=off`), the ring's own last 45 % fade.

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
quality high, on an RTX 3060 Ti (NVIDIA 595.112.07) with Chromium, on main
with #144 and #145 (the native meadow is render-engine's grass field). Other
agents shared the machine. The candidates are in
[`acceptance/lighting-daylight/`](acceptance/lighting-daylight/),
[`acceptance/lighting-golden-hour/`](acceptance/lighting-golden-hour/) and
[`acceptance/lighting-overcast/`](acceptance/lighting-overcast/). The before
is [`acceptance/buildings-browser/`](acceptance/buildings-browser/) (main at
#144): the flat ambient, the haze clear colour and the fixed EV100 14.5.

![Daylight: native, WebGPU, WebGL 2](acceptance/lighting-daylight/views.jpg)

![Golden hour: native, WebGPU, WebGL 2](acceptance/lighting-golden-hour/views.jpg)

![Overcast: native, WebGPU, WebGL 2](acceptance/lighting-overcast/views.jpg)

![Daylight with the atmosphere (top) and without it, the native fallback (bottom)](acceptance/lighting-fallback.jpg)

GPU milliseconds at each view (median of 120 frames):

| GPU ms | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| WebGPU, before (#144) | 2.77 | 2.78 | 1.95 | 1.72 | 1.92 |
| WebGPU, daylight | 6.26 | 6.42 | 5.00 | 4.16 | 4.74 |
| WebGPU, golden hour | 6.56 | 6.62 | 5.09 | 4.17 | 4.82 |
| WebGPU, overcast | 3.78 | 3.80 | 2.94 | 2.48 | 2.79 |
| Native, daylight | 4.09 | 4.46 | 4.52 | 4.32 | 4.24 |
| Native, overcast | 2.87 | 3.16 | 3.00 | 2.81 | 2.81 |

Where the native daylight frame's time goes: timed runs of one build, with
parts switched off.

| GPU ms | water | grass | rock | house | landscape | flight (median) |
| --- | --- | --- | --- | --- | --- | --- |
| Without atmosphere and post effects | 2.55 | 2.67 | 2.63 | 2.52 | 2.38 | 4.25 |
| + atmosphere (sky LUTs, environment light) | +0.77 | +0.75 | +0.83 | +0.82 | +0.84 | +0.99 |
| + SSAO (high, main-pass depth) and bloom | +0.79 | +1.03 | +1.05 | +0.98 | +0.98 | +0.66 |

- **Against 1080p at 60 Hz.** Every view stays under 7 ms of the 16.7 ms
  frame on the GPU, natively and on WebGPU. On WebGL 2, which has neither
  SSAO nor bloom, the wall time of 120 frames with a one-pixel read-back is
  5–12 ms. Overcast has no atmosphere and no sun shadows, so it costs 1.7–2.6
  ms less than daylight on WebGPU.
- **Native and WebGPU now differ.** The native meadow is render-engine's grass
  field (#145) and the browser's is the kit's patches, so compare the lanes per
  slice, not with each other.
- **Between runs.** Medians on the shared GPU move by 1–2 ms between runs:
  main's own native flight was 1.5 ms at #126 and 5.4 ms at #144. The split
  above comes from runs of one build, back to back.
- **Memory.** Native process VRAM went from 460 to 464 MiB. The WebGPU
  whole-GPU delta went from 644 to 585 MiB, within run-to-run noise.
- **CPU.** The native flight's CPU median is 0.9 ms without the atmosphere
  and post effects, and 1.9 ms with them.
- **Same seed.** The light changes drawing only. The snapshot and collision
  digests (`8418bca79ab272e6`, `7af2700d36a7c89f`) equal main's.

## The horizon

The atmosphere's planet ground beyond the 288 m ring was flat and uniform,
which showed from the route's `rise` and `overview` stills. The owner decided
on simplified far terrain out to the horizon (2026-12-08); it is drawn since
#150 ([far terrain](far-terrain.md)).
