import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import {
  onRockCollisions,
  publishRockCollisions,
  ROCK_FLOATS,
  rockMatrix,
  rockOrigin,
  rocksEnabled,
  unpackRocks,
  type RockCollisions,
  type RockTable,
} from "../src/render/rocks";
import { rockColliders } from "../src/world/rockColliders";

/** `worldgen-rocks`' values, which its own test keeps in step with the Rust. */
const fixture = JSON.parse(
  readFileSync(
    new URL("../../../crates/worldgen-rocks/fixtures/rocks.json", import.meta.url),
    "utf8",
  ),
) as {
  table: RockTable;
  packed: number[];
  standIn: { rock: number; piece: number; vertices: number[] };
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

  test("a solid rock's stand-in collider is its piece at its transform", () => {
    const packed = new Float32Array(fixture.packed);
    const colliders = rockColliders(packed, fixture.table, null);
    const solid = fixture.table.pieces.filter((p) => p.solid).map((p) => p.key);
    expect(colliders.length).toBe(
      unpackRocks(packed, fixture.table.pieces.length).filter((r) =>
        solid.includes(fixture.table.pieces[r.piece]?.key ?? ""),
      ).length,
    );
    const first = colliders.find((c) => c.rock === fixture.standIn.rock);
    expect(first?.shape).toBe("hull");
    fixture.standIn.vertices.forEach((v, i) => {
      expect(first?.vertices[i] ?? NaN).toBeCloseTo(v, 3);
    });
    // Debris has none.
    for (const piece of fixture.table.pieces) {
      expect(piece.collider === "none").toBe(!piece.solid);
    }
  });

  test("a kit's collision mesh replaces the stand-in, as the composition read it", () => {
    const packed = new Float32Array(fixture.packed);
    const piece = fixture.standIn.piece;
    const read: RockCollisions[] = [];
    const stop = onRockCollisions((collisions) => read.push(collisions));
    // A unit tetrahedron for the stand-in's piece, by piece index as the wasm writes it.
    publishRockCollisions(
      JSON.stringify({
        [piece]: { vertices: [0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1], triangles: [0, 1, 2, 0, 1, 3] },
      }),
    );
    stop();
    expect(read.length).toBe(1);
    const collisions = read[0] ?? null;
    const collider = rockColliders(packed, fixture.table, collisions).find(
      (c) => c.rock === fixture.standIn.rock,
    );
    expect(collider?.shape).toBe(
      fixture.table.pieces[piece]?.collider === "mesh" ? "mesh" : "hull",
    );
    expect(collider?.vertices.length).toBe(12);
    expect([...(collider?.indices ?? [])]).toEqual([0, 1, 2, 0, 1, 3]);
    // The origin lands on the rock's transform.
    const rock = unpackRocks(packed, fixture.table.pieces.length).find(
      (r) => r.index === fixture.standIn.rock,
    );
    const origin = rock ? rockOrigin(packed, rock) : [NaN, NaN, NaN];
    origin.forEach((v, i) => expect(collider?.vertices[i] ?? NaN).toBeCloseTo(v, 4));
  });
});
