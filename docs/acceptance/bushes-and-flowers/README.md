# Bushes on the drawn ground, hedgerows and flowering meadows

The [scene acceptance route](../../scene-acceptance.md) and two close review views before and
after this change ([forests](../../forests.md#on-the-drawn-ground-hedgerows-and-forest-edges),
[grass lab](../../grass-lab.md#flowers-in-the-fields-meadows)). Seed `green hills`, 1920 × 1080,
quality `high`, daylight at 10.5 h, RTX 3060 Ti (NVIDIA 595.112.07), Chromium through
`apps/web-three/scripts/river-route.py`, render-engine `da47d02`, captured on 2026-12-13. Every
run read the same fetched kits.

- [`before/`](before/): `main` at `8262fbc`.
- [`after/`](after/): this branch (the binaries were built from its work-in-progress commit
  `684e66f`; the pull request's head differs by docs, a test and `Entry::reach` keyed by kit with
  the same values).

## Close views

**The owner's floating bush** (`--view 115,77.4,180,3`): from the far bank, the holly at
(102.8, 77.4) and the pine beside it. Before, both hang over the bank (the holly 0.84 m over the
2 m lattice drawn there), their shadows on the bank below; after, they stand on it. Rows: native,
WebGPU, WebGL 2; before left, after right.

![The owner's holly before and after](holly-view.jpg)

**A meadow in bloom** (`--view 224,-60,25,-15`): before, the kit's few flower clusters drown in
the plains sward; after, the meadow blooms over a short sward, with a forest edge's juniper
(one of the new bushes) at the right.

![A flowering meadow before and after](meadow-view.jpg)

## The route

![Views before: native, WebGPU, WebGL 2](before/views.jpg)

![Views after: native, WebGPU, WebGL 2](after/views.jpg)

Flight stills: [before](before/flight.jpg), [after](after/flight.jpg). Same-seed digests: the
collision digest is unchanged (`e4e6cc76bacd6833`); the snapshot digest changes
(`a116110a3938d64c` → `2362f6fc1693b35d`) with the new bushes, 1 758 → 3 496 shrubs along the
route.

## Cost (contaminated)

Timed under the GPU lock (`heavy --gpu`) and the timing lease
(`flock ~/.cache/gpu-timing.lock`), before and after alternated twice; the fastest of each side
with half the spread. **Contaminated**: another session's Blender (pid 390866) held the GPU from
start to end (`nvidia-smi --query-compute-apps`), so the numbers are indicative.

| View | Native GPU ms | WebGPU GPU ms | WebGL 2 wall ms | Native triangles | Native instances |
| --- | ---: | ---: | ---: | ---: | ---: |
| `water` | 5.89 → 6.19 | 6.72 → 7.07 | 13.3 → 14.2 | 732 k → 765 k | 1 066 → 1 166 |
| `grass` | 6.12 → 6.21 | 7.01 → 7.08 | 13.9 → 13.8 | 592 k → 584 k | 945 → 937 |
| `rock` | 5.42 → 5.64 | 6.40 → 6.52 | 12.1 → 12.7 | 402 k → 430 k | 959 → 1 087 |
| `house` | 7.58 → 7.59 | 8.66 → 8.80 | 16.1 → 15.9 | 1 063 k → 1 060 k | 1 611 → 1 619 |
| `landscape` | 7.98 → 8.06 | 9.10 → 9.27 | 20.1 → 19.6 | 791 k → 802 k | 1 166 → 1 246 |
| holly `view` | 7.51 → 7.61 | 9.04 → 8.97 | 15.8 → 15.8 | 977 k → 976 k | 1 213 → 1 224 |
| meadow `view` (one capture run each, no lease) | 6.57 → 7.90 | 7.93 → 9.47 | 19.4 → 21.6 | 506 k → 640 k | 1 093 → 1 583 |

Round-to-round spreads were at most 0.05 ms natively and 0.09 ms on WebGPU; WebGL 2's wall times
(CPU and GPU in series, no timestamps) moved by up to 1.75 ms, so its differences are noise.

- **Bushes.** At the views the forest's plants at their second level grew by 7–17 %
  (`landscape` 1 000 → 1 153, `rock` 947 → 1 100) and at full detail by up to a fifth
  (`landscape` 301 → 366). At the route's end 2 711 → 3 186 forest instances are shown. The
  views' GPU time grew 0.0–0.3 ms natively and on WebGPU; over the flight the native GPU median
  5.82–5.86 → 5.90–5.93 ms (p95 7.06–7.08 → 7.16–7.20), triangles 615 k → 632 k, visible
  instances 954 → 1 041. The CPU and the browser's flight intervals stayed within run-to-run
  noise (WebGPU p50 4.2–4.4 → 4.1–4.2 ms, WebGL 2 6.9–7.2 → 7.0–7.4 ms).
- **Flowers.** Kit patches (all flower clusters with the grass field) follow the bloom: more
  where the meadow blooms (`water` 433 → 741, `landscape` 304 → 672, the meadow view 518 →
  1 154), none where it does not (`house`, `downstream`, the holly view). Where it blooms the
  patches cost: the meadow view, the worst case, +1.3 ms natively and +1.5 ms on WebGPU, from
  twice the shadow-casting patches and 134 k more triangles; it stays at 7.9 and 9.5 ms.
- **Memory.** Native process VRAM peak 980 MiB on both sides.

## Not verified here

- The Pages deploy job's kit fetches (network): the build ran against the same, already
  fetched kits.
- Paths: the world has none yet, so no bushes or flowers gather along them.
