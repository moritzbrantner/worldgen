# Ground and rock dressing (#127)

The native viewer and both browser lanes dress the ground, the rocks and the
trunks with render-engine's surface effects (render-engine #314):

- **Detail normals.** Asset-tooling's `surface-detail` set (asset-tooling
  #1007) gives tiling detail normal maps per material class. The ground takes
  `ground-soil-litter`, the rocks `stone-rough` and the trunks `bark-conifer`,
  each at the descriptor's tile size and strength. They fade out between 8 and
  24 m. The layers have no UVs, so the maps are world-mapped and triplanar
  (render-engine `Sampling`). The ground's grain runs on across chunks and
  instances, and slopes, boulders and trunks do not smear. Fetch the set with
  `apps/web-three/scripts/fetch-surface-detail.sh`; it is required (#194):
  without it the viewer stops and the page shows an error. The Pages build fetches it.
- **Wet banks.** `worldgen-core` gives each chunk vertex a wetness
  (`ChunkSnapshot::wetness`): 1 under water, fading over the bank up to a metre
  above the nearby water. It is presentation only and outside the same-seed
  digest. It reaches the ground as its vertex colours' alpha, which
  render-engine's `Wetness` reads as its mask. The colours already darken the
  wet ground (`shore_color`), so wetness only smooths it to a sheen.
- **Moss.** Damp moss (render-engine `Moss::FOREST`, half the amount) grows on
  the rocks' flat tops.

One material per layer stays the rule. Each lane sets the dressed materials in
place when the maps arrive: native `scene.rs`, `apps/web-render`'s `scene.rs`
and the WebGL 2 lane's `dressedMaterial` take the same values.

## Evidence

The [scene acceptance route](scene-acceptance.md) ran natively and in both
browser lanes ([`acceptance/ground-dressing/`](acceptance/ground-dressing/)).
It used seed `green hills` at 1920 × 1080, quality high and daylight, on an RTX
3060 Ti. A golden-hour native capture was added for grazing light. The before
is [`acceptance/far-terrain/`](acceptance/far-terrain/) (main at #151).

Close-ups below: the rock and the bank before (left) and after (right) in
daylight, and both at golden hour (bottom).

![Rock and bank close-ups](acceptance/ground-dressing/close-ups.jpg)

![Views: native, WebGPU, WebGL 2](acceptance/ground-dressing/views.jpg)

GPU milliseconds at the views (median of 120 frames):

| GPU ms | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| Native, before | 4.17 | 4.44 | 4.41 | 4.19 | 4.20 |
| Native, after | 4.32 | 4.64 | 4.59 | 4.30 | 4.32 |
| WebGPU, before | 6.27 | 6.38 | 4.81 | 4.14 | 4.67 |
| WebGPU, after | 6.47 | 6.53 | 5.25 | 4.18 | 4.70 |

- **GPU.** The dressing costs 0.03 to 0.44 ms at the views. The rock
  close-up, where triplanar detail covers most of the screen, costs the most.
  The machine ran at load averages of 13 to 30 from other agents during these
  runs, so treat a tenth of a millisecond as noise.
- **Pipelines compile on first draw.** The dressed materials are new pipeline
  variants. render-engine compiles a variant when a frame first draws with it
  (`Renderer::warm_up` covers vertex and alpha kinds, not material features).
  Natively the first such frames took up to 1.1 s of CPU, against 0.1 s before.
  On WebGPU in a fresh Chromium profile, one run stalled for about 9.5 s when
  the maps arrived during the flight. A run with the maps hidden stalled for at
  most 1.1 s. The river route now waits for the maps before it flies, so the
  compile falls in its startup: 3.8 s on WebGPU (before: 2.1 s) and 7.1 s on
  WebGL 2 (before: 2.2 s), under heavy load. Chromium keeps compiled shaders in
  its disk cache, so this is mostly a first-visit cost. The fix belongs in
  render-engine: compile pipelines asynchronously in the browser, or warm up
  material features. render-engine #322 did both; see [Pipeline warm-up](#pipeline-warm-up-157).
- **Memory.** Three 512² maps with mips, 4 MiB as RGBA8. Native process VRAM
  went from 464 to 466 MiB.
- **Same seed.** The snapshot and collision digests are unchanged
  (`2b7cfe147375b82b`, `e4e6cc76bacd6833`).

## Not covered

- **Textured ground.** Covered since by [the textured ground](#textured-ground)
  below.
- **Rock meshes.** Covered since by [the rocks](rocks.md): asset-tooling's
  rock kits placed by geology. The kit pieces take `stone-rough` on their own
  UVs (at the kit's metres per UV) and the moss above; the world-mapped rock
  material and the stand-ins it drew are gone since #194.

## Pipeline warm-up (#157)

render-engine #322 compiles material pipelines in the background on WebGPU
and lets a game declare materials before it adds them. Every lane now
compiles what the scene draws before the river route flies:

- **WebGPU** (`apps/web-render`): `Renderer::set_async_pipelines(true)`, then
  `Renderer::warm_up` with `ChunkScene::warmup`. That covers the world's
  materials, the water, the sky and the dressed ground. It
  runs again when the meadow or outpost kit, the light or the quality changes.
  A draw whose pipeline is still compiling is skipped, not stalled on.
- **WebGL 2**: three-lighting's `Lighting.prepareMaterials` compiles the
  dressed layers on a stand-in map under each new light. A program depends
  on the dressing's features, not on its map, so the real maps compile
  nothing.
- **Native**: the same `ChunkScene::warmup` before the first frame, in the
  route and the windowed viewer. The route reports it as `warmUp`.

The dressing's features are uniform branches of one lit shader, so the maps
no longer add a pipeline. The river route therefore no longer waits for them.
Instead it waits for `RenderLane.pipelinesPending()` to reach 0. The route
script also records the startup's longest animation frame (`startupFrames`).

Evidence: the river route at 1920 × 1080 on seed `green hills`, RTX 3060 Ti.
Each run started with a cold driver shader cache (`__GL_SHADER_DISK_CACHE=0`)
and, in the browser, a fresh Chromium profile. Load averages were 17 to 32
from other agents. The WebGL 2 lane after the change ran twice. Startup is
the time from navigation to the first route frame. Natively, it is the
initial load plus either the first frame or the warm-up.

| | Startup | Longest startup frame | Longest flight frame | Flight frame p95 |
| --- | --- | --- | --- | --- |
| Native, before | 0.18 s load, then a 25.5 s first frame | 25.5 s | 25.5 s (frame 0) | 65.6 ms |
| Native, after | 0.10 s load + 24.5 s warm-up (30 pipelines) | 24.5 s | 69 ms | 15.6 ms |
| WebGPU, before | 8.1 s | 0.81 s | 6.3 s (others: 5.6 s, 3.3 s) | 12.9 ms |
| WebGPU, after | 13.2 s | 1.74 s | 1.36 s | 24 ms |
| WebGL 2, before | 7.0 s | 1.66 s | 0.49 s | 18.4 ms |
| WebGL 2, after | 11.1 / 10.2 s | 1.43 / 1.26 s | 0.50 / 0.80 s | 18.4 / 13.7 ms |

- **Native.** The compile moves from the first frame into the warm-up. The
  flight has no compile stall left, and its p95 falls from 66 to 16 ms.
- **WebGPU.** The multi-second compile stalls in the flight are gone: the
  longest frame falls from 6.3 s to 1.4 s. The route now waits for the
  background compile before it flies: settling took 9.7 s, against 2.0 s
  before. The remaining 1.4 s frame used 12.5 ms of page CPU, so the GPU
  process held it up. It is not identified.
- **WebGL 2.** No measured gain. Both runs after the change spent about 7 s
  loading, against 2.4 s before. Loading comes before settling, and settling
  itself took 4.1 and 3.1 s, against 4.6 s before. The cause is not isolated;
  the stand-in preparation during loading is one candidate. Runs were limited
  to save GPU time on a shared machine.

## Textured ground

The ground in the native viewer and both browser lanes is textured with
asset-tooling's `greyhaven-terrain` set. It holds scanned CC0 ground materials
from Poly Haven: KTX2 colour (height in alpha), normal and ARM maps per layer,
and a descriptor that gives each layer's tile size and mean colour. Fetch it
with `apps/web-three/scripts/fetch-terrain-kit.sh`; it is required (#194): without it the viewer
stops and the page shows an error. `--plain-ground` and `?ground=plain` keep the vertex colours on
purpose. The Pages build fetches it.

- **Layers.** render-engine's layered surface (`StandardMaterial::layered`,
  render-engine #393, docs/layered-materials.md there) blends four layers,
  mapped triplanar in the world so they run on across chunks:
  - grass everywhere (`forrest_ground_01`, 2 m a tile);
  - the forests' leaf litter (`forest_leaves_02`, 3 m);
  - the banks' gravel (`rocks_ground_02`, 2 m);
  - exposed rock (`rock_face_03`, 2.7 m).

  Each layer brings its own normal map. Its roughness is the mean of its ARM
  map. The ground therefore takes no detail normal while textured.
- **Hex tiling.** Each layer is hex tiled (render-engine#550,
  `SurfaceLayer::stochastic: Stochastic::Hex`): every read blends three
  randomly offset and rotated copies of the layer's maps on a triangle
  lattice, the higher detail (the colour map's alpha as height) winning at the
  seams, so the tiles' repeat does not show from the air. The parameters are
  the ones the set declares per layer (`sampling`: `stochastic: hex`, free
  rotation, `weight: height`, one repeat a lattice cell), with render-engine's
  defaults for the rest (exponent 7, contrast 0.6, copies under 1e-3
  skipped). `GroundLayers::load` reads them (`ground_stochastic`, a bridge
  until render-engine#554). Each layer has its own seed
  (`GROUND_HEX_SEEDS`): grass and gravel share the 2 m tile, and layers
  sharing a seed and a tile share the lattice.
- **The ways' layers** (#266, [settlements](settlements.md#way-kinds-smooth-roads-and-denser-cores-266)).
  `GroundLayers::load` also puts the set's layers for the way surfaces
  (`WaySurface::layer`: gravel, `path` for trodden earth, mud and cobble,
  asset-tooling#1184) into the same texture arrays, each hex-tiled one with a
  seed of its own (`WAY_HEX_SEEDS`); the cobbles are untiled, as the set
  declares. Gravel shares the ground's
  maps. `worldgen-scene`'s ways layer draws each road, street and lane
  ribbon with one material per surface over the ground. A surface the rules
  draw that the set lacks is an error naming the fetch script.
- **Masks.** Each terrain vertex carries four mask bytes (`_SURFACE_MASK`). Red
  is the litter under the kits' crowns (`worldgen_forest::floor_canopy`, only
  where the forest kits draw). Green and blue come from `worldgen-core`:
  `ChunkSnapshot::ground` gives each lattice vertex its exposed rock (steep
  slopes and the heights, where `terrain_color` paints rock) and its bank
  gravel (the bed, the waterline and the low beaches, where `shore_color`
  lays gravel). Both are softened across their thresholds so the layers
  blend. Like the wetness, `ground` is presentation only and outside the
  same-seed digest.
- **Slopes.** Between a rise of 0.7 and 1.1 m a metre the meadow's grass
  thins out, and over the same range the ground's colour goes from its biome's
  green to earth, then between 1.0 and 1.4 to rock, as much as the rock layer
  covers (`ground_color`, `exposed_rock`). Before, the biome's green lay bare
  up to a slope of 1.35 and turned to rock in one step. As a tint of the brown
  textures that green came out blue-green. The far terrain and the map colour
  slopes by the same rule. Slope-driven layers are the usual terrain material,
  as in Unreal's and Unity's. The biomes' greens also hold less blue than they
  did: flat ground without grass was minty as well.

  ![Steep ground before and after, on WebGL 2](acceptance/steep-ground/before-after.jpg)
- **Colour.** The vertex colours (biome, shore, litter and the grass field's
  tint) become a tint of the layers: each colour divided by the blend's mean
  colour at that vertex (render-engine's CPU reference,
  `LayeredSurface::shares`). The textures add detail, while the ground keeps
  its colour on average, and it still meets the far terrain, which draws the
  colours alone. `worldgen-scene`'s `GroundLayers` computes it for the native
  viewer and both browser lanes (on WebGL 2 the mirrored `World` carries the
  tinted meshes, #193). Since render-engine#552 the layers' colour and normal
  maps are the two texture arrays of a `LayerLibrary`, which `GroundLayers::load`
  builds from the kit's maps (a bridge until render-engine#554).
- **Meshes.** Compact vertices carry no masks, so textured terrain chunks
  upload as ordinary meshes.
- **Before/after.** The native route takes `--plain-ground`, and the page and
  the browser route script take `?ground=plain` / `--plain-ground`. These keep
  the vertex colours for before captures.

### Evidence

The scene acceptance route ran natively and in both browser lanes on seed
`green hills` at 1920 × 1080, quality high and daylight, on an RTX 3060 Ti,
with the review view of the old beech (`--view 46.5,-7.9,255,10`). The before
captures are the same build with the plain ground.

The bank and the forest floor, before (left) and after (right), natively:

![Close-ups](acceptance/textured-ground/close-ups.jpg)

The layers without the grass field, natively: a gravel bank with sand-coloured
beaches, and the meadow's grass layer beside a boulder:

![Without the grass field](acceptance/textured-ground/without-grass.jpg)

Views after (rows: native, WebGPU, WebGL 2):

![Views after](acceptance/textured-ground/views.jpg)

Before:

![Views before](acceptance/textured-ground/views-before.jpg)

Timings are medians of 120 frames per view, taken under the GPU lease. Only
the desktop's apps held the GPU before and after. The native lane ran two
alternating rounds of each, quoted as the faster with the spread; the browser
lanes ran one round each.

| GPU ms | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| Native, before | 5.86 (±0.01) | 6.01 (±0.02) | 5.31 (±0.01) | 7.48 (±0.00) | 7.90 (±0.06) |
| Native, after | 5.90 (±0.08) | 6.09 (±0.02) | 5.38 (±0.03) | 7.56 (±0.00) | 7.98 (±0.02) |
| WebGPU, before | 6.63 | 6.82 | 6.24 | 8.74 | 9.08 |
| WebGPU, after | 6.76 | 6.94 | 6.34 | 8.61 | 9.21 |
| WebGL 2 wall, before | 14.2 | 15.6 | 13.2 | 16.7 | 20.8 |
| WebGL 2 wall, after | 14.6 | 15.7 | 13.3 | 16.6 | 20.9 |

- **GPU.** The layered ground costs 0.04 to 0.10 ms natively and about 0.1 ms
  on WebGPU, mostly in the lit opaque pass (+0.05 to 0.07 ms natively). On
  WebGL 2 the wall times moved within the lane's run-to-run spread.
- **Memory.** Four 1024² colour maps and four 512² normal maps with their
  mips take 28 MiB as RGBA8. The native process's peak VRAM went from 786 to
  1042 MiB. It stayed at 1042 MiB with the masks left out and compact meshes
  kept, so the textures cause the jump, not the meshes; it is most likely
  allocator granularity, not 256 MiB of new resources. The browser's GPU
  process peak rose 92 MiB on WebGPU and 24 MiB on WebGL 2.
- **Download.** About 3 MB of KTX2 (the four layers' colour, normal and ARM
  maps) of the set's 5.3 MB.
- **Same seed.** Generation is unchanged: `ground` is new presentation data
  beside the snapshot, and the colours, heights and collision are untouched.

### Hex tiling (render-engine#550)

Before, the grass layer's bright tufts sat on a regular 2 m grid seen from
the air. With hex tiling the grid is gone on every lane, and up close the
twigs, grit and pebbles stay as sharp. The stills were taken from 40 m up
over a meadow and a gravel bank (`--view -90,-150,-125,-43,40`) and up close
with the grass field off. Rows are native, WebGPU and WebGL 2; columns are
before and after
([acceptance](acceptance/mirror-hold-hex-ground/README.md)):

![From the air, detail](acceptance/mirror-hold-hex-ground/from-above-detail.jpg)

![Up close](acceptance/mirror-hold-hex-ground/up-close-view.jpg)

- **GPU.** Natively, +0.03 to +0.20 ms a view against the same render-engine
  without hex tiling, mostly in the lit opaque pass. On WebGPU, −0.08 to +0.24
  ms. The ground's three world projections cost more than render-engine's
  one-projection figure (0.31 → 0.41 ms).
- **Compile time.** None added since render-engine#563, which reads the
  layers in one loop: the native warm-up of 58 pipelines takes 5.9–6.4 s
  against 6.1–6.2 s without hex tiling (6.6 s on render-engine `da47d02`), and
  the WebGPU first visit's fastest startup 17.8 s against 17.7 s.

### Not covered

- **More layers.** render-engine blends a base and three overlays on the
  ground, so the set's path, mud and sand layers are unused there; path and
  mud draw the ways' own surfaces (#266). On the ground, mud and sand are
  covered by the gravel layer with the shore's colours, and the wetness sheen
  stays on top.
