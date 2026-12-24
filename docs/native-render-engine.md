# Native viewer through render-engine (#123)

The native viewer (`apps/wgpu-viewer`) draws its streamed world through
render-engine: one `World` per device, every chunk resource under handles,
render-engine's `Renderer` and `Viewport` doing the passes. The viewer's own
terrain pipeline (`renderer.rs`, `terrain.wgsl`) is gone. This is the native
half of #123; the browser draws through render-engine too ([browser](browser-render-engine.md)).

## Who owns what

render-engine owns the GPU resources, pipelines, materials, lighting,
culling and drawing. The viewer owns the window, surface and device, input,
the camera, the day clock and sky colour, the quality profile, the scene's
composition, the chunk lifecycle and the props' meshes.
`worldgen-runtime` still decides which chunks are desired, cached and
evicted. `worldgen-core` still owns every snapshot.

## Chunk lifecycle (`src/scene.rs`)

- **Accept.** When the runtime accepts a chunk, `ChunkScene::accept`
  uploads its terrain and its water surface as that
  chunk's own meshes. Terrain uses render-engine's compact vertices (16 bytes,
  on the viewer's 1/128 m quantum, so neighbouring chunks keep identical
  borders) and falls back to full vertices for a chunk too tall for the
  quantum's range. Workers build the payloads (`src/mesh.rs`). The main thread
  only hands them to the `World`.
- **Show.** A resident chunk is drawn through retained instances
  (`World::add_instance`). These exist while the chunk is the LOD shown for a
  desired chunk: the chunk itself, or another resident LOD of it while the
  new one generates. `ChunkScene::show` adds the instances of newly shown
  chunks and removes those of chunks no longer shown. A chunk that stays shown
  keeps its handles, so an unchanged frame edits nothing.
- **Evict.** When the runtime evicts a chunk, `ChunkScene::evict` removes its
  instances and meshes. Residency is the runtime's cache, as before.

