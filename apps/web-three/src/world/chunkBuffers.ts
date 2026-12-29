import type { ChunkSnapshot } from "./types";

/**
 * The buffers a worker transfers with a chunk (#29). `worldgen-wasm` copies
 * each per-vertex and index buffer once out of WASM memory into its own
 * JS-owned typed array, so the worker sends them as they are: no JS array of
 * numbers, no second typed-array copy.
 */
export function chunkBuffers(chunk: ChunkSnapshot): ArrayBuffer[] {
  const buffers = new Set<ArrayBuffer>();
  for (const array of [
    chunk.positions,
    chunk.normals,
    chunk.colors,
    chunk.indices,
    chunk.biomes,
    chunk.temperatures,
    chunk.moistures,
    chunk.continentalness,
    chunk.waterPositions,
    chunk.waterIndices,
    chunk.waterDepths,
    chunk.waterAttributes,
    chunk.wetness,
    chunk.cavePositions,
    chunk.caveIndices,
  ]) {
    buffers.add(array.buffer as ArrayBuffer);
  }
  if (chunk.houseCorners) buffers.add(chunk.houseCorners.buffer as ArrayBuffer);
  if (chunk.houseSolids) buffers.add(chunk.houseSolids.buffer as ArrayBuffer);
  if (chunk.meadow) buffers.add(chunk.meadow.buffer as ArrayBuffer);
  if (chunk.rockPlacements) buffers.add(chunk.rockPlacements.buffer as ArrayBuffer);
  if (chunk.grassCover) buffers.add(chunk.grassCover.buffer as ArrayBuffer);
  if (chunk.plants) buffers.add(chunk.plants.buffer as ArrayBuffer);
  if (chunk.canopy) buffers.add(chunk.canopy.buffer as ArrayBuffer);
  if (chunk.ground) buffers.add(chunk.ground.buffer as ArrayBuffer);
  if (chunk.tended) buffers.add(chunk.tended.buffer as ArrayBuffer);
  if (chunk.flowers) buffers.add(chunk.flowers.buffer as ArrayBuffer);
  if (chunk.bare) buffers.add(chunk.bare.buffer as ArrayBuffer);
  if (chunk.ways) buffers.add(chunk.ways.buffer as ArrayBuffer);
  if (chunk.wayIndices) buffers.add(chunk.wayIndices.buffer as ArrayBuffer);
  if (chunk.normalMap) buffers.add(chunk.normalMap.buffer as ArrayBuffer);
  if (chunk.normalMapFrame) buffers.add(chunk.normalMapFrame.buffer as ArrayBuffer);
  return [...buffers];
}
