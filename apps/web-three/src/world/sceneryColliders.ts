import { Matrix4, Vector3 } from "three";
import type { PhysicsWorld, Rapier, Solid, SolidData } from "../player/movement";
import { rockMatrix, unpackRocks, type RockTable } from "../render/rocks";
import type { SceneryMesh, SceneryMeshes } from "../render/scenery";
import type { RapierRigidBody } from "@react-three/rapier";
import type { ChunkSnapshot } from "./types";

/** One house, rock, tree or piece of dead wood of a chunk that a body can touch. */
export type Placement = {
  solid: Solid;
  /** Which kit model it is, as the composition keys its meshes (`rock:12`, `tree:3:1`), or plan. */
  model: string;
  /** Its index among the chunk's buildings, rocks or plants. */
  instance: number;
  mesh: SceneryMesh;
  /** The matrix it is drawn with: scale, turn, lean and the place it is rooted at (column-major). */
  matrix: Float32Array;
  /** What its mesh becomes where it has no convex pieces. */
  shape: PlacedCollider["shape"];
};

export type PlacedCollider = {
  shape: "mesh" | "hull";
  vertices: Float32Array;
  /** A mesh's triangles; none for a hull. */
  indices: Uint32Array;
};

const NO_INDICES = new Uint32Array();

/** What the solid rocks of a chunk collide as; debris, and a kit that is not read, as nothing. */
export function rockPlacements(
  packed: Float32Array,
  table: RockTable,
  meshes: SceneryMeshes,
): Placement[] {
  return unpackRocks(packed, table.pieces.length).flatMap((rock) => {
    const model = `rock:${rock.piece}`;
    const [piece, mesh] = [table.pieces[rock.piece], meshes.get(model)];
    if (!mesh || !piece || piece.collider === "none") return [];
    const matrix = rockMatrix(packed, rock);
    const shape = piece.collider;
    return [{ solid: "rock", model, instance: rock.index, mesh, matrix, shape }];
  });
}

// worldgen_forest::pack encodes the source, index, entry and individual
// followed by scale and tint, then the 16 column-major transform values.
const PLANT_FLOATS = 24;
/** What the composition calls a source's models; shrubs, ivy and moss collide with nothing. */
const PLANT_MODELS: Record<number, string> = { 0: "tree", 2: "wood" };

/**
 * What the trees and the dead wood among a chunk's plants collide as. The player takes a log as it
 * takes a trunk: a wall to it, a step where it is low enough, and no cliff to climb.
 */
export function plantPlacements(plants: Float32Array, meshes: SceneryMeshes): Placement[] {
  const out: Placement[] = [];
  for (let at = 0; at + PLANT_FLOATS <= plants.length; at += PLANT_FLOATS) {
    const plant = plants.subarray(at, at + PLANT_FLOATS);
    const model = `${PLANT_MODELS[plant[0]!]}:${plant[2]}:${plant[3]}`;
    const mesh = meshes.get(model);
    if (!mesh) continue;
    const shape = mesh.convex ? "hull" : "mesh";
    out.push({
      solid: "tree",
      model,
      instance: plant[1]!,
      mesh,
      matrix: plant.subarray(8, PLANT_FLOATS),
      shape,
    });
  }
  return out;
}

/** A chunk's houses with what stands in them, as the convex solids generation hands over. */
export function buildingPlacements({
  buildings,
  houseCorners,
  houseSolids,
}: Pick<ChunkSnapshot, "buildings" | "houseCorners" | "houseSolids">): Placement[] {
  if (!houseCorners || !houseSolids) return [];
  let [solid, corner] = [0, 0];
  return buildings.map(({ plan, position, yaw }, instance) => {
    const from = corner;
    const pieces = Array.from({ length: houseSolids[solid++]! }, () => {
      const corners = houseSolids[solid++]!;
      const first = corner - from;
      corner += corners;
      return new Uint32Array(corners).map((_, i) => first + i);
    });
    const vertices = houseCorners.subarray(from * 3, corner * 3);
    const matrix = new Matrix4().makeRotationY(yaw).setPosition(...position);
    return {
      solid: "building",
      model: plan,
      instance,
      mesh: { vertices, triangles: NO_INDICES, pieces },
      matrix: new Float32Array(matrix.elements),
      shape: "hull",
    };
  });
}

