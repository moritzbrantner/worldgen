# Compose the scene once (#193)

The scene acceptance route ([scene acceptance](../../scene-acceptance.md)) before and after each
part of #193, on one RTX 3060 Ti (NVIDIA 595.112.07) at 1920 × 1080, quality `high`, daylight at
10.5 h, render-engine `021f25f`, captured on 2026-12-12. Every run read the same fetched kits.
Each folder holds the manifest, summary and sheets of `scripts/scene-acceptance.py`.

- [`before/`](before/): `main` at `7549f0f`.
- [`crate/`](crate/): part 1, the `worldgen-scene` crate.
- [`chunks/`](chunks/): part 2, one chunk lifecycle. Its run overlapped a Blender instance on
  the GPU: its timings are contaminated.
- [`kits/`](kits/): part 3, every kit through render-engine's kit reader. A second pair of
  `before` and `kits` runs, alternated after the first, overlapped the same Blender instance.

The GPU timings ran under the machine's GPU lease (`flock ~/.cache/gpu-timing.lock`). The
`before/` and `crate/` runs had only the desktop's apps on the GPU besides the route.

## Frames

Native frames are pixel-identical to `before/` at every still and view, and the same-seed digests
match (`a116110a3938d64c`, collision `e4e6cc76bacd6833`).

The browser lanes' stills are not deterministic from run to run. Two runs of `before/` differ by
0.4 to 8.7 mean (0–255) and 0.8 to 39 % of pixels by more than 8 at the same still, on both lanes.
Every part's browser stills differ from `before/` within that range, on the WebGL 2 lane, which
part 1 does not touch, as on WebGPU.

**Part 3: the trees as the kits state them.** Native frames differ from `before/` only on the
trees, at 0.2 to 1.2 % of pixels a still (mean difference 0.1 to 0.4) and nowhere at the rock
view. render-engine's kit reader draws the forests' kits with the maps they name: the leaf and
needle cards' normal maps, and on the baked levels the object-space normal maps and the occlusion
on `TEXCOORD_1`, which worldgen's own readers skipped (they read the base colour alone). The
cards now shade by their normal maps: [`kits/trees.jpg`](kits/trees.jpg) shows the two windows of
1920 × 1080 stills that differ most (house, downstream), before | after | the difference × 4. The
rocks draw their kits' occlusion maps as well; the rock view's pieces have none. The nature kit's
bushes switch at its chain's 60, 180 and 240 m over four levels instead of the defaults 40 and
120 m: that kit's release ships no `descriptor.json`, and the reader reads its manifest's
descriptor. The WebGL 2 lane reads the same chain since this part.

![Trees: before | after | difference × 4](kits/trees.jpg)

## Numbers

Native GPU milliseconds (median of 120 frames) at the views water, grass, rock, house and
landscape:

| Run | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| before | 3.98 | 4.16 | 3.81 | 5.46 | 6.22 |
| crate | 3.77 | 3.96 | 3.62 | 5.22 | 5.99 |
| chunks (contaminated) | 3.95 | 4.16 | 3.81 | 5.52 | 6.02 |
| kits | 3.81 | 3.99 | 3.65 | 5.56 | 6.07 |
| before, second (contaminated) | 3.81 | 4.14 | 3.66 | 5.39 | 6.01 |
| kits, second (contaminated) | 4.10 | 4.26 | 3.92 | 5.47 | 6.28 |

Flight (1800 frames), native: GPU 3.52 / 4.69 ms (median / p95) before, 3.63 / 5.45 with the
crate, 3.55 / 4.64 with one chunk lifecycle, 3.53 / 5.72 with the kits; 257 draws in each.
Process VRAM 1042 MiB before and with parts 1 and 2, 978 MiB with the kits (both kits runs);
RSS 622, 618, 620 and 581 MiB (803 in the second, contaminated kits run). Reading the forests
took 265 ms before and 299 ms with the reader (rocks 288 and 284 ms).

WebGPU GPU milliseconds at the same views (median of 120 frames), fastest of the two runs each
side with the slower in brackets:

| Run | water | grass | rock | house | landscape |
| --- | --- | --- | --- | --- | --- |
| before | 6.99 (7.27) | 7.14 (7.57) | 6.58 (6.62) | 9.02 (9.36) | 9.79 (9.83) |
| kits | 7.11 (7.12) | 7.37 (7.54) | 6.45 (6.88) | 9.01 (9.04) | 9.49 (9.67) |

WebGPU startup (navigation to the first route frame): 8.0 s before and 8.7 s with the kits in
the clean pair, 10.2 and 17.6 s in the contaminated one; the longest animation frame of the
startup 1024 and 514 ms (1635 and 693). The wasm now transcodes the KTX2 maps on the main thread
as each kit completes. Whole-GPU memory added by the lane: 1018 and 1118 MiB (1058 and 979).

Download, one page load until its kits are in (`download.json`): the WebGPU lane fetched 1027 kit
files, 45.9 MB, before and 1143, 59.6 MB, with the kits, as the reader also fetches the maps it
now draws (normal, metallic-roughness and occlusion maps and the baked levels); the whole page
81.6 and 79.4 MB. The WebGL 2 lane's kit files are unchanged (45.9 MB).
