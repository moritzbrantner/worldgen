# Grass Lab (#78, #125)

A dense, terrain-following meadow of asset-tooling's `greyhaven-meadow` kit,
drawn through render-engine in the native viewer and in both browser lanes.
Generation is untouched: the meadow is a renderer-owned visual expansion of the
streamed chunk snapshots. It reads only the drawn surface and the ecological
fields `worldgen-core` already emits, has no colliders and never feeds back into
generation, collision or the runtime.

Grass Lab first drew blades with a three.js node-material shader (#78). That
shader had no render-engine counterpart, so the meadow was not drawn from #123
until #125 brought it back on render-engine. Its rules (stable cells, nested
density, coverage, fields) carried over; its wind and per-blade dissolve did
not (below). The shader's measurements are in this file's history.

![River route with grass high: native, WebGPU and WebGL 2 (columns); downstream before and after, and the low still after (rows)](images/meadow-river-route.jpg)

## The kit

`apps/web-three/scripts/fetch-meadow-kit.sh` fetches the kit's rolling release
(checked against its sha256) into `apps/web-three/public/kits/greyhaven-meadow`.
The page serves it from there and the native viewer reads the same directory.
Without it nothing else changes and no grass is drawn. The Pages build fetches
it before building.

The kit has eight pieces: short, tall, clump and dry grass, and yellow, white,
red and mixed flowers. Each is a patch of alpha-masked cards about 0.4–1.2 m²
across, in full detail (116–228 triangles) and `lod1` (24–74), over one Basis
Universal atlas. Grass is greyscale in the atlas and takes its colour from
`COLOR_0`, so a material colour tints it. Natively the atlas is transcoded by
the `basisu` crate, as the MMORPG's native client does; in the page by three's
`KTX2Loader`, to RGBA8 for both lanes.

## Placement (`crates/worldgen-meadow`)

One implementation for every consumer. The native viewer places on its
generation threads, and the page's generation worker through `worldgen-wasm`
(`meadow_patches`), so the snapshot carries its patches (`ChunkSnapshot.meadow`).
A chunk takes 1.4 ms (64 m, about 5 500 patches, release build).

- **Stable identities.** Candidates sit on a world-space grid of 0.7 m cells
  (about two per m²). A cell's jitter, rank, yaw, scale and species are hashed
  from its global integer index with Grass Lab's `cellHash`, bit for bit. A
  patch is the same whatever chunk LOD or build order produced it, and every
  cell belongs to exactly one chunk. Chunks coarser than 4 m between lattice
  vertices carry no meadow: they lie beyond every rung's reach.
- **Coverage.** The biome (plains full, forest floor 0.55, tundra 0.45,
  drylands 0.3, alpine 0.12), scaled by moisture, zero under water and thinning
  above about 35° of slope. It is interpolated across each lattice cell and
  modulated by a slow world-space noise (9 m), so the meadow grows in coherent
  stands with gaps between them.
- **Nested density.** A candidate exists where its rank is below its coverage,
  and its local rank is `rank / coverage`. A rung and a distance keep the
  patches below their fraction, so thinner fields and lower rungs are subsets
  of denser ones, never different patches.
- **Species and tint.** Cells with a corner under water are banks: tall grass,
  with some clumps. Cells mostly under water get nothing. Elsewhere the biome
  weighs short, tall, clump and dry grass (dry in the drylands and tundra,
  clumps in forests and on alpine ground). Flowers bloom in their own slow
  noise, so they gather in drifts in the plains (and sparsely in forests and on
  alpine ground). Each biome has a tint (plains as authored, a darker forest
  floor, bleached drylands, cool alpine and tundra).
- **Terrain-following.** A patch's root is the drawn mesh's height: the chunk's
  own lattice split along the same `b`–`c` diagonal as its triangles. Its model
  matrix shears it onto that triangle's plane (slopes clamped to 0.75), so the
  cards stay upright and their feet stay on the ground.

The tests (`crates/worldgen-meadow/src/tests.rs`) check the hashes against the
TypeScript ones, determinism and LOD independence, roots on the drawn triangles
and inside the chunk, water and slope clearing, banks, biomes, tiles and rank
order, the fields, and the model matrix. `apps/web-three/tests/meadow.test.ts`
checks the page's mirror of the fields, tiles and matrices against the same
values.

