import { describe, expect, test } from "bun:test";
import {
  BLADE_STRIDE,
  BLADES_PER_TUFT,
  buildMeadowChunk,
  drawnBlades,
  meadowBands,
  meadowSource,
  visibleFraction,
} from "../src/world/meadowBlades";
import type { ChunkSnapshot } from "../src/world/types";

type Surface = (x: number, z: number) => number;

/** A lattice chunk of `surface`, all plains, moist, dry ground. */
function chunk(
  x: number,
  z: number,
  resolution: number,
  surface: Surface = () => 2,
  size = 16,
  overrides: Partial<ChunkSnapshot> = {},
): ChunkSnapshot {
  const side = resolution + 1;
  const vertices = side * side;
  const positions = new Float32Array(vertices * 3);
  const normals = new Float32Array(vertices * 3);
  const colors = new Float32Array(vertices * 3);
  for (let row = 0; row < side; row += 1) {
    for (let column = 0; column < side; column += 1) {
      const i = row * side + column;
      const wx = (x * resolution + column) * (size / resolution) - size / 2;
      const wz = (z * resolution + row) * (size / resolution) - size / 2;
      positions.set([wx, surface(wx, wz), wz], i * 3);
      normals.set([0, 1, 0], i * 3);
      colors.set([0.3, 0.5, 0.2], i * 3);
    }
  }
  return {
    coord: { x, z },
    config: { size, resolution },
    positions,
    normals,
    colors,
    indices: new Uint32Array(),
    biomes: new Uint8Array(vertices),
    temperatures: new Float32Array(vertices),
    moistures: new Float32Array(vertices).fill(0.6),
    continentalness: new Float32Array(vertices),
    waterPositions: new Float32Array(),
    waterIndices: new Uint32Array(),
    waterDepths: new Float32Array(vertices),
    cavePositions: new Float32Array(),
    caveIndices: new Uint32Array(),
    trees: [],
    shrubs: [],
    rocks: [],
    ...overrides,
  };
}

function blades(snapshot: ChunkSnapshot, density: number) {
  const meadow = buildMeadowChunk(snapshot, density, "test");
  return Array.from({ length: meadow.count }, (_, index) =>
    Array.from(meadow.blades.subarray(index * BLADE_STRIDE, (index + 1) * BLADE_STRIDE)),
  );
}

const placement = (blade: number[]) => `${blade[0]}:${blade[2]}`;

