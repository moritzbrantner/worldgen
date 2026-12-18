# Grass Lab (#78, #125)

A dense, terrain-following meadow of asset-tooling's `greyhaven-meadow` kit,
drawn through render-engine in the native viewer and in both browser lanes.
Generation is untouched: the meadow is a renderer-owned visual expansion of the
streamed chunk snapshots. It reads only the drawn surface and the ecological
fields `worldgen-core` already emits, has no colliders and never feeds back into
generation, collision or the runtime. Its grass is render-engine's procedural
grass field, natively since #142 and in both browser lanes since #156, and the
kit draws its flowers ([the grass field](#the-grass-field-142-156)).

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
It is required (#194): without it the page shows an error naming the script, and
the viewer stops while grass is on. The Pages build fetches
it before building.

The kit has eight pieces: short, tall, clump and dry grass, and yellow, white,
red and mixed flowers. Each is a patch of alpha-masked cards about 0.4–1.2 m²
across, in full detail (116–228 triangles) and `lod1` (24–74), over one Basis
Universal atlas. Grass is greyscale in the atlas and takes its colour from
`COLOR_0`, so a material colour tints it. The atlas is transcoded by the
`basisu` crate through render-engine's kit reader, natively and in the page's
wasm for both lanes (#193; on WebGL 2 in the composition worker).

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
  clumps in forests and on alpine ground). Flowers gather where the meadow
  blooms ([below](#flowers-in-the-fields-meadows)): in drifts of the open
  plains, more at forest edges and round houses, a few on alpine ground, none in
  forests. Each biome has a tint (plains as authored, a darker forest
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

- **render-engine, every lane** (`worldgen_scene::meadow`, used by
  `apps/wgpu-viewer/src/scene.rs` and `apps/web-render/src/scene.rs`). The
  kit's meshes are uploaded once, with one material per tint over the atlas.
  Each shown chunk keeps its patches as retained instances, per tile and group.
  On WebGL 2 the same instances cross to three-lighting through the mirrored
  `World` (#193).

The kit's grass and flower cards carry upward normals for soft sky lighting.
Render-engine's `BackFaceNormals::Keep` on double-sided masked materials
preserves that lighting on both faces. Upload each triangle once. This
applies to every tint and both levels, including the flowers drawn with
the procedural field.

## The grass field (#142, #156)

The native viewer (#142) and both browser lanes ([below](#in-the-browser-156))
draw the meadow's grass as render-engine's procedural grass (render-engine#298)
by default; `--grass-source kit` (`?grassSource=kit` in the page) keeps the
patches above.
`worldgen_meadow::field` turns each chunk that carries a meadow into a grass
field: the drawn lattice's heights and four species' coverage at its vertices,
the share of the ground the blades close over: a sward on open, deep, moist,
gentle ground, thinning to clumps under dense crowns, on dry soil, slopes, rock
and the water's wet margin ([below](#a-continuous-sward-168)).
The biome splits it into plains grass, the forest floor's and alpine short grass
and the drylands' dry grass; dry ground beside water grows bank grass instead,
fading out within 6 m. A border vertex looks for water along its own border
only, so two chunks give a shared vertex the same coverage.

Each shown chunk hands its field to the `World` as a grass tile, split along
the chunk's own triangle diagonal (render-engine#308) so every blade roots on
the drawn ground, and removes it when hidden or evicted. render-engine places,
culls and draws the blades on the GPU on its own world-space lattice: no chunk
seams, density thinning continuously with distance instead of the ladder's
bands, clumps, coherent gusts in a light breeze. The quality rung picks
render-engine's grass view of the same name (high: full density to 12 m,
thinning out to 120 m). The kit draws only its flowers. The ground under the
grass takes the blades' colour seen from above (`tint_ground`, by the same cover
at every level of detail, so the rings meet), and the field fades into it
without a line.

![River route, high: the kit's patches (left) and the grass field (right) at the grass, low and landscape stills](images/grass-field-river-route.jpg)

River route on high, paced at 60 fps (`--route OUT --river --grass-source kit|field`), two
alternating runs each, RTX 3060 Ti, 1280 × 720, 2026-12-08, other builds and agents on the
machine (indicative). GPU: the scene's geometry passes (shadows, lit, water, and the field's
placement), median of 120 frames at each acceptance view (the same to 0.05 ms in both runs)
and of the 1 800 route frames (which moved by up to 2.4 ms between runs); CPU: the main
thread's frame.

| | Kit grass | Grass field |
| --- | ---: | ---: |
| View `water` / `grass` GPU (ms) | 2.34 / 2.35 | 1.84 / 1.88 |
| View `rock` / `house` / `landscape` GPU (ms) | 1.72 / 1.25 / 1.50 | 2.12 / 1.86 / 1.99 |
| Route GPU median, runs 1 / 2 (ms) | 4.64 / 4.11 | 3.87 / 1.50 |
| Route CPU median, runs 1 / 2 (ms) | 1.66 / 1.63 | 1.15 / 1.72 |
| Draws, median | 47 | 38 |
| Instances drawn, median | 1 443 | 754 |
| Viewport grass buffers / world grass tiles | — | 25.6 MB / 0.26 MB |

The kit's patches are thousands of retained, shadow-casting instances; the field
is a compute pass over the tiles in view (4–11 tiles, 0.4–9.7 million
candidate blades a frame) and its blades cast no shadows. So the field is
about 0.5 ms cheaper where the kit drew many patches (the water and grass views)
and 0.4–0.6 ms dearer at views with little kit grass in sight, where the
placement still runs over every tile.
The kit drew tufts on bare sand at low coverage; the field drew an even, thin
sward there, which read as stubble on the pale ground, until it grew clumps and
its ground took its colour ([below](#the-ground-under-the-grass-and-the-volume-163)).

### In the browser (#156)

Both browser lanes draw the same field from the same data, so the Pages site
shows it too.

- **The cover.** The page's generation worker computes each chunk's cover with
  `worldgen-wasm`'s `meadow_grass` (`grass_cover` and `grows_field`, the native
  rules), beside its patches, and the snapshot carries it
  (`ChunkSnapshot.grassCover`, `grassField`).
- **WebGPU** (`apps/web-render`). As natively: the chunk's tile is its own
  lattice with that cover (`GrassField::on_lattice`, `field_tile`), added to the
  `World` while the chunk is shown and the field is on
  (`ChunkScene::set_grass_field`), drawn at the rung's `field_view` in a light
  breeze. The scene's warm-up (#157, `ChunkScene::warmup`) declares the
  field's placement and blade pipelines while it is on, so they compile when
  it turns on rather than on the frame that first draws blades: the browser
  compiles a pipeline in its GPU process, and before the warm-up a cold shader
  cache stalled a flight frame for about 4 s.
- **WebGL 2** (#193). The same species, tiles and view cross through the
  mirrored `World` (render-engine#551) to the `GrassField` under three-lighting's
  `WorldMirror`, which places the blades in its workers. The page keeps the
  species' ground colours for the tint below (`src/render/grassField.ts`'s
  `FIELD_SPECIES`): `tests/grassField.test.ts` checks them and the tint against
  `crates/worldgen-meadow/fixtures/grass-field.json`, which the crate's own test
  keeps equal to `field_species` and `tint_ground`
  (`WORLDGEN_WRITE_FIXTURES=1` rewrites it).
- **The ground.** The page builds both lanes' terrain (`terrainMesh`), so it
  tints it there (`GroundTint`, `tint_ground`'s mirror), skirts included, and
  gives the far terrain's vertices on a shown chunk's border that chunk's
  tinted colour, as the native viewer does (#150). Turning the field on or off
  draws the shown chunks' terrain and the far terrain again.
- **Fallback.** `?grassSource=kit` (`river-route.py --grass-source kit`) draws
  the kit's grass patches as before, and so does a lane without
  `grassSupport`; three-lighting reports the field on both backends. The Grass
  quality setting (or `?grass=`) picks the field's view as natively.

![River route, high, in Chromium: the kit's patches and the grass field on WebGPU and WebGL 2 (columns) at the grass, low and landscape stills (rows)](images/grass-field-browser.jpg)

River route on high in Chromium 159 (`river-route.py --grass high --grass-source
kit|field`), 1920 × 1080, RTX 3060 Ti, 2026-12-08, on this branch: three runs of
each source, alternated, and the median of the three in each cell. Other agents'
builds and GPU work ran through most runs (load averages 20–69), so the numbers
are indicative. At the views, WebGPU's GPU time from timestamps and WebGL 2's
wall time per frame (CPU and GPU in series, each frame waited for), medians of
120 frames; natively, for reference, the field's GPU time at the same views
(`--route OUT --river --size 1920x1080`, the
[acceptance candidate](acceptance/grass-field-browser/summary.md)). In flight,
the frame interval and the lane's CPU per frame (render-engine's `prepare` and
`encode`, or the meadow, `GrassField.update` and `Lighting.render`).

| | WebGPU kit | WebGPU field | WebGL 2 kit | WebGL 2 field | Native field |
| --- | ---: | ---: | ---: | ---: | ---: |
| `water` / `grass` (ms) | 6.57 / 6.66 | 4.71 / 4.95 | 12.9 / 14.0 | 12.6 / 13.6 | 4.27 / 4.63 |
| `rock` / `house` / `landscape` (ms) | 5.21 / 4.18 / 4.90 | 5.09 / 4.63 / 4.72 | 12.2 / 12.7 / 12.1 | 15.1 / 14.6 / 14.7 | 4.59 / 4.25 / 4.29 |
| `low` / `downstream` / `rise` / `overview` (ms) | 3.63 / 4.37 / 2.74 / 2.58 | 3.68 / 4.14 / 3.00 / 2.72 | 9.9 / 11.0 / 9.9 / 7.0 | 9.5 / 12.2 / 9.1 / 8.6 | — |
| Flight interval p50 / p95 (ms) | 2.9 / 9.9 | 2.9 / 8.5 | 5.2 / 12.9 | 8.2 / 16.6 | — |
| Flight interval, longest (ms) | 711–849 | 548–581 | 109–189 | 92–344 | — |
| Flight lane CPU p50 / p95 (ms) | 2.1 / 13.4 | 1.7 / 12.1 | 5.6 / 15.3 | 9.0 / 18.1 | — |
| Kit patches at `grass` | 5 224 | 337 (flowers) | 5 224 | 337 (flowers) | 337 |
| Still settled after, median per view (s) | — | — | 0 | 1–30 | — |

- **WebGPU** costs what the native viewer costs, within 0.5 ms at every view.
  As natively, the field is about 2 ms cheaper than the kit where the kit drew
  thousands of shadow-casting patches (`water`, `grass`) and within ±0.5 ms
  elsewhere, and the lane's CPU per frame falls with the retained instances.
  The field's placement tests 0.5–8.9 million candidate blades a frame over the
  6–11 tiles in view at the stills. The flight's longest frames are shorter than
  the kit's.
- **WebGL 2** draws the same blades at rest (about 370 000 near and 290 000 far
  instances at `grass`). In these runs the load from other work set the wall
  times, which put field and kit within 3 ms of each other at every view; an
  earlier set at a lighter load (before #157) measured the field 5–7 ms dearer
  at `water`, `grass` and `rock`. Placing the blades takes the main thread: up
  to 4 ms a frame while squares wait, which is the flight's extra CPU. A fresh
  view at high fills within 1–30 s (nearest squares first; 30 s at `grass`),
  and the river route now waits for that before a still. During the flight a
  median of 68 of the 69 squares in view were still being placed: the field
  lags behind the camera, and the flight's frames show it thinner than at rest.

### The ground under the grass and the volume (#163)

The owner's screenshot (2026-12-08) showed the forest floor near spawn: thin dark
blades scattered evenly over pale sand, greener farther off. Three changes answer
it, two in render-engine:

- **Clumps** (render-engine#340): coverage now picks whole clumps, so the forest
  floor's half coverage grows tufts at full density with bare ground between,
  not stubble.
- **Volume** (render-engine#341): the blades darken with their depth in the
  canopy and the sun's light through it, clumps shade as domes, tips catch the
  sun, a sheen runs over a sunlit field and the gusts, the palettes are brighter
  and a few dry and broad blades mix in.
- **The ground under the grass** (here, `tint_ground` and its mirror
  `tintGround`, at every level of detail and in both lanes as before). The near
  ground kept most of its own pale soil colour at half cover
  (`0.8 × cover` of the way to the grass), so the eye saw sand between the
  blades. Now the ground takes the grass's hue most of the way already at half
  cover (`0.9 × (1 − (1 − cover)²)`, the blades' litter between them), keeps its
  own brightness only as value around the grass's (`√(its luminance / the
  grass's)`, held to 0.75–1.15: pale sand a little lighter, dark humus darker;
  its detail normals stay as relief), and darkens where the grass is dense, the
  shade at the blades' feet (`1 − 0.4 × cover`). Bare ground, paths and wet
  banks without grass keep their colour, and the alpha (the wetness) is
  untouched. The forest floor's short grass grows taller (9–24 cm instead of
  7–18) in larger clumps (0.4 m), and its and the banks' colours follow the
  brighter palette.

The owner's spot (seed `green hills`, from (−100, −80) looking west, a local
`?spawn=` and a scratch acceptance view for the capture), worldgen `9c062b3`
against this branch with render-engine#340 and #341, natively, on WebGPU and on
WebGL 2:

![The forest floor near spawn, main (left) and after (right): native, WebGPU, WebGL 2](images/grass-ground-owner.jpg)

The river route's `grass` and `landscape` views natively:

![The grass and landscape views natively, main (left) and after (right)](images/grass-ground-native.jpg)

Natively, at the acceptance views (one run each, 1800 × 1216, RTX 3060 Ti, shared
GPU), the grass's placement pass went from 0.50–0.68 ms to 0.55–0.75 ms and the
lit opaque part (where the blades draw) from 1.81–2.80 ms to 1.90–3.07 ms: the
volume shading and the taller forest-floor grass. render-engine#341 measures the
shading itself (within 10 % of the grass at `HIGH`).

### A continuous sward (#168)

After #163 the owner's spot read as green tufts on bare ground: the forest floor
grew at about half coverage everywhere, because the field took the patches'
ecology (`√(biome × moisture × stands)`, the forest at 0.55 of the plains, the
stands taking up to 55 % anywhere), and render-engine's clumps (#340) turn half
coverage into tufts with clearings between. A meadow like Ghost of Tsushima's
reads as one sward. The field now has its own ecology (`worldgen_meadow::field`);
the kit's patches keep theirs, so their placement, like the scatter's, the
collision and the same-seed digests, is unchanged. At each vertex the sward is
the product of:

- **The biome**: plains and forest floors whole, the tundra 0.8, the drylands
  0.85, alpine ground 0.5.
- **The soil**: it thins with drought, from moisture −0.05 down to −0.45, by up
  to 55 %. The drylands lie below −0.2, so they grow clumps.
- **The slope**: whole up to about 22°, clumps to about 42°, bare beyond.
- **The crowns' shade** (`worldgen_forest::shade`, `Source::shade`): each tree's
  crown, at the litter's reach (#155), takes a share of the light by species,
  whole within half its reach. Beeches 0.9, spruces 0.88, oaks 0.65, alders 0.6,
  Scots pines 0.4, birches 0.35, young trees less, bushes none. The grass keeps
  its sward where 70 % of the light comes through and 35 % of it in the deepest
  shade. Light crowns keep a lush floor; beeches and spruces stand in tufts and
  litter. Crowns never reach a chunk's border, so shared vertices agree. A
  lattice coarser than 2 m averages each vertex's cell, so the far rings' ground
  tint sees a forest's mean shade.
- **The wet margin by the water** (`Source::wetness`, the snapshot's #127
  wetness): bare where it is soaked (wetness 0.85 and up), clumps as it dries.
  The bank grass then grows beyond it, in its own stands, within 6 m of the
  water.
- **Rock**: the ground worldgen-core colours as rock above 8 m keeps tufts
  (35 %); the pale rock above 12 m is bare. Under water and in the buildings'
  clearings nothing grows, as before.

The stands' noise now opens only the marginal ground: a sward `s` keeps between
`s²` and `s`. A full sward stays whole, and thinner ground breaks into clumps
and clearings. Without the square root, coverage is the blades' share of the
ground directly. The native viewer builds the cover from the chunk. Both
browser lanes get the same cover from the generation worker: `meadow_grass`
now also takes the snapshot's wetness and the packed plants.

Coverage by ground, over seed `green hills`' 13 × 13 chunks about the origin at
the nearest ring's 2 m lattice (`cargo run --release -p worldgen-scene --example
grass_coverage`): the mean of the four species' sum, and the shares at a sward
(≥ 0.85) and bare (≤ 0.15). The 4 m ring's lattice gives the same within 0.03.

| Ground | Vertices | Before | After | Sward before → after |
| --- | ---: | ---: | ---: | ---: |
| All dry ground | 176 084 | 0.60 | 0.80 | 1 % → 64 % |
| Open meadow, moist | 26 026 | 0.74 | 0.98 | 4 % → 96 % |
| Open meadow, dry (moisture ≤ −0.1) | 11 348 | 0.71 | 0.86 | 0 % → 64 % |
| Forest floor, open | 70 146 | 0.59 | 0.97 | 0 % → 94 % |
| Forest floor, light crowns (shade < 0.5) | 12 385 | 0.60 | 0.94 | 0 % → 85 % |
| Forest floor, dense crowns | 14 439 | 0.60 | 0.32 | 0 % → 0 % |
| Drylands | 19 903 | 0.38 | 0.40 | 0 % → 0 % |
| Tundra | 15 016 | 0.49 | 0.55 | 0 % → 0 % |
| Steep (over 31°) | 1 655 | 0.36 | 0.20 | bare 30 % → 50 % |
| Wet margin (wetness > 0.5) | 795 | 0.66 | 0.09 | bare 0 % → 77 % |
| Rock (above 8 m) | 299 | 0.54 | 0.43 | bare 5 % → 17 % |

The snapshot and collision digests (`2b7cfe147375b82b`, `e4e6cc76bacd6833`) and
the kit's patches at every view are unchanged.

**Blade lists.** More ground grows more blades. render-engine's CPU placement
(`grass::place`) gives the owner's spot about 325 000 far blades in the native
frustum and 370 000 in the page's wider one, up from 265 000. That is near
`GrassView::HIGH`'s 400 000 a list, and render-engine drops the blades over a
list's cap in no set order. `field_view` now keeps half again render-engine's
lists (high 600 000), which costs 12.8 MB more blade buffers at high and no
time. The WebGL 2 lane keeps three-lighting's caps. It thins a list over its
cap evenly: the owner's spot draws 68 % of its 1.2 million near blades there,
which still reads as a sward.

**The default caps again (#172).** render-engine now thins a list over its cap
evenly too (render-engine#365, `GrassCounts`'s shares), so `field_view` is
render-engine's views again (high 400 000 a list). Natively the owner's spot
places 257 000 near and 318 000 far blades on the GPU, and both lists keep
every blade.

The owner's spot (`--view -100,-80,180,-14`), main (left) and after (right):
native, WebGPU, WebGL 2.

![The owner's forest floor, main (left) and after (right): native, WebGPU, WebGL 2](images/grass-sward-owner.jpg)

The river route's `grass`, `landscape`, `rock` and `house` views natively, and
`grass` and `landscape` on WebGPU and WebGL 2:

![The grass, landscape, rock and house views natively, main (left) and after (right)](images/grass-sward-native.jpg)

![The grass and landscape views on WebGPU and WebGL 2, main (left) and after (right)](images/grass-sward-browser.jpg)

**Cost.** Timed under the machine's GPU lease, with no other compute apps on
the GPU. Main and after were alternated: three rounds natively, two in the
browser. The table gives the fastest of each side. Native runs varied by at
most 0.07 ms per view. WebGPU's varied by 0.06 ms, WebGL 2's by up to 0.8 ms,
except one 5 ms outlier at main's `landscape`. Setup: RTX 3060 Ti (NVIDIA
595.112.07), Chromium 159, 1920 × 1080, quality high, daylight, 2026-12-09. The columns are: the frame's GPU time
natively (median of 120 frames), with its lit opaque part where the blades
draw; WebGPU's GPU time; WebGL 2's wall time with a 1-pixel read-back.

| View | Native GPU (ms) | Native lit opaque (ms) | WebGPU GPU (ms) | WebGL 2 wall (ms) |
| --- | ---: | ---: | ---: | ---: |
| `water` | 5.66 → 5.71 | 2.14 → 2.20 | 6.17 → 6.28 | 11.0 → 11.1 |
| `grass` | 5.91 → 6.19 | 2.35 → 2.60 | 6.43 → 6.67 | 11.6 → 12.1 |
| `rock` | 7.33 → 7.96 | 3.08 → 3.62 | 8.21 → 8.85 | 15.0 → 15.8 |
| `house` | 7.00 → 7.25 | 2.90 → 3.16 | 7.80 → 8.08 | 13.2 → 13.7 |
| `landscape` | 6.90 → 7.64 | 3.14 → 3.81 | 7.39 → 8.25 | 15.5 → 16.8 |
| owner's `view` | 6.63 → 7.49 | 3.45 → 4.21 | 7.29 → 8.24 | 15.1 → 16.1 |

The grass's placement pass costs the same as before (0.64–0.79 ms, +0.01). The
cost is drawing the extra blades: 0.05–0.86 ms natively and 0.1–0.95 ms on
WebGPU where the sward closes, 0.1–1.3 ms on WebGL 2. Over the flight, the
native GPU median went from 5.85 to 5.89 ms (p95 6.84 → 6.91), and the CPU
stayed the same. In the browser the frame interval's median stayed the same.
WebGL 2's CPU p95 rose from 17.3–18.0 to 20.1–22.4 ms, as its workers place
more blades.

**Review views.** The owner's spot is now one flag away on every lane:
`--view X,Z,YAW,PITCH` natively (metres and degrees, yaw from +x towards +z; a
river route flies it last as the still `view`, otherwise the camera starts
there), `?view=` in the page (the route's last still, or where the player
starts), and `river-route.py --view=`. The owner's forest floor is
`-100,-80,180,-14` (`worldgen_core::review_view` stands the eye 1.7 m above it).

### Flowers in the field's meadows

With the grass field the kit drew its flower clusters all along, but none showed in the owner's
stills: the clusters are 0.4–0.6 m tall, the plains sward as tall, and they bloomed in a 7 m
noise at up to 40 % of the patches, so they drowned in it. Now one bloom field
(`worldgen_meadow::bloom`, a pure function of the snapshot) decides where the meadow flowers, for
both:

- **Where.** Open plains bloom in slow patches (a 13 m noise, about a sixth of the meadow in
  full bloom); forest edges (crown shade 0.04 to 0.2 from `worldgen_forest::shade`) and the
  ground up to 6 m beyond a house's clearing, fading out by 14 m, bloom more often, each in its
  own patches. Nothing blooms in the forest biome or under its crowns (shade from 0.4), in or at
  the edge of water (wetness from 0.2), on ground steeper than about 30°, or on rock (from 7 m,
  where worldgen-core colours the ground as rock). Alpine meadows bloom at a third; the drylands
  and the tundra not at all.
- **The field gives way.** Where the meadow blooms, 85 % of the plains grass turns to the
  field's short grass (`grass_cover`), so the meadow reads as a short, flowering sward.
- **The kit's clusters.** Up to 70 % of the kit's patches there are flower clusters
  (`FLOWERS_IN_BLOOM`); elsewhere none. The bloom's noise is read at each patch itself, so a
  patch's species is the same at every level of detail.

The kit's flowers end at its 60 m (`KIT_MAX_DISTANCE`), the field reaches 120 m. The world has
no paths yet, so none bloom along them.

Over seed `green hills`' 13 × 13 chunks about the origin at the 2 m lattice
(`cargo run --release -p worldgen-scene --example grass_coverage`, its `bloom` and `full`
columns: the mean bloom and the share in full bloom, over 0.9): open meadows 0.25–0.28 and
16–17 %; forest floors (open, light and dense crowns), the drylands, the tundra, steep ground,
the wet margin and rock 0. The sward's coverage is unchanged (all dry ground 0.80, 64 % sward):
only its species shift. `meadows_bloom_in_patches_more_by_forests_and_houses` and
`blooming_meadows_grow_flowers_over_a_short_sward` check the rules; the close review view
`--view 224,-60,25,-15` looks over a meadow in bloom
([`acceptance/bushes-and-flowers/`](acceptance/bushes-and-flowers/README.md)).

### Mown lawns in house gardens (#255)

The houses now stand in mown gardens that fade into the meadow. This is the
first use of render-engine's lawn (`GrassSpecies::LAWN`, render-engine#591) and
the first slice of tended land: one grass renderer, with tended ground growing
the lawn species (owner decision, 2026-12-18).

- **Land use** (`worldgen-core`'s `land_use`). A tended value from 0 (wild) to
  1 (kept), in the manner of Horizon Zero Dawn's density layers
  ([techniques](techniques.md)). Every source of tended ground is a
  `TendedArea`: an oriented rectangle, tended in full a set distance beyond its
  edge, fading out over a further one. A point takes the most any area tends it.
  `tended_areas` gathers every source in one place. The first source is the
  garden round each house (`BuildingPlacement::garden`): tended in full out to
  its hedge's outer side (`GARDEN_LAWN`, 3.8 m beyond the clearing, the band
  `hedges.rs` lays the garden hedge in), fading over 2.5 m more (`GARDEN_FADE`).
  The lawn runs on in front of the door, where the hedge is open. Parks, squares
  and yards from a settlements layer will be further `TendedArea`s in
  `tended_areas`; every consumer reads the same layer.
- **The snapshot** carries the value at each lattice vertex
  (`ChunkSnapshot::tended`, a byte a vertex; empty where nothing tends the
  chunk). It is a pure function of the world position. A garden lies within its
  house's chunk (`gardens_stay_in_their_chunk`), so a vertex two chunks share
  has the same value in both, at every level of detail.
- **The grass** (`worldgen_meadow::field`). On tended ground the wild mix
  (plains, short, dry and bank grass) gives way to the lawn (`FieldSpecies::Lawn`,
  species 4) in proportion to the tending, so the edge hands over softly. The
  lawn closes into a whole sward whatever the biome and the soil, which people
  water and keep. Rock, steep ground, the wet margin and the crowns' shade thin
  it as they thin the wild grass. The clearing, paths and water stay as before.
  Nothing blooms on a lawn: the kit's flowers keep off it and bloom again where
  it fades.
- **Drawing** (`worldgen_scene::meadow`). The field registers render-engine's
  `LAWN` as it is. A tile carries the lawn in its second coverage set
  (`GrassTile::coverage_1`) only where it grows, so the other tiles upload what
  they did before. The ground under the lawn takes its colour through
  `tint_ground`, natively and in both browser lanes (`tintGround`, whose
  `FIELD_SPECIES` mirror `tests/grassField.test.ts` checks against
  `fixtures/grass-field.json`). The browser's generation worker passes the
  snapshot's `tended` to `meadow_grass` and `meadow_patches`.

The plains house at (333, −255) on seed `green hills`
(`--view 314.6,-249.7,-15,-22,9`). Columns: `main` and after. Rows: native,
WebGPU and WebGL 2.

![A house garden, main (left) and after (right): native, WebGPU and WebGL 2](images/garden-lawn.jpg)

**Coverage.** Measured with `grass_coverage` (its new `lawn` column and garden
rows) over the 13 × 13 chunks about the origin at the 2 m lattice, outside the
houses' clearings. On the 1 639 vertices tended in full, the cover went from
0.88 to 0.98, the sward from 79 % to 96 %, and full bloom from 17 % to 0 %. The
lawn is 0.98 there. The 1 391 vertices on the gardens' edge grow half lawn
(0.46). On untended ground the cover is byte for byte the same as before, at
both the 2 m and the 4 m lattice.

**Digests.** The same-seed snapshot and collision digests are unchanged
(`59834355930937dd` / `29f8f9e9df10f3a3` on the river route, on `main` and
after), and so are the trees, shrubs and rocks. The snapshot gains `tended`,
which the digest does not hash, as it does not hash `wetness` or `ground`. Only
the grass cover changes, and the kit's flower patches within the gardens.

**Cost.** River route, native, high, 1280 × 720, RTX 3060 Ti (NVIDIA
595.112.07), 2026-12-18. `main` and after were alternated three times under the
GPU timing lease, with only the desktop's apps on the GPU. The table gives the
fastest frame median (120 frames) of each side and the spread over its rounds,
then the grass pass.

| View | `main` GPU (ms) | After GPU (ms) | Grass pass (ms) |
| --- | ---: | ---: | ---: |
| `water` | 3.91 ± 0.12 | 3.92 ± 0.13 | 0.334 → 0.337 |
| `grass` | 3.76 ± 0.01 | 3.76 ± 0.02 | 0.508 → 0.513 |
| `rock` | 4.18 ± 0.03 | 4.18 ± 0.01 | 0.495 → 0.498 |
| `house` | 3.88 ± 0.01 | 4.19 ± 0.02 | 0.338 → 0.551 |
| `landscape` | 3.64 ± 0.03 | 3.66 ± 0.01 | 0.424 → 0.430 |
| The garden above (`view`) | 3.60 ± 0.01 | 3.65 ± 0.01 | 0.580 → 0.644 |
| Route median | 5.41 ± 0.06 | 5.42 ± 0.10 | 0.479 → 0.497 |

The lawn costs what its blades cost. It grows 1 400 blades a square metre, a
quarter more than the short grass. At `house`, which looks across a garden, the
near blades went from 45 000 to 55 000 and the far ones from 110 000 to 117 000.
The grass pass there grew by 0.21 ms and the frame by 0.31 ms. Elsewhere the
lawn is out of sight or far off, and the cost is within the runs' spread. The
world's grass tiles grow by 448 bytes; the viewport's grass buffers are
unchanged.

In Chromium 161 (`river-route.py --view 314.6,-249.7,-15,-22,9`, 1920 × 1080,
quality medium, the page's defaults), `main` and after were alternated twice
under the lease, with only the desktop's apps on the GPU. The table gives
WebGPU's GPU time and WebGL 2's wall time per frame (medians of 120 frames),
fastest of each side and their spread.

| View | WebGPU `main` → after (ms) | WebGL 2 `main` → after (ms) |
| --- | ---: | ---: |
| `water` | 6.94 ± 0.07 → 6.99 ± 0.02 | 11.9 ± 3.0 → 11.8 ± 10.7 |
| `grass` | 6.43 ± 0.06 → 6.45 ± 0.05 | 10.2 ± 1.3 → 10.2 ± 5.8 |
| `rock` | 6.49 ± 0.02 → 6.47 ± 0.07 | 12.5 ± 0.4 → 12.6 ± 4.0 |
| `house` | 6.48 ± 0.02 → 6.77 ± 0.06 | 13.9 ± 0.6 → 14.3 ± 4.5 |
| `landscape` | 6.13 ± 0.01 → 6.12 ± 0.02 | 12.1 ± 0.5 → 12.5 ± 1.3 |
| The garden (`view`) | 5.98 ± 0.04 → 6.04 ± 0.01 | 13.3 ± 1.0 → 13.3 ± 1.3 |
| Flight interval p50 | 5.1 ± 0.1 → 5.0 ± 0.2 | 8.4 ± 0.0 → 8.3 ± 0.1 |

WebGPU costs what the native viewer costs: 0.29 ms at `house`, within the
spread elsewhere. WebGL 2's wall times scatter by several milliseconds between
runs; the fastest of each side are within 0.4 ms at every view.

### The player leaves a trail (#254)

The player pushes the grass field aside and leaves a trail that stands up again: render-engine's
grass interaction (render-engine#590, Jahrmann and Wimmer's *Responsive Real-Time Grass
Rendering for General 3D Scenes*, I3D 2017, on a trample map, [techniques](techniques.md)).
Rendering only: nothing feeds back into Rapier, generation or collision, and the snapshot and
collision digests do not change.

- **One entry point.** `worldgen_scene::trample` turns bodies into render-engine's grass
  interactors, and `ChunkScene::set_grass_interactors` hands the frame's list to the `World` once
  a frame for the native viewer and both browser lanes (when it changed; nothing while the field
  is off). A body is Rapier's capsule (centre, half height of its straight part, radius; half
  height 0 for a ball), packed as `BODY_FLOATS` floats for the page.
- **The page.** Each frame `src/player/body.ts`'s `grassBodies` packs the player's capsule
  (0.55 m half height, 0.35 m radius) while it walks, none while it is held at its spawn or on
  the river route, and `RenderLane.frame` hands it to the composition (`WorldRenderer.frame` on
  WebGPU, the composition worker's `MirroredWorld.frame` on WebGL 2, whose `WorldMirror.prepare`
  stamps it). No grass code in TypeScript.
- **The native viewer.** `--trample` (or T) puts a 0.4 m ball at the camera's ground point on the
  grass (`ChunkScene::grass_ground_at`): fly low to walk a trail. On the river route,
  `--view X,Z,YAW,PITCH,HEIGHT --trample --capture` rolls a 1.2 m ball across the review view
  after its still (`RollingBall`, 4 m/s, 7 m ahead, 3 s, as render-engine's
  `grass_field --trample`) and keeps the stills `view.trample.t1.5`, `t3`, `t5` and `t12`.
- **The species.** Each stands up again over its own `recovery` with its own `trail_tint`
  (`meadow::field_species`): the plains as render-engine's meadow (4 s, the lighter, warmer
  undersides of laid grass), the forest floor's short grass 2 s with little sheen, the tall dry
  stalks 9 s in pale straw, the banks' wet, lush grass 6 s with a cooler sheen; the
  gardens' lawn (#255) keeps render-engine's (2 s, a mown lawn's stripes). The page's
  `FIELD_SPECIES` and `crates/worldgen-meadow/fixtures/grass-field.json` carry the same values.
- **The rungs.** Each keeps render-engine's trample window: 64, 48 and 32 m around the eye in
  25, 30 and 33 cm texels at high, medium and low, past every rung's near field, the player's
  70 cm body two texels or more (`trails_recover_by_species_and_fit_every_rung`).

Natively, `green hills`, `--view -60,-176,215,-48,6 --trample --grass medium`: the ball
1.5 s and 3 s after its start (top), its trail 2 s after it left and stood up again at 12 s
(bottom). The trail is the ball's width, its blades laid away from its path and lighter:

![The ball's trail natively at 1.5, 3, 5 and 12 s](images/grass-trail-native.jpg)

In the page, `apps/web-three/scripts/grass-trail.py` starts the player at `?view=-60,-176,215,-25`,
holds S for 1.5 s (walking backwards, about 10.7 m, so the trail lies ahead of the camera) and
keeps stills 0.2, 2.5 and 10 s after it stopped, on WebGPU and WebGL 2:

![The player's trail in the page: WebGPU (top) and WebGL 2 (bottom), 0.2, 2.5 and 10 s after it stopped](images/grass-trail-browser.jpg)

On WebGPU the trail runs from the player's feet up the slope where it walked and has stood up again
by 10 s. On WebGL 2 the player's capsule reaches three-lighting's `GrassField` and its trample map
holds the trail (read back: 85 texels crushed along the 10 m walk, their ages advancing with the
scene's clock, the four species' recoveries crossed), but the blades drawn under `WorldMirror` do
not visibly lie down; only those at the player's feet do. That is render-engine's to draw
(render-engine#594); worldgen hands both lanes the same bodies.

## Quality ladder

asset-tooling #960's tiers. The native viewer's rung follows `--quality`, at most medium, unless
`--grass off|low|medium|high` says otherwise. The page's is the Grass quality
setting (default medium), pinned by `?grass=off|low|medium|high`. Medium is the default since
2026-12-13: on the river route's views high cost 0.9–1.9 ms more natively than medium (landscape
6.32 against 4.45 ms at 1280 × 720) and looked the same; only the far dry grass thins a little. Grass Lab's
former preset names still work (`performance` low, `baseline` medium, `quality`
high). With the grass field, the rung also picks render-engine's grass view of
the same name in every lane (full density to 6, 9 and 12 m, thinning out to 60,
90 and 120 m); the table's reach, detail and shadows are the kit's, which then
draws its flowers.

| Rung | Target | Density | Reach | Full detail to | Grass shadows |
| --- | --- | ---: | ---: | ---: | --- |
| low | Radeon 680M, 720p/30 | 35 % | 28 m | 12 m | none |
| medium | GTX 1660, 1080p/60 | 60 % | 42 m | 22 m | none |
| high | RTX 3060 Ti, 1080p/60 | 100 % | 60 m (the kit's own limit) | 36 m | nearest sun cascade |

## Measurements

The kit's patches, before the grass field drew the grass (#142, #156; now
`--grass-source kit` and `?grassSource=kit`). The river route (`green hills`,
1920 × 1080) on the RTX 3060 Ti, once per rung and lane, 2026-12-07, on a
machine shared with other agents' builds under a thermal guard. Native:
`--route OUT --river --grass RUNG` (timed, 1 800 frames).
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
- **Memory.** The kit shares a 1024² atlas with mips across all pieces and
  LODs (1.40 MB as BC7, 5.59 MB as RGBA8). A placed patch takes 36 bytes on the CPU, about
  200 kB for a 64 m chunk of plains.

The reports, `frames.csv` files, all stills and the before/after sheets per lane
are kept outside the repository.

## render-engine capability gaps

Measured against what the issue asked for; none blocks the meadow, and none was
built here. render-engine has since added each of them (wind render-engine#273,
per-instance fade and tint #277, kept back-face normals #278, alpha to coverage
#276) and the grass field (#298), which the native viewer and both browser lanes now
draw instead of the kit's grass ([above](#the-grass-field-142-156)); the patch layer
does not use them yet:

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
- **Alpha to coverage.** Not offered; the cards use the alpha mask, which
  aliases at distance under 4× MSAA.

## Left open

- Reeds: the kit has no reed piece, so banks grow its tall grass.
- Exclusion masks for roads and buildings: the seed world has neither. The
  imported profile's scatter (`docs/scatter.md`) has a grass coverage mask that
  this meadow does not read yet.
- Tuning the look against the terrain palette: the kit's grass reads olive over
  the vivid plains turf.
- The grass field casts no shadows (render-engine#341 weighs it); the ground under
  dense grass and the canopy's own shade stand in.
- The grass field on WebGL 2 lags behind the river route's flight:
  three-lighting places a fresh view's blades on the main thread, 4 ms a frame,
  nearest squares first ([in the browser](#in-the-browser-156)). Walking pace was
  not measured. A worker, or a budget that follows the frame's headroom, would
  fill it faster.
- A real-browser hand check of motion; the evidence is headless.

## Vegetation acceptance on the river route

The field keeps seven segments through the dense foreground. Render-engine
morphs blades down to three segments over 6–8, 9–12 or 12–16 m on the low,
medium or high grass settings. Density, blade limits and visibility range
stay fixed. The kit path uses the exported patch geometry and its LOD chain.

Build the viewer first. To compare unpublished builds, set WORLDGEN_KIT_ROOT
to a complete directory of kits and point its greyhaven-trees and
greyhaven-meadow entries at the respective producer bundle directories.
Use symlinks for unchanged kits. Unset the variable for the fetched releases.

```sh
cargo build --release -p worldgen-wgpu-viewer
for source in field kit; do
  heavy --gpu bash ../render-engine/scripts/gpu-timing.sh run -- \
    target/release/worldgen-wgpu-viewer --river --quality high --size 1920x1080 \
    --grass-source "$source" --route "/tmp/vegetation-$source"
done
python3 scripts/vegetation-acceptance.py /tmp/vegetation-{field,kit}/report.json
```

The preset in [vegetation-acceptance.json](../scripts/vegetation-acceptance.json)
is a local RTX 3060 Ti regression budget for green hills, High with medium
grass. Pass a separate file with `--budget` for another machine or preset.
Both timed reports must cover all 1,800 frames. CPU and GPU p95 must each fit
one 60 Hz frame. The load limits cover layer setup after opening the kit set,
excluding network and first-frame latency. Draw counts, mesh triangles and shadow triangles are
route p95. Indirect blades are counted separately at the grass camera as
15 or 7 vertices per blade, before batch padding. Coverage floors guard
against savings from disappearing grass or forest instances. Inspect the same cameras with
`--capture` separately for changes to motion, silhouettes and cutouts.
Compare alternating runs and retain their raw reports. Also check Asset
Tooling's release budgets for total download, texture memory, per-piece
triangles and draws. These checks do not measure browser frame pacing.

### Texture delivery and upload budgets

The renderer requests BC compression only on adapters that offer it.
The scene checks the enabled device features when it builds its kit loader.
Forests, surface detail, buildings and the meadow atlas use that choice.
The WebGL mirror uses its context's BPTC support. Rebuilding the browser
scene decodes the original kits again for the current device. PNGs and
devices without BC support retain the RGBA8 path.

The native report records `forest.kitEncoding`, `forest.uploadBytes`
(the increase in World upload bytes while loading the forest, including
meshes) and `meadow.atlasBytes` (the complete transcoded mip chain).
The reference budget expects compressed uploads. Supply separate limits
via `--budget` when testing a fallback device. Compression can increase
CPU transcode time, so preserve the load-time checks too. These counters
do not represent total GPU memory.
