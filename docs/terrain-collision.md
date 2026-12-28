# Browser terrain collision (#29)

Rapier is the authoritative collision of the web demo. Each near-field chunk (the 3 × 3 chunks the runtime plans with `collision`) gets:

- **Ground: a Rapier heightfield** (`terrainHeightfield`, `TerrainCollider` in `Terrain.tsx`). The chunk's lattice heights in Rapier's column-major order (z varies fastest), scaled to the extent between the chunk's first and last border vertices and centred between them. Rapier (parry) splits each cell along the diagonal from `(x0, z1)` to `(x1, z0)`, which is the `b`–`c` diagonal of the chunk's `indices` (`docs/terrain-surface.md`), so the collision surface is the drawn surface. The drawn LOD skirts have no collision.
- **Buildings and interiors** use the Asset Tooling catalog in
  `worldgen-core/data/collision.json`. The placement applies each plan,
  footing, approach and fixture transform to producer meshes. The existing
  `CaveCollider` consumes the resulting trimesh. See [buildings](buildings.md).
- **The player** is a capsule with movement rules of its own: see [the player](player.md), whose
  collision view (`B`) draws all of these over the picture.
- **Trees and solid rocks** use the enabled kits' `collisionMesh` values
  through `SceneryColliders`. Both rendering lanes forward the same meshes.
  Each trunk uses the individual and matrix in `worldgen_forest::pack`.
  Each [rock](rocks.md) uses its packed matrix. Rapier takes a convex hull
  for compact stones and for trunk meshes whose producer declares `convex: true`.
  Other trunks and concave rocks keep their indexed triangle mesh.
  Walk-through plants and debris have no shapes. The page waits for the
  meshes before mounting these colliders, so scenery has no collision until
  its kit data arrives.
  Run `bun scripts/check-tree-hulls.ts` from `apps/web-three` with the fetched
  Greyhaven tree kit to check Rapier approach hits and overhead clearance for every individual.

Before #29 the ground was the auto trimesh `@react-three/rapier` built from a clone of the drawn geometry, skirts included.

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
