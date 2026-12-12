# Browser through render-engine (#123)

render-engine draws the browser's world (`apps/web-three`). render-engine's
`selectBackend` picks one of two lanes, and both are render-engine:

- **WebGPU:** render-engine itself, compiled to wasm with its browser adapter
  render-engine-web (`apps/web-render`, `WorldRenderer`).
- **WebGL 2:** render-engine's three.js port, three-lighting (`Lighting`,
  `LitMaterial`, `WaterMaterial`), on three's `WebGLRenderer`
  (`src/render/webgl2Lane.ts`).

The three.js `WebGPURenderer` and its node materials (TSL) are gone. This is
the browser half of #123; the native viewer moved first
([native viewer](native-render-engine.md)).

## Who owns what

render-engine owns the GPU resources, pipelines, materials, lighting, shadows,
culling and drawing in both lanes. The page owns the scene's composition,
the chunk lifecycle, the camera, the day clock and light, and the quality
profile. React Three Fiber keeps the frame loop, the camera, input, Rapier and
the React UI. It draws nothing: on WebGPU its renderer is a stand-in that only
sizes the canvas, and on WebGL 2 the lane's frame callback takes R3F's render
over and calls three-lighting's `Lighting.render`. Rapier still owns collision
(`TerrainCollider`, `CaveCollider`). `worldgen-runtime` still decides which
chunks are desired, and `worldgen-core` still owns every snapshot.

## One composition, two lanes

- **Chunks** (`src/render/lane.ts`). The world hands the lane the chunks its
  streaming shows: a chunk's own LOD, or a cached LOD standing in for it.
  `ShownChunks` gives each shown snapshot an id. A new snapshot is uploaded,
  one no longer shown is removed with its meshes and instances, and an
  unchanged one keeps its handles. A regenerated chunk is a new snapshot, so it
  gets a new id.
