import init, { generate_chunk } from "../generated/worldgen_wasm/worldgen_wasm.js";
import type { ChunkConfig, ChunkCoord, WorldInstance } from "./types";

type GenerateRequest = {
  type: "generate";
  id: number;
  generation: number;
  priority: number;
  seed: string;
  coordinate: ChunkCoord;
  config: ChunkConfig;
};

type CancelRequest = { type: "cancel"; generation: number };
type Request = GenerateRequest | CancelRequest;

type RawChunkSnapshot = {
  coord: ChunkCoord;
  config: ChunkConfig;
  positions: number[];
  normals: number[];
  colors: number[];
  indices: number[];
  biomes: number[];
  temperatures: number[];
  moistures: number[];
  continentalness: number[];
  shrubs: WorldInstance[];
  waterPositions: number[];
  waterIndices: number[];
  waterDepths: number[];
  cavePositions: number[];
  caveIndices: number[];
  trees: WorldInstance[];
  rocks: WorldInstance[];
};

const requests: GenerateRequest[] = [];
let minimumGeneration = 0;
let processing = false;
const wasmReady = init();

function send(message: unknown, transfer: Transferable[] = []) {
  (
    globalThis as unknown as { postMessage: (value: unknown, items: Transferable[]) => void }
  ).postMessage(message, transfer);
}

function processNext() {
  if (processing) return;
  const next = requests
    .filter((request) => request.generation >= minimumGeneration)
    .sort((left, right) => left.priority - right.priority)[0];
  if (!next) return;

  requests.splice(requests.indexOf(next), 1);
  processing = true;
  void wasmReady
    .then(() => {
      if (next.generation < minimumGeneration) return;
      const startedAt = performance.now();
      const chunk = generate_chunk(next.seed, next.coordinate, next.config) as RawChunkSnapshot;
      const positions = new Float32Array(chunk.positions);
      const normals = new Float32Array(chunk.normals);
      const colors = new Float32Array(chunk.colors);
      const indices = new Uint32Array(chunk.indices);
      const biomes = new Uint8Array(chunk.biomes);
      const temperatures = new Float32Array(chunk.temperatures);
      const moistures = new Float32Array(chunk.moistures);
      const continentalness = new Float32Array(chunk.continentalness);
      const waterPositions = new Float32Array(chunk.waterPositions);
      const waterIndices = new Uint32Array(chunk.waterIndices);
      const waterDepths = new Float32Array(chunk.waterDepths);
      const cavePositions = new Float32Array(chunk.cavePositions);
      const caveIndices = new Uint32Array(chunk.caveIndices);
      send(
        {
          type: "chunk",
          id: next.id,
          generation: next.generation,
          generationMs: performance.now() - startedAt,
          chunk: {
            ...chunk,
            positions,
            normals,
            colors,
            indices,
            biomes,
            temperatures,
            moistures,
            continentalness,
            waterPositions,
            waterIndices,
            waterDepths,
            cavePositions,
            caveIndices,
          },
        },
        [
          positions.buffer,
          normals.buffer,
          colors.buffer,
          indices.buffer,
          biomes.buffer,
          temperatures.buffer,
          moistures.buffer,
          continentalness.buffer,
          waterPositions.buffer,
          waterIndices.buffer,
          waterDepths.buffer,
          cavePositions.buffer,
          caveIndices.buffer,
        ],
      );
    })
    .catch((reason: unknown) => {
      send({
        type: "error",
        id: next.id,
        generation: next.generation,
        message: String(reason),
      });
    })
    .finally(() => {
      processing = false;
      processNext();
    });
}

self.onmessage = ({ data }: MessageEvent<Request>) => {
  if (data.type === "cancel") {
    minimumGeneration = Math.max(minimumGeneration, data.generation);
    for (let index = requests.length - 1; index >= 0; index -= 1) {
      const request = requests[index];
      if (request && request.generation < minimumGeneration) requests.splice(index, 1);
    }
    return;
  }
  requests.push(data);
  processNext();
};
