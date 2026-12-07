# Generation, transfer and rendering hot paths (#29)

What #29 measured and removed, where each result is documented, and what still dominates. Timings come from the shared, thermally capped development machine and are relative comparisons on the same configuration, not budgets.

## Changes and before/after

| Workload | Change | Before → after | Details |
| --- | --- | --- | --- |
| Valley detail chunk (native, one thread) | Row-constant fields once per row (#110) | 1M 21.8 → 9.1–11.9 ms, 10M 313 → 156 ms, 100M 2 084 → 930 ms per chunk | [geological valley](geological-valley.md#generation-cost-29) |
| World chunk (native, `surface_bench` demo chunk) | Water level once per river row and lake (#113) | 81.4–82.4 → 62.3–64.5 ms | [terrain surface](terrain-surface.md#generation-cost-29) |
| Browser chunk transfer | Typed arrays from WASM, transferred as is; skirts built into typed arrays (#114) | WASM call 75–77 → 63 ms, worker conversion 2.5–2.7 ms → none, main-thread terrain arrays 6.1–6.5 → 0.5–0.7 ms (demo chunk, Bun) | [browser transfer](browser-transfer.md) |
| Browser near-field collision | Rapier heightfield on the drawn triangles instead of a trimesh of a geometry clone (#115) | 9 colliders built in 10–70 ms (median 16) → 0.3–1.5 ms (median 0.46) | [terrain collision](terrain-collision.md) |

All four keep their output: the core changes are bit-identical (golden hashes, scene checksums, memo-vs-reference test), the transfer is field-for-field identical, and the heightfield collides within 1 mm of the drawn triangles.

## Browser traversal

`?benchmark=1&diagnostics=1&renderer=webgl` walks the square route; the HUD was sampled once a second for 120 s in headless Chromium (WebGL 2 on SwiftShader), twice each for `main` before #29's world-chunk and browser slices (3c5a9a5) and with #113, #114 and #115 together, interleaved, 2026-12-07:

| | Before | After |
| --- | ---: | ---: |
| Worker generation per chunk (resolution 32, median) | 9.3–9.9 ms | 5.3 ms |
| Worker generation, slowest sample | 20.4–36.6 ms | 11.7–14.7 ms |
| Integration (HUD, slowest sample) | 0.1–1.1 ms | 0.1 ms |
| Chunks visited / visible at most / cached at most | 8 / 49 / 96 | 8 / 49 / 96 |
| Terrain colliders at most | 9 | 9 |
| Samples with queued work | 0 of 110 | 0 and 1 of 110 (19 requests at a diagonal crossing, empty a second later) |
| Page errors | 0 | 0 |

Frame time (175–199 ms median on both) is SwiftShader's software rendering and says nothing about a GPU. The HUD's integration time covers the runtime bookkeeping, not React's geometry construction, which the transfer measurement above covers.

## Resource bounds

- **Browser.** Active chunks follow the runtime's plan (the 7 × 7 ring plus fallbacks); cached snapshots are dropped on the runtime's evictions (`World.tsx`), bounded at 96 (`cache_remains_bounded_during_long_traversal` in `worldgen-runtime`). Geometries and materials are disposed on unmount; colliders unmount with their chunk. Cancelled and older-revision requests are dropped from the worker queue and the generator's pending map. The traversal above stays at 49 visible, 96 cached, 9 colliders.
- **Native viewer.** Chunk vertex and index buffers are created once per loaded chunk (`StreamEvent::Loaded` → `upload`) and released on eviction (`release`, shared grid indices freed with their last user); per frame only the 112-byte frame uniform is written. `long_traversal_keeps_resident_chunks_bounded` checks residency over a long route.

## Remaining dominant costs

- **Generation.** A world vertex still evaluates five natural heights (one `sample`, four central differences one unit apart, which the 1.875-unit lattice cannot share); a valley detail vertex one shared-relief `terrain_height` plus its detail noise. Making those cheaper needs a different normal rule or cached sample grids, not more reuse of the same samples.
- **Valley residency and streaming** are [valley route](valley-route.md)'s and [worker pool](worker-pool.md)'s subject.
- **Not measured here:** browser frame time on a real GPU, and Rapier's internal memory.
