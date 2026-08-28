import type { ChunkConfig, ChunkCoord, ChunkSnapshot, WorldSnapshot } from "./types";
import { ChunkGenerator } from "./chunkGenerator";

type WasmModule = typeof import("../generated/worldgen_wasm/worldgen_wasm.js");

let modulePromise: Promise<WasmModule> | undefined;
const chunks = new ChunkGenerator();

async function loadWasm(): Promise<WasmModule> {
  modulePromise ??= import("../generated/worldgen_wasm/worldgen_wasm.js").then(async (module) => {
    await module.default();
    return module;
  });

  return modulePromise;
}

export async function loadWorld(seed: string): Promise<WorldSnapshot> {
  return { seed, spawn: [0, 24, 0] };
}

export async function loadChunk(
  seed: string,
  coordinate: ChunkCoord,
  config: ChunkConfig,
  priority: number,
  generation: number,
): Promise<import("./chunkGenerator").ChunkGenerationResult> {
  return chunks.generate(seed, coordinate, config, priority, generation);
}

export function getChunkQueueDepth() {
  return chunks.queueDepth;
}

export function cancelStaleChunkRequests(generation: number) {
  chunks.reset(generation);
}
