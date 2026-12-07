import type { ChunkSnapshot } from "./types";

/**
 * A chunk's ground as a Rapier heightfield (#29): the near-field collision
 * shape of ordinary terrain, instead of a trimesh of the drawn geometry.
 *
 * Rapier (parry) splits every heightfield cell along the diagonal from
 * `(x0, z1)` to `(x1, z0)`, the `b`–`c` diagonal of the chunk's `indices`
 * (`docs/terrain-surface.md`), so the collision surface is the drawn surface.
 * Overhangs keep their trimesh (`Caves.tsx`); the drawn LOD skirts are
 * visual only and get no collision.
 */
export type TerrainHeightfield = {
  /** Cells along z (Rapier's rows) and along x (its columns). */
  rows: number;
  columns: number;
  /** `(rows + 1) × (columns + 1)` heights, column-major: z varies fastest. */
  heights: Float32Array;
  /** The heightfield's extent along x and z; y is not scaled. */
  scale: { x: number; y: number; z: number };
  /** Centre of the heightfield in world space (y = 0). */
  position: [number, number, number];
};

export function terrainHeightfield(world: ChunkSnapshot): TerrainHeightfield {
  const resolution = world.config.resolution;
  const side = resolution + 1;
  const { positions } = world;
  if (positions.length !== side * side * 3) {
    throw new Error(`chunk positions do not form a ${side} × ${side} lattice`);
  }
  const heights = new Float32Array(side * side);
  for (let row = 0; row < side; row += 1) {
    for (let column = 0; column < side; column += 1) {
      heights[row + column * side] = positions[(row * side + column) * 3 + 1] ?? 0;
    }
  }
  // Extent and centre from the chunk's own border vertices, which its
  // neighbours share bit for bit.
  const firstX = positions[0] ?? 0;
  const firstZ = positions[2] ?? 0;
  const lastX = positions[resolution * 3] ?? 0;
  const lastZ = positions[resolution * side * 3 + 2] ?? 0;
  return {
    rows: resolution,
    columns: resolution,
    heights,
    scale: { x: lastX - firstX, y: 1, z: lastZ - firstZ },
    position: [(firstX + lastX) / 2, 0, (firstZ + lastZ) / 2],
  };
}
