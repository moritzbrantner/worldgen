# Rocks

The ordinary world's rocks are asset-tooling's rock kits, placed by the ground's geology, natively
and in both browser lanes. They replace the flat-shaded grey icosahedron that stood on a 7 m
lattice, one per cell, lifted 0.18 m. Part of #127 (terrain and geological dressing): this covers
its "varied existing rock meshes, deterministic partially embedded placements". The textured
ground and the shore dressing are later slices.

## Placement (`worldgen-core`, `rocks.rs`)

Rocks are placed in world space, not per chunk. A lattice of 18 m cells (`ROCK_CELL`) holds at
most one cluster per cell. The cell's anchor is jittered inside it, and its site decides what lies
there:

| Site | Where | Cluster |
| --- | --- | --- |
| Water | in the river or a lake, at most 15 cm above the water | bed cobbles; one or two boulders for the water to break around; stepping stones across where it is under 0.5 m deep |
| Bank | within 14 m of the water's corridor and at most 4 m above it | moved down to the waterline: 3–5 bank stones strung along it, one or two gravel bars where it is flat, boulders at the edge |
| Crag | slope over 0.65 on rugged ground | a buttress or spire, talus at its foot, scree and fallen blocks below |
| Slope | slope over 0.24, or over 0.12 on rugged ground | a bedded outcrop or a ledge along the contour, scree and 2–4 fallen blocks downhill |
| Wood | the forest biome | a mossy boulder (now and then two), mossy stones round it, a drift of pebbles |
| Open | any other biome | an erratic boulder or a block with smaller ones round it; on dry or high ground broken blocks, talus and scree |

The chance of a cluster rises with the slope and the ruggedness, and with the moisture in the
woods. Each member is then put on the ground and refused where its kind may not lie: dry kinds
above the waterline, cobbles under water, bank stones, gravel and stepping stones at it, boulders
wherever their top stays out of the water; outcrops on any slope, scree up to a slope of 1.1, blocks and boulders up to
1.3; mossy stones only in the woods; never in a building's clearing, the owner's chunk or a
neighbour's (`ROCK_CLEARANCE`). Solid rocks keep clear of tree trunks in any chunk, and those over 0.6 m
tall of the bushes too, so none grows out of a rock. Where two clusters' solid rocks overlap,
the cluster with the higher priority keeps its rocks.

Each rock is turned about its own up axis, then tipped towards the ground's normal by its kind:
debris lies flat on the ground, boulders and blocks settle part of the way, outcrops lean less and
crags stand nearly upright. Its base plane is checked against the ground all round its footprint,
and where the ground falls away the rock is sunk until it no longer floats, at most 45 % of its
height, plus a little more by kind (the kits already bury their feet).

**Seam-free and deterministic.** Every rock is a pure function of the world and its position. The
chunk that owns a rock's position keeps it, and reads every cluster that can reach the chunk, so
clusters run across chunk borders. Tests check that the rocks are the same however the chunks are
generated, at any resolution, with none twice, and that the band along the chunk borders is no
emptier than the middles (the lattice left a 5 m border empty). The cluster's layout, its rocks'
kinds, places and sizes come from the Ecology seed; only their turn comes from the Scatter seed, so
a scatter pin moves no rock (`tests/seeds.rs`). A rock's size is ecology's here, unlike a tree's,
because it decides the cluster and the collision.

**What a rock is.** `WorldInstance::rock` (`RockForm`) gives the kind, the piece of the kind
(`variant`) and the up direction. `RockKind::shapes` lists each piece's footprint and height at
scale 1, from the kits' descriptors, so placement knows a rock's size without any renderer
(`rock_extent`). Trees and shrubs are unchanged: their lattice is shared (`lattice_plant`), and
their output was checked against `main` before the golden hashes were recaptured.

## The kits (`worldgen-rocks`)

`crates/worldgen-rocks` maps each kind and variant to a kit piece (`PIECES`) and holds what every
lane shares: the transform (`place`: `translate · arc(+y → up) · rotate_y · scale`), the packing
the generation worker hands both browser lanes (`pack`, `ROCK_FLOATS`), each piece's collision type and, with
`worldgen-scene`, the
render-engine layer (`RockLayer`, `ShownRocks`).

