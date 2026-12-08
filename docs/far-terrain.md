# Far terrain (#150)

The streamed world is a ring of 7 × 7 chunks of 64 m, about 288 m from the
camera. Beyond it, the native viewer and both browser lanes draw **simplified
far terrain** out to 10.24 km: the same world's ground as one coarse mesh,
without scenery, water surfaces or collision. On clear days (the
[outdoor light](outdoor-light.md) presets) hills and valleys now continue to
the horizon. Before, the ring's edge faded into the atmosphere's flat planet
ground. Owner decision 2026-12-08.

## How it is built

`worldgen_core::FarTerrain` samples the world's `TerrainSurface` on a geometry
clipmap. `worldgen_runtime::FAR_RING` lays it out as six nested squares around
the centre chunk. Their steps are 32, 64, 128, 256, 512 and 1 024 m. The
finest square reaches at least 320 m from the centre chunk's centre, which is
past the ring's corners. The coarsest reaches 10.24 km
(`worldgen_runtime::WORLD_HORIZON`). The mesh has about 4 600 triangles and
2 450 vertices.

- **No seam.** The finest level leaves a hole exactly where chunks are shown
  and fills every other cell. A chunk that is still being generated therefore
  shows coarse ground instead of a gap. Where a cell meets a shown chunk, its
  edge carries that chunk's own edge vertices at the chunk's resolution. They
  are sampled as `generate_chunk` samples them: the same heights, normals and
  colours, bit for bit (`far::tests`). Natively, the grass field's ground tint
  (#142) is copied onto those vertices from the chunk as drawn. Between levels,
  a coarse cell's edge carries the finer level's midpoints. A cell with such
  edges is a fan around its centre.
- **World-aligned.** Every level's vertices lie on multiples of its step in
  world space. Each level's square snaps to the next level's step. A moving
  camera never makes vertices swim. Now and then a band of cells changes level,
  as in any clipmap.
- **Coarse look.** The far terrain's normals are its own faces' normals. Its
  colour is the chunks' terrain colour (height, slope and biome) at the coarse
  slope. Lakes and rivers are a flat water tint at their level
  (`FAR_WATER_COLOR`). It casts no shadows; it lies beyond the sun's 200 m
  shadow distance. Each lane draws it with one material of its own (the `far`
  layer).
- **Deterministic.** The mesh is a pure function of the seed, the layout, the
  centre chunk and the shown chunks. A cache keeps the last build's samples,
  so a new build samples only the new strips. A move of one chunk samples about
  220 to 380 points. Results never depend on the cache.
- **When it is rebuilt.** It is rebuilt when the shown chunks change: their
  addresses, their resolutions or the centre. Natively, a thread of its own
  builds it, and the main thread only uploads the mesh. Route captures wait for
  the build, so stills are deterministic. In the browser, the generation worker
  builds it ahead of the next chunk (`FarTerrainBuilder`). A newer request
  replaces an older one that has not started.
- **The light.** The edge fade now covers the last 45 % of 10.24 km, not of the
  ring. Under the atmosphere, its aerial perspective hazes the distance. The
  browser's camera far plane is 16 km.

Collision, generation and the physics probe are unchanged. The route's
same-seed digests stay `2b7cfe147375b82b` (snapshots) and `e4e6cc76bacd6833`
(collision), the same with and without the far terrain.

`--no-far` natively and `?far=off` in the browser draw the ring alone with the
old edge fade. That is main's drawing, and the before images below use it.

## Evidence

The [scene acceptance route](scene-acceptance.md) ran natively and in both
browser lanes. It used seed `green hills` at 1920 × 1080, quality high and
daylight, on an RTX 3060 Ti (NVIDIA 595.112.07) with Chromium 159. It ran once
with the far terrain ([`acceptance/far-terrain/`](acceptance/far-terrain/)) and
once without it ([`acceptance/far-terrain-before/`](acceptance/far-terrain-before/)),
one build, back to back. Other agents shared the machine.

Before: the flight's stills `low`, `downstream`, `rise` and `overview`, with
rows native, WebGPU and WebGL 2.

![Flight stills without the far terrain](acceptance/far-terrain-before/flight.jpg)

After:

![Flight stills with the far terrain](acceptance/far-terrain/flight.jpg)

GPU milliseconds at the high stills and views (median of 120 frames). WebGL 2
reports the wall time of 120 frames with a 1-pixel read-back:

| | rise | overview | landscape | water | house |
| --- | --- | --- | --- | --- | --- |
| WebGPU, before | 2.46 | 2.29 | 4.54 | 6.26 | 4.12 |
| WebGPU, after | 2.58 | 2.45 | 4.67 | 6.27 | 4.14 |
| WebGL 2, before (wall) | 3.7 | 2.9 | 9.6 | 6.7 | 10.0 |
| WebGL 2, after (wall) | 3.7 | 3.7 | 6.4 | 7.8 | 6.0 |
| Native, before | | | 4.19 | 4.17 | 4.16 |
| Native, after | | | 4.20 | 4.17 | 4.19 |

The native route times its views, not the flight's stills. Its whole flight
took 5.47 ms of GPU time per frame before (median) and 5.23 ms after, with a
p95 of 6.35 and 6.24 ms.

- **GPU.** The far terrain costs about 0.1 to 0.16 ms on WebGPU at the high
  stills and nothing measurable at eye level natively. It adds one draw and
  4 600 triangles.
- **CPU.** Natively, the route built it 101 times. A build took 2.1 ms on its
  own thread on average (at most 5.8 ms; the first, which samples every vertex,
  5.0 ms). The main thread's upload took 0.5 ms on average (at most 7.7 ms). In
  the browser worker a build took 1.5 ms (median; p95 3.6 ms), about 68 per
  route. Handing it to the lane took 4.3 ms on the main thread on WebGPU
  (median; p95 13 ms, the copy into wasm and the mesh upload) and 0.1 ms on
  WebGL 2.
- **Memory.** One mesh of 212 KB natively. Process VRAM stayed at 464 MiB and
  RSS grew by 0.9 MiB.
- **Startup.** 2.08 s on WebGPU (before: 1.93 s) and 2.20 s on WebGL 2 (before:
  2.18 s), from navigation to the first route frame. The route also waits for
  the far terrain.
- **Between runs.** WebGL 2's wall times move by 1 to 4 ms between runs on the
  shared machine, in both directions. One WebGPU run had a single 650 ms frame
  at frame 17, which two other runs with the far terrain did not repeat. The run
  without it had a 618 ms frame of its own.

## Limits

- No scenery beyond the ring: forests are only their biome's darker tint, and
  the ring's trees end at its edge.
- Rivers and lakes are a flat tint at their level, sampled at the level's step.
  At the coarse levels, a narrow river shows as patches.
- The far terrain does not curve with the Earth. At 10 km that would be 8 m.
