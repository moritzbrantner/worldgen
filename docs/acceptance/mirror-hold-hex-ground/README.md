# The mirror holds batches itself, and the ground is hex tiled (render-engine#558, #550)

The scene acceptance route ([scene acceptance](../../scene-acceptance.md)) before and after two
render-engine features landed in worldgen. Hardware: one RTX 3060 Ti (NVIDIA 595.112.07) at
1920 × 1080, quality `high`, daylight at 10.5 h, Chromium 159 (Playwright), seed `green hills`.
Captured on 2026-12-13. Every run read the same fetched kits and flew one review view from the
air, `--view -90,-150,-125,-43,40`: 40 m above a meadow and the river's gravel banks, looking
down 43°.

- **Before** ([`before/`](before/)): `main` at `8262fbc` (render-engine `da47d02`, three-lighting
  `74424d0`), plus only the commit that adds the review view's height (`7cba5e1`, which draws
  nothing differently). The WebGL 2 lane still uses `holdUncompiled`.
- **After** ([`after/`](after/)): this branch (render-engine `ef40271`, three-lighting `144f871`).

Native timed runs alternated before, after, before, after, and so did the browser runs. GPU
timings ran under the machine's GPU lock (`heavy --gpu`) and timing lease
(`flock ~/.cache/gpu-timing.lock`). **All runs are contaminated**: an idle Blender (pid 390866)
and Brave's GPU process held contexts throughout, and at the start another session's viewer was
also running ([`apps.txt`](apps.txt)). Times are quoted as the faster of the two runs, with the
other run in brackets or as the spread.

## Hex-tiled ground

