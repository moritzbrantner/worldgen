# Staged chunk readiness (#38)

Does a streamed chunk become useful sooner if its resources arrive in
semantic stages instead of as one payload? The candidate stages were terrain
needed for visual continuity, near-field collision, cave and water geometry,
large scenery, and vegetation. This note measures what each stage costs and
keeps one: a **coarse preview** for chunks with nothing on screen. Every
other category stays monolithic, with the evidence below.

## What each world-chunk resource costs

`cargo run --release -p worldgen-core --example chunk_stages -- --seed SEED --repeats 5`
generates the browser's 7 × 7 ring (64 m chunks: resolution 32 within one
chunk, 16 within two, 8 beyond). It times `generate_chunk` as a whole and,
separately, the two stages it composes besides the ground pass:
`generate_instances` (trees, shrubs, rocks) and `generate_overhang_mesh`
(caves). Both are now public so they can be measured and staged; the
generator itself is unchanged. The ground pass is the remainder: heights,
normals, colours, climate and water from the same samples. Results are
single-thread medians on the shared benchmark machine, 2026-12-07; the three
seeds agree within 0.7 ms.

| Band | Chunks | Total ms | Ground ms (share) | Scenery ms (share) | Overhang ms | Scenery instances | Overhang triangles |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 32 (near, collision) | 9 | 7.5–8.2 | 7.2–7.8 (96 %) | 0.32–0.34 (4 %) | 0.00 | 267–346 | 0–144 |
| 16 | 16 | 2.3–2.4 | 2.0–2.1 (86 %) | 0.33–0.35 (14 %) | 0.00 | 482–531 | 72–180 |
| 8 (far) | 24 | 0.86–0.94 | 0.54–0.59 (62 %) | 0.33–0.35 (38 %) | 0.00 | 684–868 | 72–216 |

The whole ring takes about 130 ms on one thread, and scenery is 12 % of it.
Placement does not depend on resolution, so a far chunk pays the same
0.33 ms as a near one. Overhangs exist in about one chunk in five and
cost less than the timer resolves.

## Stages

| Candidate | Decision | Evidence |
| --- | --- | --- |
| Terrain for visual continuity | **Staged** (opt-in previews, below) | Valley, 100M, 6 workers: the first pose is covered in 1.3 s instead of 4.9 s (model) and in 5.2 s instead of 15.7 s (real run) |
| Near-field collision | Monolithic, prioritised | The browser builds its Rapier heightfields from the ground pass's positions, so there is no separate collision payload to stage. Since #37, collision chunks are urgent and go ahead of visual promotions. |
| Cave and water geometry | Monolithic | Water comes from the ground pass's own samples, and splitting it out would sample twice. Overhangs cost under 0.01 ms per chunk. |
| Large scenery and vegetation | Monolithic | 0.33 ms per chunk. Sending the ground without it would bring a near chunk's terrain 4 % sooner, about 0.3 ms. The whole ring is about 130 ms, so that gain does not justify a second payload and its state. |

The scenery numbers cover generation only. The browser flattens every
chunk's instances into whole-world arrays when a chunk changes. That
integration cost is #29's, not a reason to stage generation.

## Coarse previews

A `StreamingProfile` with `previews: true` asks `worldgen-runtime` for a
visual-continuity stage. A desired chunk with no cached LOD at all (a hole)
that is planned finer than the last band gets a preview: the same chunk at
the last band's resolution, requested ahead of every full request. The
preview is cached like any LOD and shows as the chunk's fallback until the
full LOD replaces it. The chunk's own full request gives up its
urgent-first priority, since the preview will be on screen first, unless it
carries collision.

- **Authority.** The runtime plans previews, accepts their completions,
  cancels them with their chunk, protects them from eviction while they are
  a needed fallback, and drops them on `reset_world` and `invalidate`. A
  preview is an ordinary generation request: no second generation path.
- **Bounded and observable.** There is at most one preview per desired
  chunk. `RuntimeDiagnostics::preview_chunks` counts the previews in flight.
