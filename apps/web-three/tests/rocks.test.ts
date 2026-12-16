import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import {
  ROCK_FLOATS,
  rockMatrix,
  rockOrigin,
  rocksEnabled,
  unpackRocks,
  type RockTable,
} from "../src/render/rocks";
import { onSceneryMeshes, publishSceneryMeshes, type SceneryMeshes } from "../src/render/scenery";
import { rockColliders, treeColliders } from "../src/world/sceneryColliders";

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
    expect(rockColliders(new Float32Array(fixture.packed), fixture.table, new Map())).toEqual([]);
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
    const collider = rockColliders(packed, fixture.table, collisions).find(
      (c) => c.instance === fixture.solid.rock,
    );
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
  });
});

test("trunks use the selected individual and the complete rendering transform", () => {
  const plants = new Float32Array([
    0, 5, 4, 2, 2, 1, 1, 1, 0, 0, -2, 0, 0, 2, 0, 0, 2, 0, 0, 0, 3, 7, 9, 1,
  ]);
  const vertices = new Float32Array([1, 2, 3, 0, 0, 0, 0, 1, 0]);
  const mesh = { vertices, triangles: new Uint32Array([0, 1, 2]) };
  expect(treeColliders(plants, new Map([["tree:4:1", mesh]]))).toHaveLength(0);
  const placed = treeColliders(plants, new Map([["tree:4:2", mesh]]));
  expect([...placed[0]!.vertices]).toEqual([9, 11, 7, 3, 7, 9, 3, 9, 9]);
  expect(placed[0]!.shape).toBe("mesh");
  const hull = treeColliders(plants, new Map([["tree:4:2", { ...mesh, convex: true }]]));
  expect(hull[0]!.shape).toBe("hull");
  expect(hull[0]!.vertices).toEqual(placed[0]!.vertices);
  expect(vertices[0]).toBe(1);
});
