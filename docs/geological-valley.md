# Geological valley surface source

First slice of #76: a CPU-only geological valley in `worldgen-core` with
adjustable source density. The native-viewer fly-through, screenshots and
GPU/upload metrics are the second slice: [valley route](valley-route.md).

## A surface source, not a second generator

The valley is an opt-in relief of the canonical final-surface sampler
([terrain surface](terrain-surface.md), #86). `TerrainSurface::geological_valley`
turns a surface into the valley source, and everything downstream is the shared
path: carving under water, normals and slope, mesh lowering, instances.

| Surface source | Natural relief and water | Overhangs | Visual detail |
| --- | --- | --- | --- |
| `SurfaceSource::SeedDemo` (default) | Rolling biome terrain, lakes, river at `x = 0` | Overhang boxes | none |
| `SurfaceSource::GeologicalValley` | Carved valley, river on its floor | none (in the detail mesh) | `generate_valley_detail` |

```rust
let surface = TerrainSurface::new(world).geological_valley();
let chunk = surface.generate_chunk(coord, config)?; // collision heightfield
let detail = generate_valley_detail(world, coord, detail_config)?; // visual only
```

A seeded world uses `SeededWorld::surface().geological_valley()`.
`generate_chunk` and `SeededWorld::generate_chunk` stay on the default source,
whose output is byte-identical to `main` before the valley existed: every
channel of six reference chunks and the demo world is pinned by
`default_output_matches_the_main_golden_hash` (captured on 790b1cb). The
valley's own output is pinned separately by `valley_output_matches_its_golden_hash`.

The valley is shaped from the shared natural field: its floor and rims follow
the default natural height (`terrain_height`), climate and biomes are
unchanged, and every value is a pure function of world position and seeds.

## Seeds

The valley's own shapes (axis, strata hardness, gullies, scree, detail) read
`Layer::Valley`, an independent seed stream ([seeds](seeds.md), #87), so a
valley seed change moves only valley output, and the other layers' seeds move
only through the shared natural field the valley reads. The valley is
world-scale geography, so only the world's valley seed is read: an area's
valley pin changes no output and no fingerprint. A valley artifact's
fingerprint covers the world's valley seed and the terrain seeds over its area
and over the valley axis strip on its rows (the floor on a row is the natural
height at the axis). Its digest covers the valley's final heights, water levels
and depths.

## Valley geometry

The valley runs north-south, meandering around world `x = -120` (the axis
stays within `x = -194..-46`):

- **Floor** — a gently bowled floor with a river along the axis.
- **Rock strata** — coherent, tilted 5 m strata. Each stratum has a hardness;
  hard strata form steep cliffs above soft benches (terraced walls).
- **Erosion channels** — gullies cut down the walls at a warped spacing.
- **Scree** — talus aprons at the wall foot.
- **Plateau** — mountains rising away from the rims.

## Collision versus visual detail

The chunk heightfield from the valley surface is the near-field collision
surface. `generate_valley_detail(world, coord, ChunkConfig { size, resolution })`
returns a separate `ValleyDetailMesh` per chunk (positions, normals, colors,
per-vertex `ValleyMaterial`, indices) that is visual only. It adds geometry a
heightfield cannot express: strata ledges and fractured cliff blocks displaced
horizontally toward the valley (overhangs), recessed joints between blocks,
rubble on scree and rough channel beds. Detail stays within 4.4 m horizontally
and 2.2 m vertically of the final surface (tested).

Detail vertices are evaluated at global grid indices, and normals come from a
one-vertex apron evaluated at the neighbours' indices. So:

- neighbouring chunks of one detail resolution share bit-identical border
  positions, normals and colors;
- a chunk at resolution `r` shares every border vertex with a neighbour at
  `2r` (the finer side adds the in-between vertices; no stitching is done in
  this slice);
- generation order cannot change any chunk.

## Density tiers

Source triangles per chunk are `2 * resolution^2`. The benchmark scene
(`valley_scene_coords`) is 4 x 16 chunks of 240 m (x = -2..=1 across the valley,
z = -8..=7 along it), 64 chunks in total:

| Tier | Detail resolution | Source triangles |
| --- | --- | --- |
| `1m` | 88 | 991,232 |
| `10m` | 280 | 10,035,200 |
| `100m` | 884 | 100,026,368 |

Tests generate only small resolutions and the `1m` tier's per-chunk count; the
`100m` tier is for the benchmark only and never runs in CI.

```sh
cargo run --release -p worldgen-core --example valley_bench -- 10m [--threads N] [--seed TEXT]
```

The example generates every scene chunk (collision heightfield at the demo
resolution plus the tier's detail mesh), drops each mesh once counted, and
prints one JSON object: source/collision triangle counts, wall time, per-chunk
detail and collision CPU time (total/median/p95/max) and a position checksum.
The density is uniform per chunk; adaptive density concentrated on silhouettes
is a later step.

### Generation cost (#29)

A detail chunk evaluates everything that depends on `z` alone once per grid
row instead of at every vertex: the valley axis, the floor under it (a full
`terrain_height`, which `sample` and `water` each evaluated again per vertex),
the floor's half width and the scree noise. The rubble and gully-bed noise
is evaluated only where its weight is not zero. The expressions are
unchanged, so the output is bit-identical: the output hash test and the
benchmark's scene checksum agree. Single-thread detail medians from
`valley_bench`, interleaved with `main` on the shared machine, 2026-12-07,
over two rounds (one at `100m`):

| Tier | `main` ms per chunk | Now ms per chunk | Speed-up |
| --- | ---: | ---: | ---: |
| `1m` | 21.8–27.3 | 9.1–13.4 (row cache), 11.9 (with lazy noise) | 2.0–2.4× |
| `10m` | 313–403 | 161–174 (row cache), 156 (with lazy noise) | 2.0–2.6× |
| `100m` | 2 084 (p95 5 396) | 930 (p95 1 501) | 2.2× |

A full-density `100m` chunk now takes about 0.9 s of one core instead of
2.1 s (1.2 µs per evaluated vertex instead of 2.6), and the scene 64 s
instead of 178 s. What remains
is one `terrain_height` per vertex (the shared world relief, which the
valley floor and plateau follow) and the detail noise. The valley's
collision heightfield still samples five points per vertex for its
normals, as every final surface does (`docs/terrain-surface.md`); no
consumer streams it.

## WASM

`worldgen-wasm` exports `generate_valley_chunk(seed, coordinate, config)` and
`generate_valley_detail(seed, coordinate, detail)`. The web application still
uses `generate_chunk` and the default source; its seed workbench lists the
valley layer.

## Not in this slice

The native viewer fly-through, its LOD integration and GPU metrics came in the
second slice ([valley route](valley-route.md)). Any render-engine cluster output
of the detail meshes is still open.
