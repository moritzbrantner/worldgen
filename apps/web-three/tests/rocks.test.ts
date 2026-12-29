import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { dirname } from "node:path";
import {
  ROCK_FLOATS,
  rockMatrix,
  rockOrigin,
  rocksEnabled,
  unpackRocks,
  type RockTable,
} from "../src/render/rocks";
import { onSceneryMeshes, publishSceneryMeshes, type SceneryMeshes } from "../src/render/scenery";
import { solidOf } from "../src/player/movement";
import type { BuildingPlacement } from "../src/world/types";
import {
  buildingPlacements,
  colliders,
  NearSolids,
  plantPlacements,
  rockPlacements,
} from "../src/world/sceneryColliders";

/** `worldgen-rocks`' values, which its own test keeps in step with the Rust. */
const fixture = JSON.parse(
  readFileSync(
    new URL("../../../crates/worldgen-rocks/fixtures/rocks.json", import.meta.url),
    "utf8",
  ),
) as {
  table: RockTable;
  packed: number[];
  solid: { rock: number; piece: number };
};

describe("rocks", () => {
  test("the packing and table are the crate's", () => {
    expect(fixture.table.rockFloats).toBe(ROCK_FLOATS);
    expect(fixture.table.pieces.length).toBe(27);
    const packed = new Float32Array(fixture.packed);
    const rocks = unpackRocks(packed, fixture.table.pieces.length);
    expect(rocks.length * ROCK_FLOATS).toBe(packed.length);
    // A row naming no piece is left out.
    const broken = packed.slice(0, ROCK_FLOATS);
    broken[1] = 99;
    expect(unpackRocks(broken, fixture.table.pieces.length)).toEqual([]);
    // The origin is the transform's translation.
    for (const rock of rocks) {
      const m = rockMatrix(packed, rock);
      expect([m[12], m[13], m[14]]).toEqual(rockOrigin(packed, rock));
    }
    expect(rocksEnabled("?rocks=off")).toBe(false);
    expect(rocksEnabled("")).toBe(true);
  });

  test("missing and disabled kits never spawn substitute geometry", () => {
    expect(rockPlacements(new Float32Array(fixture.packed), fixture.table, new Map())).toEqual([]);
    // Debris has none.
    for (const piece of fixture.table.pieces) {
      expect(piece.collider === "none").toBe(!piece.solid);
    }
  });

  test("a kit's collision mesh follows the rock, as the composition read it", () => {
    const packed = new Float32Array(fixture.packed);
    const piece = fixture.solid.piece;
    const read: SceneryMeshes[] = [];
    const stop = onSceneryMeshes((collisions) => read.push(collisions));
    // A unit tetrahedron for a solid piece, by piece index as the wasm writes it.
    publishSceneryMeshes(
      JSON.stringify({
        [`rock:${piece}`]: {
          vertices: [0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1],
          triangles: [0, 1, 2, 0, 1, 3],
        },
      }),
    );
    stop();
    expect(read.length).toBe(1);
    const collisions = read[0]!;
    const placement = rockPlacements(packed, fixture.table, collisions).find(
      (c) => c.instance === fixture.solid.rock,
    )!;
    expect([placement.solid, placement.model]).toEqual(["rock", `rock:${piece}`]);
    const [collider] = colliders(placement);
    expect(collider?.shape).toBe(
      fixture.table.pieces[piece]?.collider === "mesh" ? "mesh" : "hull",
    );
    expect(collider?.vertices.length).toBe(12);
    expect([...(collider?.indices ?? [])]).toEqual([0, 1, 2, 0, 1, 3]);
    // The origin lands on the rock's transform.
    const rock = unpackRocks(packed, fixture.table.pieces.length).find(
      (r) => r.index === fixture.solid.rock,
    );
    const origin = rock ? rockOrigin(packed, rock) : [NaN, NaN, NaN];
    origin.forEach((v, i) => expect(collider?.vertices[i] ?? NaN).toBeCloseTo(v, 4));
    // Convex pieces are hulls, whatever the piece's one mesh would be.
    const pieces = [new Uint32Array([0, 1, 2, 3])];
    const solid = new Map([[`rock:${piece}`, { ...collisions.get(`rock:${piece}`)!, pieces }]]);
    const cut = rockPlacements(packed, fixture.table, solid).find(
      (c) => c.instance === fixture.solid.rock,
    )!;
    expect(colliders(cut)).toEqual([
      { shape: "hull", vertices: collider!.vertices, indices: new Uint32Array() },
    ]);
  });
});

/** What the plants' placements become in Rapier's world, with each one's model. */
const plantColliders = (plants: Float32Array, meshes: SceneryMeshes) =>
  plantPlacements(plants, meshes).flatMap((placement) =>
    colliders(placement).map((collider) => ({ ...collider, model: placement.model })),
  );

