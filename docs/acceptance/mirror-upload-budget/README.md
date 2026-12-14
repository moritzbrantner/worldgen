# WebGL 2: the mirror's upload budget now that the grass counts against it

[render-engine#571](../render-engine-571/README.md) moved the grass field's uploads into
`WorldMirror.prepare`, within the mirror's per-frame upload budget. The median frame fell, but the
flight's 50–110 ms stall frames did not: they moved from `Lighting.render` into `prepare`. Those
frames sent 4–13 MiB of grass under worldgen's 16 MiB budget (`MIRROR_UPLOAD_MIB`,
`apps/web-three/src/render/mirrorLane.ts`). The budget was last swept
([mirror-hold-hex-ground](../mirror-hold-hex-ground/README.md#the-upload-budget)) before the grass
counted against it. The question here: does a smaller budget remove the stalls?

**Setup.** As in #571: one RTX 3060 Ti (NVIDIA 595.112.07), Ryzen 7 5700X, 1920 × 1080,
Chromium 160 (Playwright), seed `green hills`, grass pinned to medium, the review view from the air
(`--view=-90,-150,-125,-43,40`). Every run is a first visit with the NVIDIA shader disk cache off.
Captured on 2026-12-14 on `main` `0de576f` (render-engine `2618456`, three-lighting `28e2e14`).
There was one build, and only `?mirrorUpload=` differed between runs.

Four budgets, 2, 4, 8 and 16 MiB, ran four rounds each. The order rotated round by round (2 4 8 16 |
16 8 4 2 | 4 16 2 8 | 8 2 16 4), and each run went under `heavy --gpu` and the timing lease. **All
runs are contaminated**: Brave's GPU process was on the GPU throughout ([`apps.txt`](apps.txt)),
and the one-minute load average ran from 2.2 to 5.1. Each figure is the fastest run, with the spread in
brackets ([`browser-runs.txt`](browser-runs.txt)). Sums are over all four runs of a budget.

## The sweep

| River route flight, WebGL 2 | 2 MiB | 4 MiB | 8 MiB | 16 MiB (was the default) |
| --- | ---: | ---: | ---: | ---: |
| Frame interval p50 (ms) | 6.5 (6.5–7.1) | 6.4 (6.4–6.6) | 6.4 (6.4–6.7) | 6.5 (6.5–6.6) |
| Frame interval p95 (ms) | **16.2** (16.2–16.7) | 16.4 (16.4–17.0) | 16.8 (16.8–18.0) | 17.0 (17.0–17.3) |
| Frames over 50 ms | **5** (5–6), **23** in all | 11 (11–13), 48 in all | 11 (11–15), 51 in all | 10 (10–17), 57 in all |
| of them, flight frames of 50–110 ms (from frame 100) | **2** (2–3), **10** in all | 5 (5–8), 27 in all | 5 (5–9), 28 in all | 4 (4–12), 33 in all |
| Frames whose `prepare` took over 50 ms | **1** (1–2), **5** in all | 4 (4–5), 18 in all | 3 (3–6), 18 in all | 4 (4–5), 17 in all |
| Frames whose `render` took over 50 ms | 0 (0–1), 1 in all | 1 (1–2), 5 in all | 1 (1–4), 8 in all | 1 (1–2), 6 in all |
| Worst flight frame (ms) | 286 (286–307) | 290 (290–314) | 293 (293–312) | 300 (300–306) |
| Most bytes one `prepare` uploaded (MiB) | 9.0 (9.0–9.0) | 9.0 (9.0–9.0) | 9.0 (9.0–9.0) | 9.9 (9.9–15.6) |
| … its p99 over the flight (MiB) | 4.5 | 4.5 | 7.0–7.3 | 4.9–5.3 |
| `prepare` p50 / p95 (ms) | 1.1 / 4.1 | 1.2 / 4.8 | 1.2 / 5.2 | 1.2 / 4.5 |
| `prepare` over the flight (s) | **2.95** (2.95–3.01) | 3.14 (3.14–3.41) | 3.40 (3.40–3.60) | 3.43 (3.43–3.65) |
| Startup (s, navigation to the first flight frame) | **7.52** (7.52–7.55) | 7.74 (7.74–8.14) | 7.80 (7.80–8.10) | 8.09 (8.09–8.16) |
| Startup's longest frame (ms) | 599 (599–634) | 582 (582–617) | 582 (582–617) | 600 (600–634) |
| Flight frames missing chunks | 101 (101–103), 407 in all | 98 (98–106), 411 in all | 101 (101–107), 413 in all | 94 (94–101), 391 in all |
| Grass squares in view still being placed, summed over the flight's frames | 30 317 (30 317–31 620) | 28 537 (28 537–29 143) | 26 838 (26 838–27 708) | 26 696 (26 696–27 287) |
| … the most in one frame | 47–48 | 47 | 47 | 46–47 |
| Draws a frame, p50 | 1042 | 1043 | 1047 | 1048 |
| Page errors | 0 | 0 | 0 | 0 |

- **2 MiB cuts the stalls by two thirds.** Over four runs it had 10 flight frames of 50–110 ms,
  against 27, 28 and 33 at 4, 8 and 16 MiB. It had 23 frames over 50 ms, against 48–57, and five
  `prepare`s over 50 ms, against 17–18. The best p95 is 0.8 ms lower than at 16 MiB, and the
  median is unchanged. 4 and 8 MiB are no better than 16 MiB.
- **It does not start later.** Startup was 7.5 s at 2 MiB, against 8.1 s at 16 MiB, in every run.
  The startup's longest frame is the same 580–630 ms at every budget.
- **Chunks do not show later.** Frames missing a chunk are 101–103 a run, against 94–107 for the
  other budgets.
- **The grass fills in somewhat slower.** Summed over the flight, the grass squares in view that
  are still being placed rise by 16 % against 16 MiB (about 17 squares a frame against 15). At
  most 46–48 squares in a frame are pending at every budget. In every run, every budget has squares
  pending in about 1310 of the 1800 frames. This was not judged by eye during the flight: the
  stills wait until the grass is placed, so they look alike.

worldgen's default becomes **2 MiB**.

## What the long frames are now

See [`stall-frames.txt`](stall-frames.txt): every long frame of every timed run, two untimed
GL-call traces ([`gl_frames.py`](gl_frames.py), [`analyze_trace.py`](analyze_trace.py)) and a CPU
profile of the `prepare` stretches.

At 2 MiB, the 10 remaining stall frames are of three kinds:

- **Programs linking: 5 of them**, at route frames 100–126. Together with the worst frames
  (260–314 ms at frames 66–67 and 101–104, in every run at every budget), these are programs
  linking. This Chromium's WebGL 2 context has **no `KHR_parallel_shader_compile`**. So
  three-lighting's `linkPrograms` gives each new program its first use (`getUniforms`, whose
  `getProgramInfoLog` waits for the link) in a task between frames, and that task blocks the main
  thread for the whole link: 255 ms at frame 67, 43 ms at frame 100. Seven programs link during
  the flight, at route frames 59, 67, 100, 101 (two), 126 and 163. All seven are the lit
  `ShaderMaterial` of the forest kits, instanced, in their variants: wind (with or without the
  wind attribute), the instance cross-fade (`LIT_INSTANCE_FADE`), detail normals and moss
  (`LIT_DETAIL_NORMAL`, `LIT_MOSS`, `LIT_MOSS_MASK`). The 63 programs before the flight link
  during startup.
- **Grass pages bigger than the budget: 4 of them**, at 37–52 ms in `prepare`. A new grass page
  goes up whole even when it is over the budget, so at 2 MiB one `prepare` still sends 4.5 or
  9 MiB. In the profile, the time is one `bufferData` (60 ms, `#uploadGrass`, a new page) or a
  `bindBuffer` in `#flushEdits` (50 ms). Both are calls that wait for Chromium's GPU process.
- **One frame in `render`** (56 ms, frame 1386).

At 16 MiB, 22 of the 50–110 ms frames (over the whole flight) are spent in `prepare`, most of
them uploading 2.5–14 MiB of grass, against 4 at 2 MiB.

Frames 79–80 take 166–204 ms in every run at every budget. Almost all of it is `prepare`, with
at most 0.3 MiB uploaded and no compile. One trace puts 140 ms in a single `bufferSubData`;
another trace finds no GL call over 2 ms in that frame. This was not identified.

Both the program links and the whole-page uploads belong to three-lighting:
[render-engine#575](https://github.com/moritzbrantner/render-engine/issues/575)
(warm-up precaching of the variants; new pages filled in slices within the budget).

## Not verified

- Budgets below 2 MiB were not tried. A single grass page already goes up alone at 4.5–9 MiB.
- That the 37–52 ms whole-page `bufferData`s wait on the GPU process's transfer buffer: no
  GPU-process trace was taken.
- Grass pop-in was measured as squares pending, not judged by eye in motion.
- `KHR_parallel_shader_compile` was absent in this headless Chromium on ANGLE/Vulkan; whether a
  desktop Chrome on the same machine has it was not checked.
- WebGPU and the native viewer are untouched by the budget and were not run. Firefox and other
  GPUs were not run.
