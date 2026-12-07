import type { ChunkSnapshot } from "./types";

/** Depth of the skirt hung below each chunk edge to hide LOD seams. */
export const SKIRT_DEPTH = 10;

export type TerrainMesh = {
  positions: Float32Array;
  normals: Float32Array;
  colors: Float32Array;
  indices: Uint32Array;
};

const BIOME_DEBUG_COLORS = [
  [0.32, 0.52, 0.22],
  [0.12, 0.36, 0.16],
  [0.55, 0.42, 0.18],
  [0.36, 0.38, 0.34],
  [0.42, 0.52, 0.46],
];

function debugColor(world: ChunkSnapshot, debug: string, index: number): number[] | undefined {
  const value =
    debug === "temperature"
      ? world.temperatures[index]
      : debug === "moisture"
        ? world.moistures[index]
        : debug === "continentalness"
          ? world.continentalness[index]
          : world.biomes[index];
  return debug === "biome"
    ? BIOME_DEBUG_COLORS[value ?? 0]
    : [((value ?? 0) + 1) / 2, 0.2, 1 - ((value ?? 0) + 1) / 2];
}

/**
 * The drawn terrain of a chunk: its vertices and a skirt down each edge
 * (#29). Built straight into typed arrays sized for the skirts, copying the
 * snapshot's buffers once, instead of through JS arrays of numbers.
 */
export function terrainMesh(world: ChunkSnapshot, debug: string | null): TerrainMesh {
  const resolution = world.config.resolution;
  const side = resolution + 1;
  const vertexCount = world.positions.length / 3;
  const skirtVertices = 4 * side;
  const positions = new Float32Array((vertexCount + skirtVertices) * 3);
  const normals = new Float32Array((vertexCount + skirtVertices) * 3);
  const colors = new Float32Array((vertexCount + skirtVertices) * 3);
  const indices = new Uint32Array(world.indices.length + 4 * resolution * 6);
  positions.set(world.positions);
  normals.set(world.normals);
  colors.set(world.colors);
  indices.set(world.indices);
  if (debug) {
    for (let index = 0; index < world.biomes.length; index += 1) {
      const color = debugColor(world, debug, index);
      colors[index * 3] = color?.[0] ?? 0;
      colors[index * 3 + 1] = color?.[1] ?? 0;
      colors[index * 3 + 2] = color?.[2] ?? 0;
    }
  }

  // Edges walk the border once around: north, east, south, west.
  const edges = [
    (step: number) => step,
    (step: number) => step * side + resolution,
    (step: number) => resolution * side + resolution - step,
    (step: number) => (resolution - step) * side,
  ];
  let nextVertex = vertexCount;
  let nextIndex = world.indices.length;
  for (const edge of edges) {
    const first = nextVertex;
    for (let step = 0; step < side; step += 1) {
      const source = edge(step) * 3;
      const target = nextVertex * 3;
      positions[target] = positions[source] ?? 0;
      positions[target + 1] = (positions[source + 1] ?? 0) - SKIRT_DEPTH;
      positions[target + 2] = positions[source + 2] ?? 0;
      normals.copyWithin(target, source, source + 3);
      colors.copyWithin(target, source, source + 3);
      nextVertex += 1;
    }
    for (let step = 0; step < resolution; step += 1) {
      const top = edge(step);
      const topNext = edge(step + 1);
      const skirt = first + step;
      indices.set([top, topNext, skirt + 1, top, skirt + 1, skirt], nextIndex);
      nextIndex += 6;
    }
  }
  return { positions, normals, colors, indices };
}
