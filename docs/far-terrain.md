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
- **Woods (#152).** Trees gather in woods and copses about 200 m across: a slow
  noise of the ecology seed shared with near trees and understory. The woods cover as much of the land as
  `generate_instances` grows trees on in each biome: most of a forest, about
  four in ten parts of the plains, a few copses in drylands. Under a wood the
  ground is raised by the canopy's mean height (about 4.7 m in forests, 3.7 m
  elsewhere) and tinted towards the crowns' colour (`CANOPY_COLOR`), so wooded
  hills read as wooded to the horizon. The far canopy leaves the shoreline clear. Close up,
  alders and shrubs occupy the dry bank. It costs no triangle and no draw. Instanced impostor cards
  would cost thousands of instances on screen for a silhouette the 32 m to
  1 km lattice already approximates. The woods are a field, not a per-vertex
  value, so every level draws the same woods.
- **Deterministic.** The mesh is a pure function of the seed, the layout, the
  centre chunk and the shown chunks. A cache keeps the last build's samples,
  so a new build samples only the new strips. A move of one chunk samples about
  220 to 380 points. Results never depend on the cache.
- **When it is rebuilt.** It is rebuilt when `FarKey` changes: the centre, the
  shown chunks' addresses and the resolutions of the chunks that border it. An
  inner chunk changing its level of detail changes nothing (#152). Natively, a
  thread of its own builds it, and the main thread only uploads it. Route
  captures wait for the build, so stills are deterministic. In the browser,
  the first generation worker builds it once the chunks it holds are done
  (`FarTerrainBuilder`). A newer request replaces an older one that has not
  started.
- **Uploaded in parts (#152).** The mesh comes in nine parts: the finest level
  in four quadrants around the centre chunk, then each coarser level. Each
  part has a hash, and a lane uploads only the parts whose hash changed. A
  chunk arriving changes one or two quadrants. Each part is a compact mesh
  (16 bytes a vertex, render-engine #165) on the finest power-of-two grid its
  extent allows. The quadrants take 1/128 m, the chunks' own grid, so the
  seam stays exact.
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

- No scenery beyond the ring: woods are a raised, darker canopy without
  silhouettes of single trees (#152), and the ring's trees end at its edge.
- Rivers and lakes are a flat tint at their level, sampled at the level's step.
  At the coarse levels, a narrow river shows as patches.
- The far terrain does not curve with the Earth. At 10 km that would be 8 m.

## Woods and the hand-off (#152)

The route ran again natively and in both lanes with the woods and the parted
upload ([`acceptance/far-forest/`](acceptance/far-forest/)). The before is
[`acceptance/far-terrain/`](acceptance/far-terrain/) (#150). Same seed,
settings and machine as above.

![Native overview and rise: #150 (left), with woods (right)](acceptance/far-forest/woods.jpg)

![Flight stills with woods: native, WebGPU, WebGL 2](acceptance/far-forest/flight.jpg)

Main-thread milliseconds to hand a build to the lane, per build:

| | median | p95 | max |
| --- | --- | --- | --- |
| WebGPU, #150 (one mesh, 64-byte vertices) | 4.3 | 13 | 16.7 |
| WebGPU, #152 (changed parts, compact) | 0.3 | 1.1 | 3.4 |
| WebGL 2, #150 | 0.1 | 0.2 | 0.3 |
| WebGL 2, #152 | 0.2 | 0.4 | 1.1 |
| Native, #150 (mean / max) | 0.5 | | 7.7 |
| Native, #152 (mean / max) | 0.4 | | 4.4 |

- **Fewer bytes.** A build hands over six of the nine parts on average
  (416 parts in 69 builds on WebGPU). Natively, 98 builds uploaded 2.4 MB in
  all, 25 KB a build, against 212 KB a build before. The hand-off's time
  followed those bytes: converting the arrays took 1.3 ms over the whole
  route.
- **GPU.** The woods add no triangle or draw. On WebGPU the high stills take
  what they took with #150: rise 2.57 ms (before 2.58), overview 2.45 ms
  (2.45), landscape 4.63 ms (4.67).
- **Builds.** A build takes 2.4 ms in the browser worker (median, p95 5.8 ms)
  and 3.3 ms on the native far thread on average. The woods' noise adds a
  little to every new sample. No build skipped as unchanged on this route.
  The `FarKey` skip guards against inner chunks' level-of-detail changes,
  which the route does not make.
- **Native GPU not comparable this time.** The native timed runs overlapped a
  load average of 15 to 22 from other agents. A `--no-far` run at the same
  moment took 7.9 to 10 ms at the views, against 4.2 ms in the quiet run
  above. These native GPU numbers measure the load, not the change.
- **Same seed.** Snapshot and collision digests are unchanged
  (`2b7cfe147375b82b`, `e4e6cc76bacd6833`).

## Normal maps (#158)

The coarse rings (16 and 8 vertices a chunk side) and the far terrain lose the
shading of the heights the finest ring draws: ridges and gullies flatten with
distance. Each now draws over an **object-space normal map** baked from the
heights, as geometry clipmaps shade their coarse levels (Losasso and Hoppe
2004, §5.2; [techniques](techniques.md)). Terrain is never rotated, so the map
holds world (Y-up) normals, which render-engine's layered ground builds on
(render-engine#609).

- **Chunks.** `TerrainSurface::generate_chunk_mapped` bakes the drawn ground
  (levelled under the ways) at 1 m, 65 × 65 texels over a 64 m chunk, its
  texel centres on whole metres, so neighbours share their border texels.
  `StreamingProfile::normal_texel` asks for it for every band coarser than the
  finest; the native generation threads and the page's generation worker
  (`worldgen-wasm`) alike. `worldgen-scene` draws such a chunk with its own
  material (the textured ground's over the map) while the terrain kit is here.
- **Far parts.** `FarTerrain::with_normal_maps` bakes each part over its
  extent at `FAR_NORMAL_TEXELS_PER_STEP` (2) texels a step of its level, and
  keeps a part's map while its extent stays. A mapped part draws in full
  vertices, since compact ones carry no UVs.
- **Lanes.** One path: the maps cross to the page with their frame
  (`NormalMap::frame`) beside the chunk's and the far part's arrays, and
  `worldgen-scene` draws them on WebGPU and, mirrored, through three-lighting
  (`normalMapSpace: 'object'`).

**Evidence** (RTX 3060 Ti, native river route capture at 1280 × 720,
`--grass off`, against a `--finest` capture that streams every chunk at the
finest band; contaminated: a browser, Blender and desktop apps held the GPU):

| | before | after |
| --- | --- | --- |
| Mean 8-bit error, 60 route frames | 0.488 (max 1.84) | 0.412 (max 1.30) |
| Overview / rise still | 1.25 / 1.06 | 0.93 / 0.88 |
| Pixels off the reference, total over the frames | 115.5 % | 109.6 % |
| Peak resident upload | 4.43 MB | 6.41 MB |

A coarse chunk's map is 22 KB with its mips; baking it takes 5.4 ms on a
generation thread (a 16-band chunk 9.6 ms instead of 4.2 ms, an 8-band one
8.3 ms instead of 2.9 ms, release build). The far maps are 53 KB in all; a
rebuilt far terrain takes about 17 ms instead of 2 ms natively, most of it
baking the maps of the levels whose square moved. The rest of the error is
the coarse rings' silhouettes, which a normal map cannot restore.