/** A placement's shapes where it stands. The kit's data stays as it is. */
export function colliders({ mesh, matrix, shape }: Placement): PlacedCollider[] {
  const place = new Matrix4().fromArray(matrix);
  const at = new Vector3();
  const vertices = new Float32Array(mesh.vertices.length);
  for (let i = 0; i < vertices.length; i += 3) {
    at.fromArray(mesh.vertices, i).applyMatrix4(place).toArray(vertices, i);
  }
  if (!mesh.pieces) return [{ shape, vertices, indices: mesh.triangles }];
  return mesh.pieces.map((piece) => {
    const own = new Float32Array(piece.length * 3);
    piece.forEach((v, i) => own.set(vertices.subarray(v * 3, v * 3 + 3), i * 3));
    return { shape: "hull", vertices: own, indices: NO_INDICES };
  });
}

/** Puts one placement's colliders into the world on a fixed body that says what they are. */
export function addSolid(
  rapier: Rapier,
  world: PhysicsWorld,
  placement: Placement,
): RapierRigidBody {
  const { solid, model } = placement;
  const body = world.createRigidBody(rapier.RigidBodyDesc.fixed());
  const models = new Map<number, string>();
  for (const { shape, vertices, indices } of colliders(placement)) {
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

/** How near a body a placement is solid, from its outermost part (m): past what the collision view draws. */
const NEAR = 14;
/** How near it may not wait for its turn (m). */
const AT_ONCE = 3;
/** How much farther it stays so, for a body that goes to and fro (m). */
const LINGER = 6;

/** How far a mesh reaches from its origin, aside and up or down, unscaled (m). */
const reaches = new WeakMap<SceneryMesh, { aside: number; along: number }>();
function reachOf(mesh: SceneryMesh): { aside: number; along: number } {
  let reach = reaches.get(mesh);
  if (reach === undefined) {
    reach = { aside: 0, along: 0 };
    for (let i = 0; i < mesh.vertices.length; i += 3) {
      const [x, y, z] = [mesh.vertices[i]!, mesh.vertices[i + 1]!, mesh.vertices[i + 2]!];
      reach.aside = Math.max(reach.aside, Math.hypot(x, z));
      reach.along = Math.max(reach.along, Math.abs(y));
    }
    reaches.set(mesh, reach);
  }
  return reach;
}

/**
 * What of a chunk is solid only near the body that could touch it: rocks, trees and dead wood as
 * their kits are read, and the houses, about 40 pieces each with their furniture. The nine
 * near chunks of a dense wood or among crags hold 5 000 to 7 000 convex pieces: put up whole, a
 * chunk takes a frame or two and every physics step a millisecond more
 * (docs/terrain-collision.md#near-the-player-only).
 */
export class NearSolids {
  readonly #solids: { placement: Placement; reach: number; body: RapierRigidBody | null }[];

  constructor(
    readonly rapier: Rapier,
    readonly world: PhysicsWorld,
    placements: readonly Placement[],
  ) {
    this.#solids = placements.map((placement) => {
      const { aside, along } = reachOf(placement.mesh);
      const [x, y, z] = placement.matrix.subarray(4, 7) as unknown as [number, number, number];
      // Its own up, tilted, lays part of its height aside. The matrix scales alike every way.
      const reach = aside * Math.hypot(x, y, z) + along * Math.hypot(x, z);
      return { placement, reach, body: null };
    });
  }

  /**
   * Puts up what is near a body at `x` and `z` and takes down what it has left, before a physics
   * step: at once what the body could touch soon, and of the rest one a step.
   */
  around(x: number, z: number): void {
    let waits = false;
    for (const solid of this.#solids) {
      const { placement, reach, body } = solid;
      const away = Math.hypot(placement.matrix[12]! - x, placement.matrix[14]! - z) - reach;
      if (!body && away < NEAR) {
        if (away > AT_ONCE && waits) continue;
        solid.body = addSolid(this.rapier, this.world, placement);
        waits = true;
      } else if (body && away > NEAR + LINGER) {
        this.#remove(solid);
      }
    }
  }

  /** Takes them all down. */
  free(): void {
    for (const solid of this.#solids) this.#remove(solid);
  }

  #remove(solid: { body: RapierRigidBody | null }): void {
    // The whole physics world may be gone before its chunks.
    if (solid.body && this.world.getRigidBody(solid.body.handle)) {
      this.world.removeRigidBody(solid.body);
    }
    solid.body = null;
  }
}
