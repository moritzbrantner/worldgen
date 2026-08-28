import type { ChunkConfig, ChunkCoord, ChunkSnapshot, WorldSnapshot } from "./types";

type WasmModule = typeof import("../generated/worldgen_wasm/worldgen_wasm.js");

let modulePromise: Promise<WasmModule> | undefined;

async function loadWasm(): Promise<WasmModule> {
  modulePromise ??= import("../generated/worldgen_wasm/worldgen_wasm.js").then(async (module) => {
    await module.default();
    return module;
  });

  return modulePromise;
}

export async function loadWorld(seed: string): Promise<WorldSnapshot> {
  const wasm = await loadWasm();
  return wasm.generate_world(seed) as WorldSnapshot;
}

export async function loadChunk(
  seed: string,
  coordinate: ChunkCoord,
  config: ChunkConfig,
): Promise<ChunkSnapshot> {
  const wasm = await loadWasm();
  return wasm.generate_chunk(seed, coordinate, config) as ChunkSnapshot;
}