`GroundLayers` gives grass, forest litter, gravel and rock the hex tiling the terrain set
declares per layer (`sampling`: hex, free rotation, height weight, one repeat a cell). Each
layer gets its own seed, and render-engine's defaults cover the rest
([ground dressing](../../ground-dressing.md#textured-ground)).

**From the air.** Before, the grass layer's bright tufts sit on a regular 2 m grid across the
whole meadow, on all three lanes. After, the grid is gone.

![From the air: rows native, WebGPU, WebGL 2; before | after](from-above.jpg)

The meadow at full resolution:

![From the air, detail](from-above-detail.jpg)

**Up close.** The detail survives: twigs, grit and pebbles are as sharp after as before. Close
to the camera the seams blend by height, so no blur shows. These stills are taken with the
grass field off (`--grass off`), so the ground shows. The first sheet stands on the water
view's bank and looks 35° down (`--view -126.4,-206,50,-35`). The second is the `grass` view.
Both sheets are crops of the lower middle of the frame.

![Up close, standing on the bank: before | after](up-close-view.jpg)

![Up close, the grass view's ground: before | after](up-close-grass.jpg)

The parameters are the kit's, with render-engine's defaults. Both checks passed with them, so
no other tuning was tried.

### GPU time at the views

Medians of 120 frames ([`native-runs.txt`](native-runs.txt),
[`browser-runs.txt`](browser-runs.txt)):

| GPU ms | water | grass | rock | house | landscape | from the air |
| --- | --- | --- | --- | --- | --- | --- |
| Native, before | 5.89 (±0.02) | 6.14 (±0.02) | 5.46 (±0.03) | 7.58 (±0.04) | 8.01 (±0.02) | 4.34 (±0.01) |
| Native, after | 6.07 (±0.02) | 6.36 (±0.01) | 5.62 (±0.04) | 7.80 (±0.01) | 8.10 (±0.06) | 4.56 (±0.01) |
| WebGPU, before | 6.68 (6.80) | 6.98 (7.00) | 6.42 (6.47) | 8.59 (8.81) | 9.10 (9.10) | 5.40 (5.43) |
| WebGPU, after | 6.92 (7.10) | 7.30 (7.31) | 6.66 (6.69) | 8.97 (9.01) | 9.22 (9.28) | 5.64 (5.65) |

- **Natively** hex tiling costs +0.09 to +0.23 ms a view. Most of it is in the lit opaque pass:
  +0.24 ms from the air (1.75 → 1.99 ms) and +0.20 ms at the grass view. render-engine
  measured +0.10 ms (0.31 → 0.41 ms) for a four-layer ground with one projection. worldgen's
  ground is mapped in the world (three projections), where it measured 0.37 → 0.64 ms.
- **On WebGPU** the cost is +0.12 to +0.38 ms a view. The flight's interval is unchanged
  (p50 / p95 4.1–4.2 / 15.8–15.9 ms before, 4.3–4.4 / 16.3–16.4 after).
- **WebGL 2** has no GPU timer. Its read-back wall times move by up to 14 ms between the two
  `main` runs (landscape 33.6 and 19.8), so they say nothing about hex tiling's cost.
- **Pipeline compile time.** This regression is filed upstream as render-engine#563. Native
  warm-up of the same 58 pipelines took 4.46 and 4.73 s before and 9.87 and 10.25 s after. On
  WebGPU, the settle before the route's first frame took 6.8 and 6.8 s before and 22.4 and
  11.9 s after, so the startup went from 8.6 and 11.4 s to 24.2 and 13.8 s.
- **Same seed.** Generation is unchanged: snapshot `a116110a3938d64c` and collision
  `e4e6cc76bacd6833` on both sides.

## WebGL 2: the mirror holds batches itself

The lane's `holdUncompiled` bridge is gone. `new WorldMirror({ renderer, uploadBudget })` now
holds a batch until its programs have linked and its resources are uploaded.
`pipelinesPending` reads `mirror.pending`, and the route's stills wait for 0.

### The upload budget

One WebGL 2 route per budget, on this branch (`?mirrorUpload=`,
[`upload-budget.txt`](upload-budget.txt)):

| MiB a frame | startup (s) | longest startup frame (ms) | flight p50 / p95 (ms) | frames over 50 ms | worst flight frame (ms) |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 4 | 6.50 | 484 | 7.8 / 19.4 | 15 | 168 |
| **16** | **6.06** | **414** | **7.5 / 19.3** | **14** | **168** |
| 64 | 7.01 | 523 | 7.6 / 21.6 | 12 | 128 |
| none | 6.94 | 650 | 15.3 / 28.4 | 13 | 99 |

The default stays at three-lighting's 16 MiB (`MIRROR_UPLOAD_MIB`). It started fastest and drew
the flight like 4 and 64 MiB. With no budget, the startup's longest frame uploaded 170 MB at
once and the flight's median doubled.

### Against `main`

| WebGL 2, river route flight | before | before2 | after | after2 |
| --- | ---: | ---: | ---: | ---: |
| Frame interval p50 / p95 (ms) | 8.2 / 19.9 | 6.9 / 19.0 | 8.2 / 20.4 | 7.3 / 20.3 |
| Main-thread CPU p50 / p95 (ms) | 10.3 / 19.7 | 9.6 / 19.6 | 10.3 / 20.5 | 10.1 / 21.0 |
| Frames over 50 ms | 12 | 11 | 13 | 16 |
| Worst flight frame (ms) | 156 | 165 | 180 | 157 |
| Startup (s), its longest frame (ms) | 6.3, 495 | 8.5, 1070 | 6.6, 624 | 6.4, 560 |
| Whole-GPU memory added (MiB) | 1012 | 1020 | 1069 | 1102 |

#201 measured `main` at 13–17 frames over 50 ms, a worst streaming frame of 209–497 ms and a
6.4–6.6 s startup. On this day's machine `main` drew 11–12, 156–165 ms and 6.3–8.5 s. The
mirror's holding matches the bridge: the flight is the same within the runs' spread, and the
startup's longest frame is now one `prepare` that starts 6 programs (622 and 440 ms).

### Where the hitches are

`frames.csv` now carries each WebGL 2 frame's `prepareMs`, `renderMs`, `compiles`,
`heldUploadBytes` and the context's `programs`. On every flight frame over 50 ms, `apply` took
at most 7.3 ms and `prepare` at most 6.3 ms. 12 of 13 and 14 of 16 of those frames spent most
of their time in three-lighting's `Lighting.render` (38–167 ms), and the context's program
count rose from 54 to 65 during the flight.

A CPU profile of one flight ([`webgl2-render-profile.txt`](webgl2-render-profile.txt), recorded
with [`profile_route.py`](profile_route.py)) found 11 stretches of `render` over 40 ms, 855 ms
in all:

- `bufferData` (338 ms) and `bufferSubData` (89 ms): the instance attributes of shown batches,
  re-uploaded at draw after their rows changed, outside the upload budget;
- `getUniformBlockIndex` (192 ms): a program's first use waiting for its link;
- `getProgramInfoLog` (112 ms): a shadow-pass program compiled inside `render`.

These are the mirror's, not worldgen's chunk lifecycle: worldgen's `apply` and the worker's
frames stay small. They are filed as render-engine#564. Batching by mesh and material with no
cells (`mirrorCell=inf`, render-engine#560) makes each re-upload a whole batch.

## Not verified

- The before and after builds also differ by the render-engine bump (`da47d02` → `ef40271`).
  render-engine measured +1–4 % for layers without hex tiling in its worst case. The GPU
  deltas above include that, so they are not hex tiling's alone.
- Firefox and other GPUs were not run.
