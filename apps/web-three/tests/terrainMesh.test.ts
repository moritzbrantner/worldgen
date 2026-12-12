import { describe, expect, test } from "bun:test";
import { chunkBuffers } from "../src/world/chunkBuffers";
import { terrainMesh } from "../src/world/terrainMesh";
import type { ChunkSnapshot } from "../src/world/types";

function chunk(resolution: number): ChunkSnapshot {
  const side = resolution + 1;
  const vertices = side * side;
  const ramp = (count: number, scale: number) =>
    Float32Array.from({ length: count }, (_, index) => Math.sin(index * 0.37) * scale);
  const indices: number[] = [];
  for (let row = 0; row < resolution; row += 1) {
    for (let column = 0; column < resolution; column += 1) {
      const a = row * side + column;
      indices.push(a, a + side, a + 1, a + 1, a + side, a + side + 1);
    }
  }
  return {
    coord: { x: -1, z: 2 },
    config: { size: 64, resolution },
    positions: ramp(vertices * 3, 37.3),
    normals: ramp(vertices * 3, 1),
    colors: ramp(vertices * 3, 0.5),
    indices: Uint32Array.from(indices),
    biomes: Uint8Array.from({ length: vertices }, (_, index) => index % 5),
    temperatures: ramp(vertices, 1),
    moistures: ramp(vertices, 0.8),
    continentalness: ramp(vertices, 0.6),
    waterPositions: ramp(vertices * 3, 3),
    waterIndices: new Uint32Array(6),
    waterDepths: ramp(vertices, 1),
    waterAttributes: new Float32Array(),
    wetness: ramp(vertices, 0.9),
    ground: Uint8Array.from({ length: vertices * 2 }, (_, index) => (index * 37) % 256),
    cavePositions: new Float32Array(),
    caveIndices: new Uint32Array(),
    trees: [],
    shrubs: [],
    rocks: [],
    buildings: [],
  };
}

/** The skirt builder before #29, through JS arrays, as the reference. */
function arrayTerrainMesh(world: ChunkSnapshot, debug: string | null) {
  const positions = Array.from(world.positions);
  const normals = Array.from(world.normals);
  // RGBA since #127: the wetness as alpha, none under a debug view.
  const colors = Array.from({ length: world.biomes.length }, (_, index) => [
    world.colors[index * 3] ?? 0,
    world.colors[index * 3 + 1] ?? 0,
    world.colors[index * 3 + 2] ?? 0,
    debug ? 0 : (world.wetness[index] ?? 0),
  ]).flat();
  // The textured ground's masks since #127: rock as green, bank gravel as blue, none under debug.
  const masks = Array.from({ length: world.biomes.length }, (_, index) =>
    debug
      ? [0, 0, 0, 0]
      : [0, world.ground?.[index * 2] ?? 0, world.ground?.[index * 2 + 1] ?? 0, 0],
  ).flat();
  if (debug) {
    for (let index = 0; index < world.biomes.length; index += 1) {
      const value =
        debug === "temperature"
          ? world.temperatures[index]
          : debug === "moisture"
            ? world.moistures[index]
            : debug === "continentalness"
              ? world.continentalness[index]
              : world.biomes[index];
      const color =
        debug === "biome"
          ? [
              [0.32, 0.52, 0.22],
              [0.12, 0.36, 0.16],
              [0.55, 0.42, 0.18],
              [0.36, 0.38, 0.34],
              [0.42, 0.52, 0.46],
            ][value ?? 0]
          : [((value ?? 0) + 1) / 2, 0.2, 1 - ((value ?? 0) + 1) / 2];
      colors[index * 4] = color?.[0] ?? 0;
      colors[index * 4 + 1] = color?.[1] ?? 0;
      colors[index * 4 + 2] = color?.[2] ?? 0;
    }
  }
  const indices = Array.from(world.indices);
  const side = world.config.resolution + 1;
  const resolution = world.config.resolution;
  const addSkirt = (edge: number[]) => {
    const skirt = edge.map((index) => {
      const source = index * 3;
      const next = positions.length / 3;
      positions.push(
        positions[source] ?? 0,
        (positions[source + 1] ?? 0) - 10,
        positions[source + 2] ?? 0,
      );
      normals.push(normals[source] ?? 0, normals[source + 1] ?? 1, normals[source + 2] ?? 0);
      colors.push(...colors.slice(index * 4, index * 4 + 4));
      masks.push(...masks.slice(index * 4, index * 4 + 4));
      return next;
    });
    for (let index = 0; index < edge.length - 1; index += 1) {
      const next = index + 1;
      indices.push(
        edge[index] ?? 0,
        edge[next] ?? 0,
        skirt[next] ?? 0,
        edge[index] ?? 0,
        skirt[next] ?? 0,
        skirt[index] ?? 0,
      );
    }
  };
  addSkirt(Array.from({ length: side }, (_, index) => index));
  addSkirt(Array.from({ length: side }, (_, index) => index * side + resolution));
  addSkirt(Array.from({ length: side }, (_, index) => resolution * side + resolution - index));
  addSkirt(Array.from({ length: side }, (_, index) => (resolution - index) * side));
  return {
    positions: new Float32Array(positions),
    normals: new Float32Array(normals),
    colors: new Float32Array(colors),
    surfaceMask: new Uint8Array(masks),
    indices: new Uint32Array(indices),
  };
}

describe("terrain mesh (#29)", () => {
  for (const debug of [null, "biome", "temperature", "moisture", "continentalness"]) {
    test(`matches the array-based skirt builder (debug ${debug})`, () => {
      for (const resolution of [1, 4, 16]) {
        const world = chunk(resolution);
        expect(terrainMesh(world, debug)).toEqual(arrayTerrainMesh(world, debug));
      }
    });
  }

  test("leaves the snapshot's buffers untouched", () => {
    const world = chunk(8);
    const before = world.colors.slice();
    terrainMesh(world, "biome");
    expect(world.colors).toEqual(before);
  });

  test("transfers each typed array's buffer once", () => {
    const world = chunk(4);
    const buffers = chunkBuffers(world);
    expect(new Set(buffers).size).toBe(buffers.length);
    expect(buffers).toContain(world.positions.buffer as ArrayBuffer);
    expect(buffers).toContain(world.caveIndices.buffer as ArrayBuffer);
    expect(() => structuredClone(world, { transfer: buffers })).not.toThrow();
  });
});
