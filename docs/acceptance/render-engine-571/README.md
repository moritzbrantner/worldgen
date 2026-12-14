# WebGL 2 after render-engine#571: pooled grass pages, grass uploads in `prepare`

render-engine moves `9db555c` → `2618456` and three-lighting `fd02975` → `28e2e14`. That is one
change, render-engine#571 (PR render-engine#574). three-lighting's `GrassField` gives its pages
power-of-two sizes and keeps a released page's buffers for the next page of its size. Every page
shares one index buffer and one positions buffer. The grass is uploaded in `WorldMirror.prepare`,
within the upload budget, instead of in `Lighting.render`. `WorldMirror` also keeps a dropped
batch's `InstancedMesh` (64 per kind) for the next batch of its kind, so dropping a batch no
longer disposes it. The other two commits between the revisions are dependency updates. No Rust
crate changed, and worldgen's code is untouched; the new `GrassField` API
(`uploadBudget`, `appended`, `GrassWork.pages`) is not used.

The question was whether the 50–110 ms render stalls that
[#570](../render-engine-570/README.md#the-webgl-2-flight) traced to the grass field's buffers
are gone.

**Setup.** As in #570: one RTX 3060 Ti (NVIDIA 595.112.07), Ryzen 7 5700X, 1920 × 1080,
Chromium 160 (Playwright), seed `green hills`, grass pinned to medium (`--grass medium`), the
review view from the air (`--view=-90,-150,-125,-43,40`). Every run is a first visit with the
NVIDIA shader disk cache off. Captured on 2026-12-14. Two sides, with the same fetched kits:

- **main**: `3788b1e` (render-engine `9db555c`, three-lighting `fd02975`), built in its own clone;
- **this branch**: `main` with `2618456` / `28e2e14`.

The runs alternated (main, then branch, main, … six of each), each under `heavy --gpu` and the
timing lease. **All runs are contaminated**: Brave's GPU process was on the GPU throughout
([`apps.txt`](apps.txt)), and the CPU was shared, with load averages from 3.0 to 6.4. Each figure
is the fastest run, with the spread in brackets ([`browser-runs.txt`](browser-runs.txt)). Sums are
over all six runs of a side.

## The WebGL 2 flight

| River route flight | main | this branch |
| --- | ---: | ---: |
| Runs | 6 | 6 |
| Frame interval p50 (ms) | 8.5 (8.5–9.7) | **6.8** (6.8–8.0) |
| Frame interval p95 (ms) | 21.7 (21.7–23.4) | **17.7** (17.7–19.7) |
| Main-thread CPU p50 (ms) | 11.7 (11.7–12.4) | **8.8** (8.8–10.3) |
| Main-thread CPU p95 (ms) | 21.4 (21.4–23.0) | **18.2** (18.2–19.6) |
| Frames over 50 ms | 9 (9–14), 71 in all | 8 (8–13), 66 in all |
| of them, flight frames of 50–110 ms (from frame 100) | 35 in all | 33 in all |
| Frames whose `render` took over 50 ms | 1 (1–7), 26 in all | **0** (0–1), 4 in all |
| Frames whose `prepare` took over 50 ms | 0 (0–1), 1 in all | 3 (3–5), 23 in all |
| Worst flight frame (ms) | 283 (283–343) | 290 (290–314) |
| Startup (s) | 8.1 (8.1–10.0) | 8.0 (8.0–8.7) |
| Startup's longest frame (ms) | 599 (599–669) | 600 (600–651) |
| `prepare` p50 / p95 (ms) | 1.9 / 5.5 | **1.3 / 4.6** |
| `prepare` over the flight (s) | 3.98 (3.98–4.19) | 3.46 (3.46–3.92) |
| Most bytes one `prepare` uploaded (MiB, budget 16) | 3.2 | 10.2–15.3 |
| `render` p50 (ms) | 8.6 (8.6–9.0) | **6.8** (6.8–8.0) |
| `render` over the flight (s) | 16.8 (16.8–17.4) | **13.5** (13.5–15.0) |
| `apply` over the flight (s) | 1.32 (1.32–1.40) | **0.70** (0.70–0.88) |
| Draws a frame, p50 | 1060 (1060–1066) | 1047 (1047–1051) |
| Whole-GPU memory added (MiB) | 1041 (1041–1077) | 1080 (1080–1111) |

GL buffers, counted in one untimed run a side by wrapping the WebGL 2 context's buffer calls
([`gl_buffers.py`](gl_buffers.py), [`webgl2-flight-profile.txt`](webgl2-flight-profile.txt)):

| Over the flight | main | this branch |
| --- | ---: | ---: |
| GL buffers created | 64 190 | **21 516** |
| of them in `Lighting.render` | 16 812 | **81** |
| GL buffers deleted | 56 441 | 19 968 |
| `bufferData` in `Lighting.render` (MiB) | 861 | **0.2** |
| `bufferData` + `bufferSubData` in `prepare` (MiB) | 97 | 1 066 |
| `bufferData` + `bufferSubData`, all steps (MiB) | 1 265 | 1 072 |

- **The common frame is cheaper.** Against `main` the median frame is 1.7 ms shorter (−20 %),
  the p95 4.0 ms, and main-thread CPU 2.9 ms less at the median. `render` takes 1.8 ms less at
  the median and 3.3 s less over the flight, and `apply` halves (no `InstancedMesh.dispose`, so
  three no longer walks every geometry's binding states: `releaseStatesOfObject` 504 → 53 ms in
  the profiled `apply`). `prepare`'s median falls too, although it now carries the grass. The GL
  buffers created fall by two thirds, and `Lighting.render` creates almost none.
- **The 50–110 ms stalls are not gone; they moved into `prepare`.** Six runs a side have 35 flight
  frames of 50–110 ms on `main` and 33 on the branch. On `main`, 24 of them were spent in
  `Lighting.render`; on the branch, 28 are spent in `prepare`. Those `prepare`s upload up to
  13.1 MiB (most 4–10 MiB), within the 16 MiB budget, against at most 3.2 MiB in any frame on
  `main`. They fall in the stretches where `main`'s render stalls fell (frames 445–571 and
  1050–1085). The grass bytes still go up in bursts, now on the budget's schedule instead of the
  render's. Frames over 50 ms in all: 71 → 66, inside the run-to-run spread.
