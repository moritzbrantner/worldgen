import type { ChunkSnapshot } from "./types";

/** What the water is read from: the water on a chunk's lattice. */
export type WaterChunk = Pick<
  ChunkSnapshot,
  "config" | "waterPositions" | "waterIndices" | "waterAttributes"
>;

/** The water at a place: its level (m), and how its current goes along x and z (m/s). */
export type Water = { level: number; current: readonly [number, number] };

/** How fast the river runs where its current is full (m/s): `worldgen_core::RIVER_SPEED`. */
export const RIVER_SPEED = 1.45;
/** Floats per vertex of the water's attributes, and where the way across and the current are. */
const ATTRIBUTES = 4;
const ACROSS = 1;
const CURRENT = 2;

/**
 * The water at `x`, `z` in `chunk`, or null where the chunk has no water or does not reach. The
 * water lies on the ground's lattice (`worldgen-core`'s `chunk.rs`), one level per vertex; on dry
 * land that level is under the ground, so what stands there is in none of it. The current goes the
 * way on which the distance across the river stays the same, downstream towards +z.
 */
export function waterAt(chunk: WaterChunk, x: number, z: number): Water | null {
  const { waterPositions: water, waterAttributes: attributes, waterIndices } = chunk;
  if (waterIndices.length === 0) return null;
  const cells = chunk.config.resolution;
  const at = (row: number, column: number, axis: 0 | 1 | 2) =>
    water[(row * (cells + 1) + column) * 3 + axis] ?? 0;
  const [left, back] = [at(0, 0, 0), at(0, 0, 2)];
  const [width, length] = [at(cells, cells, 0) - left, at(cells, cells, 2) - back];
  const across = ((x - left) / width) * cells;
  const along = ((z - back) / length) * cells;
  if (!(across >= 0 && across <= cells && along >= 0 && along <= cells)) return null;
  const column = Math.min(Math.floor(across), cells - 1);
  const row = Math.min(Math.floor(along), cells - 1);
  const [s, t] = [across - column, along - row];
  /** A value of the lattice there, and how it grows along x and z (1/m). */
  const read = (value: (row: number, column: number) => number) => {
    const [a, b] = [value(row, column), value(row, column + 1)];
    const [c, d] = [value(row + 1, column), value(row + 1, column + 1)];
    const [near, far] = [a + (b - a) * s, c + (d - c) * s];
    return {
      value: near + (far - near) * t,
      alongX: (((b - a) * (1 - t) + (d - c) * t) * cells) / width,
      alongZ: ((far - near) * cells) / length,
    };
  };
  const attribute = (which: number) =>
    read((r, c) => attributes[(r * (cells + 1) + c) * ATTRIBUTES + which] ?? 0);
  const level = read((r, c) => at(r, c, 1)).value;
  const speed = attribute(CURRENT).value * RIVER_SPEED;
  const { alongX, alongZ } = attribute(ACROSS);
  const steep = Math.hypot(alongX, alongZ);
  if (speed <= 0 || steep === 0) return { level, current: [0, 0] };
  const share = (speed / steep) * Math.sign(alongX || 1);
  return { level, current: [-alongZ * share, alongX * share] };
}

/** The water in whichever of `chunks` reaches `x`, `z`. */
export function waterIn(chunks: Iterable<WaterChunk>, x: number, z: number): Water | null {
  for (const chunk of chunks) {
    const water = waterAt(chunk, x, z);
    if (water) return water;
  }
  return null;
}
