# Ivy and moss

Before and after [ivy and moss](../../ivy-and-moss.md) on the [scene acceptance
route](../../scene-acceptance.md) and three review views. Seed `green hills`, 1920 × 1080,
quality `high`, daylight at 10.5 h, RTX 3060 Ti (NVIDIA 595.112.07), Chromium through
`apps/web-three/scripts/river-route.py`, render-engine `da47d02`, captured on 2026-12-13. Every
run read the same fetched kits, `ivy` and `moss` among them.

- **Before:** `main` at `9c67999`.
- **After:** this branch (built from its work in progress, the same placement, materials and
  kit tables as the pull request's head).

Each sheet: rows native, WebGPU, WebGL 2; before left, after right.

## Ivy on a house (`--view 62,-50,239,-12`)

The house nearest the river (the `house` view's subject) from the meadow behind it: a
`corner-wrap` climbs the corner from the socle onto the timber frame, another the far corner,
and `runner`s climb the gable walls, clear of the windows.

![Ivy on a house](house.jpg)

Full resolution, native: [`house-native.jpg`](house-native.jpg).

## Ivy on a trunk (`--view -142.2,-145.1,6,3`)

A grown beech carrying a `column-wrap` sized to its bark, seen from the side it faces.

![Ivy on a trunk](trunk.jpg)

Full resolution, native: [`trunk-native.jpg`](trunk-native.jpg).

## Moss on rocks (`--view -31.3,-74.5,90,-16`)

A limestone ledge in the woods, from the slope above it: three `top-cap`s at its measured
sites. The caps are 0.3–0.6 m patches, so they read at this distance and not much farther; the
limestone's own shader moss was there before.

![Moss on a ledge](rock.jpg)

![Moss on the ledge, native, full resolution](rock-moss-crop.jpg)

## Wider views

The route's `house` view (the same house from across the river, 18 m off: the ivy on its
corner at the right) and its `landscape` view (no visible change at 120 m and more, as
expected: the ivy and moss are near-field dressing).

![The house view](wide-house-view.jpg)

![The landscape view](wide-landscape.jpg)

## Cost (contaminated)

Every timing ran under the GPU lock (`heavy --gpu`) and the timing lease
(`flock ~/.cache/gpu-timing.lock`). **Contaminated:** Brave's GPU process (pid 12407) held the
GPU from start to end besides the desktop's apps (`nvidia-smi --query-compute-apps`, before and
after every batch), and other sessions kept the CPU busy (load average about 7 on 8 cores), so
the numbers are indicative.

**Native GPU milliseconds** (median over 120 frames per view), two timed runs per side
alternated (before, after, before, after); the fastest of each side, with half the spread:

| View | water | grass | rock | house | landscape | house review view | flight (median / p95) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Before | 5.28 (±0.00) | 5.29 (±0.01) | 4.37 (±0.01) | 6.49 (±0.00) | 5.92 (±0.01) | 6.16 (±0.02) | 5.73 / 6.69 |
| After | 5.30 (±0.00) | 5.32 (±0.00) | 4.31 (±0.01) | 6.51 (±0.01) | 5.95 (±0.01) | 6.20 (±0.01) | 5.61 / 6.51 |

| Native, per view | water | grass | rock | house | landscape | house review view |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Triangles | 717 k → 760 k | 570 k → 602 k | 414 k → 423 k | 1 060 k → 1 114 k | 802 k → 840 k | 645 k → 689 k |
| Visible instances | 1 043 → 1 225 | 885 → 1 011 | 1 034 → 1 089 | 1 619 → 1 826 | 1 246 → 1 396 | 1 021 → 1 182 |
| Draws | 239 → 261 | 263 → 280 | 269 → 281 | 382 → 406 | 358 → 385 | 321 → 343 |

**WebGPU GPU milliseconds** at the route's views, from the browser runs at the three review
views and a second pair at the house's (four runs a side, alternated); the fastest of each side
with half the spread, and each review view before and after:

| View | water | grass | rock | house | landscape | house review | trunk review | rock review |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Before | 5.89 (±0.11) | 5.90 (±0.10) | 5.32 (±0.04) | 7.32 (±0.03) | 6.97 (±0.05) | 7.36 | 6.84 | 7.24 |
| After | 5.92 (±0.12) | 6.00 (±0.07) | 5.26 (±0.04) | 7.35 (±0.02) | 7.02 (±0.02) | 7.40 | 6.90 | 7.26 |

**WebGL 2** (wall time with a 1-pixel read-back, CPU and GPU in series), fastest of four:
water 11.8 → 11.9, grass 12.1 → 12.1, rock 10.3 → 10.4, house 14.0 → 14.3, landscape
16.8 → 16.9 ms; within its run-to-run noise (one before run took 25–31 ms at three views).

- **GPU.** Within 0.06 ms of before at every view natively and within 0.1 ms on WebGPU, inside
  the spread; WebGL 2 within its noise. The pieces are few and cheap: 2 to 1 758 triangles at the
  finest level, the near cascades only.
- **Scene.** 3 282 → 3 889 forest instances shown at the route's end; 5–17 % more visible
  instances and 2–7 % more triangles at the views; 12–27 more native draws (each ivy and moss
  kit material is a draw per level). In the browser, draws per route frame (p50) 1 179 → 1 246
  on WebGPU and 1 016–1 018 → 1 056–1 060 on WebGL 2.
- **CPU.** Placement costs 0.02–0.035 ms per chunk (`overgrowth` over 49 chunks at each
  lattice, release build). At the views the native CPU median moved +0.1 ms; over the flight
  it rose from 2.4–2.6 to 3.5–4.0 ms, along with untouched work (the meadow's preparation
  1.1–1.2 → 1.5–1.7 ms, chunk generation 9.0–9.5 → 11.4–11.7 ms) on the loaded machine, so most of
  that is load, not this layer. The browsers' frame intervals held (WebGPU p50 3.6–3.8 →
  3.6–3.7 ms, WebGL 2 6.1–6.5 → 6.3–6.7 ms); WebGPU's renderer CPU p50 3.1–3.3 → 3.3–3.6 ms.
- **Memory.** Native process VRAM peak 978 MiB on both sides; the browser's whole-GPU delta
  891–911 → 913–933 MiB on WebGPU.

## Determinism and digests

The same-seed digests along the route are unchanged: snapshot `2362f6fc1693b35d`, collision
`e4e6cc76bacd6833`. Ivy and moss are presentation only and in no snapshot or collider; the
acceptance fixture's views did not move. `crates/worldgen-forest/fixtures/forest.json` gains
the eleven ivy and moss entries (rewritten with `WORLDGEN_WRITE_FIXTURES=1`); the page reads
only its litter from it.

## Not verified here

- The Pages deploy's kit fetch (network): the build ran against the kits fetched with the same
  script.
- `ivy.kit.curtain`, `ivy.kit.pedestal-patch` and `moss.kit.edge-drape` are not placed
  ([ivy and moss](../../ivy-and-moss.md#the-kits)).
