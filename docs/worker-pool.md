# Generation worker pool (#37)

The [valley fly-through](valley-route.md) showed that CPU generation of the
detail meshes is the bottleneck: during the fast flight, LOD streaming fell
behind. This note evaluates the native viewer's small generation pool on that
route by worker count and queue policy, and records what changed.

## Ownership

- `worldgen-runtime` stays the one scheduling authority. It decides what is
  desired, at which priority, and what is obsolete.
- The viewer's `JobQueue` (`apps/wgpu-viewer/src/scheduler.rs`) only holds
  that decision for the workers. The next idle worker takes the most urgent
  pending job. Jobs the runtime cancels are dropped while pending; running
  ones are flagged.
- A worker only executes. The valley's detail generation checks the flag once
  per grid row (`worldgen_core::generate_valley_detail_unless`) and stops. A
  completed mesh is identical to `generate_valley_detail`'s. The world's
  chunk snapshots are cheap and still run to the end.
- There is no general job system. The pool is a fixed number of threads over
  one queue, and the worker count is a command-line choice (`--workers N`,
  default available parallelism − 1, at most 4).

## What changed

- **Urgent first** (runtime). A desired chunk with no cached LOD to show,
  or one whose LOD carries collision, now goes before every visual promotion
  that already has a fallback on screen. Distance and heading still order
  each group. Before, a chunk entering the far edge of the valley's 25 × 25
  ring queued behind up to 300 promotions and stayed a hole for seconds. In
  the browser's world ring the same rule puts new edge chunks and near-field
  collision ahead of visual refinements.
  `WorldRuntime::with_distance_only_priority` keeps the old order for
  comparisons.
- **Stop obsolete work** (viewer). A running valley job the runtime cancels
  now stops at its next row instead of finishing a mesh the runtime will
  reject.
- **Metrics.** The route report has a `pool` section: queue depth (pending
  and running jobs) per frame, requested, dropped, flagged, aborted,
  completed, stale and accepted jobs, and the worker time each used.
  `frames.csv` adds `pending` and `running` columns. `--pool-before` runs the
  route with the policy before #37.

## Deterministic model

`worldgen-wgpu-viewer --pool-model OUT [--valley TIER]` plays the route's
1 800 poses through the same runtime profile and the same `JobQueue` with
virtual workers. A job costs 2.6 µs per evaluated detail vertex, the padded
grid included. That is the single-thread `valley_bench` median: 21.3 ms per
chunk at 1M and 209 ms at 10M, and the 100M reference's 2.06 s. The tables
below keep that calibration. #29 has since made a detail chunk about 2.2×
cheaper to generate (`docs/geological-valley.md`), so the model's times are
now pessimistic; its comparisons between policies still hold. Time advances
by 1/60 s per frame. The model does not measure the machine, so it gives the
same numbers on every run. It ignores contention between workers and upload
cost, and an aborted job stops at once.

| Tier | Workers | Policy | Frames missing a chunk | Pending jobs (median / p95 / max) | In flight (max) | Stale / aborted / dropped jobs | Request to resident, frames (median / p95) | Worker time wasted |
| --- | ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 10m | 1 | before | 126 | 0 / 45 / 79 | 80 | 0 / 0 / 4 | 48 / 64 | 0 % |
| 10m | 1 | current | 6 | 0 / 18 / 55 | 56 | 0 / 0 / 3 | 47 / 64 | 0 % |
| 10m | 2 | before | 62 | 0 / 39 / 43 | 45 | 2 / 0 / 0 | 25 / 32 | 3 % |
| 10m | 2 | current | 2 | 0 / 14 / 31 | 33 | 0 / 2 / 0 | 23 / 30 | 2 % |
| 10m | 4 | before | 32 | 0 / 28 / 40 | 44 | 0 / 0 / 0 | 13 / 16 | 0 % |
| 10m | 4 | current | 2 | 0 / 7 / 18 | 22 | 0 / 0 / 0 | 13 / 16 | 0 % |
| 10m | 6 | before | 16 | 0 / 0 / 38 | 44 | 0 / 0 / 0 | 7 / 13 | 0 % |
| 10m | 6 | current | 2 | 0 / 0 / 15 | 21 | 0 / 0 / 0 | 7 / 13 | 0 % |
| 100m | 1 | before | 1 318 | 188 / 288 / 311 | 312 | 0 / 0 / 116 | 308 / 692 | 0 % |
| 100m | 1 | current | 109 | 81 / 111 / 121 | 122 | 0 / 1 / 80 | 155 / 384 | 4 % |
| 100m | 2 | before | 1 318 | 185 / 282 / 308 | 308 | 3 / 0 / 106 | 185 / 477 | 6 % |
| 100m | 2 | current | 62 | 79 / 106 / 117 | 119 | 0 / 1 / 73 | 170 / 592 | 3 % |
| 100m | 4 | before | 946 | 38 / 240 / 246 | 249 | 4 / 0 / 60 | 178 / 840 | 6 % |
| 100m | 4 | current | 39 | 13 / 69 / 90 | 94 | 0 / 5 / 32 | 154 / 628 | 6 % |
| 100m | 6 | before | 170 | 0 / 116 / 133 | 137 | 6 / 0 / 7 | 94 / 179 | 8 % |
| 100m | 6 | current | 22 | 0 / 24 / 58 | 64 | 0 / 4 / 2 | 91 / 198 | 3 % |
| 100m | 8 | before | 108 | 0 / 36 / 68 | 76 | 4 / 0 / 0 | 55 / 125 | 7 % |
| 100m | 8 | current | 14 | 0 / 10 / 19 | 27 | 0 / 4 / 0 | 47 / 123 | 3 % |

