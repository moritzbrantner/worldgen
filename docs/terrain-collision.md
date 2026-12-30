# Browser terrain collision (#29)

Rapier is the authoritative collision of the web demo. Each near-field chunk (the 3 × 3 chunks the runtime plans with `collision`) gets:

- **Ground: a Rapier heightfield** (`terrainHeightfield`, `TerrainCollider` in `Terrain.tsx`). The chunk's lattice heights in Rapier's column-major order (z varies fastest), scaled to the extent between the chunk's first and last border vertices and centred between them. Rapier (parry) splits each cell along the diagonal from `(x0, z1)` to `(x1, z0)`, which is the `b`–`c` diagonal of the chunk's `indices` (`docs/terrain-surface.md`), so the collision surface is the drawn surface. The drawn LOD skirts have no collision.
- **Houses and furniture**: [convex solids](#houses-and-furniture) from Asset Tooling's catalog in
  `worldgen-core/data/collision.json`, placed by each plan. See [buildings](buildings.md).
- **The player** is a capsule with movement rules of its own: see [the player](player.md), whose
  collision view (`B`) draws all of these over the picture.
- **Trees, rocks and dead wood** use their kits' `collisionPieces`: convex solids fitted to the
  drawn model. [Trees](#trees) have them along the trunk and the limbs thicker than about 10 cm,
  [outcrops, crags, blocks, logs, stumps and root plates](#rocks-and-dead-wood) all over. River
  stones and the mossy boulder are compact: one hull of their `collisionMesh`.

Walk-through plants, branch piles and debris have no shapes. The rest goes through
`SceneryColliders`, the same on both rendering lanes. The houses' solids come with the chunk;
trees, rocks and wood have no collision until their kit data arrives.

Before #29 the ground was the auto trimesh `@react-three/rapier` built from a clone of the drawn geometry, skirts included.

## Trees

A tree used to collide as one hexagonal prism round its lower trunk, up to its first fork and at
most 3 m high. It stood 5 to 50 cm off the bark and was open above, so a player could stand inside
the trunk of an old beech. asset-tooling now fits a chain of convex pieces to the bark
([kit standard](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/kit-standard.md#collision)),
as SpeedTree does with capsules.

- **Shapes.** `worldgen_scene::kits::tree_collisions` reads a kit's `collisionPieces`, or its
  `collisionMesh` where a kit has none yet. Each piece is a Rapier convex hull. They are solid, so a
  body that gets into one is pushed out.
- **Place.** A tree's pieces take the matrix it is drawn with, from its row of
  `worldgen_forest::pack`: scale by age, turn, lean and the height it is rooted at.
- **Near the player only**, as the rocks and the dead wood ([below](#near-the-player-only)).
- **Not covered.** Wood thinner than about 10 cm, and limbs more than 8 m above the ground in the
  kit's size. A player who falls into a treetop from a cliff goes through both; the trunk is solid
  to its top.
- **Check.** `check-solids.ts` ([below](#the-push-check)).

![The same stroll and jump against an old beech, before and after](acceptance/tree-collision/before-after.jpg)

![Cross-sections of two beeches: the bark, the old prism and the new pieces](acceptance/tree-collision/sections.png)

The nine near chunks of the densest wood within 450 m of `green hills`' origin (chunk 3, 6: 399
trees), under Bun, fastest of seven alternating runs on the shared machine, 2026-12-29:

| | One prism a tree | Pieces, all chunks | Pieces, near the player |
| --- | ---: | ---: | ---: |
| Colliders of all kinds, at most | 448 | 5 466 | 319 |
| Putting up nine chunks' trees | 6.7 ms | 116 ms | 2.4 ms on arrival |
| Putting up trees on the way, at most | 0.9 ms a chunk | 17 ms a chunk | 1.2 ms a step |
| `world.step`, median | 0.042 ms | 0.58 ms | 0.023 ms |

Not measured: the browser's frame time.

## Rocks and dead wood

The limestone and crag rocks used to collide as hollow triangle meshes of about 120 triangles. A
body that pushed on one sank 40 to 90 cm in and stayed there. Even the drawn model as a mesh holds a
body 50 cm deep, so more triangles do not help. The outcrops' meshes also stood up to 60 cm off the
rock, and the stones round their feet, some a metre across, had no shape. Fallen logs, stumps and
root plates had none at all.

asset-tooling now cuts each of them into convex solids with
[CoACD](https://github.com/SarahWeiii/CoACD), the usual tool for approximate convex decomposition,
and fits these to the model as it is drawn
([kit standard](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/kit-standard.md#collision),
asset-tooling#1513).

- **Shapes.** `worldgen_scene::kits::rock_collisions` and `wood_collisions` read the same field the
  trees have. A rock has 3 to 191 pieces, its loose stones included, a log 9 to 21, the root plate
  48. The hollow log is solid. On every one, 19 in 20 points of the pieces and of the drawn surface
  lie within 5 cm of each other.
- **Place.** A rock's packed matrix, and a log's row of `worldgen_forest::pack`: the matrices they
  are drawn with. A log lies as the ground under it does.
- **Kits from before the pieces.** A rock keeps its `collisionMesh`. Dead wood stays walk-through,
  because a body gets into its hollow mesh and stays there.
- **What the player does with them.** Dead wood counts as a tree for the movement: a wall or a step,
  no cliff to climb. It runs over the slim pine log and jumps over or onto every other one. Rock faces of 60 to 82 degrees are [climbed](player.md#how-the-body-moves), as before. The
  drawn rock has more upright faces than the old meshes had, so fewer of its sides can be climbed.
- **Not covered.** Twigs and roots thinner than 10 cm, branch piles and scattered branches, and
  rubble that stands less than 10 cm above the ground.

![A log and an outcrop in the collision view, before and after](acceptance/rock-log-collision/before-after.jpg)

![Cross-sections of two rocks and the hollow log: the drawn model, the old mesh and the new pieces](acceptance/rock-log-collision/sections.png)

## Houses and furniture

A chunk's houses used to collide as one hollow triangle mesh. A sprinting body got up to 63 cm in
and stayed there. The roof's mesh had no eaves, and a chair was one box as high as its back.

- **Shapes.** asset-tooling bakes `solids` beside the meshes of the catalog
  ([kit standard](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/kit-standard.md#baking-local-collision-for-consumers)):
  the kit's boxes, with the modules of a wall joined into one so that nobody catches on a joint. The
  roof, chimney, hearth, chairs, benches and the sofa have parts of their own, cut from the drawn
  models by `interior-kit/collision-recipe.json`. Most of a house is boxes, so it needs no CoACD.
- **Place.** `worldgen_core::building_solids` lays them out in the plan's frame, about 40 to 65 for a
  house with its furniture, and adds what depends on the plan: the floor as one 40 cm slab, the
  door's ramp over the edges of the drawn steps, and boxes in the gaps under 70 cm between furniture
  and a wall, where a jump would wedge the body.
- **The attic** is solid, so a body on the roof stays on it. Nobody fits under a table or a seat, so
  that room is filled too.
- **`cave_*`** keeps the old mesh and its digests, for the physics probe.
- **Windows.** A window's sill and shutters are one solid of 6 cm before the wall, from a metre up.
  One body: a shutter each would leave a niche between them to catch on.
- **Plants** are solid in their middle, 45 cm across: a body brushes through the outer leaves and
  stops at the stem. The flowers on a table are too.
- **`cave_*`** has neither, as it has no other solids.

![A house from outside, its table and its sofa in the collision view, before and after](acceptance/building-collision/before-after.jpg)

How far the player's capsule stops from where the drawn model would stop it, 19 in 20 casts,
measured 2026-12-29. The first number is how far it gets into what is drawn, the second how far
short of it it stops:

| | Old mesh | Solids |
| --- | ---: | ---: |
| Walls from outside | 25 / 10 cm | 7 / 4 cm |
| Eaves and gables | 44 / 36 cm | 0 / 4 cm |
| Onto the roof | 231 / 9 cm | 0 / 10 cm |
| Rooms, unfurnished | 0 / 4 cm | 0 / 4 cm |
| Onto a chair or a bench | 0 / 55 cm | 3 / 2 cm |
| Onto the sofa | 49 / 53 cm | 2 / 3 cm |
| Against a table | 0 / 5 cm | 0 / 5 cm |

`worldgen-scene`'s `the_houses_solids_cover_what_is_drawn` holds the first of the two against the
fetched kit.

The village at 289, −464 on `green hills`, the player running through it for two minutes, median of
five runs under Bun, 2026-12-29:

| | One mesh a chunk | Solids near the player |
| --- | ---: | ---: |
| Colliders of all kinds, at most | 82 | 221 |
| Putting up the first nine chunks | 23 ms | 7 ms |
| `world.step`, median | 0.020 ms | 0.036 ms |
| `WalkingBody.drive`, median | 0.003 ms | 0.023 ms |

All 26 houses there at once would be 1 308 colliders and take 21 ms. One house takes 1 ms. A chunk
carries up to 42 KB of them. Not measured: the browser's frame time.

## Near the player only

`NearSolids` puts up a house, a tree, a rock or a log when the player comes within 14 m of its outermost
part and takes it down past 20 m. `B` draws 12 m round the player, less than that. In one physics
step a chunk puts up one of them, and at once whatever is nearer than 3 m.

The nine near chunks of the rockiest ground on `canyon` (chunk 0, 7: 197 solid rocks) and of the
densest wood on `green hills` (chunk 3, 6: 39 rocks and 429 trees and logs), under Bun, the player
running through, fastest of seven runs on the shared machine, 2026-12-29:

| | Rocks as meshes, no logs | Pieces, all chunks | Pieces, near the player |
| --- | ---: | ---: | ---: |
| `canyon`: colliders of all kinds, at most | 207 | 7 622 | 395 |
| `canyon`: putting up, at most | 3.2 ms a chunk | 30 ms a chunk | 3.2 ms a step |
| `canyon`: `world.step`, median | 0.026 ms | 1.7 ms | 0.067 ms |
| `green hills`: colliders of all kinds, at most | 329 | 6 498 | 408 |
| `green hills`: putting up, at most | 3.5 ms a step | 20 ms a chunk | 2.3 ms a step |
| `green hills`: `world.step`, median | 0.037 ms | 0.82 ms | 0.040 ms |

The first column has the trees' pieces near the player, as the page had them before. Not measured:
the browser's frame time.

## The push check

`bun scripts/check-solids.ts` in `apps/web-three` runs, jumps and drops the page's own player at
every fetched tree, rock, log, stump and root plate from twelve sides, and starts it inside the
wood. It exits non-zero when the middle of the body gets in, when the body stays more than 3 cm deep
for 0.2 s, when the wood does not let it out, when it ends where it can go neither back nor to a
side, and when it cannot jump over a log. How near the pieces are to the drawn model is the kits'
test in asset-tooling.

It does the same at a generated house of each plan with its furniture, and pushes the player eight
ways from every free place of a 60 cm grid over it, inside and out. Where the grid lies in a wall or
a chair the body starts in it, and has to get out. A tenth of those starts may end between two parts
that push against each other, as a wall and the chimney on it do; nobody walks in there.

2026-12-29, the houses: none of the three fails. A body is at most 15 cm deep, on the edge of a step
or landing, and for 0.1 s at most. With the old meshes and rules it got 63 cm deep, stayed deep for
up to 4.7 s and was trapped after 51 to 301 pushes. 13 of 336 starts end between two parts.

2026-12-29, over eleven rocks, six pieces of dead wood and 63 trees and stones: none fails. With the
meshes all eleven rocks failed: the body stayed deep for up to 4.8 s. The pieces are climbed and run
over as the drawn rock is: by running alone the player gets over the outcrops, the ledge and the
largest block in 45, 95, 72 and 103 of 120 ways, and with the drawn models themselves as meshes in
42, 95, 64 and 90. In a cleft between an outcrop and one of its stones, or under an overhang, the
player can stop at what is no upright wall; it gets out again.

## Spawn (#200)

The player's capsule starts with its feet 0.5 m above the highest ground within 1 m of the origin (`worldgen_core::spawn_point`, through `worldgen-wasm`'s `spawn_point` and `spawn_point_from_spec`), or at a text seed's review view. `Player.tsx` holds it there, gravity off, until a Rapier ray finds collision within 5 m below it, and again after a fall respawn; then gravity takes it onto the ground. Nothing snaps the body to the terrain height: the ray only says the spawn's collision exists.

Before #200 every world spawned at `y = 24` and the body was simulated from the first frame. On `green hills` (ground near `y = 0.5` at the origin) it fell through the loading frames' hitches before its chunk's heightfields arrived and hit them at ~30 m/s. The capsule ended 0.6 m inside the heightfield, its only contacts the heightfield's triangle edges with horizontal normals on opposite sides (±x, +z and the cell diagonal, 0.3–0.4 m deep), so every step cancelled the walk velocity: WASD reached the page, the body stayed put, headless and headed, on both lanes. `scripts/walk-smoke.py` walks from the spawn on `green hills`, `canyon`, `worldgen` and `river valley` on both lanes and fails when the player does not move.

## Checks

`tests/terrainHeightfield.test.ts` loads the same Rapier build the app uses and casts 402 vertical rays per chunk, inside cells (both triangles), on lattice lines and at corners, against a trimesh of the chunk's own triangles and against the heightfield: they agree within 1 mm on three chunks, negative coordinates included. Neighbouring heightfields share their border heights and meet at the shared border.

## Measured

Rapier 0.19.2 (`@dimforge/rapier3d-compat`) under Bun, the 9 near-field chunks of seed `green hills` around the origin (64 units, resolution 32), interleaved rounds on the shared, heavily loaded development machine, 2026-12-07:

| | Trimesh with skirts | Heightfield |
| --- | ---: | ---: |
| Collider input per chunk | 1 221 vertices, 2 304 triangles: 42 KB | 1 089 heights: 4.4 KB |
| Building the 9 colliders | 10.3–70.4 ms (median 16 ms over 9 rounds) | 0.30–1.5 ms, conversion included (median 0.46 ms) |
| `world.step` with 64 dropped capsules and spheres | 0.29–0.94 ms | 0.28–0.68 ms |
| 1 000 vertical rays | 1.7–9.5 ms | 1.4–8.4 ms |

Step and ray costs are within the machine's noise; the build is 20–30× cheaper and no longer needs the geometry clone the auto collider made. Every body came to rest on the ground in both, and every ray hit. Since the ground collider is now a sibling of the drawn mesh, a chunk promoted to collision keeps its mesh instead of remounting it.

The benchmark script is evidence, not in git (`artifacts-wg/29/bench/collider-bench.ts` on the development machine). Not measured: a real browser's frame time and Rapier's internal memory.
