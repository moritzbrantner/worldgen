import type { ChunkSnapshot } from "./types";

/**
 * Grass Lab's meadow (#78): a renderer-owned visual expansion of a chunk
 * snapshot into grass blades. Generation stays in `worldgen-core`; this only
 * reads the snapshot's drawn surface and its ecological fields (biome,
 * moisture, water depth, normal) to decide where blades stand.
 *
 * Each candidate is a tuft of {@link BLADES_PER_TUFT} blades; densities count
 * blades.
 *
 * Not drawn since render-engine took over the browser's drawing (#123): its
 * three.js node-material shader has no render-engine counterpart yet. The
 * placement stays, renderer-independent and tested, for the port.
 *
 * - **Stable identities.** Tufts sit on a world-space grid of
 *   `CELLS_PER_METRE²` candidate cells. Each cell has one hashed position,
 *   rank, yaw and size from its global integer index, so a blade is the same
 *   whatever chunk LOD, build order or density setting produced it, and every
 *   cell belongs to exactly one chunk.
 * - **Nested density.** A candidate with rank `r` exists at density `D` (blades
 *   per m²) where `r < D / MAX_DENSITY × coverage`. Lower densities are
 *   subsets of higher ones, and so are the thinner distance bands
 *   ({@link visibleFraction}): a blade's local rank `u = r / (D / MAX × coverage)`
 *   decides at which distance it dissolves.
 * - **Terrain-following.** A blade's root is the drawn mesh's height at its
 *   position: the snapshot's lattice split along the same `b`–`c` diagonal
 *   as its indices.
 */

/** Candidate cells per metre along each axis: up to 16 tufts per m². */
export const CELLS_PER_METRE = 4;
/** Blades in one tuft, the drawn instance. */
export const BLADES_PER_TUFT = 4;
/** Blades per m² when every candidate cell holds a tuft. */
export const MAX_DENSITY = CELLS_PER_METRE * CELLS_PER_METRE * BLADES_PER_TUFT;

/** Floats per blade in {@link MeadowChunk.blades}. */
export const BLADE_STRIDE = 9;

/**
 * The part of a chunk snapshot the meadow reads: its drawn surface and
 * ecological fields. The main thread copies only these to the meadow worker.
 */
export type MeadowSource = Pick<
  ChunkSnapshot,
  "coord" | "config" | "positions" | "normals" | "colors" | "biomes" | "moistures" | "waterDepths"
>;

/** {@link MeadowSource} of a snapshot, without the fields the meadow does not read. */
export function meadowSource(snapshot: ChunkSnapshot): MeadowSource {
  const { coord, config, positions, normals, colors, biomes, moistures, waterDepths } = snapshot;
  return { coord, config, positions, normals, colors, biomes, moistures, waterDepths };
}

/**
 * One chunk's blades, sorted by local rank `u` ascending, so the first `n`
 * are the blades of any distance band that keeps a fraction `≥ u[n-1]`.
 * Per blade: x, y, z, u, yaw, size and the terrain colour under it (r, g, b).
 */
export type MeadowChunk = {
  key: string;
  blades: Float32Array;
  count: number;
  /** World-space rectangle of the chunk: [minX, minZ, maxX, maxZ]. */
  bounds: [number, number, number, number];
  /** Lowest and highest blade root (m); `[0, 0]` without blades. */
  heights: [number, number];
  /** Candidates tested and the build time, for diagnostics. */
  candidates: number;
  buildMs: number;
};

export type MeadowBand = {
  /** Full density out to here (m). */
  near: number;
  /** Mid density out to here (m), then far density out to `coverage`. */
  mid: number;
  coverage: number;
  /** Width of each smooth transition (m). */
  transition: number;
};

/** Fractions of the blades kept in the mid and far fields. */
export const MID_FRACTION = 0.45;
export const FAR_FRACTION = 0.18;

/** The near, mid and far fields of a coverage distance. */
export function meadowBands(coverage: number, transition: number): MeadowBand {
  return { near: coverage * 0.35, mid: coverage * 0.7, coverage, transition };
}

function smoothstep(edge0: number, edge1: number, value: number): number {
  const t = Math.min(1, Math.max(0, (value - edge0) / (edge1 - edge0)));
  return t * t * (3 - 2 * t);
}

