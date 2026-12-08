import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { GrassView, grassGroundColor } from "@moritzbrantner/three-lighting";
import {
  FIELD_SPECIES,
  fieldTile,
  fieldView,
  grassSource,
  GROUND_SHADE,
  GROUND_TINT,
  GROUND_VALUE,
  GroundTint,
  tintGround,
} from "../src/render/grassField";
import { isFlower, SPECIES } from "../src/world/meadow";
import { terrainMesh } from "../src/world/terrainMesh";
import type { ChunkSnapshot, FarTerrainPart } from "../src/world/types";

/** `worldgen-meadow`'s values, which its own test keeps in step with the Rust (#156). */
const fixture = JSON.parse(
  readFileSync(
    new URL("../../../crates/worldgen-meadow/fixtures/grass-field.json", import.meta.url),
    "utf8",
  ),
) as {
  species: Record<string, number | number[]>[];
  groundColors: number[][];
  groundTint: number;
  groundShade: number;
  groundValue: number[];
  tint: { color: number[]; covers: number[][]; tinted: number[][] };
};

function close(
  actual: ArrayLike<number> | number,
  expected: ArrayLike<number> | number,
  digits = 6,
) {
  const a = typeof actual === "number" ? [actual] : Array.from(actual);
  const e = typeof expected === "number" ? [expected] : Array.from(expected);
  expect(a.length).toBe(e.length);
  a.forEach((value, index) => expect(value).toBeCloseTo(e[index] ?? NaN, digits));
}

/** A flat 2 × 2 cell chunk of 2 m at `coord`, on whole metres, with `cover` at every vertex. */
function chunk(coord: { x: number; z: number }, cover: number[]): ChunkSnapshot {
  const resolution = 2;
  const size = 4;
  const side = resolution + 1;
  const vertices = side * side;
  const positions = new Float32Array(vertices * 3);
  for (let row = 0; row < side; row += 1) {
    for (let column = 0; column < side; column += 1) {
      const at = (row * side + column) * 3;
      positions[at] = coord.x * size - size / 2 + column * 2;
      positions[at + 1] = 0.25 * row;
      positions[at + 2] = coord.z * size - size / 2 + row * 2;
    }
  }
  return {
    coord,
    config: { size, resolution },
    positions,
    normals: new Float32Array(vertices * 3).fill(0),
    colors: Float32Array.from({ length: vertices * 3 }, (_, i) => fixture.tint.color[i % 3] ?? 0),
    indices: new Uint32Array([0, 3, 1, 1, 3, 4]),
    biomes: new Uint8Array(vertices),
    temperatures: new Float32Array(vertices),
    moistures: new Float32Array(vertices),
    continentalness: new Float32Array(vertices),
    waterPositions: new Float32Array(),
    waterIndices: new Uint32Array(),
    waterDepths: new Float32Array(vertices),
    waterAttributes: new Float32Array(),
    wetness: new Float32Array(vertices),
    cavePositions: new Float32Array(),
    caveIndices: new Uint32Array(),
    trees: [],
    shrubs: [],
    rocks: [],
    buildings: [],
    grassCover: Uint8Array.from({ length: vertices * 4 }, (_, i) => cover[i % 4] ?? 0),
    grassField: true,
  };
}