The route has 1 800 frames. At 1M every configuration keeps up: 0 to 12
frames miss a chunk. The full table, with each change on its own, is
written to `OUT/pool-model.md`. At 100M with 6 workers, urgent first alone
takes the frames missing a chunk from 170 to 22. Stopping obsolete work alone
takes the wasted worker time from 8 to 5 %, and both together to 3 %.

## Timed route runs

Real threads, `--route --valley TIER --workers N` with and without
`--pool-before`, one timed LOD run each, interleaved. Same machine as the
[valley route](valley-route.md) (RTX 3060 Ti, Ryzen 7 5700X), 2026-12-06. The
CPU was shared with other agents' builds and tests and held to a 10–16 core
quota by the thermal guard. Generation times on the same configuration
differed by up to 2× between runs, so read the spread, not single values.

| Tier | Workers | Policy | Frames missing a chunk | Pending jobs (max) | Generate ms per chunk (median / p95) | Request to resident ms (median) | Stale jobs (worker s) | Aborted jobs (worker s) | Worker time wasted |
| --- | ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 10m | 2 | before | 68 | 43 | 53 / 222 | 485 | 2 (0.5) | 0 | 4 % |
| 10m | 2 | current | 6 | 33 | 52 / 222 | 469 | 0 | 2 (0.3) | 2 % |
| 10m | 6 | before | 26, 21 | 38, 38 | 78 / 300, 54 / 331 | 241, 232 | 1 (0.3), 0 | 0 | 2 %, 0 % |
| 10m | 6 | current | 4, 15 | 18, 45 | 55 / 269, 110 / 618 | 238, 502 | 0 | 0, 2 (0.7) | 0 %, 2 % |
| 100m | 4 | before | 1 318 | 310 | 594 / 5 975 | 17 116 | 7 (45.7) | 0 | 29 % |
| 100m | 4 | current | 183 | 117 | 724 / 6 180 | 18 881 | 1 (5.5) | 10 (34.5) | 24 % |
| 100m | 6 | before | 1 318, 1 318 | 309, 309 | 499 / 5 678, 310 / 6 887 | 11 313, 8 996 | 11 (99.8), 9 (78.3) | 0 | 53 %, 45 % |
| 100m | 6 | current | 173, 26 | 113, 74 | 467 / 8 531, 563 / 4 606 | 16 911, 7 140 | 0, 1 (4.1) | 13 (45.6), 7 (11.8) | 19 %, 8 % |

The second 10m current run generated at half the speed of the others (the
CPU was busier), which is where its 15 frames come from. Real runs waste more
than the model predicts: under contention a full-density 100M chunk took 5 to
8 s instead of 2 s, so a promotion that turns obsolete has burnt more worker
time by then. Aborted jobs still cost the time they ran before their next row
check.

## Conclusions

- **Queue policy matters more than worker count.** With the old order, no
  worker count kept the 100M flight free of holes. Urgent first removes most
  of them at every count: with 2 workers it leaves fewer holes (62 frames)
  than 8 workers did before (108).
- **Worker count.** Past 4 workers at 10M, and past 6 at 100M, the model
  gains little: the queue is empty for most of the route and workers are busy
  for under half of it. On a shared, quota-limited CPU, more threads mostly
  make each job slower. The default stays available parallelism − 1, at
  most 4; the route script keeps `WORKERS=6`. These are structural results on
  this route, not FPS claims.
- **Bounded.** The queue and the in-flight set stay within the ring: at most
  2 × 625 jobs, asserted by the model test, and well below it on the route
  (max 121 with the current policy). `long_traversal_keeps_resident_chunks_bounded`
  keeps the world ring's residency bounded over 24 chunks of travel.
- **Remaining bottleneck.** Every full-density 100M chunk still takes about
  2 s of one core, and request-to-resident latency is unchanged. Making a chunk
  cheaper to generate and to hold is the next step: compressed residency
  (#76) and the generation hot paths (#29). Showing a coarse LOD first for
  chunks with nothing on screen belongs to staged readiness (#38).

## Reproducing

```sh
cargo build --release -p worldgen-wgpu-viewer
target/release/worldgen-wgpu-viewer --pool-model OUT            # deterministic, about 25 s
target/release/worldgen-wgpu-viewer --route OUT/current --valley 100m --workers 6
target/release/worldgen-wgpu-viewer --route OUT/before --valley 100m --workers 6 --pool-before
```

Evidence (not in git): `/home/moenarch/moritzbrantner/artifacts-wg/37/` on
the benchmark machine, with the model's JSON and table and each timed run's
report and frame CSV.
