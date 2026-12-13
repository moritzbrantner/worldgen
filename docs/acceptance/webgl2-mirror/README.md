# WebGL 2 through the mirrored `World` (#193 part 3)

The scene acceptance route ([scene acceptance](../../scene-acceptance.md)) before and after the
WebGL 2 lane switched to the one composition (`worldgen-scene` on a mirrored render-engine
`World` in a worker, drawn by three-lighting's `WorldMirror`), on one RTX 3060 Ti (NVIDIA
595.112.07) at 1920 × 1080, quality `high`, daylight at 10.5 h, Chromium 159 (Playwright), seed
`green hills`, captured on 2026-12-13. Every run read the same fetched kits.

- [`before/`](before/) and [`before2/`](before2/): `main` at `2440272` (render-engine `021f25f`,
  three-lighting `346360d`).
- [`after/`](after/) and [`after2/`](after2/): this branch (render-engine `da47d02`,
  three-lighting `74424d0`). `after2` is a browser-only run; its native rows are `after`'s.

Runs alternated before, after, before2, after2. GPU timings ran under the machine's GPU lease
(`flock ~/.cache/gpu-timing.lock`) and lock (`heavy --gpu`). **All four are contaminated**:
another session's Blender (pid 390866) held the GPU throughout, and a render-engine test binary
ran during `after` and `after2` (`apps.txt` of each run lists them).

## Frames

- **Native**: pixel-identical to `before/` at every still and view; same-seed digests unchanged
  (`a116110a3938d64c`, collision `e4e6cc76bacd6833`). The native viewer now sets one
  `ViewSettings` (`ChunkScene::view_settings`) instead of `set_grass`, `set_wind` and
  `apply_water`, with the same values.
- **WebGPU**: within run-to-run variance (before vs after 0.3–6.7 mean, 0.3–28 % of pixels off
  by more than 8; before vs before2 0.2–7.9 and 0.2–34 %).
- **WebGL 2**: before vs after 0.9–8.7 mean and 2–39 % (`compare-before-after.json`), against
  0.5–8.9 and 2–39 % between the two `main` runs (`compare-before-before2.json`). The animated
  parts (water, wind-blown grass and foliage) differ between any two runs. Mean brightness is
  unchanged (lower half of each still within ±0.5 of 255, the grass view −1.5) and the distance
  from the WebGPU frame is the same as before. What the mirror draws differently:
  - **Trees**: the leaf and needle cards shade by the kits' normal maps, the bark by its maps, and
    the baked levels by their object-space normals and occlusion, as on WebGPU and natively since
    #198; the old TypeScript reader read the base colour alone ([`trees.jpg`](trees.jpg): WebGL 2
    before | WebGL 2 after | WebGPU after).
  - **Rocks, buildings, meadow, ground**: the same reader's materials (occlusion maps included);
    the textured ground's layers as texture arrays whose mips WebGL 2 builds from level 0
    (render-engine#549).
  - [`webgl2-downstream.jpg`](webgl2-downstream.jpg), [`webgl2-rock.jpg`](webgl2-rock.jpg) and
    [`webgl2-grass.jpg`](webgl2-grass.jpg): before | after | difference × 4.

## Numbers

River route flight, 1800 frames, uncapped (`river-route.py`):

| WebGL 2 | before | before2 | after | after2 |
| --- | ---: | ---: | ---: | ---: |
| Frame interval p50 / p95 (ms) | 10.7 / 24.6 | 9.2 / 19.9 | 7.7 / 19.6 | 8.3 / 20.1 |
| Main-thread CPU p50 / p95 (ms) | 12.0 / 23.0 | 9.7 / 19.1 | 9.9 / 20.2 | 10.9 / 20.6 |
| Worst flight frame (ms) | 229 | 220 | 209 | 497 (CPU 185) |
| Frames over 50 ms | 13 | 8 | 17 | 13 |
| `WorldMirror.apply` p50 / p95 / max (ms) | – | – | 0.6 / 2.6 / 18.6 | 0.6 / 2.6 / 14.8 |
| Draws p50 | 906 | 853 | 1006 | 988 |
| Startup to the flight (s), its longest frame (ms) | 4.9, 266 | 5.2, 274 | 6.6, 483 | 6.4, 358 |
| Whole-GPU memory added by the lane (MiB) | 1150 | 1122 | 1012 | 1045 |

| WebGPU | before | before2 | after | after2 |
| --- | ---: | ---: | ---: | ---: |
| Frame interval p50 / p95 (ms) | 4.2 / 15.5 | 4.0 / 15.9 | 4.1 / 16.0 | 4.1 / 15.6 |
| Startup (s), longest frame (ms) | 7.7, 513 | 7.9, 589 | 8.1, 480 | 12.0, 521 |
| Whole-GPU memory added (MiB) | 973 | 929 | 981 | 940 |

- **Streaming.** The worker builds the chunks and the mirror's changes; the main thread's
  `apply` stays under 3 ms at the 95th percentile. Every flight frame over 50 ms spent it in
  `Lighting.render` (first-draw uploads of what just arrived) with `apply` at 0.5–4.5 ms, so the
  fix is the mirror's upload budget (render-engine#558), not a budget in worldgen's chunk
  lifecycle. The `after2` worst interval (497 ms) had 185 ms of main-thread work.
- **Startup.** The WebGL 2 lane now fetches the composition's wasm and starts its worker, and the
  kits arrive as BC7 batches compiled in the background before they show
  (render-engine#558's bridge): 6.4–6.6 s against 4.9–5.2 s, the longest frame 358–483 ms
  against 266–274. Without the program bridge the first kit frame took 6.2 s, and with
  render-engine's 64 m batching cells the flight took 25.7 ms a frame (render-engine#560; both
  measured before these runs, not under the lease).
- **WebGPU** is unchanged by this part: its KTX2 transcoding stays on the main thread until
  render-engine's kit reader takes maps transcoded in a worker (render-engine#559). The after2
  startup (12.0 s) ran beside the render-engine test binary.
- **Stills.** GPU (WebGPU) and read-back wall time (WebGL 2) at the views are in each run's
  `summary.md`; WebGL 2's walls move by up to 4 ms between the two `main` runs.

## Download

One page load per lane until its kits are in, uncompressed bodies from a local server, the
page's workers included ([`download.json`](download.json); one run each, under the lease):

| | WebGL 2 before | WebGL 2 after | WebGPU before | WebGPU after |
| --- | ---: | ---: | ---: | ---: |
| Requests | 1180 | 960 | 1194 | 954 |
| Bytes (MB) | 51.8 | 59.2 | 60.2 | 58.9 |
| Kit files, MB | 1027, 45.5 | 942, 48.6 | 1143, 48.9 | 942, 48.6 |
| Last kit file in (s) | 9.1 | 2.4 | 5.0 | 3.4 |

The WebGL 2 lane now fetches the composition's wasm (5.0 MB, 2.1 MB gzipped) and the maps the
reader draws (normal, metallic-roughness and occlusion maps), and no longer three's Basis
transcoder. Both lanes fetch the same kit files. Why the WebGPU lane asks for 201 fewer kit files
(0.4 MB less) than on `main` was not analysed; the render-engine bump (`021f25f` → `da47d02`)
is the only change on that path.
