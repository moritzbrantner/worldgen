import { BufferAttribute, Matrix4 } from "three";
import { rockMatrix, unpackRocks, type RockTable } from "../render/rocks";
import type { SceneryMeshes } from "../render/scenery";

export type PlacedCollider = {
  shape: "mesh" | "hull";
  vertices: Float32Array;
  indices: Uint32Array;
  instance: number;
  /** Which kit model it is, as the composition keys its meshes (`rock:12`, `tree:3:1`). */
  model: string;
};

// Keep kit data immutable. Rapier and the renderer receive the same placement,
// including scale, lean, rooting and the chosen individual.
function place(
  meshes: SceneryMeshes,
  key: string,
  instance: number,
  matrix: Float32Array,
  shape?: PlacedCollider["shape"],
): PlacedCollider[] {
  const mesh = meshes.get(key);
  if (!mesh) return [];
  const vertices = mesh.vertices.slice();
  new BufferAttribute(vertices, 3).applyMatrix4(new Matrix4().fromArray(matrix));
  return [
    {
      shape: shape ?? (mesh.convex ? "hull" : "mesh"),
      vertices,
      indices: mesh.triangles,
      instance,
      model: key,
    },
  ];
}

export function rockColliders(
  packed: Float32Array,
  table: RockTable,
  meshes: SceneryMeshes,
): PlacedCollider[] {
  return unpackRocks(packed, table.pieces.length).flatMap((rock) => {
    const piece = table.pieces[rock.piece];
    if (!piece || piece.collider === "none") return [];
    return place(
      meshes,
      "rock:" + rock.piece,
      rock.index,
      rockMatrix(packed, rock),
      piece.collider,
    );
  });
}

// worldgen_forest::pack encodes the source, index, entry and individual
// followed by scale and tint, then the 16 column-major transform values.
export function treeColliders(plants: Float32Array, meshes: SceneryMeshes): PlacedCollider[] {
  const result: PlacedCollider[] = [];
  for (let at = 0; at + 24 <= plants.length; at += 24) {
    if (plants[at] !== 0) continue;
    const key = `tree:${plants[at + 2]}:${plants[at + 3]}`;
    result.push(...place(meshes, key, plants[at + 1]!, plants.subarray(at + 8, at + 24)));
  }
  return result;
}
