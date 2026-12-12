import type { RockKit } from "../render/rockKit";
import { rockMatrix, unpackRocks, type RockTable } from "../render/rocks";

/** One rock's collision in world space: a convex hull of its points, or a closed triangle mesh. */
export type RockCollider = {
  shape: "hull" | "mesh";
  vertices: Float32Array;
  indices: Uint32Array;
  /** The rock's index in the chunk's `rocks`. */
  rock: number;
};

/**
 * The collision of a chunk's packed rocks (`rockPlacements`): for each solid rock, its piece's
 * declared `collisionMesh` from `kit` (or, without it, the piece's stand-in), turned into the world
 * by the rock's transform, as `worldgen_rocks::Collider` says: a hull for compact stones, the mesh
 * for outcrops and blocks. Debris has none.
 */
export function rockColliders(
  packed: Float32Array,
  table: RockTable,
  kit: RockKit | null,
): RockCollider[] {
  const declared = new Map(kit?.pieces.map((p) => [p.piece, p.collision]) ?? []);
  const colliders: RockCollider[] = [];
  for (const rock of unpackRocks(packed, table.pieces.length)) {
    const piece = table.pieces[rock.piece];
    if (!piece || piece.collider === "none") continue;
    const collision = declared.get(rock.piece);
    const local = collision
      ? { vertices: collision.vertices, indices: collision.triangles }
      : {
          vertices: new Float32Array(piece.primitive.positions),
          indices: new Uint32Array(piece.primitive.indices),
        };
    const m = rockMatrix(packed, rock);
    const vertices = new Float32Array(local.vertices.length);
    for (let at = 0; at + 2 < local.vertices.length; at += 3) {
      const x = local.vertices[at] ?? 0;
      const y = local.vertices[at + 1] ?? 0;
      const z = local.vertices[at + 2] ?? 0;
      for (let row = 0; row < 3; row += 1) {
        vertices[at + row] =
          (m[row] ?? 0) * x + (m[4 + row] ?? 0) * y + (m[8 + row] ?? 0) * z + (m[12 + row] ?? 0);
      }
    }
    colliders.push({
      // A stand-in is convex: its hull is itself.
      shape: collision ? piece.collider : "hull",
      vertices,
      indices: local.indices,
      rock: rock.index,
    });
  }
  return colliders;
}
