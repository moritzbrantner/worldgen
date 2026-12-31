import { describe, expect, test } from "bun:test";
import { RIVER_SPEED, waterAt, waterIn, type WaterChunk } from "../src/world/water";

/**
 * Two cells of 4 m each way from `left`, 0 on; the water falls by 1 m a cell towards +z, and its
 * middle goes `bend` metres towards +x with every metre of that.
 */
function river(left: number, { wet = true, bend = 0, current = 1 } = {}): WaterChunk {
  const [water, attributes]: [number[], number[]] = [[], []];
  for (const row of [0, 1, 2]) {
    for (const column of [0, 1, 2]) {
      const [x, z] = [left + column * 4, row * 4];
      water.push(x, 10 - row, z);
      attributes.push(z, x - bend * z, current, 1);
    }
  }
  return {
    config: { size: 8, resolution: 2 },
    waterPositions: new Float32Array(water),
    waterIndices: new Uint32Array(wet ? 6 : 0),
    waterAttributes: new Float32Array(wet ? attributes : []),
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
      expect(waterAt(chunk, x, z)?.level).toBeCloseTo(level, 5);
    }
  });

  test("is none outside the chunk and in one without water", () => {
    expect(waterAt(river(0), -0.1, 2)).toBeNull();
    expect(waterAt(river(0), 2, 8.1)).toBeNull();
    expect(waterAt(river(0, { wet: false }), 2, 2)).toBeNull();
  });

  test("is that of the chunk that reaches there", () => {
    const chunks = [river(0, { wet: false }), river(8)];
    expect(waterIn(chunks, 2, 2)).toBeNull();
    expect(waterIn(chunks, 12, 2)?.level).toBeCloseTo(9.5, 5);
  });
});

describe("the water's current", () => {
  test("runs down the river and round its bends", () => {
    for (const bend of [0, 0.75, -0.75]) {
      const [x, z] = waterAt(river(0, { bend }), 5, 3)?.current ?? [0, 0];
      expect(Math.hypot(x, z)).toBeCloseTo(RIVER_SPEED, 4);
      expect(z).toBeGreaterThan(0);
      expect(x / z).toBeCloseTo(bend, 4);
    }
  });

  test("is as strong as its attribute says, and none on a lake", () => {
    expect(waterAt(river(0, { current: 0.5 }), 5, 3)?.current[1]).toBeCloseTo(RIVER_SPEED / 2, 4);
    expect(waterAt(river(0, { current: 0 }), 5, 3)?.current).toEqual([0, 0]);
  });
});
