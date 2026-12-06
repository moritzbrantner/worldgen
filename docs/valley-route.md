# Geological valley fly-through (#76)

Second slice of #76: a reproducible fixed-camera route through the
[geological valley](geological-valley.md) in the native wgpu viewer (#62). It runs in
the runtime's conventional LOD and in a full-source reference mode, at the 1M,
10M and 100M source-triangle tiers. This is evidence, not a gate.

## Running it

```sh
cargo build --release -p worldgen-wgpu-viewer
apps/wgpu-viewer/scripts/valley-route.sh OUT_DIR 1m 10m 100m
```

Per tier and mode the script makes a **timed** run and a **capture** run
(`--route DIR --valley TIER [--reference] [--capture] [--compare REF_DIR]`).
Each run writes `report.json`, `frames.csv` (every frame) and a
`gpu-memory.json` sampled with `nvidia-smi`. A capture run also writes
`stills/`, `frames/` (every 30th frame) and `route.mp4`, and the script adds
`reference-vs-lod.mp4` (reference on the left). Rendering is headless,
through the viewer's own pipeline and shader, at 1280 × 720.
`--valley TIER [--reference]` flies the same scene in the window.

- **Route.** 30 s at 60 frames, a pure function of the seed (`geological
  valley`). It goes slowly along the foot of the east cliff (close-up rocks,
  0–6 s), flies at about 135 m/s over the floor across six 240 m chunk rows
  (chunk transitions, 7.5–18 s), then rises to about 360 m and looks down the
  valley at the plateau mountains (18–30 s). Stills: `closeup` (frame 150),
  `transition` (660), `rise` (1380), `mountains` (1740).
- **Timed run.** Frames are paced at 60 Hz. The route advances by frame, so
  streaming gets real time to keep up. CPU time covers one frame's streaming
  poll, uploads, culling, encode and submit. GPU time is the terrain pass,
  measured with timestamp queries that are read back asynchronously.
- **Capture run.** Before each frame it reads back, it waits until no
  requested chunk is in flight. LOD frames therefore show what the policy
  asks for, and they are deterministic.
- **Reference mode.** All 64 scene chunks are drawn at the tier's full
  detail resolution, with no skirts. They are generated once and kept.
- **LOD mode.** `worldgen-runtime` remains the one LOD authority. It
  plans the valley with a `StreamingProfile` instead of the world's default
  budget: 240 m chunks, ring radius 12 (covering the 2.6 km far plane), the
  tier's resolution within 1 chunk, ½ within 3 chunks, ¼ beyond, and its
  existing fallback-until-promotion. Neighbours of different LOD share every
  coarse border vertex. A 6 m skirt under each chunk hides the T-junction
  slivers. Chunks outside the bounded scene are empty.
- Both modes cull chunks against the frustum and use the same far plane and
  fog.

## Results

RTX 3060 Ti, Vulkan, NVIDIA 595.99.02, 6 generation threads, 2026-12-06.
The machine was shared with other agents' builds and tests under a thermal
CPU quota, so CPU timings, generation timings above all, are noisy. Frame
times are from the timed runs. Image quality is from the capture runs,
compared with the reference capture at 60 frames: **off** is the share of
pixels more than 8/255 off, and **holes** are enclosed sky pixels where the
reference has terrain, the measures of render-engine's terrain LOD report.

| Tier | Mode | Source tris | Resident tris (median / max) | Submitted tris (median / p95) | Generate ms per chunk (median / p95) | Upload ms per chunk (median / p95) | Load s | CPU ms (median / p95) | GPU ms (median / p95) | GPU buffers | Device memory above idle | RSS peak | Frames missing a chunk | Off % (median / p95 / max) | Holes px |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1m | reference | 991 232 | 0.99 M / 0.99 M | 480 k / 712 k | 74 / 121 | 0.14 / 0.18 | 0.8 | 0.39 / 0.58 | 1.15 / 1.58 | 30 MB | 262 MiB | 314 MiB | 0 | — | — |
| 1m | lod | 991 232 | 0.60 M / 0.96 M | 135 k / 156 k | 9 / 94 | 0.09 / 0.61 | 0.3 | 0.80 / 1.68 | 0.48 / 0.54 | 29 MB | 227 MiB | 316 MiB | 17 (49 on a fallback) | 0.98 / 10.0 / 10.5 | 0 |
| 10m | reference | 10 035 200 | 10.0 M / 10.0 M | 4.86 M / 7.21 M | 712 / 824 | 0.96 / 59 | 8.0 | 0.30 / 0.46 | 3.99 / 7.89 | 302 MB | 603 MiB | 712 MiB | 0 | — | — |
| 10m | lod | 10 035 200 | 5.65 M / 8.96 M | 1.16 M / 1.49 M | 142 / 886 | 0.90 / 8.1 | 2.1 | 0.70 / 2.40 | 2.09 / 2.79 | 271 MB | 599 MiB | 351 MiB | 101 (453 on a fallback) | 0.85 / 7.5 / 7.9 | 0 |
| 100m | reference | 100 026 368 | 100.0 M / 100.0 M | 48.5 M / 71.9 M | 2 064 / 2 154 | 15 / 78 | 22.8 | 0.31 / 0.48 | 9.87 / 14.49 | 3.00 GB | 3 400 MiB | 6.30 GiB | 0 | — | — |
| 100m | lod | 100 026 368 | 43.0 M / 67.6 M | 7.10 M / 12.3 M | 538 / 5 315 | 1.7 / 80 | 12.4 | 0.74 / 3.66 | 4.83 / 6.15 | 2.03 GB | 2 334 MiB | 1.27 GiB | 1 191 (1 318 on a fallback) | 0.56 / 4.3 / 4.4 | 1 (1 frame) |

How to read the columns:

- **Source tris** count the tier's whole scene.
- **Resident tris** include LOD skirts: 0.5 to 2 % of the tris submitted in
  LOD mode.
- **Submitted tris** are after frustum culling.
- **Load** is the time until the first pose has every chunk: the whole scene
  in reference mode, the ring in LOD mode.
- **Upload** is CPU-side buffer creation (`create_buffer_init`). Request to
  resident, which includes queueing, generation and upload, has a median of
  0.5 / 4.4 / 12.4 s for the reference at 1M / 10M / 100M.
- **Missing a chunk** counts timed-run frames where a desired in-scene chunk
  had no resident LOD. The capture run settles first and has none.
- **Device memory** is whole-device `nvidia-smi` peak minus idle, sampled
  every 200 ms.

Unavailable counters: per-draw GPU counters (primitives actually rasterised,
overdraw) are not exposed on this wgpu path. GPU upload completion is not
timed separately, so upload latency above is CPU-side. Driver-reported
per-process VRAM is not read; the whole-device sample stands in.

Run times: with the 100M tier, the reference scene takes about 23 s to
generate, and the full route with 64 chunks at full density holds 3.0 GB of
vertex and index buffers. The RSS peak of the 100M reference was 6.3 GiB,
slightly above the 6 GB per-run budget this machine allows. It ran to the
end. The 100M LOD capture settled each captured frame and took 53 s for the
30 s route.

### Image quality

LOD frames stay close to the reference near the camera. All of the error is
in the far bands: at the ¼ resolution the plateau's rock texture smooths out
and the distant strata thin. The worst frames are the high down-valley view
(frames 1530–1710). The error falls with density because a ¼-resolution
chunk at the 100M tier still has about 1.1 m spacing, close to a pixel at
840 m, while at 1M it has 22 m. Skirts close the LOD seams: 0 hole pixels at
1M and 10M, and 1 pixel in 1 frame at 100M. For comparison, render-engine's
report (PR #243) measured the valley heightfield at 2.1 M triangles: 1.2 to
7.8 % off at p95 for mmorpg's tiles and 0.42 % for the virtual geometry cut.

Stills and videos are not committed. They are listed under *Evidence* below.

## Bottleneck

**CPU generation of the detail meshes, then their residency. GPU
rasterisation is not the bottleneck.**

- **Generation.** A full-density 240 m chunk takes 0.7 s at 10M and 2.1 s at
  100M on one thread. During the fast flight, LOD streaming falls behind:
  at 10M, 101 frames are missing a chunk; at 100M, 1 191 of the 1 800 frames
  are. Even with the coarse fallbacks, a full-source scene load takes 8 s at
  10M and 23 s at 100M.
- **Residency.** Vertices are uncompressed: 36 bytes each and 4 bytes per
  index. The 100M scene therefore needs 3.0 GB of GPU buffers and 6.3 GiB of
  peak process memory. LOD mode at 100M still kept up to 67.6 M triangles
  resident (2.0 GB). Its cache budget counts the empty out-of-scene keys of
  the ring, so nothing was evicted along this route.
- **GPU.** The same GPU draws the whole 100M scene (48.5 M submitted
  triangles after culling) in 9.9 ms (p95 14.5 ms). The conventional LOD
  halves that, to 4.8 ms. CPU frame time stays under 1 ms at the median in
  every mode. Its p95 and max come from uploads that land in a frame: up to
  80 ms for a 47 MB full-density chunk at 100M.

So the representative bottleneck is producing and holding the source, not
drawing it. A GPU-driven virtual geometry cut mainly saves GPU time, which
here is not what limits a 100M valley. Deepening it pays off only together
with offline or cached cluster builds and streamed, compressed residency. The
dense LOD numbers above give the baseline that work must beat.

## Compact residency (third slice)

The viewer now keeps chunks in a compact form. Vertices are packed on the
generation threads, and the main thread only creates buffers.

- **Vertices: 16 bytes instead of 36.** A position is three 16-bit counts of
  a 1/128 m quantum from the chunk's origin. The origin lies on the quantum
  grid, and the quantum is a power of two, so neighbouring chunks decode
  their shared border vertices to identical bits (tested). Each position is
  within 3.9 mm of the source. The normal is octahedral in two snorm16. The
  colour is sRGB-encoded in four bytes and decoded in the shader. Each chunk
  has one 16-byte instance holding its origin and quantum. Every chunk of the
  valley scene fits the finest quantum. A chunk whose relief exceeds 512 m
  would double it.
- **Indices: one buffer per grid topology.** Every valley chunk of one
  resolution, with or without skirts, has the same indices. The renderer
  keeps one shared index buffer per topology and frees it when no chunk uses
  it. Before, a chunk's own `u32` indices took 24 bytes per vertex, more than
  the vertices. World chunks keep their own indices.

Same route and machine, 6 workers, 2026-12-06. This time the CPU was held to
a 7–9 core quota. The 100M chunks took 7–8 s each to generate, 4× slower than
before, so the 100M load times and the LOD readiness are not comparable
between the two slices. The bytes and image differences below do not depend
on the CPU.

| Tier | Mode | Resident GPU buffers, before → now | Bytes per resident triangle | RSS peak, before → now | GPU ms (median / p95), now | Off % vs the f32 reference (median / p95 / max) | Holes px |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1m | reference | 30 MB → 8.3 MB | 30 → 8.4 | 314 → 314 MiB | 0.91 / 1.37 | — | — |
| 10m | reference | 302 MB → 82.7 MB | 30 → 8.2 | 712 → 472 MiB | 3.94 / 5.26 | 0.025 / 0.038 / 0.040 | 1 (1 frame) |
| 10m | lod | 271 MB → 75.0 MB (8.96 M tris max both) | 30 → 8.4 | 351 → 333 MiB | 1.63 / 2.23 | 0.88 / 7.6 / 8.0 (was 0.85 / 7.5 / 7.9) | 1 (1 frame) |
| 100m | reference | 3.00 GB → 821 MB | 30 → 8.2 | 6.30 → 2.09 GiB | 9.63 / 14.3 | 0.072 / 0.116 / 0.125 | 0 |

- **Bytes per resident triangle** fall from 30 to 8.2–8.4, a factor of 3.6
  at every tier. The 100M scene now holds 821 MB of GPU buffers instead of
  3.0 GB, and its process peak is 2.35 GiB instead of 6.3. That is under this
  machine's 6 GB per-run budget.
- **Image cost.** Against the f32 reference capture of the second slice, the
  compact reference differs on at most 0.13 % of pixels, and 1 hole pixel in
  1 of 120 compared frames. That is below the LOD's own error. The LOD capture
  keeps its error (median 0.88 % against 0.85 %).
- **GPU time** barely moves: rasterisation dominates. The 100M timed
  reference ran at 9.6 ms median against 9.9 ms before; 10M LOD at 1.6
  against 2.1 ms. Upload is cheaper: the
  median CPU buffer creation of a full-density 100M chunk took 5–6 ms instead
  of 15 ms.
- **Generation is unchanged.** Request to resident is still about 2 s of one
  core per full-density 100M chunk. #37 reorders that work, and #29 owns
  making it cheaper.

Device memory sampled with `nvidia-smi` is left out of this table. The GPU
was shared with other agents' runs, and the samples were not repeatable
(990 to 2 047 MiB above idle for the same 100M reference).

## Virtual geometry cut: what remains

The cut is not drawn by worldgen's viewer yet. Two of the earlier gaps are
closed in render-engine:

- **A builder for these meshes.** render-engine #248 added
  `ClusterMeshData::from_grid(mesh, cells, GridClusters { cluster_cells,
  diagonal })`, library API rather than example code. It builds a crack-free
  quadtree hierarchy over any regular `(cells + 1)²` vertex grid, including
  grids whose vertices lean off it, so the valley's ledges and overhangs need
  no heightfield. Any cell count works: 88, 280 and 884 need no padding.
  `Diagonal::Anti` matches `generate_valley_detail`'s index order, so with
  the cut off the mesh draws exactly worldgen's triangulation. The hierarchy
  adds indices only, never vertices.
- **A measurement on this workload.** render-engine #251
  (`examples/valley_route.rs`, `docs/virtual-geometry-mode.md`) draws this
  route's 64 real detail chunks, with ledges and overhangs, against
  worldgen's own LOD bands, settled rather than streamed.
  - At 10M, at equal error, the GPU-selected cut costs about 15 % less GPU
    time: 1.08 against 1.27 ms at 2.35 % of pixels off, and 0.77 against
    0.92 ms at about 12 %. The saving is in the shadow cascades. It costs
    about 0.1 ms more CPU. CPU selection costs 3.5 ms of `prepare` at this
    scale.
  - At 1M the cut does not pay: 2.7 m between vertices leaves the GPU
    nothing to save.
  - `from_grid` adds 46 ms to a 0.66 s full-density 10M chunk (7 %).
    Generation stays the load cost.

What remains:

1. **The viewer does not render through render-engine.** The cut runs only
   through render-engine's `World` and `Viewport`
   (`World::add_cluster_mesh`, `VirtualGeometry::Cut { pixels }`,
   `CutSelection::Gpu`, which needs `MULTI_DRAW_INDIRECT_COUNT`). The viewer
   draws with its own wgpu pipeline. A valley mode on the cut still means
   drawing the valley through render-engine's renderer with its frame and
   camera setup. The wgpu major matches (30); glam does not (viewer 0.33,
   render-engine 0.34). Browsers' WebGPU has no counted multi-draw, so there
   the cut would be selected on the CPU.
2. **Residency per triangle.** The cut keeps every level of every chunk
   resident: 539 MB at 10M, about 54 bytes per source triangle (f32
   vertices plus 79 % more indices for the hierarchy). The compact residency
   above holds the same 10M source in 82.7 MB, 8.2 bytes per triangle, and
   worldgen's LOD bands less. At 100M the cut would need about 5.4 GB on an
   8 GB GPU, so render-engine did not run that tier. On this route, where the
   bottleneck is producing and holding the source, the cut makes residency
   worse until it pages, and it holds more than the compact form even then
   unless its vertices are compressed too.
3. **Paging is in progress.** render-engine #165 continues with paging the
   hierarchy so residency follows the cut. Its estimate at 10M and 1 px is
   about 300 MB of the 539 MB, near `lod-fine`'s 263 MB and not below it. The
   100M tier waits on that paging.

So the cut wins GPU time at 10M, which here is not the limit. It becomes
worth a viewer valley mode once render-engine pages the hierarchy, ideally
with compact vertices, or once GPU time limits a denser route.

## Evidence

Not in git. On the benchmark machine, under
`/home/moenarch/moritzbrantner/artifacts-wg76/route/<tier>/`:

- `reference/{timed,capture}/` and `lod/{timed,capture}/` with each run's
  report, frame CSV, device-memory samples, and the capture's stills,
  comparison frames and `route.mp4`;
- `reference-vs-lod.mp4`, the two captures side by side.

The compact residency runs (third slice) are under
`/home/moenarch/moritzbrantner/artifacts-wg/76/route/<tier>/<mode>/{timed,capture}/`.

The generation pool on this route is evaluated in [worker-pool.md](worker-pool.md) (#37):
urgent-first ordering and stopping obsolete jobs cut the 100M frames missing
a chunk from 1 318 to 26–173.

## Not in this slice

The virtual geometry cut on the detail meshes (above: a viewer mode through
render-engine, once its hierarchy pages). Streaming compressed
residency from disk or a cache instead of regenerating it. Adaptive source density
on silhouettes. Error-driven LOD selection. Bounding LOD residency to in-scene
chunks. Repeat runs on an idle machine for tighter CPU timings.