| Kind | Kit | Pieces | Collision |
| --- | --- | --- | --- |
| Outcrop | `limestone-rocks` | `outcrop-1`, `outcrop-2` | convex pieces |
| Ledge | `limestone-rocks` | `ledge` | convex pieces |
| Block | `limestone-rocks` | `block-1`–`3` | convex pieces |
| Scree | `limestone-rocks` | `scree-1`, `scree-2` | none |
| Crag | `crag-kit` | `outcrop-buttress-1`, `-2`, `outcrop-spire` | convex pieces |
| Talus | `crag-kit` | `outcrop-talus-1`, `-2` | convex pieces |
| Boulder | `river-stones` | `boulder-1`–`3` | convex hull |
| Step | `river-stones` | `step-1`, `step-2` | convex hull |
| Bed | `river-stones` | `bed-1`, `bed-2` | none |
| Bank | `river-stones` | `bank-1`, `bank-2` | none |
| Bar | `river-stones` | `bar-1`, `bar-2` | none |
| Mossy boulder | `greyhaven-old-growth` | `boulder-mossy` | convex hull |
| Mossy stones | `greyhaven-old-growth` | `stones-mossy` | none |
| Pebbles | `greyhaven-old-growth` | `pebbles` | none |

Fetch them with `apps/web-three/scripts/fetch-rock-kits.sh` (the Pages build does). A kit that is
not fetched is an error naming that script (#194): the viewer stops and the page shows it. Nothing
stands in for its pieces.
`?rocks=off` draws no rocks in the browser, for the comparisons without the layer.

- **Levels of detail.** Each piece's levels from its descriptor's LOD chain, switching at its
  `referenceMaxDistance`s times the instance's scale (and the forests' quality scale). The last 8% before a switch uses the
  [forest cross-fade](forests.md) in 16 steps. Pebbles dissolve over the last 8% of their
  60 m scatter distance. That final band takes priority over a mesh switch. The crag kit's outcrops draw their baked
  levels (`default.baked` … `lod3.baked`: object-space normal maps, no tangents needed).
- **Materials.** The kit's own colour, normal and roughness maps carry the sculpt. The layer adds
  the `surface-detail` set's `stone-rough` normals up close, at a constant size in metres over the
  kit's even texel density (`metres_per_uv`), and moss on the tops of the limestone and crag rock
  ([ground dressing](ground-dressing.md)). The river stones and the old-growth stones keep the
  colour they were baked with (their moss is painted). One material per kit material.
- **Shadows.** The [shared cascade policy](forests.md) keeps the camera mesh up close and
  uses the matching LOD1 part for full-detail rocks in the second cascade. Solid rocks cast
  through their last level farther out. Debris stops after the second cascade.
