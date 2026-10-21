import type { ChunkSnapshot, RuntimeChunkKey, RuntimePlannedChunk } from "./types";

export type StreamedChunk = {
  snapshot: ChunkSnapshot;
  lod: number;
  collision: boolean;
};

function coordKey({ x, z }: { x: number; z: number }) {
  return `${x}:${z}`;
}

export function runtimeChunkKey({ x, z, resolution }: RuntimeChunkKey) {
  return `${x}:${z}:${resolution}`;
}

function sameStreamedChunk(
  chunk: StreamedChunk | undefined,
  snapshot: ChunkSnapshot,
  request: RuntimePlannedChunk,
): chunk is StreamedChunk {
  return (
    chunk?.snapshot === snapshot &&
    chunk.lod === request.lod &&
    chunk.collision === request.collision
  );
}

function sameActiveChunks(
  left: ReadonlyMap<string, StreamedChunk>,
  right: ReadonlyMap<string, StreamedChunk>,
) {
  if (left.size !== right.size) return false;
  for (const [key, chunk] of left) {
    if (right.get(key) !== chunk) return false;
  }
  return true;
}

function removeCoordinate(
  chunks: Map<string, StreamedChunk>,
  coordinate: { x: number; z: number },
  exceptKey?: string,
) {
  const target = coordKey(coordinate);
  for (const [key, chunk] of chunks) {
    if (key !== exceptKey && coordKey(chunk.snapshot.coord) === target) {
      chunks.delete(key);
    }
  }
}

export function reconcileActiveChunks(
  current: ReadonlyMap<string, StreamedChunk>,
  desired: readonly RuntimePlannedChunk[],
  cache: ReadonlyMap<string, ChunkSnapshot>,
): ReadonlyMap<string, StreamedChunk> {
  const next = new Map<string, StreamedChunk>();

  // The runtime names which cached LOD stands in for a pending one; the
  // fallback takes the requested chunk's collision role until promotion.
  for (const request of desired) {
    const requestedKey = runtimeChunkKey(request.key);
    const shownKey = cache.has(requestedKey)
      ? requestedKey
      : request.fallback
        ? runtimeChunkKey(request.fallback)
        : undefined;
    const snapshot = shownKey === undefined ? undefined : cache.get(shownKey);
    if (shownKey === undefined || !snapshot) continue;

    const existing = current.get(shownKey);
    next.set(
      shownKey,
      sameStreamedChunk(existing, snapshot, request)
        ? existing
        : { snapshot, lod: request.lod, collision: request.collision },
    );
  }

  return sameActiveChunks(current, next) ? current : next;
}

export function integrateCompletedChunk(
  current: ReadonlyMap<string, StreamedChunk>,
  request: RuntimePlannedChunk,
  snapshot: ChunkSnapshot,
): ReadonlyMap<string, StreamedChunk> {
  const key = runtimeChunkKey(request.key);
  const existing = current.get(key);
  const nextChunk = sameStreamedChunk(existing, snapshot, request)
    ? existing
    : { snapshot, lod: request.lod, collision: request.collision };

  const next = new Map(current);
  removeCoordinate(next, request.coord, key);
  next.set(key, nextChunk);

  return sameActiveChunks(current, next) ? current : next;
}

export function activeChunkList(chunks: ReadonlyMap<string, StreamedChunk>) {
  return [...chunks.entries()]
    .toSorted(([left], [right]) => left.localeCompare(right))
    .map(([, chunk]) => chunk);
}

/**
 * The highest terrain vertex among the chunk's vertices nearest `(x, z)`, or
 * `undefined` when the point lies outside the chunk. Used to stand the player
 * on a surface that was regenerated under it.
 */
export function groundHeightAt(snapshot: ChunkSnapshot, x: number, z: number): number | undefined {
  const { size } = snapshot.config;
  const centerX = snapshot.coord.x * size;
  const centerZ = snapshot.coord.z * size;
  if (Math.abs(x - centerX) > size / 2 || Math.abs(z - centerZ) > size / 2) return undefined;
  const reach = (size / snapshot.config.resolution) * 1.5;
  let ground: number | undefined;
  const positions = snapshot.positions;
  for (let index = 0; index + 2 < positions.length; index += 3) {
    const dx = (positions[index] ?? 0) - x;
    const dz = (positions[index + 2] ?? 0) - z;
    if (Math.abs(dx) <= reach && Math.abs(dz) <= reach) {
      ground = Math.max(ground ?? -Infinity, positions[index + 1] ?? -Infinity);
    }
  }
  return ground;
}