## Drawing

Patches are sorted into world-aligned tiles of 16 m, and per tile into groups of
one species and tint, by rank. From the camera's distance to its box, a tile
keeps the prefix of each group below the rung's fraction, and draws the full
detail meshes nearer than the rung's detail distance and `lod1` beyond. The
fraction follows Grass Lab's fields: all of the rung's density to 35 % of its
reach, 45 % to 70 %, 18 % to the reach, then none, with smooth transitions.
Moving only adds or removes patches at the end of a prefix, in a fixed order,
or swaps a tile's meshes. A tile whose view did not change edits nothing.

- **render-engine, native and WebGPU** (`worldgen_meadow::render`, used by
  `apps/wgpu-viewer/src/scene.rs` and `apps/web-render/src/scene.rs`). The
  kit's meshes are uploaded once, with one material per tint over the atlas.
  Each shown chunk keeps its patches as retained instances, per tile and group.
- **WebGL 2** (`apps/web-three/src/render/webgl2Lane.ts`). Each tile and group
  is one `InstancedMesh` holding every patch's matrix, whose `count` is the
  prefix and whose geometry is the full or `lod1` piece. It is in the scene only
  while it shows patches.

The kit's cards carry upward normals, for soft, sky-lit grass. A double-sided
material would flip them on back faces (render-engine, like Bevy, mirrors the
normal of a back face) and light half the cards from below, near black. So both
lanes draw single-sided materials over two-sided geometry: every triangle again
with the opposite winding, sharing its vertices.

## Quality ladder

asset-tooling #960's tiers. The native viewer's rung follows `--quality` unless
`--grass off|low|medium|high` says otherwise. The page's is the Grass quality
setting (default high), pinned by `?grass=off|low|medium|high`. Grass Lab's
former preset names still work (`performance` low, `baseline` medium, `quality`
high).