- **Layers.** Terrain (vertex colours, with the page's LOD skirts), overhang
  rock (flat-shaded, double-sided), water through `WaterMaterial` (flow,
  waves, foam and caustics from the snapshot's `waterAttributes`, the depth as
  vertex alpha, local reflections on WebGPU only; [river
  surfaces](river-surfaces.md), #124), and trunks, crowns and shrubs
  as instances of three meshes the whole world shares; where the Greyhaven kits
  are fetched, the trees and shrubs are their plants instead, which the
  generation worker packs (`ChunkSnapshot.plants`), drawn by `worldgen-scene`'s forest
  layer on WebGPU and by `src/render/forestLayer.ts` on three-lighting's
  `LitMaterial` on WebGL 2 ([forests](forests.md), #155; `?forest=off` keeps
  the primitives). The rocks are the rock kits' pieces, which the generation
  worker places (`ChunkSnapshot.rockPlacements`), drawn by `worldgen-scene`'s rock
  layer on WebGPU and by `src/render/rockLayer.ts` on WebGL 2, each piece's
  stand-in where its kit is not fetched ([rocks](rocks.md); `?rocks=off`
  keeps the stand-ins). Each layer has one
  material, as in the native viewer (`crates/worldgen-scene`). The buildings standing where the
  overhang arches stood are the outpost kit's modules with their own
  materials, composed by `worldgen-outpost` ([buildings](buildings.md), #126). Water casts no shadow, and
  shrubs and rocks cast into the two nearest sun cascades only. On WebGPU each
  chunk's meshes and instances are retained `World` handles
  (`worldgen-scene`'s `chunks`, the native viewer's lifecycle). On WebGL 2 each chunk is a group of meshes
  and `InstancedMesh`es. Beyond the shown chunks, the [far terrain](far-terrain.md)
  (#150) is one more mesh in a material of its own, which the generation worker
  builds; `?far=off` draws the ring alone.
- **Meadow** ([grass lab](grass-lab.md), #125, #156). The generation worker
  places each chunk's `greyhaven-meadow` kit patches and computes its grass
  field's cover (`worldgen-meadow` through `worldgen-wasm`'s `meadow_patches`
  and `meadow_grass`), and the snapshot carries both. The grass is
  render-engine's procedural grass field, as natively: on WebGPU,
  `apps/web-render` adds each shown chunk's tile to its `World`
  (`ChunkScene::set_grass_field`); on WebGL 2, three-lighting's `GrassField`
  places the same blades on the main thread (`src/render/grassField.ts`). The
  page tints both lanes' ground under it (`GroundTint`). The kit draws its
  flowers: on WebGPU with the native viewer's meadow layer
  (`worldgen_scene::meadow`), retained instances per tile and group; on WebGL
  2, each tile and group is one `InstancedMesh` whose `count` is the same
  prefix, on the same two-sided geometry and tints, and which is in the scene
  only while it shows patches. `?grassSource=kit` draws the kit's grass
  patches instead of the field, and so does a lane without `grassSupport`. The
  settings' quality also picks the field's view.
- **Kits** (#193, [ownership](ownership.md)). On WebGPU the wasm reads every
  kit through render-engine's kit reader (`worldgen-scene`'s `kits`): per
  release the lane fetches the files the wasm asks for (`kitNeeds`: the
  manifest, the descriptor, then exactly the files the layers draw), and the
  wasm draws each layer once all its kits are here and keeps them for a new
  device (`RenderLane.readKits`). The WebGL 2 lane still takes the page's
  TypeScript readers' kits (`src/render/*Kit.ts`, KTX2 through three's
  `KTX2Loader`) until it draws the same composition (#193 part 3).
- **Light** (`src/render/sceneLighting.ts`, #128). The page asks
  `worldgen-wasm`'s `scene_light` for the settings' [outdoor light
  preset](outdoor-light.md) at its clock (`?hour=`, `?time=`) and gives both
  lanes the same values, the native viewer's: sun, atmosphere or overcast sky,
  metered EV100, the ring's edge fade and shadows to 200 m. The WebGPU lane binds
  them through `worldgen_light::render`, as natively, with SSAO and a restrained
  bloom; the WebGL 2 lane through three-lighting's `Lighting` (`sky`, `sun`,
  `fog`), without SSAO and bloom, which it does not have. Tone mapping is Tony
  McMapface, and the quality profile is `high`.

## Fallback and recovery

- `?renderer=auto` (the default, also the settings' Automatic) tries WebGPU,
  then WebGL 2. A probe that fails or a lane that throws while starting falls
  through. The diagnostics keep each reason.
- `?renderer=webgpu` is WebGPU or an error page that says why and what to do.
  `?renderer=webgl2` never tries WebGPU.
- A WebGPU surface that fails after claiming the canvas leaves the canvas
  unusable for WebGL 2. Under `auto`, the page then starts WebGL 2 on a fresh
  canvas.
- render-engine-web recreates a lost WebGPU device. The lane keeps a CPU copy
  of every shown chunk and uploads it again. A device that cannot come back
  makes the page fall back to WebGL 2. On WebGL 2, three.js restores a lost
  context.

`?diagnostics=1` shows the asked and the active backend, each backend that did
not start and why, and the device. For WebGPU that is the adapter, canvas
format and timestamp support. For WebGL 2 it is the renderer string. It also
shows the quality profile and what the device could not give it, and the
lane's CPU time, draws, triangles and chunk uploads. `window.__worldgenLane`
exposes the lane to the evidence scripts.

## Capability boundaries

Two features were three.js node-material paths with no render-engine
counterpart. Grass Lab's meadow is drawn again since #125, as kit patches
through render-engine, and its grass since #156 as render-engine's grass
field, which bends in the wind and thins with distance blade by blade
([grass lab](grass-lab.md)). The other is not drawn under render-engine:

- **Linear canvas output** ([colour output](color-output.md)).
  render-engine-web configures the canvas as the sRGB view of the browser's
  preferred format. `?color=` is ignored.

`?gputime=1` is gone too. GPU time now comes from render-engine's timestamps
in `RenderLane.measure` (below).

**Anti-aliasing** (#172). The WebGPU lane draws under render-engine's temporal
anti-aliasing with a single-sampled main pass, as the native viewer does
(`setAntiAliasing`; [outdoor light](outdoor-light.md)); `?aa=msaa` keeps 4×
MSAA (`river-route.py --aa msaa`). The page starts the history over when the
eye jumps by more than 25 m between frames: a route's stills and views, a
review view. three-lighting has no temporal anti-aliasing yet
(render-engine#360), so WebGL 2 keeps its 4× MSAA HDR target (`Lighting`)
and ignores `?aa=`.

Timed on 2026-12-09 under the GPU lease with no other compute apps, Chromium
on an RTX 3060 Ti at 1920 × 1080: main, `?aa=msaa` and TAA alternated over two
rounds (WebGL 2 three); the fastest of each.

| WebGPU GPU ms | main | `?aa=msaa` | TAA |
| --- | ---: | ---: | ---: |
| low | 4.84 | 5.01 | 4.96 |
| downstream | 6.75 | 7.10 | 6.98 |
| rise | 5.03 | 5.22 | 4.82 |
| overview | 3.78 | 3.92 | 3.69 |
| water | 6.33 | 6.46 | 6.66 |
| grass | 6.71 | 6.84 | 6.62 |
| rock | 8.76 | 9.15 | 9.74 |
| house | 7.95 | 8.32 | 8.49 |
| landscape | 8.21 | 8.44 | 8.46 |
| owner's view | 8.34 | 8.41 | 8.73 |

- **WebGPU.** TAA costs −0.4 to +0.6 ms against 4× MSAA, less than MSAA at the
  flight's stills and more at the close views (rock +0.6 ms). The flight's
  frame interval stayed at a 4.0 ms median (main 3.9). The start is slower:
  6.0 s from navigation to the flight on main, 9.0 s with TAA in the faster of
  two runs and 16.8 s in the other, which had one 4.0 s frame while pipelines
  compiled (main's longest, 0.4 s).
- **WebGL 2.** No TAA; the crown volume costs 0.4 to 1.5 ms of wall time per
  still (owner's view 15.8 → 17.1 ms; a scratch build without it timed as main).

![The owner's view on all three lanes, main (left) and after (right)](images/render-engine-678b4a8-owner.jpg)

![River route stills on WebGPU and WebGL 2, main (left) and after (right)](images/render-engine-678b4a8-browser.jpg)

## Fallback smoke

`apps/web-three/scripts/backend-smoke.py` runs against a built app in
Chromium. Each case is a fresh page that must draw at least 9 chunks and 60
frames, with a screenshot whose world region is not flat:

| Case | Expected | 2026-12-07, RTX 3060 Ti |
| --- | --- | --- |
| `auto` | WebGPU, nothing tried before | ok, 49 chunks |
| `no-webgpu` (`navigator.gpu` removed) | WebGL 2 with WebGPU's reason | ok, "navigator.gpu is missing" |
| `?renderer=webgl2` | WebGL 2, WebGPU not tried | ok |
| `?renderer=webgpu` without WebGPU | the error page | ok |
| `webgpu-loss` (`GPUDevice.destroy`) | device generation 2, same chunks, drawing | ok, 49 chunks before and after |
| `webgl2-loss` (`WEBGL_lose_context`) | drawing again after the restore | ok |

`bun run test` covers the same selection without a browser
(`tests/renderLanes.test.ts`). Fake probes check that WebGPU starts where
there is an adapter, that `auto` falls back with the reason when there is
none, that a lane that throws falls back too, that `webgpu` alone fails with
every reason, and that only a spoiled canvas under `auto` asks for a fresh
one.

## River route in Chromium

`?route=river` flies the native viewer's river route: the same poses
(`worldgen_core::river_route`, seed `green hills`), paced the same way (route
frame *i* at *i*/60 s, never skipped). It first waits for the start's chunks.
The world streams around the camera as it would around the player. Afterwards
the page settles at each still (`low` 180, `downstream` 720, `rise` 1440,
`overview` 1740) and then at the five [scene acceptance](scene-acceptance.md)
views (`water`, `grass`, `rock`, `house`, `landscape`, #129), times 120 frames
at each, and under `?routeHold=1` waits for a capture. `apps/web-three/scripts/river-route.py` runs it once per lane in
Chromium at 1920 × 1080, device pixel ratio 1. The frame rate is uncapped
(`--disable-gpu-vsync --disable-frame-rate-limit`), so the animation frames
between route frames show the headroom. It writes `report.json`,
`frames.csv`, the stills and a `summary.json`.

Run once per lane on 2026-12-07: Chromium 159 (Playwright 1.65) with Vulkan on an
RTX 3060 Ti, NVIDIA 595.99.02. The machine was shared with other agents under
a thermal guard. `performance.now()` resolves 0.1 ms here.

| | WebGPU (render-engine) | WebGL 2 (three-lighting) |
| --- | --- | --- |
| Shown | 49 chunks; ~960 trees, ~250 shrubs, ~520 rocks | the same |
| Animation frame interval (p50 / p95), uncapped during the paced flight | 1.6 / 4.0 ms | 0.9 / 3.0 ms |
| Renderer CPU per route frame (p50 / p95) | 0.4 / 3.2 ms (render-engine `prepare` + `encode`) | 0.9 / 10.8 ms (`Lighting.render`, shader compiles at first sight included) |
| Draws per frame (p50 / p95) | 128 / 150 | 309 / 360 |
| Triangles per frame (p50 / p95) | 41 106 / 52 600 main view, plus 143 628 / 187 124 in shadow views | 185 996 / 225 706 over every pass |
| GPU at the stills (median of 120 frames, timestamps) | low 0.75, downstream 0.77, rise 0.69, overview 0.63 ms | not available (no timestamps); wall time with a 1-pixel read-back: 2.0, 2.2, 2.1, 2.0 ms |
| Route frames missing a chunk (of 1800) | 52 | 42 |
| Animation frames over 50 ms | 9 (max 275 ms) | 0 (max 28 ms) |
| Chunk hand-over on the main thread (p50 / p95 / max) | 0.1 / 1.3 / 9.5 ms over 677 chunks | 0.1 / 0.3 / 3.3 ms over 679 chunks |
| Bytes per chunk (mean) | 14.4 kB uploaded (compact terrain) | 29.6 kB of geometry handed to three.js |
| Whole-GPU memory, peak minus before Chromium | 1.7 GiB | 0.9 GiB |

- **Against 1080p at 60 Hz.** Both lanes leave most of the 16.7 ms frame
  free. At the stills, WebGPU takes under 0.8 ms of GPU time with sun shadows,
  water and every layer. At the 95th percentile, animation frames take 4.0 ms
  on WebGPU and 3.0 ms on WebGL 2.
- **Spikes.** WebGPU had 9 animation frames over 50 ms. Their cause was not
  separated; pipeline creation and buffer growth as layers and chunks first
  appear are the likely candidates. The largest single chunk hand-over was
  9.5 ms. WebGL 2 compiles programs in its first frames (its p95 CPU) and
  uploads geometry lazily at draw time, so its hand-over time leaves the
  upload out.
- **Native comparison.** Natively (#123 PR A, the same route at 1080p) the
  same scene took 3.2 / 6.2 ms GPU (p50 / p95) per route frame, measured per
  frame during the flight. The browser numbers are 120-frame medians at four
  fixed poses. Not the same measurement, and not comparable one to one.
- **Memory.** The memory row is whole-GPU, sampled with `nvidia-smi`, and
  includes Chromium's GPU process and anything else on the GPU then. Other
  agents used the GPU, and the baseline differed between the two runs (785
  and 1534 MiB). Treat it as an upper bound, not a per-lane cost.
- **Not measured.** The three.js `WebGPURenderer` path this replaces could not
  fly the route, so there is no browser before/after. The same-seed snapshot
  and collision digests are the native route's. The browser generates through
  the same `worldgen-core` calls, and this change does not touch them.

![River route in Chromium, WebGPU (left) and WebGL 2 (right): downstream and rise](images/river-route-browser-lanes.jpg)

The reports, `frames.csv` files and full-size stills are kept outside the
repository.

## Building

`bun run build:wasm` builds `apps/web-render` with wasm-pack, next to
`worldgen-wasm` and the physics probe. wasm-pack takes the wasm-bindgen CLI
version from `Cargo.lock`. render-engine-web pins wasm-bindgen exactly
(0.2.130), so the workspace resolves that version. The page fetches the
WebGPU lane's wasm (1.7 MB, 0.84 MB gzipped) only when it tries WebGPU.
three-lighting's tone-mapping LUTs are bundled as assets.
