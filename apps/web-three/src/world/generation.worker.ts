import init, {
  generate_chunk,
  SeededChunkGenerator,
} from "../generated/worldgen_wasm/worldgen_wasm.js";
import type { ChunkConfig, ChunkCoord, WorldInstance, WorldSource } from "./types";

type GenerateRequest = {
  type: "generate";
  id: number;
  key: string;
  revision: number;
  priority: number;
  source: WorldSource;
  coordinate: ChunkCoord;
  config: ChunkConfig;
};

type ResetRequest = { type: "reset"; revision: number };
type CancelRequest = { type: "cancel"; revision: number; keys: string[] };
type ReprioritizeRequest = {
  type: "reprioritize";
  revision: number;
  updates: Array<{ key: string; priority: number }>;
};
type Request = GenerateRequest | ResetRequest | CancelRequest | ReprioritizeRequest;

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
let minimumRevision = 0;
let processing = false;
const wasmReady = init();

// One resolved seed tree, kept while consecutive requests share its spec.
let seeded: { spec: string; generator: SeededChunkGenerator } | undefined;

function generate(source: WorldSource, coordinate: ChunkCoord, config: ChunkConfig): unknown {
  if (source.kind === "text") return generate_chunk(source.seed, coordinate, config);
  if (seeded?.spec !== source.spec) {
    seeded?.generator.free();
    seeded = { spec: source.spec, generator: new SeededChunkGenerator(source.spec) };
  }
  return seeded.generator.generate_chunk(coordinate, config);
}

function send(message: unknown, transfer: Transferable[] = []) {
  (
    globalThis as unknown as { postMessage: (value: unknown, items: Transferable[]) => void }
  ).postMessage(message, transfer);
}

function processNext() {
  if (processing) return;
  const next = requests
    .filter((request) => request.revision >= minimumRevision)
    .sort(
      (left, right) =>
        left.priority - right.priority || left.key.localeCompare(right.key) || left.id - right.id,
    )[0];
  if (!next) return;

  requests.splice(requests.indexOf(next), 1);
  processing = true;
  void wasmReady
    .then(() => {
      if (next.revision < minimumRevision) return;
      const startedAt = performance.now();
      const chunk = generate(next.source, next.coordinate, next.config) as RawChunkSnapshot;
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
          revision: next.revision,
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
        revision: next.revision,
        message: String(reason),
      });
    })
    .finally(() => {
      processing = false;
      processNext();
    });
}

self.onmessage = ({ data }: MessageEvent<Request>) => {
  if (data.type === "reset") {
    minimumRevision = Math.max(minimumRevision, data.revision);
    for (let index = requests.length - 1; index >= 0; index -= 1) {
      const request = requests[index];
      if (request && request.revision < minimumRevision) {
        requests.splice(index, 1);
      }
    }
    return;
  }

  if (data.type === "cancel") {
    const keys = new Set(data.keys);
    for (let index = requests.length - 1; index >= 0; index -= 1) {
      const request = requests[index];
      if (request && request.revision === data.revision && keys.has(request.key)) {
        requests.splice(index, 1);
      }
    }
    return;
  }

  if (data.type === "reprioritize") {
    const priorities = new Map(data.updates.map((update) => [update.key, update.priority]));
    for (const request of requests) {
      if (request.revision !== data.revision) continue;
      const priority = priorities.get(request.key);
      if (priority !== undefined) request.priority = priority;
    }
    return;
  }

  if (data.revision < minimumRevision) {
    send({
      type: "error",
      id: data.id,
      revision: data.revision,
      message: "Chunk request belongs to an older world revision",
    });
    return;
  }

  requests.push(data);
  processNext();
};
