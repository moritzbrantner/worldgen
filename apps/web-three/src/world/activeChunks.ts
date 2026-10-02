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
  const desiredByCoordinate = new Map(
    desired.map((request) => [coordKey(request.coord), request] as const),
  );
  const next = new Map<string, StreamedChunk>();

  for (const [key, chunk] of current) {
    if (desiredByCoordinate.has(coordKey(chunk.snapshot.coord))) {
      next.set(key, chunk);
    }
  }

  for (const request of desired) {
    const key = runtimeChunkKey(request.key);
    const snapshot = cache.get(key);
    if (!snapshot) continue;

    const existing = current.get(key);
    const chunk = sameStreamedChunk(existing, snapshot, request)
      ? existing
      : { snapshot, lod: request.lod, collision: request.collision };

    removeCoordinate(next, request.coord, key);
    next.set(key, chunk);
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
