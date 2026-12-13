# No placeholder models (#194)

The scene acceptance route ([scene acceptance](../../scene-acceptance.md)) before and after the
stand-ins were removed from the one composition (`worldgen-scene`): the cone, cylinder and sphere
trees and shrubs, the rocks' per-piece icosahedra, the buildings' plaster massing and the stone
foundation for kits without socles. One RTX 3060 Ti (NVIDIA 595.112.07) at 1920 × 1080, quality
`high`, daylight at 10.5 h, Chromium (Playwright), seed `green hills`, captured on 2026-12-13.
Every run read the same fetched kits.

- [`before/`](before/): `main` at `5c224b4`.
- [`after/`](after/): this branch.

The order was native capture before, browser before, native timed before, then the same after.
GPU timings ran under the machine's GPU lock (`heavy --gpu`) and timing lease
(`flock ~/.cache/gpu-timing.lock`). **All are contaminated**: another session's Blender (pid
390866) held the GPU throughout ([`apps.txt`](apps.txt), the same at the start and end of both
sides).

## Frames with the kits fetched

- **Native**: pixel-identical to `before/` at every still and view
  ([`compare-before-after.json`](compare-before-after.json): mean 0, no pixel off). The same-seed
  digests are unchanged (snapshot `a116110a3938d64c`, collision `e4e6cc76bacd6833`), and so are
  the draws, visible instances and triangles at every view and the shown instances at the end
  (`Building` 439, `Forest` 2696, `Rocks` 325, `Terrain` 49, `Water` 13; no stand-in layer was
  drawn before either).
- **WebGPU**: the same draws (989–1473) and forest levels at every still; the pixels differ by
  0.2–4.1 mean and 0.3–20 % of pixels off by more than 8, the animated water, grass and foliage
  between two runs (two runs of `main` differed by 0.2–7.9 and up to 34 % in
  [webgl2-mirror](../webgl2-mirror/README.md)).
- **WebGL 2**: the same forest levels at every still; 0.3–9.1 mean and 1–41 % of pixels off by
  more than 8, the grass view the most (two runs of `main`: 0.5–8.9 and up to 39 %).
- **Shared upload**: the scene no longer uploads the four primitive meshes and 27 rock
  icosahedra: 136 KB less resident at the route's start (1 717 184 → 1 580 992 bytes), and the
  chunks' own triangles no longer count the buildings' massing (31 714 → 31 518).

![Views: native, WebGPU, WebGL 2, after](after/views.jpg)

## A kit missing

With `river-stones` moved aside ([`missing-kit/`](missing-kit/)):

- **Native** (`--route … --river`): stops before the flight, exit code 1
  ([`native.txt`](missing-kit/native.txt)):

  ```text
  error: kits: Rocks: river-stones: not fetched; fetch it with `bash apps/web-three/scripts/fetch-rock-kits.sh`
  error: the viewer draws its kits and has no stand-ins for them (#194)
  ```

- **Page**, both lanes: the "Kits are missing" alert over the world, naming the same script
  ([`page.json`](missing-kit/page.json); the console carries the same line as a warning).

![WebGPU lane without river-stones](missing-kit/page-webgpu.jpg)

![WebGL 2 lane without river-stones](missing-kit/page-webgl2.jpg)

## Numbers (contaminated)

| | before | after |
| --- | ---: | ---: |
| Native flight CPU p50 / p95 (ms) | 3.0 / 5.9 | 3.3 / 7.0 |
| Native flight GPU p50 / p95 (ms) | 5.85 / 7.04 | 5.88 / 7.08 |
| WebGPU frame interval p50 / p95 (ms) | 4.2 / 15.7 | 4.2 / 15.5 |
| WebGL 2 frame interval p50 / p95 (ms) | 8.1 / 19.3 | 9.0 / 23.2 |
| WebGPU / WebGL 2 startup (s) | 9.2 / 6.7 | 8.6 / 9.2 |

One run per side, so no spread: with the stand-ins never drawn while the kits are fetched, the
drawing is unchanged and the differences are the shared machine's. The per-view GPU times are in
each side's `summary.md`.