- **Opt-in.** The valley's LOD profile turns previews on. The world profile
  (browser and default viewer) keeps them off: its whole ring generates in
  about 130 ms. `--no-previews` turns them off for comparison runs.

### Deterministic model

`--pool-model` (see [worker-pool.md](worker-pool.md)) now also reports
**coverage**: the frames until every desired in-scene chunk of the first
pose shows some LOD. It compares #37's policy with and without previews.

| Tier | Workers | Coverage / settled s, #37 | Coverage / settled s, + previews | Frames missing a chunk on the route | Pending jobs p95 / max, #37 → + previews |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1m | 2 | 0.2 / 0.2 | 0.1 / 0.2 | 0 → 0 | 0 / 20 → 0 / 13 |
| 10m | 1 | 3.0 / 3.0 | 0.8 / 3.2 | 6 → 6 | 0 / 56 → 0 / 45 |
| 10m | 2 | 1.5 / 1.5 | 0.4 / 1.6 | 2 → 2 | 0 / 33 → 0 / 26 |
| 10m | 6 | 0.5 / 0.5 | 0.1 / 0.6 | 2 → 2 | 0 / 21 → 0 / 14 |
| 100m | 1 | 28.8 / 28.8 | 7.3 / 31.4 | 109 → 109 | 82 / 122 → 41 / 86 |
| 100m | 2 | 14.4 / 14.4 | 3.7 / 15.9 | 62 → 62 | 81 / 119 → 43 / 85 |
| 100m | 4 | 7.2 / 7.2 | 1.8 / 8.0 | 39 → 39 | 17 / 94 → 10 / 57 |
| 100m | 6 | 4.9 / 4.9 | 1.3 / 5.4 | 22 → 22 | 3 / 64 → 3 / 47 |
| 100m | 8 | 4.1 / 4.1 | 0.9 / 5.0 | 14 → 14 | 3 / 27 → 3 / 20 |

- **Coverage** comes 3.5 to 5 times sooner at 10M and 100M, at every
  worker count (about 2 times at 1M, where it is already 0.1–0.3 s).
- **Settling** the full-detail pose takes about 10 % longer. That is the
  previews' extra work, done up front.
- **The route requests the same number of jobs** with previews (1 013 at
  1M and 10M, 1 014 at 100M). A preview is the quarter-resolution LOD the
  chunk drops to later in the flight, so it is generated early, not extra.
- **Frames missing a chunk on the route do not change.** Those holes are
  chunks entering the far edge of the ring, already at the coarsest
  resolution, so there is nothing coarser to show first.

### Timed route runs

Real threads, `--route --valley TIER --workers 6`, with and without
`--no-previews`, one run each, 2026-12-07, under a 9–11 core thermal quota
shared with other builds.

| Tier | Previews | Coverage s | Settled s | Frames missing a chunk | Generate ms per chunk (median) |
| --- | --- | ---: | ---: | ---: | ---: |
| 10m | off | 2.23 | 2.23 | 4 | 106 |
| 10m | on | 0.42 | 1.42 | 9 | 117 |
| 100m | off | 15.7 | 15.7 | 91 | 401 |
| 100m | on | 5.20 | 22.9 | 98 | 725 |

Coverage follows the model. Settling and the route's missing frames vary
with the CPU the other jobs left: the 100M run with previews generated at
half the speed of the run without. The model, not these runs, is the
like-for-like comparison.

## Not in this slice

- Staging the world's scenery or collision payloads (no evidence that it
  pays; above).
- Previews for chunks entering the ring's far edge. They are already at the
  coarsest band. A coarser band would mean a new LOD level, not a stage.
- Browser measurements: the costs above are native, single-thread. The
  browser's world profile keeps previews off.

Evidence (not in git): `/home/moenarch/moritzbrantner/artifacts-wg/38/` on the
benchmark machine: the stage costs, the model's table and JSON, and each
timed run's report.
