# The mirror holds batches itself, and the ground is hex tiled (render-engine#558, #550)

The scene acceptance route ([scene acceptance](../../scene-acceptance.md)) before and after two
render-engine features landed in worldgen. Hardware: one RTX 3060 Ti (NVIDIA 595.112.07), Ryzen 7
5700X, at 1920 × 1080, quality `high`, grass pinned to `medium` on both sides (`--grass medium`,
`?grass=medium`), daylight at 10.5 h, Chromium 160 (Playwright), seed `green hills`. Captured on
2026-12-13. Every run read the same fetched kits and flew one review view from the air,
`--view -90,-150,-125,-43,40`: 40 m above a meadow and the river's gravel banks, looking down 43°.

- **Before** ([`before/`](before/)): `main` at `9c67999` (render-engine `da47d02`, three-lighting
  `74424d0`), plus only the commit that adds the review view's height (`7cba5e1`, which draws
  nothing differently). The WebGL 2 lane still uses `holdUncompiled`.
- **Bump** (no sheets): the same with only render-engine moved to `7daa214` (and three-lighting to
  `1a484bf`), no hex tiling. It separates what hex tiling costs from what the bump changes.
- **After** ([`after/`](after/)): this branch (render-engine `7daa214`, three-lighting `1a484bf`).

