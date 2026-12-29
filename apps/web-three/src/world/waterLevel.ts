import type { ChunkSnapshot } from "./types";

/** What a water level is read from: the water on a chunk's lattice. */
export type WaterChunk = Pick<ChunkSnapshot, "config" | "waterPositions" | "waterIndices">;

/**
 * The water's level at `x`, `z` in `chunk`, or null where the chunk has no water or does not reach.
 * The water lies on the ground's lattice (`worldgen-core`'s `chunk.rs`), one level per vertex; on
 * dry land that level is under the ground, so what stands there is in none of it.
 */
export function waterLevel(chunk: WaterChunk, x: number, z: number): number | null {
  const { waterPositions: water, waterIndices } = chunk;
  if (waterIndices.length === 0) return null;
  const cells = chunk.config.resolution;
  const at = (row: number, column: number, axis: 0 | 1 | 2) =>
    water[(row * (cells + 1) + column) * 3 + axis] ?? 0;
  const [left, back] = [at(0, 0, 0), at(0, 0, 2)];
  const across = ((x - left) / (at(cells, cells, 0) - left)) * cells;
  const along = ((z - back) / (at(cells, cells, 2) - back)) * cells;
  if (!(across >= 0 && across <= cells && along >= 0 && along <= cells)) return null;
  const column = Math.min(Math.floor(across), cells - 1);
  const row = Math.min(Math.floor(along), cells - 1);
  const [s, t] = [across - column, along - row];
  const near = at(row, column, 1) * (1 - s) + at(row, column + 1, 1) * s;
  const far = at(row + 1, column, 1) * (1 - s) + at(row + 1, column + 1, 1) * s;
  return near * (1 - t) + far * t;
}

/** The level in whichever of `chunks` reaches `x`, `z`. */
export function waterLevelIn(chunks: Iterable<WaterChunk>, x: number, z: number): number | null {
  for (const chunk of chunks) {
    const level = waterLevel(chunk, x, z);
    if (level !== null) return level;
  }
  return null;
}
