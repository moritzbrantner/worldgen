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
  `apps/web-three/scripts/fetch-surface-detail.sh`. Without it, nothing else
  changes. The Pages build fetches it.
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

- **Textured ground.** The ground keeps its vertex colours. Asset-tooling has
  published no albedo set for grass, soil, gravel and rock, so there is nothing
  to blend by slope, moisture and biome yet. The detail normals and wetness
  above are the part of #127 the published assets support.
- **Rock meshes.** Covered since by [the rocks](rocks.md): asset-tooling's
  rock kits placed by geology. The kit pieces take `stone-rough` on their own
  UVs (at the kit's metres per UV) and the moss above; the world-mapped rock
  material stays for the stand-ins of pieces whose kit is not fetched.

## Pipeline warm-up (#157)

render-engine #322 compiles material pipelines in the background on WebGPU
and lets a game declare materials before it adds them. Every lane now
compiles what the scene draws before the river route flies:

- **WebGPU** (`apps/web-render`): `Renderer::set_async_pipelines(true)`, then
  `Renderer::warm_up` with `ChunkScene::warmup`. That covers the world's
  materials, the water, the sky and the dressed ground, rocks and trunks. It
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