- **Readers.** Natively and on both browser lanes through render-engine-kits (`worldgen-scene`'s
  `RockKit::load`, #193): over the fetched directories, and in the wasm over the files the page
  fetches as it asks; the materials as the kits state them, occlusion maps included, textures
  capped at 2048 px by dropping mip levels (a bridge until the reader takes a texture budget,
  render-engine#553). On WebGL 2 the same layer draws through a mirrored `World`.
- **Collision.** The page's Rapier colliders take each solid piece's declared `collisionPieces`,
  or its `collisionMesh` where it has none, from the same read kits
  (`worldgen_scene::kits::rock_collisions`, the lane's `sceneryCollisions`). A disabled kit
  contributes no bodies.

**Not used: `sandstone-kit`.** asset-tooling's `sandstone-kit` release is the red sandstone
*building* kit (walls, windows, doors, gables, roofs and a chimney, `sandstone.kit.*`), not rock:
it ships no freestanding rock, boulder or scree piece, so there is nothing of it to place as
geology.

## Collision

Rapier collides with the solid rocks near the player ([terrain
collision](terrain-collision.md#rocks-and-dead-wood)): convex solids fitted to the drawn rock at the
rock's transform, one hull for compact stones. Debris is walk-on. The native viewer has no physics, and its same-seed
collision digest (heightfields and overhangs) is unchanged.

## Evidence

The [scene acceptance route](scene-acceptance.md) ran before (`main` at `bf7a343`) and after on
2026-12-12, natively and in both browser lanes, at 1920 × 1080 on the RTX 3060 Ti (NVIDIA
595.112.07), quality `high`, with the review view `-48.3,-122.4,291,-3`: an outcrop on the slope
above a bank, looking down at the waterline. The sheets are in
[`acceptance/rocks/`](acceptance/rocks/) and [`acceptance/rocks-before/`](acceptance/rocks-before/).
Rows: native, WebGPU, WebGL 2; columns: the rock view before and after, the slope and bank view
before and after.

![Rock view and slope/bank view, before and after](acceptance/rocks/close-ups.jpg)

The rock view picks the largest dry solid rock up to 3 m in footprint radius 6–60 m from the river
(`acceptance_views`), so it now looks at limestone blocks on a slope where it looked at one grey
polyhedron. Its pose moved, so its timings are not comparable across the change; the other views
stand where they stood.

**GPU milliseconds**, timed over 120 frames at each view. Two runs per side, alternated, each under
the machine-wide GPU lease; the GPU ran only the desktop's apps (terminal, browser, file manager)
besides. The fastest of each side, with the spread over both runs:

| GPU ms | water | grass | house | landscape | slope/bank view |
| --- | --- | --- | --- | --- | --- |
| Native before (median) | 5.61 (±0.08) | 5.83 (±0.02) | 7.23 (±0.01) | 7.59 (±0.02) | 7.20 (±0.01) |
| Native after | 5.64 (±0.06) | 5.86 (±0.02) | 7.20 (±0.02) | 7.61 (±0.04) | 7.28 (±0.03) |
| WebGPU before | 6.39 (±0.01) | 6.65 (±0.05) | 8.37 (±0.03) | 8.84 (±0.09) | 8.40 (±0.07) |
| WebGPU after | 6.42 (±0.10) | 6.73 (±0.03) | 8.22 (±0.21) | 8.86 (±0.01) | 8.32 (±0.14) |
| WebGL 2 before (wall time, 1-pixel read-back) | 12.0 (±0.8) | 13.1 (±0.1) | 14.6 (±1.1) | 18.9 (±0.7) | 15.3 (±0.9) |
| WebGL 2 after | 13.0 (±0.8) | 14.0 (±0.9) | 14.9 (±1.0) | 18.4 (±1.6) | 15.8 (±1.8) |

At the rock view's new pose: native 5.22 ms, WebGPU 6.09 ms, WebGL 2 11.4 ms.

| | Before | After |
| --- | --- | --- |
| Rocks along the route (same-seed count) | 4,322 | 2,737, in clusters |
| Triangles at the views, native | 476k–1,003k | +20k–41k |
| Draws at the views, native | 178–295 | +27–34 |
| Flight GPU, native (median / p95) | 5.71 / 6.81 ms | 5.69 / 6.87 ms |
| Flight draws, WebGPU (median) | 947 | 1,043 |
| Chunk generation, native (median / p95) | 3.13 / 10.3 ms | 3.81 / 11.0 ms |
| Startup to the first route frame, WebGPU / WebGL 2 (fastest) | 5.55 / 4.25 s | 6.44 / 4.27 s |
| Native process RSS (high water; the decoded kits stay on the CPU) | 477 MiB | 608 MiB |
| Same-seed digests, snapshot / collision | `2b7cfe147375b82b` / `e4e6cc76bacd6833` | `a116110a3938d64c` / `e4e6cc76bacd6833` |

The snapshot digest changes because the rocks do; the native collision digest (heightfields and
overhangs) does not.

**The kits' cost.** What the page fetches of each kit (only the pieces and levels drawn) and what it
uploads, every texture decoded to RGBA8 with its mips and capped at 2048 px:

| Kit | Pieces | LOD0 triangles (all pieces) | Download | Texture memory |
| --- | --- | --- | --- | --- |
| `limestone-rocks` | 8 | 13,096 | 3.84 MB (1.72 MB KTX2) | 32.0 MiB, 3 maps |
| `river-stones` | 11 | 9,200 | 2.34 MB (1.19 MB KTX2) | 12.0 MiB, 3 maps |
| `crag-kit` (outcrops, baked levels) | 5 | 9,598 | 4.31 MB (2.98 MB KTX2) | 64.0 MiB, 6 maps |
| `greyhaven-old-growth` (stones) | 3 | 4,277 | 0.68 MB (0.29 MB KTX2) | 10.7 MiB, 1 map |
| All | 27 | 36,171 | 11.2 MB | 119 MiB |

The crag kit is the dearest: its outcrops' 4096 px atlas (drawn from its 2048 px level) and the
baked levels' second material set, for a kind this seed places rarely. Uploading the kits' KTX2 as
compressed textures (BC7 where the device has it, render-engine-kits `Encoding`) would cut the
texture memory about fourfold; that is left for later, as the other kits decode to RGBA8 too.

**Seen:** the browser's forest reader fails on some of today's tree and pine kit files (pre-existing
and independent of the rocks; the same before and after), so the browser shots draw some trees as
primitives.
