import { describe, expect, test } from "bun:test";
import { waterLevel, waterLevelIn, type WaterChunk } from "../src/world/waterLevel";

/** Two cells of 4 m each way from `left`, 0 on; the water falls by 1 m a cell towards +z. */
function river(left: number, wet = true): WaterChunk {
  const water: number[] = [];
  for (const row of [0, 1, 2]) {
    for (const column of [0, 1, 2]) water.push(left + column * 4, 10 - row, row * 4);
  }
  return {
    config: { size: 8, resolution: 2 },
    waterPositions: new Float32Array(water),
    waterIndices: new Uint32Array(wet ? 6 : 0),
  };
}

describe("the water's level", () => {
  test("follows the river down between the lattice's vertices, to the chunk's border", () => {
    const chunk = river(0);
    for (const [x, z, level] of [
      [0, 0, 10],
      [3, 2, 9.5],
      [8, 5, 8.75],
      [8, 8, 8],
    ] as const) {
      expect(waterLevel(chunk, x, z)).toBeCloseTo(level, 5);
    }
  });

  test("is none outside the chunk and in one without water", () => {
    expect(waterLevel(river(0), -0.1, 2)).toBeNull();
    expect(waterLevel(river(0), 2, 8.1)).toBeNull();
    expect(waterLevel(river(0, false), 2, 2)).toBeNull();
  });

  test("is that of the chunk that reaches there", () => {
    const chunks = [river(0, false), river(8)];
    expect(waterLevelIn(chunks, 2, 2)).toBeNull();
    expect(waterLevelIn(chunks, 12, 2)).toBeCloseTo(9.5, 5);
  });
});