Every run is a first launch: the NVIDIA driver's shader disk cache was off
(`__GL_SHADER_DISK_CACHE=0`). With it on, whatever another session had compiled came back from it
(`main`'s 58 pipelines warmed up in 0.13 s), so the cold runs would not have been cold. Browser
runs start from an empty profile (a first visit). Runs alternated (before, after, before, after),
each under the machine's GPU lock (`heavy --gpu`) and timing lease
(`flock ~/.cache/gpu-timing.lock`). **All runs are contaminated:** Brave's GPU process held a
context throughout, and other sessions' viewers were on the GPU just before three of the runs
([`apps.txt`](apps.txt)). Each figure is the fastest run, with the spread in brackets
([`native-runs.txt`](native-runs.txt), [`browser-runs.txt`](browser-runs.txt)).

## Hex-tiled ground

`GroundLayers` gives grass, forest litter, gravel and rock the hex tiling the terrain set
declares per layer (`sampling`: hex, free rotation, height weight, one repeat a cell). Each
layer gets its own seed, and render-engine's defaults cover the rest
([ground dressing](../../ground-dressing.md#textured-ground)).

**From the air.** Before, the grass layer's bright tufts sit on a regular 2 m grid across the
whole meadow, on all three lanes. After, the grid is gone.

![From the air: rows native, WebGPU, WebGL 2; before | after](from-above.jpg)

The meadow natively at full resolution:

![From the air, detail](from-above-detail.jpg)

**Up close** (taken earlier, on render-engine `ef40271`, and not taken again). The detail
survives: twigs, grit and pebbles are as sharp after as before. Close to the camera the seams
blend by height, so no blur shows. These stills are taken with the grass field off
(`--grass off`), so the ground shows. The first sheet stands on the water view's bank and looks
35° down (`--view -126.4,-206,50,-35`). The second is the `grass` view. Both sheets are crops of
the lower middle of the frame.

![Up close, standing on the bank: before | after](up-close-view.jpg)

![Up close, the grass view's ground: before | after](up-close-grass.jpg)

### Startup

render-engine#563 (`7daa214`) reads the layers in one loop, so a hex-tiled ground compiles what a
plain one does. Before it, this branch doubled the native warm-up (4.5 → 10.2 s) and lengthened
the WebGPU startup (8.6–11.4 → 13.8–24.2 s).

| | before | bump | after |
| --- | ---: | ---: | ---: |
| Native warm-up, 58 pipelines, no cache (s) | 6.61 (6.61–6.63) | 6.11 (6.11–6.16) | 5.94 (5.94–6.43) |
| Native warm-up from `--pipeline-cache` (s) | 0.13 | | 0.14 |
| WebGPU startup, first visit (s) | 18.1 (18.1–18.7) | 17.7 (17.7–18.0) | 17.8 (17.8–21.9) |
| of it, the settle before the first route frame (s) | 16.1 (16.1–16.6) | 15.6 (15.6–16.0) | 15.8 (15.8–20.0) |

- **Natively** the branch now warms up 10 % faster than `main`, and as fast as the bump alone
  (−3 %, inside the after runs' spread). Hex tiling adds nothing. The bump's own speed-up is #563
  reading every layered surface in one loop.
- **On WebGPU** the fastest runs are within 2 % of each other. Two of the four after runs were
  slower (20.6 and 21.9 s, both in the first round); the other two were 17.8 and 18.3 s. No before
  or bump run was that slow; the cause was not found.
- **The pipeline cache** (2.8 MB on both sides) brings the native warm-up to 0.13–0.14 s.

### GPU time at the views

Medians of 120 frames:

| GPU ms | water | grass | rock | house | landscape | from the air | flight p50 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Native, before | 5.26 | 5.27 | 4.36 | 6.41 | 5.89 | 3.84 | 5.62 |
| Native, bump | 5.32 | 5.35 | 4.37 | 6.55 | 5.98 | 3.91 | 5.83 |
| Native, after | 5.48 | 5.53 | 4.54 | 6.66 | 6.01 | 4.11 | 5.70 |
| WebGPU, before | 5.90 | 5.99 | 5.17 | 7.32 | 6.97 | 4.84 | |
| WebGPU, bump | 5.96 | 6.03 | 5.43 | 7.37 | 7.08 | 4.93 | |
| WebGPU, after | 6.17 | 6.27 | 5.35 | 7.48 | 7.14 | 5.12 | |

- **Natively** the branch costs +0.12 to +0.27 ms a view against `main`, and +0.03 to +0.20 ms
  against the bump alone. Most of it is in the lit opaque pass: 1.48 → 1.75 ms from the air. The
  native spreads are within 0.04 ms but for one bump run.
- **On WebGPU** it costs +0.16 to +0.28 ms a view against `main`, and −0.08 to +0.24 ms against
  the bump. The flight's interval is unchanged (p50 / p95 3.8–3.9 / 13.9–14.5 ms before,
  3.9–4.1 / 14.8–15.1 after).
- **WebGL 2** has no GPU timer, and its read-back wall times at the views match within 1.3 ms
  ([`before/summary.md`](before/summary.md), [`after/summary.md`](after/summary.md)).
- **Same seed.** Generation is unchanged: snapshot `2362f6fc1693b35d` and collision
  `e4e6cc76bacd6833` on every side.

## WebGL 2: the mirror holds batches itself

The lane's `holdUncompiled` bridge is gone. `new WorldMirror({ renderer, uploadBudget })` now
holds a batch until its programs have linked and its resources are uploaded.
`pipelinesPending` reads `mirror.pending`, and the route's stills wait for 0. Since
render-engine#564 (`ed6ef3b`), three-lighting compiles and first uses every program in `prepare`,
not in `Lighting.render`. It also uploads the edits to shown batches' instances there, within
the budget.

### Against `main`

| WebGL 2, river route flight | before | before2 | after | after2 |
| --- | ---: | ---: | ---: | ---: |
| Frame interval p50 / p95 (ms) | 6.6 / 20.0 | 6.5 / 18.6 | 9.5 / 24.3 | 9.6 / 24.4 |
| Main-thread CPU p50 / p95 (ms) | 10.5 / 19.8 | 9.3 / 19.9 | 12.9 / 23.6 | 13.0 / 23.6 |
| Frames over 50 ms | 9 | 15 | 7 | 6 |
| Worst flight frame (ms) | 288 | 306 | 265 | 290 |
| Startup (s), its longest frame (ms) | 7.5, 1080 | 7.2, 868 | 7.7, 600 | 8.1, 617 |
| Whole-GPU memory added (MiB) | 983 | 1047 | 1065 | 1081 |

Against `main`, the branch has fewer long frames and a shorter longest startup frame. Its steady
frame is about 3 ms slower, though: the median frame spends 4.6–4.7 ms in `prepare` (p95 10.0 ms)
and 7.3 ms in `render`. On render-engine `ef40271`, before #564 (and with high grass), the branch
drew this flight at p50 7.3–8.2 ms and 10.1–10.3 ms of CPU, with 13–16 frames over 50 ms. So #564
removed long frames and added a per-frame cost.

### Where the time goes

`frames.csv` carries each WebGL 2 frame's `prepareMs`, `renderMs`, `compiles`,
`heldUploadBytes` and the context's `programs`. The 13 flight frames over 50 ms in the two after
runs fall into three kinds:

- 4 spend most of their time in `Lighting.render` (63–155 ms), and none compiles;
- 1 spends 168 ms in `prepare`;
- 8 start one to three compiles in `prepare`, but `apply`, `prepare` and `render` together take
  at most 18 ms of their 77–290 ms. The rest is outside the frame's JavaScript, presumably the
  GPU process compiling: this Chromium has no `KHR_parallel_shader_compile`.

The context's program count still rises from 59 to 66 during the flight.

A CPU profile of one flight ([`webgl2-flight-profile.txt`](webgl2-flight-profile.txt), recorded
with [`profile_route.py`](profile_route.py)) puts 9.1 s of 30 s in `WorldMirror.prepare`. Of that,
5.7 s is the stand-in draw three-lighting renders to upload buffers (`#uploadBuffers`). Each upload
builds a fresh wrapper geometry and stand-in. three.js sorts the stand-ins, so it computes each
instanced stand-in's bounding sphere from scratch over all its instances
(`computeBoundingSphere` 3.1 s, `setFromBufferAttribute` 1.9 s). Each upload also creates and
deletes the stand-ins' vertex arrays. That is three-lighting's, not worldgen's chunk lifecycle:
`apply` takes 1.6 s of the profile.

### The upload budget

Measured before render-engine#564 moved the instance edits into the budget; not measured again.
One WebGL 2 route per budget, on this branch then (three-lighting `144f871`,
`?mirrorUpload=`, [`upload-budget.txt`](upload-budget.txt)):

| MiB a frame | startup (s) | longest startup frame (ms) | flight p50 / p95 (ms) | frames over 50 ms | worst flight frame (ms) |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 4 | 6.50 | 484 | 7.8 / 19.4 | 15 | 168 |
| **16** | **6.06** | **414** | **7.5 / 19.3** | **14** | **168** |
| 64 | 7.01 | 523 | 7.6 / 21.6 | 12 | 128 |
| none | 6.94 | 650 | 15.3 / 28.4 | 13 | 99 |

The default stays at three-lighting's 16 MiB (`MIRROR_UPLOAD_MIB`). It started fastest and drew
the flight like 4 and 64 MiB. With no budget, the startup's longest frame uploaded 170 MB at
once and the flight's median doubled.

## Not verified

- The up-close stills and the upload budget sweep were not taken again on render-engine
  `7daa214`.
- Why two of the four after WebGPU startups were 10–17 % slower than the slowest before run.
- That the long WebGL 2 frames whose JavaScript is short wait on the GPU process's compiles: no
  GPU-process trace was taken.
- Firefox and other GPUs were not run.
