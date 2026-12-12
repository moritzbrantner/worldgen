import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { capTexture } from "../src/render/rockKit";
import { metresPerUv } from "../src/render/rockLayer";
import {
  ROCK_FLOATS,
  rockLevel,
  rockMatrix,
  rockOrigin,
  rocksEnabled,
  unpackRocks,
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
  levels: { distance: number; levels: number; level: number }[];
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
  });

  test("levels switch where the crate's do", () => {
    for (const { distance, levels, level } of fixture.levels) {
      expect(rockLevel(fixture.table.switch, levels, distance)).toBe(level);
    }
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

  test("textures above the cap lose their finest levels", () => {
    const levels = [4096, 2048, 1024].map((edge) => new Uint8Array(edge));
    const capped = capTexture({ width: 4096, height: 2048, levels }, 2048);
    expect([capped.width, capped.height, capped.levels.length]).toEqual([2048, 1024, 2]);
    expect(capTexture({ width: 1024, height: 1024, levels }, 2048).levels.length).toBe(3);
  });

  test("a quad 2 m wide on a quarter of the UV square covers 4 m per UV unit", () => {
    const quad = {
      positions: new Float32Array([0, 0, 0, 2, 0, 0, 2, 0, 2, 0, 0, 2]),
      uvs: new Float32Array([0, 0, 0.5, 0, 0.5, 0.5, 0, 0.5]),
      indices: new Uint32Array([0, 1, 2, 0, 2, 3]),
    };
    expect(metresPerUv([quad]) ?? 0).toBeCloseTo(4, 5);
    expect(rocksEnabled("?rocks=off")).toBe(false);
    expect(rocksEnabled("")).toBe(true);
  });
});