describe("the grass field in the page (#156)", () => {
  test("species, ground colours and tint match worldgen-meadow's", () => {
    expect(FIELD_SPECIES.length).toBe(fixture.species.length);
    FIELD_SPECIES.forEach((species, index) => {
      const expected = fixture.species[index] ?? {};
      expect(Object.keys(species).sort()).toEqual(Object.keys(expected).sort());
      for (const [key, value] of Object.entries(expected)) {
        close(species[key as keyof typeof species] as number | number[], value);
      }
      close(grassGroundColor(species), fixture.groundColors[index] ?? [], 5);
    });
    expect(GROUND_TINT).toBe(fixture.groundTint);
    expect(GROUND_SHADE).toBe(fixture.groundShade);
    expect([...GROUND_VALUE]).toEqual(fixture.groundValue);
    const { color, covers, tinted } = fixture.tint;
    const colors = new Float32Array(covers.flatMap(() => color));
    tintGround(colors, Uint8Array.from(covers.flat()));
    close(colors, tinted.flat(), 5);
  });

  test("the rungs pick render-engine's views of the same names", () => {
    expect(fieldView("low")).toBe(GrassView.LOW);
    expect(fieldView("medium")).toBe(GrassView.MEDIUM);
    expect(fieldView("high")).toBe(GrassView.HIGH);
  });

  test("?grassSource= picks the kit, the field otherwise", () => {
    expect(grassSource("")).toBe("field");
    expect(grassSource("?grassSource=kit&grass=high")).toBe("kit");
    expect(grassSource("?grassSource=field")).toBe("field");
    expect(grassSource("?grassSource=nonsense")).toBe("field");
  });

  test("the kit keeps its flowers beside the field", () => {
    expect(SPECIES.map((_, species) => isFlower(species))).toEqual([
      false,
      false,
      false,
      false,
      true,
      true,
      true,
      true,
    ]);
  });

  test("a chunk's tile is its own lattice, split along its triangles", () => {
    const snapshot = chunk({ x: 3, z: -1 }, [255, 0, 0, 0]);
    const tile = fieldTile(snapshot, snapshot.grassCover ?? new Uint8Array());
    expect(tile.origin).toEqual([10, -6]);
    expect([tile.size, tile.samples, tile.split]).toEqual([4, 3, "antiDiagonal"]);
    expect(Array.from(tile.heights)).toEqual([0, 0, 0, 0.25, 0.25, 0.25, 0.5, 0.5, 0.5]);
    expect(tile.coverage).toBe(snapshot.grassCover ?? new Uint8Array());
  });

  test("the ground is tinted, skirts included, only while the field draws", () => {
    const snapshot = chunk({ x: 0, z: 0 }, [255, 0, 0, 0]);
    const plain = terrainMesh(snapshot, null);
    const off = new GroundTint(false);
    expect(off.terrain(1, snapshot, null)).toEqual(plain);
    const on = new GroundTint(true);
    const tinted = on.terrain(1, snapshot, null);
    close(tinted.colors.subarray(0, 3), fixture.tint.tinted[1]?.slice(0, 3) ?? [], 5);
    // Every skirt vertex takes its border vertex's tinted colour; the wetness alpha stays.
    const vertices = snapshot.positions.length / 3;
    for (let skirt = vertices; skirt < tinted.colors.length / 4; skirt += 1) {
      close(tinted.colors.subarray(skirt * 4, skirt * 4 + 3), tinted.colors.subarray(0, 3));
    }
    expect(tinted.colors[3]).toBe(0);
    // No tint under a debug view.
    expect(on.terrain(1, snapshot, "biome")).toEqual(terrainMesh(snapshot, "biome"));
    expect(on.set(true)).toBe(false);
    expect(on.set(false)).toBe(true);
    expect(on.terrain(1, snapshot, null)).toEqual(plain);
  });

  test("the far terrain takes a shown chunk's tinted colour where it meets it", () => {
    const part: FarTerrainPart = {
      index: 0,
      // On chunk (0, 0)'s border at whole metres, inside it, and off its border.
      positions: new Float32Array([-2, 0, -2, 2, 0, 0, 0, 0, 0, 0.5, 0, -2, 6, 0, 6]),
      normals: new Float32Array(15),
      colors: new Float32Array(15).fill(0.5),
      indices: new Uint32Array([0, 1, 2]),
      quantum: 1,
    };
    const ground = new GroundTint(true);
    const tinted = ground.terrain(1, chunk({ x: 0, z: 0 }, [255, 0, 0, 0]), null);
    const [drawn] = ground.far([part]);
    close(drawn?.colors.subarray(0, 3) ?? [], tinted.colors.subarray(0, 3));
    close(drawn?.colors.subarray(3, 6) ?? [], tinted.colors.subarray(5 * 4, 5 * 4 + 3));
    expect(Array.from(drawn?.colors.subarray(6) ?? [])).toEqual(new Array(9).fill(0.5));
    // The part as the worker built it stays as it was.
    expect(Array.from(part.colors)).toEqual(new Array(15).fill(0.5));
    // Off, or once the chunk is gone, the far terrain is drawn as built.
    expect(ground.set(false)).toBe(true);
    expect(ground.allFar()).toEqual([part]);
    ground.set(true);
    ground.terrain(1, chunk({ x: 0, z: 0 }, [255, 0, 0, 0]), null);
    expect(ground.allFar()[0]).not.toBe(part);
    ground.forget(1);
    expect(ground.allFar()).toEqual([part]);
    ground.clearFar();
    expect(ground.allFar()).toEqual([]);
  });
});