test("trunks use the selected individual and the complete rendering transform", () => {
  const plants = new Float32Array([
    0, 5, 4, 2, 2, 1, 1, 1, 0, 0, -2, 0, 0, 2, 0, 0, 2, 0, 0, 0, 3, 7, 9, 1,
  ]);
  const vertices = new Float32Array([1, 2, 3, 0, 0, 0, 0, 1, 0]);
  const mesh = { vertices, triangles: new Uint32Array([0, 1, 2]) };
  expect(plantColliders(plants, new Map([["tree:4:1", mesh]]))).toHaveLength(0);
  const placed = plantColliders(plants, new Map([["tree:4:2", mesh]]));
  expect([...placed[0]!.vertices]).toEqual([9, 11, 7, 3, 7, 9, 3, 9, 9]);
  expect(placed[0]!.shape).toBe("mesh");
  const hull = plantColliders(plants, new Map([["tree:4:2", { ...mesh, convex: true }]]));
  expect(hull[0]!.shape).toBe("hull");
  expect(hull[0]!.vertices).toEqual(placed[0]!.vertices);
  expect(vertices[0]).toBe(1);
  // Convex pieces share the kit's vertices; each becomes a hull of its own under the same matrix.
  const pieces = [new Uint32Array([0, 1]), new Uint32Array([1, 2])];
  const parts = plantColliders(plants, new Map([["tree:4:2", { ...mesh, pieces }]]));
  expect(parts.map(({ shape, model }) => [shape, model])).toEqual([
    ["hull", "tree:4:2"],
    ["hull", "tree:4:2"],
  ]);
  expect(parts.map((part) => [...part.vertices])).toEqual([
    [9, 11, 7, 3, 7, 9],
    [3, 7, 9, 3, 9, 9],
  ]);
});

test("dead wood lies where it is drawn, and is solid only where its kit has pieces for it", () => {
  // A log of the understory, a shrub and a climber of the same entry.
  const row = (source: number) =>
    [source, 7, 36, 1, 1, 1, 1, 1, 0, 0, -1, 0, 0, 1, 0, 0, 1, 0, 0, 0, 5, 2, 8, 1] as const;
  const plants = new Float32Array([...row(2), ...row(1), ...row(3)]);
  const vertices = new Float32Array([0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0, 1]);
  const pieces = [new Uint32Array([0, 1, 2, 3])];
  const log = { vertices, triangles: new Uint32Array(), pieces };
  const placed = plantPlacements(plants, new Map([["wood:36:1", log]]));
  expect(placed.map(({ solid, model, instance }) => [solid, model, instance])).toEqual([
    ["tree", "wood:36:1", 7],
  ]);
  expect([...colliders(placed[0]!)[0]!.vertices]).toEqual([5, 2, 8, 5, 2, 6, 5, 3, 8, 6, 2, 8]);
  // A kit from before the pieces: the composition hands nothing over for it.
  expect(plantPlacements(plants, new Map([["tree:36:1", log]]))).toEqual([]);
});

test("houses stand as the solids their chunk hands over", () => {
  const house = { plan: "house", position: [10, 2, 20], yaw: Math.PI / 2 };
  const buildings = [house, { ...house, plan: "smithy", yaw: 0 }] as unknown as BuildingPlacement[];
  // The first of two solids, the second of one; every corner numbered by its x.
  const houseSolids = new Uint32Array([2, 4, 5, 1, 4]);
  const houseCorners = new Float32Array(13 * 3).map((_, i) => (i % 3 === 0 ? i / 3 : 0));
  const placed = buildingPlacements({ buildings, houseCorners, houseSolids });
  expect(placed.map(({ solid, model, instance }) => [solid, model, instance])).toEqual([
    ["building", "house", 0],
    ["building", "smithy", 1],
  ]);
  expect(placed.map((one) => colliders(one).map(({ vertices }) => vertices.length / 3))).toEqual([
    [4, 5],
    [4],
  ]);
  // Turned a quarter, the plan's x runs against the world's z.
  const [, second] = colliders(placed[0]!);
  expect([...second!.vertices.slice(0, 3)].map(Math.round)).toEqual([10, 2, 16]);
  expect([...colliders(placed[1]!)[0]!.vertices.slice(0, 3)]).toEqual([19, 2, 20]);
  expect(buildingPlacements({ buildings: [] })).toEqual([]);
});

test("rocks, trees and logs are solid near the player only", async () => {
  const wrapper = dirname(Bun.resolveSync("@react-three/rapier", import.meta.dir));
  const R = (await import(Bun.resolveSync("@dimforge/rapier3d-compat", wrapper))).default;
  await R.init();
  const world = new R.World({ x: 0, y: -24, z: 0 });
  // Two trees of two tetrahedra, 50 m apart, and a shrub.
  const row = (source: number, x: number) =>
    [source, 0, 4, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, x, 0, 0, 1] as const;
  const plants = new Float32Array([...row(0, 0), ...row(0, 50), ...row(1, 0)]);
  const vertices = new Float32Array([0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 1, 1, 1]);
  const pieces = [new Uint32Array([0, 1, 2, 3]), new Uint32Array([1, 2, 3, 4])];
  const read = new Map([["tree:4:1", { vertices, triangles: new Uint32Array(), pieces }]]);
  const trees = new NearSolids(R, world, plantPlacements(plants, read));
  const at = () => {
    const xs: number[] = [];
    world.forEachCollider((c: any) => xs.push(Math.round(c.shape.vertices[0] / 50) * 50));
    return xs;
  };
  expect(at()).toEqual([]);
  trees.around(0, 0);
  expect(at()).toEqual([0, 0]);
  world.forEachCollider((c: any) =>
    expect(solidOf(c)).toEqual({ solid: "tree", model: "tree:4:1" }),
  );
  // It stays up a little longer than it took to come up, and the other one comes.
  trees.around(18, 0);
  expect(at()).toEqual([0, 0]);
  trees.around(40, 0);
  expect(at()).toEqual([50, 50]);
  trees.free();
  expect(world.colliders.len() + world.bodies.len()).toBe(0);
  world.free();
});
