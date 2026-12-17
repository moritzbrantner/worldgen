# Scene acceptance route

One fixed route for every visual slice of the render-engine migration (#123):
river surfaces (#124), the buildings (#126), ground and rocks
(#127) and lighting (#128, [outdoor light](outdoor-light.md)). Each slice captures and times the same views on
the same seed natively and in both browser lanes, before (baseline) and after
(candidate), and commits the result (#129).

## The route

The route is the [river route](native-render-engine.md#river-route) followed
by five close views. The river route flies along the river for 30 s, with
four stills: `low`, `downstream`, `rise` and `overview`. After it, the camera
stands still at each view, at eye height:

| View | What it shows | How it is chosen |
| --- | --- | --- |
| `water` | Shoreline and river surface | The lowest natural bank of the river between z = −200 and 200. The camera stands 4 m behind the water's edge and looks across and down the river. |
| `grass` | Meadow at your feet | The moistest flat, dry plains point 12–70 m from the river with no tree within 6 m. The camera is crouched (1 m) and 3 m away. |
| `rock` | One rock up close | The largest dry rock 6–60 m from the river. The camera is on its river side, 2 m plus twice its scale away. |
| `house` | The built structure nearest the river | A clear view of its wall, roof edge and ground contact from 13.5–18 m. |
| `landscape` | Eye-level vista | The highest dry ground 40–160 m from the river with no tree within 10 m. The camera looks at the river corridor 120 m downstream, and the ground stays below that line of sight. |

`worldgen_core::acceptance_views` derives the views from the generated world:
the terrain surface, the river axis and the scenery of the streaming chunks.
It is a pure function of the seed. The native viewer and the browser
(`worldgen-wasm`'s `acceptance_views`) fly the same poses.

**The house view.** Since #247 the shared selector keeps the nearest
building fixed and checks candidate views starting on the door side. It
samples terrain and tests sightlines across the wall against conservative
plant and rock bounds. No trees are removed. A missing subject or blocked
site reports an unavailable house view. Review the rendered wall joints,
roof edge and contact with the ground because placement bounds approximate
the kit meshes. Use a fresh matched reference after this camera change.

For a second layout use `--seed other` natively and append `?seed=other`
to the preview URL passed to `river-route.py`. Browser stills record
`cameraPose` as x, y, z, yaw and pitch in the shared route convention.

**Kits.** The route draws every layer from asset-tooling's kits, fetched with
`apps/web-three/scripts/fetch-*.sh`. They are required (#194): a missing kit
stops the native viewer and shows the page's "Kits are missing" alert, each
naming its script, and nothing stands in for it, so frames taken without kits
are no longer a different world. A comparison without a layer uses the
draw-nothing switches (`--no-forest`, `?forest=off`, `?rocks=off`). Evidence:
[`acceptance/no-placeholders/`](acceptance/no-placeholders/README.md).

## Running it

On a machine with a GPU, from the repository root, after `bun run build` in
`apps/web-three` and `bunx vite preview --port 4173` there:

```bash
cargo run --release -p worldgen-wgpu-viewer -- --route OUT/native-timed --river --size 1920x1080
cargo run --release -p worldgen-wgpu-viewer -- --route OUT/native-capture --river --capture --size 1920x1080
uv run --with playwright apps/web-three/scripts/river-route.py --url http://localhost:4173/ --out OUT/browser
python3 scripts/scene-acceptance.py OUT --label baseline --publish docs/acceptance/baseline
```

The native timed run paces the flight at 60 frames per second. It then
settles at each view and times 120 frames there, with GPU timestamps. The
capture run writes every still and view as a PNG. The browser script flies
each lane at 1920 × 1080 and times 120 frames at every still and view. It
also records the startup: from navigation to the first route frame,
including the page, the wasm, the lane and the start's chunks, and its
longest animation frame (#157). The script
polls every 100 ms.

**A review view (#168).** To capture and time one more spot on every lane, pass
`--view X,Z,YAW,PITCH` to both native runs and `--view=X,Z,YAW,PITCH` to the
browser script. The route then flies one more still, `view`, after the views
above. The camera stands at eye height over (X, Z) and looks along YAW and PITCH
in degrees, with the yaw turning from +x towards +z
(`worldgen_core::review_view`). The page takes the same view as `?view=`;
without a route, the player starts there. The native viewer without `--route`
starts its camera there. `scripts/scene-acceptance.py` leaves the still out of
its sheets. The owner's forest floor for the grass (#168) is
`-100,-80,180,-14`. A fifth value, `X,Z,YAW,PITCH,HEIGHT`, raises the eye to HEIGHT metres
above the ground (`worldgen_core::review_view_above`): the ground's tiling from 30–60 m up
([ground dressing](ground-dressing.md#textured-ground)).

`scripts/scene-acceptance.py` writes `manifest.json`, `summary.md`,
`views.jpg` and `flight.jpg`. The manifest pins:

- the seed, resolution and quality preset;
- every camera;
- the worldgen commit, render-engine's revision from `Cargo.lock`, the browser
  packages from `bun.lock` and the meadow kit's bundle hash;
- the GPU, driver, CPU, kernel, Chromium version and each lane's device.

It also records the frame CPU and GPU percentiles, draws, instances and
triangles. For memory, it records peak process VRAM and RSS natively, and
whole-GPU memory in the browser. It records upload costs and spikes, the
startup and the same-seed digests. In the sheets, rows are native, WebGPU and
WebGL 2.

A slice publishes its candidate with `--label <slice>` into
`docs/acceptance/<slice>/` and compares it with `docs/acceptance/baseline/`
in its PR. Every image there is a capture of actual output. No concept art
or generated image is used as evidence.

## Structural regression checks

There is no pixel equality across GPUs. Two deterministic checks run in CI
without a GPU:

- **The views.** `worldgen-core`'s `acceptance::tests` compare the views
  with `crates/worldgen-core/fixtures/acceptance-green-hills.json`. The
  fixture holds each view's pose and subject, to the centimetre and
  milliradian, and the trees, shrubs and rocks within 40 m of its camera. A
  generation change that moves or empties a view fails there. Review it, then
  rerun with `WORLDGEN_UPDATE_FIXTURES=1`. Further tests check that each view
  looks at its subject and has a clear line of sight where it needs one.
- **Generation and collision.** The native report's `sameSeed` hashes every
  snapshot and collision input along the route. These hashes are
  `d72060774d305254` and `496b3bed3e071f87` since #123. A slice that changes
  only drawing keeps them.

The reports' per-view draws, visible instances and triangles describe the
scene's structure on each lane. Treat them as evidence, not as a gate.

## Baseline

The baseline is in [`docs/acceptance/baseline/`](acceptance/baseline/). It
was captured on 2026-12-08 at 1920 × 1080 on an RTX 3060 Ti (NVIDIA
595.112.07, Ryzen 7 5700X) with Chromium 159. It used render-engine
`7283671`, quality `high` at hour 10.5, and the drawing of #123 and #125.
Other agents shared the machine under a thermal guard.

GPU milliseconds at each view, timed over 120 frames:

| GPU ms | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| Native (median / p95) | 2.54 / 11.07 | 2.68 / 2.95 | 1.77 / 1.98 | 1.44 / 1.46 | 1.77 / 1.79 |
| WebGPU (median) | 2.64 | 2.71 | 1.82 | 1.54 | 1.87 |
| WebGL 2 (wall time with a 1-pixel read-back) | 11.0 | 10.2 | 7.5 | 7.0 | 7.1 |

Over the flight and startup:

| | Native | WebGPU | WebGL 2 |
| --- | --- | --- | --- |
| Startup | 132 ms to the first pose's chunks | 1.75 s from navigation | 2.46 s from navigation |
| Frame CPU (median / p95) | 2.2 / 6.4 ms | 0.9 / 3.5 ms renderer | 3.8 / 11.7 ms renderer |
| Frame GPU (median / p95) | 3.7 / 6.2 ms per frame | at the stills only | not available |
| Draws (median) | 45 | 153 | 440 |
| Chunk upload (median / p95 / max) | 0.08 / 0.23 / 25 ms | 0.4 / 1.0 / 4.2 ms | 0.2 / 0.4 / 1.9 ms |
| Frames missing a chunk (of 1800) | 40 | 59 | 50 |
| Memory | 460 MiB process VRAM, 349 MiB RSS | +464 MiB whole GPU | +562 MiB whole GPU |

![Views: native, WebGPU, WebGL 2](acceptance/baseline/views.jpg)

![Flight stills: native, WebGPU, WebGL 2](acceptance/baseline/flight.jpg)

- **Native and WebGPU agree.** At each view the GPU time is within 0.1 ms
  between the two, as the same engine draws the same scene.
- **Spikes on arrival.** The views' CPU p95 (14–21 ms at three views) comes
  from the first frames after the camera arrives, as the shown chunks' instances and meadow patches are
  edited. The water view's GPU p95 (11 ms) is also from its first frames.
  The steady state is the median.
- **Against 1080p at 60 Hz.** At every view, the GPU uses under 3 ms of the
  16.7 ms frame natively and on WebGPU. This is evidence on one machine, not
  a universal gate.

### Capability differences

- **WebGL 2 has no GPU times.** Its stills report the wall time of 120 frames
  with a 1-pixel read-back.
- **Field of view.** The browser's camera has a narrower field of view than the
  native viewer's, so the same pose frames less.
- **Sky and water.** The browser lanes' sky and the WebGPU lane's sun glint
  on water differ from the native frame. Compare a slice per lane, not across
  lanes.
- **Not comparable.** The browser's memory row is whole-GPU, including
  Chromium and anything else on the GPU then. The native row is the
  process's own.

## Visual review against photographs

Realism is reviewed by eye against real photographs. It is separate from the
measurements above and has no pixel matching. Review each view for
plausible vegetation distribution, geology, water appearance, construction
and light. The references below are linked, not copied. They are on
Wikimedia Commons, under the licences shown.

| View | Reference | Author, licence |
| --- | --- | --- |
| water | [Athabasca River](https://commons.wikimedia.org/wiki/File:Athabasca_River.jpg): cobble shore and calm river | Mags55, public domain |
| water | [Blue fragments on the Skykomish](https://commons.wikimedia.org/wiki/File:Blue_fragments_on_the_Skykomish.jpg): gravel bed through clear shallow water | PinchyCC, CC BY 4.0 |
| grass | [Rolling Down to the Ouse](https://commons.wikimedia.org/wiki/File:Rolling_Down_to_the_Ouse_-_geograph.org.uk_-_896865.jpg): meadow against a forest edge | Simon Carey, CC BY-SA 2.0 |
| grass | [Dülmen, Börnste, Feld](https://commons.wikimedia.org/wiki/File:D%C3%BClmen,_Kirchspiel,_B%C3%B6rnste,_Feld_--_2017_--_3171.jpg): grass heads against low sun | Dietmar Rabich, CC BY-SA 4.0 |
| rock | [Grundvik, Jurmo](https://commons.wikimedia.org/wiki/File:Grundvik_-_Jurmo.jpg): boulders in heath | Xepheid, CC BY-SA 4.0 |
| rock | [Sequoia and Giant Boulder by the Meadow](https://commons.wikimedia.org/wiki/File:Sequoia_and_Giant_Boulder_by_the_Meadow_-_panoramio.jpg): a partly embedded boulder | Aaron Zhu, CC BY-SA 3.0 |
| house | [Timber-framed farmhouse](https://commons.wikimedia.org/wiki/File:Timber-framed_farmhouse_(geograph_6644384).jpg) | Philip Halling, CC BY-SA 2.0 |
| house | [Timber-framed former farmhouse, Bothfeld](https://commons.wikimedia.org/wiki/File:Timber-framed_former_farmhouse,_Bothfeld.jpg) | Gerda Arendt, CC0 |
| landscape | [Sheyenne River Valley, rolling hills near Lake Ashtabula](https://commons.wikimedia.org/wiki/File:Sheyenne_River_Valley_Scenic_Byway_-_Rolling_Hills_near_Lake_Ashtabula_-_NARA_-_7722125.jpg) | S. Clyde (NARA), public domain |
