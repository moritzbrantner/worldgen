# WebGL 2 after render-engine#570: uploads without rebuilt stand-ins

render-engine moves `7daa214` → `9db555c` and three-lighting `1a484bf` → `fd02975`. That is one
change, render-engine#570 (for #569): `WorldMirror`'s `#uploadBuffers` keeps its stand-ins from
upload to upload, hides them (three uploads a hidden object's buffers but never draws it), puts
indices on carriers that share one geometry, and gives both a fixed bounding sphere. Nothing is
sorted, and no sphere is computed over a batch. No API changed; worldgen's code is untouched.

The question was whether WebGL 2's per-frame cost, which
[#204](../mirror-hold-hex-ground/README.md#webgl-2-the-mirror-holds-batches-itself) raised by
about 3 ms, is back.

**Setup.** As in #204: one RTX 3060 Ti (NVIDIA 595.112.07), Ryzen 7 5700X, 1920 × 1080,
Chromium 160 (Playwright), seed `green hills`, grass pinned to medium (`--grass medium`), the
review view from the air (`--view=-90,-150,-125,-43,40`). Every run is a first visit with the
NVIDIA shader disk cache off. Captured on 2026-12-13. Four sides, each built in its own clone
with the same fetched kits:

- **pre-#204**: `9c67999` plus `7cba5e1` (#204's own "before"; render-engine `da47d02`,
  three-lighting `74424d0`);
- **#204 merge**: `38f68f3` (`7daa214` / `1a484bf`);
- **main**: `372f171` (`7daa214` / `1a484bf`, plus #209–#211: ivy and moss, kit-driven plant
  sizes);
- **this branch**: `main` with `9db555c` / `fd02975`.

The runs alternated (main, branch, … then pre-#204, branch, … then #204 merge, main, branch, …),
each under `heavy --gpu` and the timing lease. **All runs are contaminated**: Brave's and
Signal's GPU processes were on the GPU throughout ([`apps.txt`](apps.txt)), and the CPU was
shared, with load averages from 3 to 13. During runs 1–3 another session's job used six cores.
Each figure is the fastest run, with the spread in brackets
([`browser-runs.txt`](browser-runs.txt)).

## The WebGL 2 flight

| River route flight | pre-#204 | #204 merge | main | this branch |
| --- | ---: | ---: | ---: | ---: |
| Runs | 2 | 2 | 7 | 9 |
| Frame interval p50 (ms) | 6.4 (6.4–7.3) | 10.4 (10.4–11.1) | 12.1 (12.1–16.5) | **8.2** (8.2–12.3) |
| Frame interval p95 (ms) | 18.1 (18.1–19.6) | 24.6 (24.6–26.1) | 27.6 (27.6–32.8) | **20.3** (20.3–24.6) |
| Main-thread CPU p50 (ms) | 9.6 (9.6–10.1) | 12.8 (12.8–13.8) | 14.1 (14.1–15.9) | **11.8** (11.8–13.1) |
| Main-thread CPU p95 (ms) | 19.1 (19.1–19.6) | 23.4 (23.4–24.9) | 25.5 (25.5–30.0) | **20.0** (20.0–22.6) |
| Frames over 50 ms | 13 (13–14) | 6 (6–9) | 5 (5–13) | 9 (9–13) |
| Worst flight frame (ms) | 270 (270–306) | 301 (301–316) | 261 (261–324) | 287 (287–328) |
| Startup (s) | 7.2 (7.2–7.4) | 8.0 (8.0–8.3) | 8.3 (8.3–9.0) | 8.3 (8.3–8.9) |
| Startup's longest frame (ms) | 756 (756–892) | 636 (636–723) | 616 (616–686) | 600 (600–713) |
| `prepare` p50 / p95 (ms) | | 4.6 / 9.8 | 5.0 / 11.0 | **1.8 / 5.5** |
| `prepare` over the flight (s) | | 8.6 (8.6–9.2) | 9.7 (9.7–11.3) | **3.8** (3.8–4.7) |
| `render` p50 (ms) | | 7.3 (7.3–7.6) | 7.9 (7.9–9.0) | 8.5 (8.5–9.8) |
| `render` over the flight (s) | | 13.8 (13.8–14.0) | 14.7 (14.7–16.7) | 16.3 (16.3–18.1) |
| `apply` over the flight (s) | | 1.6 (1.6–1.7) | 1.8 (1.8–2.2) | 1.2 (1.2–1.6) |
| Whole-GPU memory added (MiB) | 1006 (1006–1204) | 1126 (1126–1215) | 1014 (1014–1281) | 976 (976–1273) |

(pre-#204's lane has no `prepare`, so `frames.csv` has no split for it.)

- **Against `main`** the branch's median frame is 3.9 ms shorter (−32 %), and its main-thread
  CPU 2.3 ms less. The p95s fall by 7.3 and 5.5 ms. `prepare` takes 3.2 ms less at the median
  and 5.9 s less over the flight (−61 %).
- **Against #204's numbers.** #204 measured `main` before it at 6.6 / 6.5 ms (CPU 10.5 / 9.3)
  and itself at 9.5 / 9.6 ms (CPU 12.9 / 13.0). Tonight pre-#204 measures 7.3 / 6.4 ms
  (CPU 10.1 / 9.6) and #204's merge 11.1 / 10.4 ms (CPU 13.8 / 12.8), so tonight's machine ran
  about as fast as then. In the block they shared, the branch beat #204's merge in CPU in both
  pairs (11.8 and 12.4 against 13.8 and 12.8 ms), though it draws more. Its frame interval was
  8.2 and 10.9 against 11.1 and 10.4 ms.
- **Against pre-#204** the branch is still 1.8 ms slower at the median frame and 2.2 ms in CPU.
  Most of that is not the mirror. #209–#211 cost 1.3 ms of CPU on #204's base (#204 merge
  12.8 → `main` 14.1, the same alternated block), and they draw about 45 more batches a frame
  (about 1018 → 1054–1070). That leaves about 1 ms. Not every run is that close: five of the
  branch's nine runs had a median frame of 10.3–12.3 ms, against 6.4–7.3 ms for both of
  pre-#204's.
- **Long frames.** On `main` and the branch the worst frames, 260–330 ms, are compiles. The branch has
  more frames over 50 ms than `main`, because it has more 50–110 ms frames spent in
  `Lighting.render` with nothing compiling: 48 in nine runs, against 11 in seven runs on
  `main`. They cluster at flight frames 420–580 and 850–1180, where draws peak (1200–1380). See
  below.

## Where the time goes

A CPU profile of one flight per side, on unminified builds so the names are three.js's and
three-lighting's own ([`webgl2-flight-profile.txt`](webgl2-flight-profile.txt)), recorded with
[`profile_route.py`](../mirror-hold-hex-ground/profile_route.py):

| One 30 s flight (s) | main | this branch |
| --- | ---: | ---: |
| `WorldMirror.prepare` | 10.3 | 4.3 |
| of it, `#uploadBuffers` | 7.9 | 2.3 |
| of that, bounding spheres (`computeBoundingSphere`) | 3.3 | 0 |
| stand-ins' vertex arrays created and deleted | 0.55 | 0 |
| `GrassField.update` (in `prepare`) | 0.97 | 0.98 |
| `Lighting.render` | 16.9 | 21.1 |
| of it, in WebGL calls | 2.4 | 4.4 |
| `WorldMirror.apply` | 2.0 | 1.5 |

**`prepare` now** (4.3 s):

- **3.3 s in `#settle`.** Most of it is `#flushEdits` uploading the shown batches' instance
  edits (2.9 s), through one render of the upload stage (`#uploadBuffers`, 2.3 s). That is
  three.js's own path: `projectObject` → `WebGLObjects.update` → `WebGLAttributes.update`
  (1.5 s), with 0.5 s in `bufferSubData`. That is uploading the bytes, which before #204 happened
  inside `Lighting.render`. No sphere is computed and no vertex array is made.
- **0.38 s in `#swapBuffers`**, mostly dropping batches. Each `InstancedMesh.dispose` makes
  three's `releaseStatesOfObject` walk every geometry's binding states: 0.31 s here and 0.52 s
  in `apply`. That predates #204: pre-#204's `apply` spent 1.3 s in it.
- **0.98 s in the grass field's `update`**, as on `main`.

**`render` got slower.** The median `Lighting.render` is 0.6 ms longer than on `main` (8.5–9.8
against 7.9–9.0 ms), and the profile's WebGL calls inside it take 2.0 s more. The JavaScript
around them takes 2.2 s more. The long render frames each spend their time in a single cheap
call: one `uniform4fv` took 144 ms and two `bufferData` calls 34 and 53 ms (on `main`, a
`drawElementsInstanced` took 102 ms and a `uniformMatrix4fv` 69 ms). So the main thread is
waiting on Chromium's GPU process there, not computing. The heaviest GL traffic in
`Lighting.render` is the grass field's, not the mirror's. Counted on instrumented copies of the
same builds, the grass field creates 10 852 buffers (760 MiB) over the flight, outside the
mirror's upload budget. Each page is a new `InstancedBufferGeometry` whose instance arrays go up
at full capacity. The mirror's own buffers come to 33 MiB. The bytes are the same on both sides
(780 MiB on `main`), but the branch spends 454 ms in that `bufferData`, against 316 ms on `main`.
Presumably, with `prepare` 3 ms shorter, the frame reaches these calls sooner and waits longer
for the GPU process. No GPU-process trace was taken to show it.

## The other lanes

- **Native** (one route on the branch, [`native-run.txt`](native-run.txt)): same-seed snapshot
  `2362f6fc1693b35d` and collision `e4e6cc76bacd6833`, unchanged. No errors. render-engine#570
  changes only three-lighting, so the native viewer draws what it did. Its GPU medians, 4.16–6.75
  ms a view, are 0.05–0.25 ms above #204's, with ivy and moss added since and a web build
  running beside it. For the same reason the warm-up is not comparable.
- **WebGPU** (one route on the branch, `pr/webgpu1` in [`browser-runs.txt`](browser-runs.txt)):
  no page errors. Flight p50 / p95 3.8 / 15.2 ms; GPU 4.05–7.59 ms a view, which is #204's
  after +0.02 to +0.27 ms with ivy and moss added since. The browser report carries no
  same-seed digest.

## Not verified

- That the longer `Lighting.render` and its long frames wait on the GPU process: no GPU-process
  trace was taken.
- What pre-#204 costs with #209–#211 on top. That was not built, so the content's 1.3 ms is
  taken from #204's merge against `main`.
- The pre-#204 CPU profile (`9c67999`) was recorded twice at load averages of 12–19 and is not
  used for numbers.
- WebGPU and native were not timed against `main`. The upload budget sweep was not taken again.
- Firefox and other GPUs were not run.
