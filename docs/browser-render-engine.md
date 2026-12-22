# Browser through render-engine (#123)

render-engine draws the browser's world (`apps/web-three`). render-engine's
`selectBackend` picks one of two lanes, and both are render-engine:

- **WebGPU:** render-engine itself, compiled to wasm with its browser adapter
  render-engine-web (`apps/web-render`, `WorldRenderer`).
- **WebGL 2:** render-engine's three.js port, three-lighting, on three's
  `WebGLRenderer`: the same `World`, mirrored (`apps/web-render`'s
  `MirroredWorld` in a worker, three-lighting's `WorldMirror` and `Lighting`;
  `src/render/mirrorLane.ts`, #193, render-engine#551).

Both lanes draw one composition, `crates/worldgen-scene` compiled to wasm
(`apps/web-render`), which the native viewer draws too: the page hands either
lane the same calls (`src/render/composition.ts`).

The three.js `WebGPURenderer` and its node materials (TSL) are gone. This is
the browser half of #123; the native viewer moved first
([native viewer](native-render-engine.md)).

## Who owns what

render-engine owns the GPU resources, pipelines, materials, lighting, shadows,
culling and drawing in both lanes. worldgen owns the scene's composition and
the chunk lifecycle, once, in Rust (`crates/worldgen-scene` through
`apps/web-render`); the page owns which chunks are shown, the camera, the day
clock and light, and the quality profile. React Three Fiber keeps the frame
loop, the camera, input, Rapier and the React UI. It draws nothing: on WebGPU
its renderer is a stand-in that only sizes the canvas, and on WebGL 2 the
lane's frame callback takes R3F's render over and calls three-lighting's
`Lighting.render`. Rapier still owns collision
(`TerrainCollider`, `CaveCollider`). `worldgen-runtime` still decides which
chunks are desired, and `worldgen-core` still owns every snapshot.

## Boundary prefetch

Both browser lanes use `WorldRuntime::with_boundary_prefetch()` (#232).
The generation worker fills the active 7 × 7 square first, then the 32 cells
around it at the active edge’s resolution. These snapshots count toward the
96-entry cache. The browser continues to show 49 chunks with 9 collision
chunks. One step, including a diagonal, can use the completed ring immediately.
Teleports and motion that outruns generation can still expose cold cells.

To use this with another streaming profile, opt in when creating the runtime.
The edge must be visual only and the cache must fit the expanded square.
Apply accepted completions and evictions to the snapshot cache first. Skip
scene and physics integration when `cacheOnly` is true. The runtime decides
this at completion because the camera can move while a worker runs.
Reconcile from the cache using the next plan’s `desired` list as usual.

Run `apps/web-three/scripts/river-route.py` against a production build.
In each lane’s `frames.csv`, compare `missing` and `fallbackChunks` from the
runtime with `activeSnapshots` and `cachedSnapshots` from the browser maps.
An active fallback covers the coordinate during promotion. These counts
measure snapshot availability, not GPU upload completion.

## Sun shadow updates

`worldgen_light::render::scene` sets the outdoor shadow schedule for WebGPU,
WebGL 2 and the native viewer (#234). The nearest map (normally the
first 10 m) updates every frame. The remaining maps take turns, one per
frame on High and Medium. Low retains its second map every other frame.
The schedule uses the resolved device cascade count. A new light preset
using this shared scene needs no material or layer changes.

Each cached map keeps its projection. A camera cut, a large sun turn or a
changed fit can trigger an early refresh. Moving shadows beyond the first
split can lag by two frames on High and one on Medium or Low. The engine
adds a margin to cached maps, which slightly reduces their texel density.
The camera geometry, shadow distance and number of maps are unchanged.

For a daylight check, run the river route on WebGL 2. In `frames.csv`,
`sunCascadeMask` records submitted passes, with bit zero for the nearest map.
High normally gives 3, 5 or 9 (nearest plus one outer map), and 15 on
a full refresh. Successive sampled positions can have the same mask because
the renderer draws additional frames between poses. Overcast has no direct
sun and gives 0. Check `draws`, `triangles` and `missing` alongside the mask.

## One composition, two lanes

The composition is Rust, written once (#193, [ownership](ownership.md)):
`crates/worldgen-scene`'s layers, materials, tints, kits and chunk lifecycle,
compiled to wasm in `apps/web-render` (`compose.rs`'s `Composition`). Each lane
wraps it in one class with the same calls: `WorldRenderer` on WebGPU, whose
`World` is on the device, and `MirroredWorld` on WebGL 2, whose `World` is
mirrored (`World::mirrored`, render-engine#551). The page
(`src/render/composition.ts`) hands either the same calls.

- **Chunks** (`src/render/lane.ts`, `composition.ts`). The world hands the
  lane the chunks its streaming shows: a chunk's own LOD, or a cached LOD
  standing in for it. `ShownChunks` gives each shown snapshot an id. A new
  snapshot crosses as a `Payload`, one no longer shown is removed with its
  meshes and instances, and an unchanged one keeps its handles. A regenerated
  chunk is a new snapshot, so it gets a new id.
- **Layers** (`worldgen-scene`'s `layers`, `chunks`). Terrain (vertex colours,
  with the page's LOD skirts), water
  through `WaterMaterial` (flow, waves, foam and caustics from the snapshot's
  `waterAttributes`, the depth as vertex alpha, local reflections on WebGPU
  only; [river surfaces](river-surfaces.md), #124), the Greyhaven kits' plants
  that the generation worker packs (`ChunkSnapshot.plants`, [forests](forests.md),
  #155; `?forest=off` draws none), the
  rock kits' pieces it places (`ChunkSnapshot.rockPlacements`,
  [rocks](rocks.md); `?rocks=off` draws none), the outpost kit's
  buildings ([buildings](buildings.md), #126; their collision massing is Rapier's
  alone) and, beyond the shown chunks, the
  [far terrain](far-terrain.md) (#150; `?far=off` draws the ring alone). Each
  layer has one material, the native viewer's. Water casts no shadow, and
  shrubs and rocks cast into the two nearest sun cascades only. Each chunk's
  meshes and instances are retained `World` handles on both lanes.
- **Kits are required** (#194). Nothing stands in for a kit: until a layer's
  kits are read it draws nothing, and a kit the page asked for that could not
  be read is an error. The composition keeps each with the script that fetches
  it (`Composition::kit_errors`, `kitErrors` on both lanes' wasm), `readKits`
  resolves with them and the page shows them in a "Kits are missing" alert
  (`data-kit-failure`) over the world. The switches `?forest=off` and
  `?rocks=off` draw no trees or rocks, for comparisons without the layer.
- **Meadow** ([grass lab](grass-lab.md), #125, #156). The generation worker
  places each chunk's `greyhaven-meadow` kit patches and computes its grass
  field's cover (`worldgen-meadow` through `worldgen-wasm`'s `meadow_patches`
  and `meadow_grass`), and the snapshot carries both. The grass is
  render-engine's procedural grass field: each shown chunk's tile is added to
  the `World` (`ChunkScene::set_grass_field`), placed by render-engine's compute
  pass on WebGPU and by three-lighting's `GrassField` workers on WebGL 2. The
  page tints both lanes' ground under it (`GroundTint`). The kit draws its
  flowers through `worldgen_scene::meadow`, retained instances per tile and
  group. `?grassSource=kit` draws the kit's grass patches instead of the field,
  and so does a lane without `grassSupport`. The settings' quality also picks
  the field's view.
- **Kits** (#193, [ownership](ownership.md)). The wasm reads every kit through
  render-engine's kit reader (`worldgen-scene`'s `kits`): per release the lane
  fetches the files the wasm asks for (`kitNeeds`: the manifest, the
  descriptor, then exactly the files the layers draw), and the wasm draws each
  layer once all its kits are here and keeps them for a new device
  (`RenderLane.readKits`, `compositionProtocol.ts`'s `fetchKits`). The rock
  kits' collision meshes go to the page's Rapier colliders from the same read
  (`rockCollisions`). On WebGL 2 all of it runs in the composition worker
  (below), KTX2 maps transcoded to BC7 where the context has
  `EXT_texture_compression_bptc`, else RGBA8; on WebGPU it runs on the main
  thread, except the transcoding: two workers (`kitMaps.ts`, one on a machine of four cores or
  fewer; `?kitWorkers=0` for none) run `transcodeKitMap` of the same wasm and the page hands
  their maps over with `addKitMap` (render-engine#559). Every layer takes its maps from
  render-engine's reader (`Kit::texture_data`), so none is transcoded again; the terrain set's
  are RGBA8 (`GROUND_ENCODING`), the rest BC7 where the device samples it. `worldgen-scene`'s tests supply every map
  and fail when a layer opens a map file itself (`supplied_maps.rs`).
  `scripts/startup-bench.py` times the startup. On 2026-12-22 (RTX 3060 Ti shared with Blender,
  sixteen loads each, medians and ranges) the workers against `?kitWorkers=0` blocked the main
  thread for 0.96 s (0.87–1.01) against 2.08 (2.02–2.11), and the river route began after 3.68 s
  against 4.25. About 0.46 s of either is the route's own `acceptanceViews`. Downloading the files
  in the workers too was tried and left (branch `agent/kit-downloads`): the route began no sooner
  and the long tasks grew by 0.09 s. The world waits for its terrain, and the longest task left,
  about 0.3 s, is the forest going into the `World`. `scripts/time-tree-river.mjs` is the route as
  a time tree: start there before optimising the page (render-engine's `docs/time-tree.md`).
- **Light and view** (`src/render/sceneLighting.ts`, #128). The page asks
  `worldgen-wasm`'s `scene_light` for the settings' [outdoor light
  preset](outdoor-light.md) at its clock (`?hour=`, `?time=`) and gives both
  lanes the same values, the native viewer's: sun, atmosphere or overcast sky,
  metered EV100, the ring's edge fade and shadows to 200 m. Both lanes bind
  them through `worldgen_light::render`'s `Scene`. The view settings are one
  `ViewSettings` (`ChunkScene::view_settings`: the grass field's view, the
  breeze, the profile's water effects, the debanding), set on the WebGPU
  viewport and carried by the mirror's frame on WebGL 2; water reflections,
  SSAO, bloom and temporal anti-aliasing stay WebGPU's. Tone mapping is Tony
  McMapface, and the quality profile is `high`, resolved in Rust against each
  lane's capabilities (on WebGL 2 three-lighting's `webgl2Capabilities`).

### WebGL 2 through the mirrored `World` (#193 part 3)

`src/render/mirrorLane.ts` starts three's `WebGLRenderer` and a worker
(`composition.worker.ts`) running `MirroredWorld`. The page posts it every
composition call in order (`compositionProtocol.ts`), and once an animation
frame the camera: the worker updates the levels of detail and meadow patches
for it and answers with `World::mirror_frame`'s changes (one transferred
buffer). The page applies every answered frame in order (`WorldMirror.apply`),
sets `Lighting` to the frame (`WorldMirror.prepare`) and draws R3F's scene, the
mirror's root among it, with `Lighting.render`. One frame is in flight at a
time, so the composition trails the camera by a frame; the camera itself is the
page's. The kits' fetching, reading and transcoding, the chunks' meshes and the
mirror's batching all run in the worker; the main thread applies the changes.

- **Batching.** Instances batch by mesh, material, fade and shadow casting
  alone (`World::set_mirror_cell(INFINITY)`; `?mirrorCell=` takes metres): the
  mirror's 64 m cells drew 2.4 times the batches on the route
  (render-engine#560).
- **Holding.** The mirror holds a new batch until its programs have linked
  (compiled in the background, a few kinds a frame) and its geometry, instance
  buffers and textures are uploaded, within an upload budget of bytes a frame;
  a batch given a new material draws the old one until the new one is ready
  (`new WorldMirror({ renderer, uploadBudget })`, render-engine#558).
  `pipelinesPending` counts `mirror.pending` and the worker's calls not yet
  applied, and the river route's stills wait for 0. `?mirrorUpload=` takes the
  budget in MiB (`inf` for none); the default is `MIRROR_UPLOAD_MIB`, 2 MiB
  since the grass pages count against it
  ([acceptance](acceptance/mirror-upload-budget/README.md),
  [before](acceptance/mirror-hold-hex-ground/README.md)). Since
  render-engine#564, `prepare` also compiles and first uses every program and
  uploads the shown batches' instance edits within the budget, so
  `Lighting.render` neither compiles nor uploads the world. Since
  render-engine#570 the uploads ride on kept, hidden stand-ins with no sphere to
  compute. The flight's median frame spends 1.8–2.3 ms in `prepare`, down from
  5.0–5.5 ms, mostly on the uploads themselves
  ([acceptance](acceptance/render-engine-570/README.md)). Since
  render-engine#571 the grass field reuses its pages' buffers and uploads them
  in `prepare` within the budget, and dropped batches' objects are pooled.
  `Lighting.render` creates about 80 GL buffers over the flight, down from
  about 16 800. The median frame falls by 1.7 ms. The 50–110 ms stalls moved
  from `render` into `prepare`, which now sends up to 15 MiB in one frame, and
  are as many as before
  ([acceptance](acceptance/render-engine-571/README.md)). Since
  render-engine#575 the mirror links every material's programs, with both
  cross-fades, in `prepare` before its batches arrive (`WorldMirror.warm`
  links them at once), so no program links mid-flight where the context lacks
  `KHR_parallel_shader_compile` (headless Chromium on ANGLE/Vulkan), and a new
  grass page holds no more than the budget uploads in a frame. On the river
  route frames over 50 ms fell from 7–10 to 0–1 a flight, the worst frame from
  about 300 ms to 45–66 ms and the largest `prepare` upload from 9 to 2 MiB,
  for 0.1–0.4 s more startup (render-engine PR #576, two contaminated rounds a
  side). The route's
  `frames.csv` splits each frame into `applyMs`, `prepareMs` and `renderMs`.
- **Levels of detail.** The forests, rocks and buildings keep the medium
  profile's switch distances on WebGL 2 (`LOD_PROFILE`), as the lane did before.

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

Each run starts from an empty browser profile: a first visit, with nothing cached. `--profile
DIR` keeps each lane's profile in `DIR/<lane>` between runs, as a returning visitor's, with
Chromium's HTTP, code and Dawn pipeline caches. On 2026-12-13 the WebGPU lane started in 8.2–8.4 s
on a first visit and 7.6 s on a returning one (contaminated: Brave's GPU process ran). With
Dawn's pipelines cached, a returning visit starts only 0.6–0.8 s sooner, so most of the startup
is not pipeline compiles.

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
(0.2.130), so the workspace resolves that version. Both lanes fetch the
composition's wasm (5.0 MB, 2.1 MB gzipped, on 2026-12-13), WebGPU on the main
thread and WebGL 2 in its composition worker; three's Basis transcoder is no
longer bundled. three-lighting's tone-mapping LUTs are bundled as assets.