| Rung | Target | Density | Reach | Full detail to | Grass shadows |
| --- | --- | ---: | ---: | ---: | --- |
| low | Radeon 680M, 720p/30 | 35 % | 28 m | 12 m | none |
| medium | GTX 1660, 1080p/60 | 60 % | 42 m | 22 m | none |
| high | RTX 3060 Ti, 1080p/60 | 100 % | 60 m (the kit's own limit) | 36 m | nearest sun cascade |

## Measurements

The river route (`green hills`, 1920 × 1080) on the RTX 3060 Ti, once per rung
and lane, 2026-12-07, on a machine shared with other agents' builds under a
thermal guard. Native: `--route OUT --river --grass RUNG` (timed, 1 800 frames).
Browser: `apps/web-three/scripts/river-route.py --grass RUNG` in Chromium 159.
Both lanes and the native viewer show the same patches at every still: 2 591
(`low`), 3 829 (`downstream`), 739 (`rise`) and none (`overview`, 100 m up) at
high.

Native, per route frame (median / p95):

| Rung | Patches shown | Main triangles | Shadow triangles | Draws | Meadow update (ms) | `prepare` (ms) | CPU (ms) | GPU (ms) |
| --- | --- | ---: | ---: | ---: | --- | --- | --- | --- |
| off | 0 | 34 240 | 116 320 | 29 | — | 0.33 / 0.50 | 0.75 / 1.20 | 3.32 / 7.00 |
| low | 320 / 631 | 42 484 | 116 320 | 37 | 0.07 / 0.13 | 0.41 / 0.71 | 0.96 / 1.53 | 3.10 / 3.82 |
| medium | 1 096 / 1 895 | 76 580 | 116 320 | 41 | 0.07 / 0.13 | 0.44 / 0.85 | 0.90 / 1.59 | 3.13 / 5.74 |
| high | 3 623 / 5 546 | 208 312 | 149 544 | 45 | 0.11 / 0.19 | 0.85 / 1.59 | 1.51 / 2.57 | 3.09 / 6.00 |

WebGPU (render-engine) GPU time at the stills, median of 120 frames from
timestamps, and the lane's CPU per route frame:

| Rung | `low` | `downstream` | `rise` | `overview` | Lane CPU p50 / p95 (ms) | Triangles p50 (main / shadow) |
| --- | --- | --- | --- | --- | --- | --- |
| off | 0.75 | 0.78 | 0.69 | 0.62 | 0.4 / 1.9 | 41 024 / 143 620 |
| low | 0.81 | 0.84 | 0.69 | 0.62 | 0.6 / 2.1 | 51 988 / 143 624 |
| medium | 0.89 | 1.00 | 0.70 | 0.62 | 0.5 / 2.1 | 94 098 / 143 660 |
| high | 1.12 | 1.43 | 0.70 | 0.62 | 0.8 / 3.5 | 253 234 / 223 460 |

WebGL 2 (three-lighting) wall time at the stills (each frame waited for by a
one-pixel read-back, CPU and GPU in series), and `Lighting.render` per route
frame:

| Rung | `low` | `downstream` | `rise` | `overview` | Render CPU p50 / p95 (ms) | Draws p50 |
| --- | --- | --- | --- | --- | --- | ---: |
| off | 2.0 | 2.2 | 2.1 | 2.0 | 1.4 / 11.2 | 309 |
| low | 2.6 | 3.2 | 3.2 | 2.9 | 1.0 / 4.0 | 327 |
| medium | 2.3 | 2.6 | 2.2 | 2.1 | 1.1 / 7.0 | 356 |
| high | 2.8 | 3.2 | 2.3 | 2.0 | 2.1 / 7.4 | 439 |

- **GPU.** On WebGPU the meadow costs 0.06–0.1 ms at low, 0.1–0.2 ms at medium
  and 0.37–0.65 ms at high at the busiest stills, with shadows into the nearest
  cascade. Natively the per-frame GPU medians stay within the noise of the
  shared GPU (3.1–3.3 ms at every rung); the fixed-pose browser numbers are the
  cleaner measure. Every rung leaves most of a 60 Hz frame free on this GPU.
- **CPU.** Natively the meadow update takes 0.07–0.11 ms a frame and
  render-engine's `prepare` grows by 0.1 ms at low and medium and 0.5 ms at high
  (about 3 600 retained instances). Instance edits are 9 / 25 / 71 a frame at
  the median.
- **WebGL 2** has the same counts with one draw per visible tile and group; its
  wall times move within the run-to-run spread (low measured above medium).
- **Low- and mid-tier GPUs were not measured.** The rungs are sized from these
  counts: low draws about a tenth of high's patches, no grass shadows and
  `lod1` beyond 12 m.
- **Memory.** The kit is 160 kB of mesh data (1 852 triangles over all pieces
  and LODs, twice the indices once two-sided) and a 1024² atlas with mips
  (5.6 MB as RGBA8) per world. A placed patch takes 36 bytes on the CPU, about
  200 kB for a 64 m chunk of plains.

The reports, `frames.csv` files, all stills and the before/after sheets per lane
are kept outside the repository.

## render-engine capability gaps

Measured against what the issue asked for; none blocks the meadow, and none was
built here:

- **Wind.** render-engine has no vertex animation for static meshes (only
  skinning). Wind needs a per-material vertex displacement (a sway from world
  position, time and a height weight, such as the kit's vertex colour), on the
  lit, prepass and shadow passes, mirrored in three-lighting.
- **Per-instance fade.** Patches appear and leave whole at the end of a
  prefix. A dissolve needs a per-instance fade value (or a distance-dithered
  alpha mask) in the instance data, as Grass Lab's shader had.
- **Per-instance tint.** render-engine instances carry only a matrix, so tints
  are materials (five) and each tint is its own draw. three-lighting already
  has `instanceColor`; render-engine would need a per-instance colour too.
- **Double-sided foliage.** Double-sided materials flip normals on back faces,
  so foliage with upward normals needs two-sided geometry. A "keep normals"
  double-sided mode would halve the meadow's indices.
- **Alpha to coverage.** Not offered; the cards use the alpha mask, which
  aliases at distance under 4× MSAA.

## Left open

- Reeds: the kit has no reed piece, so banks grow its tall grass.
- Exclusion masks for roads and buildings: the seed world has neither. The
  imported profile's scatter (`docs/scatter.md`) has a grass coverage mask that
  this meadow does not read yet.
- Tuning the look against the terrain palette: the kit's grass reads olive over
  the vivid plains turf.
- A real-browser hand check of motion; the evidence is headless.