/**
 * Share of a chunk's blades visible at `distance` from the anchor: 1 in the
 * near field, {@link MID_FRACTION} in the mid field, {@link FAR_FRACTION} in
 * the far field, 0 beyond coverage, with smooth transitions centred on each
 * edge. Non-increasing in distance, so the bands nest.
 */
export function visibleFraction(distance: number, band: MeadowBand): number {
  const half = band.transition * 0.5;
  const step = (edge: number) => smoothstep(edge - half, edge + half, distance);
  const toMid = 1 - (1 - MID_FRACTION) * step(band.near);
  const toFar = (MID_FRACTION - FAR_FRACTION) * step(band.mid);
  const toNone = FAR_FRACTION * step(band.coverage);
  return Math.max(0, toMid - toFar - toNone);
}

/** A 32-bit integer hash of a cell and a stream, as a fraction in [0, 1). */
export function cellHash(ix: number, iz: number, stream: number): number {
  let h =
    Math.imul(ix | 0, 0x8da6b343) ^ Math.imul(iz | 0, 0xd8163841) ^ Math.imul(stream, 0xcb1ab31f);
  h = Math.imul(h ^ (h >>> 16), 0x7feb352d);
  h = Math.imul(h ^ (h >>> 15), 0x846ca68b);
  h ^= h >>> 16;
  return (h >>> 0) / 4294967296;
}

/** Grass coverage of a biome (`worldgen_core::Biome` order). */
const BIOME_COVERAGE = [
  1.0, // plains
  0.55, // forest floor
  0.3, // drylands
  0.12, // alpine
  0.45, // tundra
];

/** Ecological coverage in [0, 1] at one lattice vertex of a snapshot. */
function vertexCoverage(snapshot: MeadowSource, vertex: number): number {
  if ((snapshot.waterDepths[vertex] ?? 0) > 0) return 0;
  const biome = BIOME_COVERAGE[snapshot.biomes[vertex] ?? 0] ?? 0;
  const moisture =
    0.55 + 0.45 * Math.min(1, Math.max(0, ((snapshot.moistures[vertex] ?? 0) + 0.6) / 1.2));
  // The normal's y is cos(slope): grass thins on slopes steeper than ~35°.
  const upright = snapshot.normals[vertex * 3 + 1] ?? 1;
  const slope = smoothstep(0.72, 0.86, upright);
  return biome * moisture * slope;
}

/**
 * Bilinear coverage and the drawn surface height at a point inside lattice
 * cell `(column, row)` with fractions `(u, v)`, plus the terrain colour.
 */
function sampleCell(
  snapshot: MeadowSource,
  column: number,
  row: number,
  u: number,
  v: number,
): { height: number; coverage: number; tint: [number, number, number] } {
  const side = snapshot.config.resolution + 1;
  const a = row * side + column;
  const b = a + 1;
  const c = a + side;
  const d = c + 1;
  const y = (index: number) => snapshot.positions[index * 3 + 1] ?? 0;
  // The chunk's triangles [a, c, b] and [b, c, d]: split along b–c.
  const height =
    u + v <= 1
      ? y(a) + (y(b) - y(a)) * u + (y(c) - y(a)) * v
      : y(d) + (y(c) - y(d)) * (1 - u) + (y(b) - y(d)) * (1 - v);
  const weights = [(1 - u) * (1 - v), u * (1 - v), (1 - u) * v, u * v];
  const corners = [a, b, c, d];
  let coverage = 0;
  const tint: [number, number, number] = [0, 0, 0];
  for (let corner = 0; corner < 4; corner += 1) {
    const vertex = corners[corner] ?? 0;
    const weight = weights[corner] ?? 0;
    coverage += vertexCoverage(snapshot, vertex) * weight;
    for (let channel = 0; channel < 3; channel += 1) {
      tint[channel] = (tint[channel] ?? 0) + (snapshot.colors[vertex * 3 + channel] ?? 0) * weight;
    }
  }
  return { height, coverage, tint };
}

/** Candidate cells along one chunk side. */
export function cellsPerChunkSide(size: number): number {
  return Math.round(size * CELLS_PER_METRE);
}