Each layer has its own material: terrain (vertex colours), water and the far
terrain; the kits' layers bring one per kit material. Water uses render-engine's
`WaterMaterial` with its flow, waves, foam, caustics and, above the low
profile, local reflections. The mesh reaches the true waterline and carries the
flow plane as UVs, the local current and foam as vertex colour and the depth
as alpha ([river surfaces](river-surfaces.md), #124). The buildings standing where the overhang
arches stood are the outpost kit's modules, one instance per module primitive, with the kit's
socles on slopes ([buildings](buildings.md), #126); their collision massing is not drawn. The
trees and shrubs are the Greyhaven tree, pine and nature kits' models, by species, individual
and level of detail with dithered cross-fades and render-engine's foliage treatment
(`worldgen-scene`'s forest layer, `ChunkScene::update_forest` each frame;
[forests](forests.md), #155); `--no-forest` draws none. The rocks are the rock kits' pieces
([rocks](rocks.md)). Bushes and debris cast only into the two nearest sun cascades.

**Kits are required** (#194). The viewer reads every kit its layers draw from
`apps/web-three/public/kits` (`kits.rs`); one that is missing or cannot be read stops it before
the first frame, one line per kit naming its fetch script:

```text
error: kits: Rocks: river-stones: not fetched; fetch it with `bash apps/web-three/scripts/fetch-rock-kits.sh`
```

No cone, cylinder, sphere, icosahedron or plaster massing stands in for a kit any more.

The meadow ([grass lab](grass-lab.md), #125) is the kit's patches, placed on
the generation threads with the rest of a chunk's payload
(`worldgen-meadow`) and drawn by `worldgen-scene`'s meadow layer: one material per tint,
and per shown chunk the retained instances its tiles keep for the camera
(`ChunkScene::update_meadow`, each frame after `show`). `--grass
off|low|medium|high` picks the rung (by default the one named like
`--quality`), and `--meadow-kit DIR` the kit (by default the page's
`apps/web-three/public/kits/greyhaven-meadow`). The river route reports the
meadow's patches, edits, update and `prepare` milliseconds per frame.

By default the grass itself is render-engine's procedural grass field
(#142, [grass lab](grass-lab.md#the-grass-field-142-156)): each shown
chunk adds its grass tile (`ChunkScene::set_grass_field`, built on the
generation threads with the payload) and removes it when hidden or evicted, and
the kit draws only its flowers. `--grass-source kit` draws the kit's grass
instead. Both browser lanes draw the same field since #156. The river route reports the field's tiles and candidate blades per
frame and times its placement pass with the scene's geometry.

The interactive viewer, the river route and the valley's streamed LOD and
reference modes all draw through this scene. The valley's virtual-geometry
cut (`--cut`, `--cut-source`, `src/cut.rs`) keeps its own `World` of
cluster hierarchies.

### Materials and handles

`worldgen-scene`'s `chunks` keeps each chunk's mesh handles from acceptance to eviction, and its
retained instances while it is the LOD shown, for the viewer and both browser lanes alike. Each
layer keeps one material:

- terrain, water and the far terrain one each, except that a coarse level's terrain and each far
  part take their own over their object-space normal map (#158);
- the meadow one per tint;
- the forests one per kit material and model height;
- the rocks and buildings one per kit material.

The far terrain beyond the ring is one mesh `worldgen-core` builds (`FarTerrain`, #150); it never
feeds collision. Material and visual work changes a layer, not the chunk lifecycle. The valley's
virtual-geometry cut (`cut.rs`) is a render-engine path too, not a second native pipeline.

## Lighting (`world_scene`)

The ordinary world draws one of the [outdoor light presets](outdoor-light.md)
(#128, `--light daylight|golden-hour|overcast`, default daylight) at the day
clock (`--hour`, by default the preset's own): render-engine's atmosphere or an
overcast sky, the sun's shadows out to 200 m, a metered exposure and the ring's
edge fading into what lies beyond it, with SSAO and a restrained bloom on medium
and high. render-engine's quality profile (`--quality low|medium|high`, default
high) is applied to every frame and to the water's effects. Beyond the ring, the
[far terrain](far-terrain.md) (#150) continues the ground to 10.24 km; `--no-far` draws
the ring alone with its own edge fade. `--no-atmosphere`
draws a device's fallback without render-engine's sky, for evidence. The valley benchmark keeps its
plain scene (one sun, no shadows or fog), so its image comparisons can still
find holes.

## River route

`--route OUT --river [--capture]` flies the ordinary world along its river
(seed `green hills`, `src/river.rs`). The river's centre line runs along
world z. The route is 30 s at 60 frames, a pure function of the seed. It runs
low over the water for 6 s, fast downstream across ten chunk rows until 20 s,
then rises to look back down on the valley. Stills: `low` (frame 180),
`downstream` (720), `rise` (1440) and `overview` (1740). Timed and capture
runs work as on the [valley route](valley-route.md). The report adds the
process's device memory from `nvidia-smi` and render-engine's work counters.
After the flight the route settles at the five
[scene acceptance](scene-acceptance.md) views (`water`, `grass`, `rock`,
`house`, `landscape`, #129), times 120 frames at each and, in a capture run,
writes each as a still. The report's `acceptance` section holds their poses,
GPU and CPU times, draws, instances and triangles, and the grass field's
blades at each view's last frame with the share each list kept
(`grassBlades`, render-engine's `GrassCounts`, #172).

### Studio LOD flights

Pass a [Studio kit](../README.md#inspect-a-procgen-studio-bake) with its optimized
levels and a model key. The 30-second flight uses the live preview, ordinary
world, streaming, lighting and selected quality. It pulls back from the
model, crosses its eligible switches, then returns. The camera climbs so
the ground at the focus stays inside the streamed ring. A single-level key
cannot exercise a transition and is rejected.

```sh
cargo build --release -p worldgen-wgpu-viewer
viewer=target/release/worldgen-wgpu-viewer
heavy --gpu bash ../render-engine/scripts/gpu-timing.sh run -- "$viewer" \
  --route artifacts/flight --river --studio "$run/lods" --focus rock-field \
  --quality high --size 1920x1080
heavy --gpu "$viewer" --route artifacts/film --river --studio "$run/lods" \
  --focus rock-field --quality high --size 1920x1080 --no-forest --capture
```

Check `report.json` for `source: studioFlight`. The `studio` section counts
frames drawing two levels of the focus, reports CPU and GPU times on those
frames, and counts frames where either exceeded 1/60 s. Check GPU sample
counts before drawing conclusions. CPU and GPU work can overlap. These are
headless measurements, excluding presentation. The usual river acceptance
views are omitted. Use the ordinary river flight for like-for-like comparisons.
Capture writes `route.mp4` at 30 fps and waits for streaming, so time a
separate run. Hiding forests makes the inspection meshes easier to see.
The source kit sits alongside its assembled field over existing ground.

To isolate changes in rendered pixels, use the same kit in the following
test. It holds camera and light still and advances the LOD selection eye
through all 16 steps of each switch. The largest step must change less
than a quarter of the summed absolute channel difference of a direct cut.
This catches a sudden swap. It cannot certify perceptual quality for every
camera speed, material or display.

```sh
cargo test -p worldgen-wgpu-viewer --no-run
WORLDGEN_STUDIO_LODS="$run/lods" WORLDGEN_FOCUS=rock-field \
  heavy --gpu cargo test -p worldgen-wgpu-viewer rendered_lod_steps -- --ignored --nocapture
```

**Same-seed check.** The report's `sameSeed` regenerates every chunk the
world's runtime plans along the route: 426 chunks, of which 85 are
near-field collision chunks. It hashes every snapshot channel, and
separately every collision input: the heightfield's lattice and
triangulation and the overhang trimesh. It does not depend on the renderer or
on streaming timing.

## Anti-aliasing (#172)

The ordinary world draws under render-engine's temporal anti-aliasing
(render-engine#356, Bevy's, `TemporalAntiAliasing::DEFAULT`) with a
single-sampled main pass instead of 4× MSAA, on every quality profile
([outdoor light](outdoor-light.md)). `--aa msaa` keeps 4× MSAA. Every
instance the viewer draws is retained and stands still, so
`Instance::previous_world_from_local` is `None` throughout; the wind and the
grass carry their own motion. The route starts the history over at each view.

Timed on 2026-12-09 under the GPU lease with no other compute apps: main
(`b6527e6`, 4× MSAA), this update with `--aa msaa` and with TAA, alternated
over three rounds; the fastest of each, GPU ms, RTX 3060 Ti at 1920 × 1080,
quality high. Each view varied by at most 0.12 ms between rounds.

| View | main | `--aa msaa` | TAA | TAA resolve |
| --- | ---: | ---: | ---: | ---: |
| water | 5.70 | 5.87 | 5.72 | 0.23 |
| grass | 6.18 | 6.32 | 5.96 | 0.25 |
| rock | 8.03 | 8.15 | 8.01 | 0.26 |
| house | 7.28 | 7.40 | 7.43 | 0.23 |
| landscape | 7.67 | 7.80 | 7.76 | 0.24 |
| owner's view | 7.51 | 7.60 | 7.62 | 0.24 |
| flight (median) | 5.62 | 5.73 | 5.55 | |

TAA costs what 4× MSAA did or less (−0.36 to +0.03 ms): its resolve is paid
for by the samples it drops. Against main, the update with MSAA costs 0.09 to
0.17 ms more per view, mostly in the lit pass, where the forests' crown volume
shades (render-engine#342, [forests](forests.md)).

**Startup.** TAA's single-sampled, motion-writing pipelines take longer to
compile. The route's warm-up compiled 36 pipelines on main, 37 with
`--aa msaa` (the crown volume's) and 39 with TAA, in 2.0, 4.7 and 8.1 s (the
fastest of three rounds; other work on the CPU made the others up to three
times slower). The frames after it are unaffected.

![The owner's view and the river route natively, main (left) and after (right)](images/render-engine-678b4a8-native.jpg)

![Under 4× MSAA (left) and TAA (right): the owner's view natively and on WebGPU](images/render-engine-678b4a8-taa.jpg)

## Pipeline cache (render-engine #391)

The window keeps its compiled pipelines between launches: a Vulkan pipeline cache keyed by
adapter, driver and wgpu version under `$XDG_CACHE_HOME/worldgen/` (else `~/.cache/worldgen/`),
stored once the warm-up's background compiles are done and again on exit. A second launch builds
its pipelines from it. `--no-pipeline-cache` compiles every one as on a first launch. The NVIDIA
driver's own disk cache does not do this on the development machine: it is shared and full.

The route compiles everything by default, so its warm-up stays comparable between runs;
`--pipeline-cache FILE` reads the file before the warm-up if it exists and writes it after, and
the report's `warmUp` says which (`none`, `empty`, `read`). The river route's 58 pipelines warmed
up in 4.3–5.8 s without a cache and 0.15–0.17 s from it (2.7 MB), with the same frames.

## Evidence

The route ran once on the old pipeline (the parent of the change) and once
on render-engine. Each run was a timed run and a capture run, at
1920 × 1080 on an RTX 3060 Ti (Vulkan, NVIDIA 595.99.02) with 4 generation
threads, on 2026-12-07. Frame times are from the timed runs. The old pipeline
drew terrain only. render-engine draws every layer, with shadows, so the two
columns do different work.

| | Old pipeline (terrain only) | render-engine (every layer) |
| --- | --- | --- |
| Shown per frame (median) | 18 terrain chunks after culling | 49 chunks: terrain, overhangs, water, ~960 trees, ~250 shrubs, ~520 rocks; ~710 visible instances |
| Main-view triangles (median / p95) | 12 288 / 17 024 | 34 062 / 42 590, plus 115 836 / 142 276 in shadow views |
| Draws (median) | 18, one per chunk | 29 |
| CPU ms per frame (median / p95) | 0.14 / 0.28 | 1.23 / 4.12 |
| GPU ms per frame (median / p95) | 0.28 / 0.33 | 3.23 / 6.18; geometry passes (shadows, lit, water) 2.81 / 5.22 |
| Upload ms per chunk (median / p95 / max) | 0.013 / 0.045 / 0.22 | 0.052 / 0.162 / 7.2 |
| Uploaded per chunk (mean) | 11.2 kB | 10.7 kB |
| Resident mesh bytes (peak) | 1.46 MB | 1.56 MB |
| Process device memory (peak, nvidia-smi) | 200 MiB | 462 MiB |
| RSS high water | 305 MiB | 333 MiB |
| Snapshot digest | `d72060774d305254` | `d72060774d305254` |
| Collision digest (85 chunks, 87 040 heightfield cells, 612 overhang triangles) | `496b3bed3e071f87` | `496b3bed3e071f87` |

- **Against 1080p at 60 Hz.** At p95, render-engine takes 6.2 ms of the
  16.7 ms frame on the GPU and 4.1 ms on the CPU. Most of the GPU time (2.8
  of 3.2 ms at the median) goes to the passes that draw geometry: the sun's
  shadow cascades, the lit pass and the water.
- **Device memory.** The extra 262 MiB is mostly render-engine's own
  targets: 4× MSAA HDR colour and depth, the 2048² shadow cascades, the
  water's scene-colour copy (16.6 MB) and the tone-mapping targets. wgpu does
  not itemise them. Chunk meshes stay
  around 1.5 MB, because compact terrain and 16-bit indices offset the new
  water, overhang and scenery meshes.
- **Same seed.** Both captures give the same snapshot and collision
  digests. The renderer change leaves generation and collision topology
  unchanged.
- **Not comparable.** Generation and request-to-resident latency rose:
  generation went from 1.2 to 3.0 ms per chunk (median), request-to-resident
  from 17 to 56 ms. Frames missing a chunk went from 27 to 73. The workers now
  do less than before (no compaction). The agents' CPU slice was throttled by
  the thermal guard while other agents built, and render-engine's main
  thread and driver threads add load. This was not separated out.

![River route, old pipeline (left) and render-engine (right): downstream and rise](images/river-route-old-vs-render-engine.jpg)

The captures (reports, `frames.csv`, stills, every 30th frame and the MP4s)
are kept outside the repository.
