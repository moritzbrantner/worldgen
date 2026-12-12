# Compose the scene once (#193)

The scene acceptance route ([scene acceptance](../../scene-acceptance.md)) before and after each
part of #193, on one RTX 3060 Ti (NVIDIA 595.112.07) at 1920 × 1080, quality `high`, daylight at
10.5 h, render-engine `021f25f`, captured on 2026-12-12. Every run read the same fetched kits.
Each folder holds the manifest, summary and sheets of `scripts/scene-acceptance.py`.

- [`before/`](before/): `main` at `7549f0f`.
- [`crate/`](crate/): part 1, the `worldgen-scene` crate.
- [`chunks/`](chunks/): part 2, one chunk lifecycle. Its run overlapped a Blender instance on
  the GPU: its timings are contaminated.

The GPU timings ran under the machine's GPU lease (`flock ~/.cache/gpu-timing.lock`). The
`before/` and `crate/` runs had only the desktop's apps on the GPU besides the route.

## Frames

Native frames are pixel-identical to `before/` at every still and view, and the same-seed digests
match (`a116110a3938d64c`, collision `e4e6cc76bacd6833`).

The browser lanes' stills are not deterministic from run to run. Two runs of `before/` differ by
0.4 to 8.7 mean (0–255) and 0.8 to 39 % of pixels by more than 8 at the same still, on both lanes.
Every part's browser stills differ from `before/` within that range, on the WebGL 2 lane, which
part 1 does not touch, as on WebGPU.

## Numbers

Native GPU milliseconds (median of 120 frames) at the views water, grass, rock, house and
landscape:

| Run | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| before | 3.98 | 4.16 | 3.81 | 5.46 | 6.22 |
| crate | 3.77 | 3.96 | 3.62 | 5.22 | 5.99 |
| chunks (contaminated) | 3.95 | 4.16 | 3.81 | 5.52 | 6.02 |

Flight (1800 frames), native: GPU 3.52 / 4.69 ms (median / p95) before, 3.63 / 5.45 with the
crate, 3.55 / 4.64 with one chunk lifecycle; 257 draws in each. Process VRAM 1042 MiB in each,
RSS 622, 618 and 620 MiB.