describe("meadow placement (#78)", () => {
  test("is deterministic and the same blades at any chunk LOD", () => {
    const fine = blades(chunk(-1, 2, 32), 8);
    expect(blades(chunk(-1, 2, 32), 8)).toEqual(fine);
    const coarse = blades(chunk(-1, 2, 8), 8);
    // Identity (position, yaw, size) is exact; the local rank depends on the
    // coverage interpolated at each LOD, here equal up to rounding.
    const identity = (list: number[][]) =>
      list
        .map((blade) => [blade[0], blade[2], blade[4], blade[5]])
        .sort((a, b) => a[0]! - b[0]! || a[1]! - b[1]!);
    expect(identity(coarse)).toEqual(identity(fine));
    const fineRank = new Map(fine.map((blade) => [placement(blade), blade[3]!]));
    for (const blade of coarse) expect(blade[3]!).toBeCloseTo(fineRank.get(placement(blade))!, 6);
    // About 8 blades per m² on full coverage, in tufts of four.
    expect((fine.length * BLADES_PER_TUFT) / (16 * 16)).toBeGreaterThan(7);
    expect((fine.length * BLADES_PER_TUFT) / (16 * 16)).toBeLessThan(9);
  });

  test("every blade stays inside its own chunk, so neighbours never share one", () => {
    const left = blades(chunk(-1, 0, 16), 64);
    const right = blades(chunk(0, 0, 16), 64);
    for (const blade of left) expect(blade[0]!).toBeLessThan(-8);
    for (const blade of right) expect(blade[0]!).toBeGreaterThanOrEqual(-8);
    const all = new Set([...left, ...right].map(placement));
    expect(all.size).toBe(left.length + right.length);
  });

  test("the worker's copy of a snapshot builds the same blades and height range", () => {
    // The main thread posts `meadowSource` (structured clone) to the worker.
    const hilly: Surface = (x, z) => Math.sin(x * 0.4) * 2 + Math.cos(z * 0.3);
    const snapshot = chunk(2, -3, 16, hilly);
    const local = buildMeadowChunk(snapshot, 24, "test");
    const posted = buildMeadowChunk(structuredClone(meadowSource(snapshot)), 24, "test");
    expect(posted.blades).toEqual(local.blades);
    expect(posted.count).toBe(local.count);
    const roots = blades(snapshot, 24).map((blade) => blade[1]!);
    expect(local.heights).toEqual([Math.min(...roots), Math.max(...roots)]);
    const water = chunk(0, 0, 4, () => 2, 16, { waterDepths: new Float32Array(25).fill(1) });
    expect(buildMeadowChunk(water, 24, "test").heights).toEqual([0, 0]);
  });

  test("lower densities are subsets of higher ones", () => {
    const hilly: Surface = (x, z) => Math.sin(x * 0.4) * 2 + Math.cos(z * 0.3);
    let previous = new Set<string>();
    for (const density of [4, 12, 24, 48, 64]) {
      const current = new Set(blades(chunk(1, -1, 16, hilly), density).map(placement));
      for (const each of previous) expect(current.has(each)).toBe(true);
      expect(current.size).toBeGreaterThan(previous.size);
      previous = current;
    }
  });

  test("blades stand on the drawn triangles, split along b–c", () => {
    // One cell with only corner d raised: triangle [a, c, b] is flat at 0,
    // [b, c, d] rises towards d.
    const saddle = chunk(0, 0, 1, (x, z) => (x > 0 && z > 0 ? 4 : 0), 4);
    for (const blade of blades(saddle, 16)) {
      const u = (blade[0]! + 2) / 4;
      const v = (blade[2]! + 2) / 4;
      const expected = u + v <= 1 ? 0 : 4 * (u + v - 1);
      expect(blade[1]!).toBeCloseTo(expected, 4);
    }
  });

  test("water, steep slopes and sparse biomes thin or clear the meadow", () => {
    const vertices = 17 * 17;
    const wet = chunk(0, 0, 16, undefined, 16, {
      waterDepths: new Float32Array(vertices).fill(0.5),
    });
    expect(blades(wet, 16)).toHaveLength(0);
    const steepNormals = new Float32Array(vertices * 3);
    for (let i = 0; i < vertices; i += 1) steepNormals.set([0.7, 0.5, 0.5], i * 3);
    expect(blades(chunk(0, 0, 16, undefined, 16, { normals: steepNormals }), 16)).toHaveLength(0);
    const alpine = blades(
      chunk(0, 0, 16, undefined, 16, { biomes: new Uint8Array(vertices).fill(3) }),
      16,
    );
    const plains = blades(chunk(0, 0, 16), 16);
    expect(alpine.length).toBeLessThan(plains.length * 0.2);
    // Sparse patches keep the same blades, only fewer.
    const set = new Set(plains.map(placement));
    for (const blade of alpine) expect(set.has(placement(blade))).toBe(true);
  });

  test("blades are sorted by local rank in [0, 1)", () => {
    const sorted = blades(
      chunk(2, 3, 16, (x) => x * 0.1),
      10,
    ).map((blade) => blade[3]!);
    expect(sorted).toEqual([...sorted].sort((a, b) => a - b));
    expect(sorted[0]!).toBeGreaterThanOrEqual(0);
    expect(sorted.at(-1)!).toBeLessThan(1);
  });
});

describe("meadow distance bands (#78)", () => {
  const band = meadowBands(40, 8);

  test("the visible share never grows with distance and ends at coverage", () => {
    let previous = 1;
    for (let distance = 0; distance <= 50; distance += 0.25) {
      const fraction = visibleFraction(distance, band);
      expect(fraction).toBeLessThanOrEqual(previous + 1e-12);
      previous = fraction;
    }
    expect(visibleFraction(0, band)).toBe(1);
    expect(visibleFraction(20, band)).toBeCloseTo(0.45, 2);
    expect(visibleFraction(35, band)).toBeCloseTo(0.18, 2);
    expect(visibleFraction(44.01, band)).toBe(0);
  });

  test("transitions are smooth: no step larger than the band allows", () => {
    for (let distance = 0; distance <= 50; distance += 0.05) {
      const jump = visibleFraction(distance, band) - visibleFraction(distance + 0.05, band);
      expect(jump).toBeLessThan(0.02);
    }
  });

  test("drawn prefixes nest as the anchor moves away", () => {
    const meadow = buildMeadowChunk(chunk(0, 0, 16), 16, "test");
    let previous = meadow.count;
    for (let x = 0; x <= 60; x += 2) {
      const drawn = drawnBlades(meadow, band, 8 + x, 0);
      expect(drawn).toBeLessThanOrEqual(previous);
      previous = drawn;
    }
    expect(drawnBlades(meadow, band, 0, 0)).toBe(meadow.count);
    expect(drawnBlades(meadow, band, 70, 0)).toBe(0);
  });
});
