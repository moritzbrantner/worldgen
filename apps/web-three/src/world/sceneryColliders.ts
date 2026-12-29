import { Matrix4, Vector3 } from "three";
import type { PhysicsWorld, Rapier, Solid, SolidData } from "../player/movement";
import { rockMatrix, unpackRocks, type RockTable } from "../render/rocks";
import type { SceneryMesh, SceneryMeshes } from "../render/scenery";
import type { RapierRigidBody } from "@react-three/rapier";

export type PlacedCollider = {
  shape: "mesh" | "hull";
  vertices: Float32Array;
  /** A mesh's triangles; none for a hull. */
  indices: Uint32Array;
  instance: number;
  /** Which kit model it is, as the composition keys its meshes (`rock:12`, `tree:3:1`). */
  model: string;
};

const NO_INDICES = new Uint32Array();

function transformed(vertices: Float32Array, matrix: Float32Array): Float32Array {
  const place = new Matrix4().fromArray(matrix);
  const at = new Vector3();
  const out = new Float32Array(vertices.length);
  for (let i = 0; i < vertices.length; i += 3) {
    at.fromArray(vertices, i).applyMatrix4(place).toArray(out, i);
  }
  return out;
}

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
  const vertices = transformed(mesh.vertices, matrix);
  if (mesh.pieces) {
    return mesh.pieces.map((piece) => {
      const own = new Float32Array(piece.length * 3);
      piece.forEach((v, i) => own.set(vertices.subarray(v * 3, v * 3 + 3), i * 3));
      return { shape: "hull", vertices: own, indices: NO_INDICES, instance, model: key };
    });
  }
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
const PLANT_FLOATS = 24;

const treeModel = (plant: Float32Array) => `tree:${plant[2]}:${plant[3]}`;

/** The rows of `plants` that are trees. */
function trees(plants: Float32Array): Float32Array[] {
  const rows: Float32Array[] = [];
  for (let at = 0; at + PLANT_FLOATS <= plants.length; at += PLANT_FLOATS) {
    if (plants[at] === 0) rows.push(plants.subarray(at, at + PLANT_FLOATS));
  }
  return rows;
}

export function treeColliders(plants: Float32Array, meshes: SceneryMeshes): PlacedCollider[] {
  return trees(plants).flatMap((plant) =>
    place(meshes, treeModel(plant), plant[1]!, plant.subarray(8, PLANT_FLOATS)),
  );
}

/** Puts one kind's colliders into the world on a fixed body that says what each of them is. */
export function addSolids(
  rapier: Rapier,
  world: PhysicsWorld,
  solid: Solid,
  placed: readonly PlacedCollider[],
): RapierRigidBody {
  const body = world.createRigidBody(rapier.RigidBodyDesc.fixed());
  const models = new Map<number, string>();
  for (const { shape, vertices, indices, model } of placed) {
    const desc =
      shape === "hull"
        ? rapier.ColliderDesc.convexHull(vertices)
        : rapier.ColliderDesc.trimesh(vertices, indices);
    if (!desc) throw new Error(`${model}: its collision has no volume`);
    models.set(world.createCollider(desc, body).handle, model);
  }
  body.userData = { solid, models } satisfies SolidData;
  return body;
}

/** How near a body a tree is solid, from its outermost wood (m): past what the collision view draws. */
const NEAR = 14;
/** How much farther it stays so, for a body that goes to and fro (m). */
const LINGER = 6;

/** How far a tree's wood reaches from its foot, unscaled (m). */
const reaches = new WeakMap<SceneryMesh, number>();
function reachOf(mesh: SceneryMesh): number {
  let reach = reaches.get(mesh);
  if (reach === undefined) {
    reach = 0;
    for (let i = 0; i < mesh.vertices.length; i += 3) {
      reach = Math.max(reach, Math.hypot(mesh.vertices[i]!, mesh.vertices[i + 2]!));
    }
    reaches.set(mesh, reach);
  }
  return reach;
}

/**
 * A chunk's trees, solid only near the body that could touch them. The nine near chunks of a dense
 * wood hold 400 trees of 5 000 convex pieces: put up whole, a chunk takes a frame and every physics
 * step half a millisecond more (docs/terrain-collision.md#trees).
 */
export class NearTrees {
  readonly #trees: { plant: Float32Array; reach: number; body: RapierRigidBody | null }[];

  constructor(
    readonly rapier: Rapier,
    readonly world: PhysicsWorld,
    readonly meshes: SceneryMeshes,
    plants: Float32Array,
  ) {
    this.#trees = trees(plants).flatMap((plant) => {
      const mesh = meshes.get(treeModel(plant));
      return mesh ? [{ plant, reach: reachOf(mesh) * plant[4]!, body: null }] : [];
    });
  }

  /** Puts up the trees near a body at `x` and `z` and takes down those it has left. */
  around(x: number, z: number): void {
    for (const tree of this.#trees) {
      const { plant, reach, body } = tree;
      const away = Math.hypot(plant[20]! - x, plant[22]! - z) - reach;
      if (!body && away < NEAR) {
        const placed = treeColliders(plant, this.meshes);
        tree.body = addSolids(this.rapier, this.world, "tree", placed);
      } else if (body && away > NEAR + LINGER) {
        this.#remove(tree);
      }
    }
  }

  /** Takes them all down. */
  free(): void {
    for (const tree of this.#trees) this.#remove(tree);
  }

  #remove(tree: { body: RapierRigidBody | null }): void {
    // The whole physics world may be gone before its chunks.
    if (tree.body && this.world.getRigidBody(tree.body.handle)) {
      this.world.removeRigidBody(tree.body);
    }
    tree.body = null;
  }
}
