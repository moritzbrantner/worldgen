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
import { ChunkGenerator, generationWorkers } from "./chunkGenerator";
import { onPlantFit } from "./plantFit";
import { reviewViewParam, type ReviewView } from "./reviewView";
import { centreAboveFeet } from "../player/body";

type WasmModule = typeof import("../generated/worldgen_wasm/worldgen_wasm.js");
type WasmStreamingRuntime = InstanceType<WasmModule["WorldStreamingRuntime"]>;

let modulePromise: Promise<WasmModule> | undefined;
let plannerPromise: Promise<WorldStreamingPlanner> | undefined;
const chunks = new ChunkGenerator(
  // The tests import this without a page.
  generationWorkers(globalThis.location?.search ?? "", navigator.hardwareConcurrency),
  () => new Worker(new URL("./generation.worker.ts", import.meta.url), { type: "module" }),
);
// The forests' kits' fit, once the lane's composition read it (#205).
onPlantFit((fit) => chunks.setPlantFit(fit));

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

/**
 * A review view's pose for a text seed (#168): `[x, y, z, yaw, pitch]`, radians, at eye height or
 * the view's height above the ground.
 */
export async function reviewView(
  seed: string,
  [x, z, yaw, pitch, height]: ReviewView,
): Promise<Float32Array> {
  const module = await loadWasm();
  const radians = Math.PI / 180;
  return module.review_view(seed, x, z, yaw * radians, pitch * radians, height);
}

/**
 * The world keyed `seed` (`seed:<text>` or `spec:<id>`) of `source`, with the body's centre at its
 * spawn: standing on the ground at the origin (`worldgen_core::spawn_point`, #200), or at a text
 * seed's review view (#168).
 */
export async function loadWorld(seed: string, source: WorldSource): Promise<WorldSnapshot> {
  const module = await loadWasm();
  const view = reviewViewParam(window.location.search);
  if (view && source.kind === "text") {
    const [x = 0, y = 0, z = 0] = await reviewView(source.seed, view);
    return { seed, spawn: [x, y, z] };
  }
  const feet =
    source.kind === "text"
      ? module.spawn_point(source.seed)
      : module.spawn_point_from_spec(source.spec);
  return { seed, spawn: centreAboveFeet(feet) };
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