- **The worst frames** are unchanged: 283–343 ms at flight frames 66–67 and 102–104 on both
  sides, where programs compile, and 170–230 ms at frame 79 (in `render` on `main`, in
  `prepare` on the branch).

## Where the time goes

A CPU profile of one flight per side on unminified builds
([`webgl2-flight-profile.txt`](webgl2-flight-profile.txt)), recorded with
[`profile_route.py`](../mirror-hold-hex-ground/profile_route.py). One profiled run a side is
noisy; the timed runs above carry the numbers.

| One 30 s flight (s) | main | this branch |
| --- | ---: | ---: |
| `WorldMirror.prepare` | 4.39 | 4.40 |
| of it, `#settle` | 3.37 | 2.84 |
| of it, `#uploadGrass` | – | 0.74 |
| of it, `GrassField.update` | 0.97 | 0.80 |
| of it, in WebGL calls | 1.19 | 1.62 |
| `Lighting.render` | 21.2 | 21.6 |
| of it, in WebGL calls | 4.93 | 3.38 |
| of that, `bufferData` | 0.50 | – |
| `WorldMirror.apply` | 1.48 | 1.00 |

`prepare`'s WebGL time now includes the grass's `bufferData` (0.62 s) and more `bufferSubData`.
In this profile `Lighting.render`'s WebGL calls take 1.5 s less but its JavaScript 2.0 s more;
the timed runs show `render` 3.3 s shorter over the flight, so the profiled run is not
representative there.

## The other lanes

- **Native** (one route on the branch, [`native-run.txt`](native-run.txt)): same-seed snapshot
  `2362f6fc1693b35d` and collision `e4e6cc76bacd6833`, unchanged. No errors, 58 pipelines warmed.
  render-engine#571 changes only three-lighting, so the native viewer draws what it did. GPU
  medians of 4.13–6.71 ms a view are within 0.2 ms of #570's.
- **WebGPU** (one route on the branch, `after/webgpu1` in
  [`browser-runs.txt`](browser-runs.txt)): no page errors. Flight p50 / p95 3.8 / 14.9 ms; GPU
  4.03–7.54 ms a view, as #570's 4.05–7.59 ms.

## Not verified

- That the `prepare` stalls wait on Chromium's GPU process for the grass bytes: no GPU-process
  trace was taken. A smaller upload budget (`?mirrorUpload=`) would spread those bytes over
  more frames, but it was not tried.
- WebGPU and native were not timed against `main`. The upload budget sweep was not run again.
- The GL buffer counts come from one instrumented run a side, which was not timed.
- Firefox and other GPUs were not run.
