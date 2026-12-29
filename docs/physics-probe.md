# Physics Engine probe

`worldgen-physics-probe` runs [Physics Engine](https://github.com/moritzbrantner/physics-engine) as a non-authoritative diagnostic workload over the streamed near-field terrain (`?physics=probe`, `worldgen-physics-probe-wasm` in the browser). Rapier stays authoritative for the player and terrain collision; probe state never feeds back into generation, rendering or player movement.

## Geometry

The probe admits the ground Rapier collides with in the demo (`Terrain.tsx` gives every near-field chunk a fixed Rapier heightfield on the same lattice and diagonal), and the houses as closed triangle meshes. The player collides with the houses as [convex solids](terrain-collision.md#houses-and-furniture) instead, which are closer to what is drawn:

- **Ground**: the chunk's generated lattice (`ChunkSnapshot.positions`) as one `PreparedHeightfield`: origin at the first vertex, one cell per lattice step, heights read in the snapshot's row-major order (Z rows, X columns). Physics Engine splits every cell along the `b`–`c` diagonal (`HeightfieldDiagonal3::Fixed`, parry's split), which is the triangulation of the chunk's `indices` and of `worldgen_core::interpolate_cell` (`docs/terrain-surface.md`). Heightfield triangle `2 × (row × resolution + column) + k` is the chunk's index triangle of the same number, so a body resting on the terrain rests on what is drawn. The conversion lives in `terrain.rs` only; vertices off the regular lattice fail closed.
- **Overhangs**: `cave_positions` / `cave_indices` unchanged as a `PreparedTriangleMesh`.
- No box columns, no height snapping, no approximation by bounds.

## Lifecycle

The probe follows the application's near-field set (`worldgen-runtime`'s collision chunks: 3×3 chunks of 64 m at 32 cells) and has no scheduler of its own.

- **Keys**: every body carries a stable key, `shape_key(kind, chunk_x, chunk_z)`: two kind bits (dynamic, ground, overhang, character) and 31 bits per chunk axis. Chunk coordinates outside ±2³⁰ fail closed. Load order, body slots and world rebuilds never change a key.
- **Reuse**: an unchanged chunk keeps its bodies; a removed chunk's preparation stays in a 16-entry cache and is re-admitted without preparing when it returns with the same geometry (FNV-1a fingerprint of resolution, vertices and indices). A regenerated chunk is prepared again.
- **Seams**: neighbouring chunks share their border vertices exactly. Each heightfield's cell size is rounded up by ulps when needed so its last column reaches the neighbour's first, so seams overlap by at most a few ulps and never gap. A point exactly on a seam touches two (or four) heightfields at one height; the engine reports the lowest key (Physics Engine orders keyed bodies by key), independent of load order.
- **Bounded residency**: resident colliders are the near-field heightfields plus their overhangs. Physics Engine keeps a removed heightfield's prepared grid in the world ([physics-engine#614](https://github.com/moritzbrantner/physics-engine/issues/614)), so after 18 removals the probe rebuilds its world from the resident preparations (no preparation runs) when it next resets its bodies.

## Workload

48 dynamic bodies (24 CCD spheres, 24 free boxes) dropped around the focus, plus 4 player-sized capsule characters (0.55 m half segment, 0.35 m radius, `Player.tsx`) walking through Physics Engine's character controller with gravity, reset every 300 steps or on recenter. `ground_ray`, `capsule_sweep` and `traverse` expose rays, capsule casts and a single-capsule walk for comparisons.

Physics Engine gives dynamic spheres and boxes rigid contacts with heightfields and meshes; dynamic capsules and wedges take none from heightfields (and fail against meshes), so the former mixed capsule/wedge bodies are gone and capsules are exercised as characters instead. Box CCD against meshes is unsupported, so boxes do not use CCD.

## Comparison with Rapier

`tests/rapier_parity.rs` builds the demo's Rapier trimeshes from the same generated 3×3 near field (seed 1, re-pinned from 42 in #130 when the terrain changed; negative coordinates) and compares (`cargo test -p worldgen-physics-probe --release`):

| Check | Samples | Tolerance | Observed (2026-12-07) |
| --- | --- | --- | --- |
| Vertical rays, every 0.5 m (every lattice line, seam and corner) and every 0.37 m between | 415,780 | 1 mm height; same kind; same chunk off seams | 0.045 mm; 1,297 overhang hits |
| Horizontal rays into the overhang supports and upward rays under the roof | 80 | 1 mm | 0.004 mm |
| Capsule sweeps: down from 4 m above the ground, sideways into the overhang | 4,144 | 2 cm time of impact | 5.4 mm |
| Character traversal: four 8–10 s routes across seams, diagonally and under the overhang (Rapier's controller with the engine's offset, slope and snap) | 2,280 ticks | 5 cm centre per tick | 0.8 cm |

The current walking probes place the patrol on an open patch selected by relief,
and select a low-slope crossing for each seam direction before simulation.
Both controllers must cross the specified seams, including both axes on the
diagonal. The fourth route passes the building wall. The former northbound
path now meets a cliff and separately checks that both controllers advance
and stop below it. The table above records the earlier benchmark.

Unit tests also pin rays to the drawn triangle IDs and to `TerrainSurface::mesh_height` (≤ 1 mm), gap-free seams and corners at negative coordinates (rays and capsule casts), identical results and keys across load orders and evict/reload churn, bounded residency while streaming 12 chunks out and back, bodies and characters resting on the drawn surface, and fail-closed input.

## Determinism, native and WASM

`reference::run_reference` builds 3×3 chunks from integer millimetre heights on the near-field lattice (worldgen's `f32` sampling is not bit-identical across targets, see `docs/terrain-surface.md`), loads them in a scrambled order, casts 2,401 rays and capsule sweeps, then steps the workload 240 times. Repeated runs are identical (`repeated_workloads_are_deterministic`). The WASM build exports it as `referenceReport()`; on 2026-12-02 native and WASM (Node 24) gave the same digest, `06108bb45281243f`, bit for bit. It is not pinned as a fixture: it moves whenever Physics Engine's `main` does.

## Measurements

`cargo run --release -p worldgen-physics-probe --example probe_bench [out.json]` compares the former box columns (rebuilt on the current engine), the prepared shapes and Rapier's trimeshes on the same near field. Wall-clock times are advisory medians on one development machine (three runs on 2026-12-02, ranges); memory is live heap from a counting allocator.

| | Box columns | Prepared heightfields + meshes | Rapier trimeshes |
| --- | --- | --- | --- |
| Fixed bodies for 9 chunks | 576 | 9 + 3 | 9 + 3 |
| Admission of 9 chunks (preparation included) | 0.13–0.23 ms | 1.9–2.6 ms (preparation 1.8–2.5 ms) | 3.1–5.7 ms |
| Retained / peak heap | 304 / 412 KiB | 559 / 563 KiB | 1,959 / 2,148 KiB |
| Vertical ray | 0.21–0.39 µs | 0.28–0.55 µs | 0.24–0.36 µs |
| Worst ray departure from the drawn mesh | up to 5 m | 0.004 mm | 0.043 mm |
| Capsule sweep (8 m) | 0.9–2.0 µs | 1.5–3.2 µs | 5.9–9.1 µs |
| Worst sweep difference from Rapier | 6.8 m | 1.0 cm | — |
| Step, 48 bodies only | 0.026–0.047 ms | 0.23–0.27 ms | — |
| Step, probe workload (48 bodies + 4 characters) | — | 0.34–0.44 ms (p95 0.73–0.75) | 0.37–0.46 ms (p95 0.98–1.30) |

The box columns are cheap because they are wrong: their flat tops sit up to 5 m off the drawn ground, so bodies come to rest early on few contacts. Streaming the near field 12 chunks east and back (24 moves, 66 admissions): 0.75–1.04 ms median per move (2.2–3.2 ms worst), 10–12 resident colliders throughout, live heap 0.60 → 1.66 MiB at most (including the preparation cache), against 0.53 → 4.40 MiB for a bare world that only adds and removes the same heightfields (physics-engine#614).

## Remaining gaps

- **Removed heightfields are retained** by Physics Engine ([#614](https://github.com/moritzbrantner/physics-engine/issues/614)); the probe's world rebuild works around it.
- **Embedded capsule casts**: a long capsule cast that starts overlapping a mesh face can miss the initial overlap ([physics-engine#615](https://github.com/moritzbrantner/physics-engine/issues/615)); 29 of 4,156 parity sweeps start that way against overhang supports and are skipped. A walking player never starts embedded.
- **Dynamic shapes**: dynamic capsules and wedges take no terrain contacts in Physics Engine; the probe drops them rather than letting them fall through.
- **Player model**: the demo's player is a Rapier dynamic capsule, not a character controller; the traversal comparison runs both engines' controllers on identical inputs instead.
- **Mixed LOD seams**: collision chunks are all at the near-field resolution; seams between different resolutions are not admitted or tested.
- The bit-for-bit WASM comparison covers the reference workload in Node (native 120–145 ms per run, WASM 220 ms). In headless Chromium on the WebGL 2 backend (`?physics=probe&diagnostics=1`, with and without `renderer=webgl`) the probe reported 0.70–0.76 ms per step with 9 heightfields, 4 overhangs and all 4 characters grounded; the native WebGPU backend was not available there.
