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
  material features.
- **Memory.** Three 512² maps with mips, 4 MiB as RGBA8. Native process VRAM
  went from 464 to 466 MiB.
- **Same seed.** The snapshot and collision digests are unchanged
  (`2b7cfe147375b82b`, `e4e6cc76bacd6833`).

## Not covered

- **Textured ground.** The ground keeps its vertex colours. Asset-tooling has
  published no albedo set for grass, soil, gravel and rock, so there is nothing
  to blend by slope, moisture and biome yet. The detail normals and wetness
  above are the part of #127 the published assets support.
- **Rock meshes.** The rocks are still the generated grey polyhedra, partly
  sunk. No kit of varied rock meshes is published for worldgen to place.
