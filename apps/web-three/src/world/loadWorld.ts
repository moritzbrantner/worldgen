import type {
  RuntimeChunkKey,
  RuntimeCompletion,
  RuntimePlan,
  RuntimePlannedChunk,
  RuntimePriorityUpdate,
  RuntimeReset,
  WorldBounds,
  WorldSnapshot,
  WorldSource,
} from "./types";
import { ChunkGenerator } from "./chunkGenerator";

type WasmModule = typeof import("../generated/worldgen_wasm/worldgen_wasm.js");
type WasmStreamingRuntime = InstanceType<WasmModule["WorldStreamingRuntime"]>;

let modulePromise: Promise<WasmModule> | undefined;
let plannerPromise: Promise<WorldStreamingPlanner> | undefined;
const chunks = new ChunkGenerator();

export async function loadWasm(): Promise<WasmModule> {
  modulePromise ??= import("../generated/worldgen_wasm/worldgen_wasm.js").then(async (module) => {
    await module.default();
    return module;
  });

  return modulePromise;
}

export class WorldStreamingPlanner {
  constructor(private readonly runtime: WasmStreamingRuntime) {}

  resetWorld(): RuntimeReset {
    return this.runtime.reset_world() as RuntimeReset;
  }

  planView(position: [number, number, number]): RuntimePlan {
    return this.runtime.plan_view(position[0], position[2]) as RuntimePlan;
  }

  completeChunk(key: RuntimeChunkKey, revision: number): RuntimeCompletion {
    return this.runtime.complete_chunk(key.x, key.z, key.resolution, revision) as RuntimeCompletion;
  }

  /** Scoped regeneration: drops cached chunks touching `areas`, under a new revision. */
  invalidate(areas: WorldBounds[]): RuntimeReset {
    return this.runtime.invalidate(areas) as RuntimeReset;
  }

  failChunk(key: RuntimeChunkKey, revision: number): boolean {
    return this.runtime.fail_chunk(key.x, key.z, key.resolution, revision);
  }
}

export async function getWorldStreamingPlanner(): Promise<WorldStreamingPlanner> {
  plannerPromise ??= loadWasm().then(
    (module) => new WorldStreamingPlanner(new module.WorldStreamingRuntime()),
  );
  return plannerPromise;
}

export async function loadWorld(seed: string): Promise<WorldSnapshot> {
  return { seed, spawn: [0, 24, 0] };
}

export async function loadChunk(
  source: WorldSource,
  request: RuntimePlannedChunk,
  revision: number,
): Promise<import("./chunkGenerator").ChunkGenerationResult> {
  return chunks.generate(source, request, revision);
}

/** The far terrain (#150) beyond the `shown` chunks; `null` when a newer request replaced it. */
export function loadFarTerrain(
  source: WorldSource,
  center: { x: number; z: number },
  shown: Int32Array,
  fresh: boolean,
): Promise<import("./chunkGenerator").FarTerrainResult | null> {
  return chunks.buildFar(source, center, shown, fresh);
}

/** Whether the far terrain is drawn (#150): on unless `?far=off`, which draws the ring alone. */
export function farTerrainEnabled(search: string): boolean {
  return new URLSearchParams(search).get("far") !== "off";
}

export function getChunkQueueDepth() {
  return chunks.queueDepth;
}

export function reprioritizeChunkRequests(updates: RuntimePriorityUpdate[], revision: number) {
  chunks.reprioritize(updates, revision);
}

export function cancelChunkRequests(keys: RuntimeChunkKey[], revision: number) {
  chunks.cancel(keys, revision);
}

export function resetChunkRequests(revision: number) {
  chunks.resetWorld(revision);
}

/** The river route's poses for a text seed (#123): `[x, y, z, yaw, pitch]` per frame at 60 fps. */
export async function riverRoute(seed: string): Promise<Float32Array> {
  const module = await loadWasm();
  return module.river_route(seed);
}

/** The scene acceptance views' poses for a text seed (#129): `[x, y, z, yaw, pitch]` per view. */
export async function acceptanceViews(seed: string): Promise<Float32Array> {
  const module = await loadWasm();
  return module.acceptance_views(seed);
}