/**
 * Expands one chunk snapshot into the blades of `density` blades per m²
 * (clamped to {@link MAX_DENSITY}). Deterministic for a snapshot and density.
 */
export function buildMeadowChunk(
  snapshot: MeadowSource,
  density: number,
  key: string,
): MeadowChunk {
  const startedAt = performance.now();
  const { size, resolution } = snapshot.config;
  const keep = Math.min(1, Math.max(0, density / MAX_DENSITY));
  const cells = cellsPerChunkSide(size);
  const cellSize = size / cells;
  const step = size / resolution;
  const originX = snapshot.coord.x * size - size * 0.5;
  const originZ = snapshot.coord.z * size - size * 0.5;
  const baseX = snapshot.coord.x * cells;
  const baseZ = snapshot.coord.z * cells;

  const kept: number[] = [];
  for (let row = 0; row < cells; row += 1) {
    for (let column = 0; column < cells; column += 1) {
      const ix = baseX + column;
      const iz = baseZ + row;
      const rank = cellHash(ix, iz, 1);
      if (rank >= keep) continue;
      const localX = (column + cellHash(ix, iz, 2)) * cellSize;
      const localZ = (row + cellHash(ix, iz, 3)) * cellSize;
      const latticeColumn = Math.min(resolution - 1, Math.floor(localX / step));
      const latticeRow = Math.min(resolution - 1, Math.floor(localZ / step));
      const sample = sampleCell(
        snapshot,
        latticeColumn,
        latticeRow,
        localX / step - latticeColumn,
        localZ / step - latticeRow,
      );
      const limit = keep * sample.coverage;
      if (rank >= limit) continue;
      const [r, g, b] = sample.tint;
      kept.push(
        originX + localX,
        sample.height,
        originZ + localZ,
        rank / limit,
        cellHash(ix, iz, 4) * Math.PI * 2,
        0.7 + cellHash(ix, iz, 5) * 0.6,
        r,
        g,
        b,
      );
    }
  }

  // Sort by local rank so a prefix is any distance band's blades.
  const count = kept.length / BLADE_STRIDE;
  const order = Array.from({ length: count }, (_, index) => index).sort(
    (left, right) => (kept[left * BLADE_STRIDE + 3] ?? 0) - (kept[right * BLADE_STRIDE + 3] ?? 0),
  );
  const blades = new Float32Array(kept.length);
  order.forEach((source, target) => {
    for (let field = 0; field < BLADE_STRIDE; field += 1) {
      blades[target * BLADE_STRIDE + field] = kept[source * BLADE_STRIDE + field] ?? 0;
    }
  });
  let low = count > 0 ? Infinity : 0;
  let high = count > 0 ? -Infinity : 0;
  for (let index = 0; index < count; index += 1) {
    const y = blades[index * BLADE_STRIDE + 1] ?? 0;
    low = Math.min(low, y);
    high = Math.max(high, y);
  }
  return {
    key,
    blades,
    count,
    bounds: [originX, originZ, originX + size, originZ + size],
    heights: [low, high],
    candidates: cells * cells,
    buildMs: performance.now() - startedAt,
  };
}

/** Nearest distance in the ground plane from `(x, z)` to a chunk's rectangle. */
export function distanceToBounds(
  [minX, minZ, maxX, maxZ]: MeadowChunk["bounds"],
  x: number,
  z: number,
): number {
  const dx = Math.max(minX - x, 0, x - maxX);
  const dz = Math.max(minZ - z, 0, z - maxZ);
  return Math.hypot(dx, dz);
}

/**
 * How many of a chunk's rank-sorted blades can be visible from an anchor at
 * `(x, z)`: those whose local rank is below the visible fraction at the
 * chunk's nearest point. The shader dissolves the rest of each band.
 */
export function drawnBlades(chunk: MeadowChunk, band: MeadowBand, x: number, z: number): number {
  const fraction = visibleFraction(distanceToBounds(chunk.bounds, x, z), band);
  if (fraction <= 0) return 0;
  let low = 0;
  let high = chunk.count;
  while (low < high) {
    const middle = (low + high) >> 1;
    if ((chunk.blades[middle * BLADE_STRIDE + 3] ?? 0) < fraction) low = middle + 1;
    else high = middle;
  }
  return low;
}
