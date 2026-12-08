import { describe, expect, test } from "bun:test";
import {
  activeChunkList,
  groundHeightAt,
  integrateCompletedChunk,
  reconcileActiveChunks,
  runtimeChunkKey,
  type StreamedChunk,
} from "../src/world/activeChunks";
import type { ChunkSnapshot, RuntimePlannedChunk } from "../src/world/types";

function snapshot(x: number, z: number, resolution: number): ChunkSnapshot {
  return {
    coord: { x, z },
    config: { size: 64, resolution },
    positions: new Float32Array(),
    normals: new Float32Array(),
    colors: new Float32Array(),
    indices: new Uint32Array(),
    biomes: new Uint8Array(),
    temperatures: new Float32Array(),
    moistures: new Float32Array(),
    continentalness: new Float32Array(),
    waterPositions: new Float32Array(),
    waterIndices: new Uint32Array(),
    waterDepths: new Float32Array(),
    waterAttributes: new Float32Array(),
    wetness: new Float32Array(),
    cavePositions: new Float32Array(),
    caveIndices: new Uint32Array(),
    trees: [],
    shrubs: [],
    rocks: [],
    buildings: [],
  };
}

function request(
  x: number,
  z: number,
  resolution: number,
  lod = 0,
  collision = false,
  fallbackResolution?: number,
): RuntimePlannedChunk {
  return {
    key: { x, z, resolution },
    coord: { x, z },
    config: { size: 64, resolution },
    lod,
    collision,
    distance: 0,
    priority: 0,
    fallback:
      fallbackResolution === undefined ? undefined : { x, z, resolution: fallbackResolution },
  };
}

function streamed(requested: RuntimePlannedChunk, chunk: ChunkSnapshot): StreamedChunk {
  return {
    snapshot: chunk,
    lod: requested.lod,
    collision: requested.collision,
  };
}

describe("incremental streamed chunk integration", () => {
  test("publishes one completed chunk without waiting for unrelated desired chunks", () => {
    const firstRequest = request(0, 0, 32, 0, true);
    const secondRequest = request(1, 0, 32, 0, true);
    const firstSnapshot = snapshot(0, 0, 32);
    const secondSnapshot = snapshot(1, 0, 32);
    const current = new Map([
      [runtimeChunkKey(firstRequest.key), streamed(firstRequest, firstSnapshot)],
    ]);

    const next = integrateCompletedChunk(current, secondRequest, secondSnapshot);

    expect(next.size).toBe(2);
    expect(activeChunkList(next).map((chunk) => chunk.snapshot)).toContain(secondSnapshot);
    expect(next.get(runtimeChunkKey(firstRequest.key))).toBe(
      current.get(runtimeChunkKey(firstRequest.key)),
    );
  });

  test("retains overlapping active chunks while a new edge chunk is still missing", () => {
    const leavingRequest = request(-3, 0, 8, 2);
    const retainedRequest = request(0, 0, 32, 0, true);
    const enteringRequest = request(4, 0, 8, 2);
    const leaving = snapshot(-3, 0, 8);
    const retained = snapshot(0, 0, 32);
    const retainedStream = streamed(retainedRequest, retained);
    const current = new Map<string, StreamedChunk>([
      [runtimeChunkKey(leavingRequest.key), streamed(leavingRequest, leaving)],
      [runtimeChunkKey(retainedRequest.key), retainedStream],
    ]);
    const cache = new Map([[runtimeChunkKey(retainedRequest.key), retained]]);

    const next = reconcileActiveChunks(current, [retainedRequest, enteringRequest], cache);

    expect(next.size).toBe(1);
    expect(next.get(runtimeChunkKey(retainedRequest.key))).toBe(retainedStream);
  });

  test("shows the runtime fallback LOD until its desired replacement is available", () => {
    const fallbackRequest = request(2, 0, 8, 2);
    const desiredRequest = request(2, 0, 16, 1, false, 8);
    const fallbackKey = runtimeChunkKey(fallbackRequest.key);
    const fallbackSnapshot = snapshot(2, 0, 8);
    const current = new Map<string, StreamedChunk>([
      [fallbackKey, streamed(fallbackRequest, fallbackSnapshot)],
    ]);
    const cache = new Map([[fallbackKey, fallbackSnapshot]]);

    const waiting = reconcileActiveChunks(current, [desiredRequest], cache);

    expect([...waiting.keys()]).toEqual([fallbackKey]);
    expect(waiting.get(fallbackKey)?.snapshot).toBe(fallbackSnapshot);

    const desiredSnapshot = snapshot(2, 0, 16);
    const promoted = integrateCompletedChunk(waiting, desiredRequest, desiredSnapshot);

    expect(promoted.size).toBe(1);
    expect(promoted.has(fallbackKey)).toBe(false);
    expect(promoted.get(runtimeChunkKey(desiredRequest.key))?.snapshot).toBe(desiredSnapshot);
  });

  test("shows a cached fallback for a chunk that was not active yet", () => {
    const desiredRequest = request(1, 0, 32, 0, true, 16);
    const fallbackKey = runtimeChunkKey({ x: 1, z: 0, resolution: 16 });
    const fallbackSnapshot = snapshot(1, 0, 16);

    const next = reconcileActiveChunks(
      new Map(),
      [desiredRequest],
      new Map([[fallbackKey, fallbackSnapshot]]),
    );

    expect(next.get(fallbackKey)).toEqual({
      snapshot: fallbackSnapshot,
      lod: 0,
      collision: true,
    });
  });
});

describe("regenerated ground", () => {
  test("the ground under a point is the highest nearby vertex of its chunk", () => {
    // Chunk (1, 0): x 32..96, z -32..32, a 2×2 grid of 32-unit cells.
    const chunk = snapshot(1, 0, 2);
    const heights = [1, 2, 3, 4, 9, 6, 7, 8, 5];
    chunk.positions = new Float32Array(
      heights.flatMap((height, index) => [
        32 + (index % 3) * 32,
        height,
        -32 + Math.floor(index / 3) * 32,
      ]),
    );
    expect(groundHeightAt(chunk, 64, 0)).toBe(9);
    expect(groundHeightAt(chunk, 33, -31)).toBe(9);
    expect(groundHeightAt(chunk, 0, 0)).toBeUndefined();
  });
});
