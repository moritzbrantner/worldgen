import type { Capabilities } from "@moritzbrantner/three-lighting/quality";
import type { FarTerrainPart } from "../world/types";

/**
 * What both lanes hand the wasm composition (`apps/web-render`: `WorldRenderer` on WebGPU,
 * `MirroredWorld` on WebGL 2), and the WebGL 2 lane's calls to its composition worker
 * (`composition.worker.ts`). Kept free of three.js and the page so the worker loads only this.
 */

/** A chunk as the composition takes it: the arrays of `apps/web-render`'s `Payload`. */
export type ChunkArrays = {
  positions: Float32Array;
  normals: Float32Array;
  colors: Float32Array;
  indices: Uint32Array;
  waterPositions: Float32Array;
  waterDepths: Float32Array;
  waterAttributes: Float32Array;
  waterIndices: Uint32Array;
  rocks: Float32Array;
  meadow: Float32Array;
  buildings: Float32Array;
  plants: Float32Array;
  grass: Uint8Array;
  surfaceMask: Uint8Array;
  x: number;
  z: number;
  size: number;
  resolution: number;
};

/** `apps/web-render`'s wasm: the composition, for both lanes. */
export type RenderModule = typeof import("../generated/worldgen_web_render/worldgen_web_render.js");
type Payload = import("../generated/worldgen_web_render/worldgen_web_render.js").Payload;

/** A chunk's arrays as the wasm composition's `Payload`, which `addChunk` takes over. */
export function payloadOf(module: RenderModule, a: ChunkArrays): Payload {
  return new module.Payload(
    a.positions,
    a.normals,
    a.colors,
    a.indices,
    a.waterPositions,
    a.waterDepths,
    a.waterAttributes,
    a.waterIndices,
    a.rocks,
    a.meadow,
    a.buildings,
    a.plants,
    a.grass,
    a.surfaceMask,
    a.x,
    a.z,
    a.size,
    a.resolution,
  );
}

/** The wasm composition's kit staging (`WorldRenderer` and `MirroredWorld` alike). */
export interface KitReader {
  kitReleases(forest: boolean, rocks: boolean, ground: boolean): string[];
  kitNeeds(release: string): string[];
  addKitFile(release: string, path: string, bytes: Uint8Array): void;
  kitFileMissing(release: string, path: string): void;
  hasForest(): boolean;
  kitErrors(): string[];
}

/** Which kits to read, each release's directory under `root` (an absolute URL). */
export type KitRequest = { root: string; forest: boolean; rocks: boolean; ground: boolean };

/**
 * What reading the kits gave: whether the forests are drawn from their kits, and the kits that
 * could not be read, each naming its `scripts/fetch-*.sh` (#194: the kits are required).
 */
export type KitsRead = { forest: boolean; errors: string[] };

/**
 * Fetches the kits `choice` asks for into `reader` (#193): per release, the files the composition
 * asks for (its manifest, its descriptor, then those its layers draw) from the release's directory
 * under `root`; the composition reads each kit through render-engine's kit reader and draws each
 * layer once all its kits are here. Resolves with what that gave ({@link KitsRead}).
 */
export async function fetchKits(
  reader: KitReader,
  choice: KitRequest,
  stopped: () => boolean,
): Promise<KitsRead> {
  const read = async (release: string) => {
    const base = new URL(`${release}/`, choice.root);
    let need = reader.kitNeeds(release);
    while (need.length > 0 && !stopped()) {
      await Promise.all(
        need.map(async (path) => {
          const response = await fetch(new URL(path, base)).catch(() => null);
          if (stopped()) return;
          if (response?.ok) {
            reader.addKitFile(release, path, new Uint8Array(await response.arrayBuffer()));
          } else {
            reader.kitFileMissing(release, path);
          }
        }),
      );
      if (stopped()) return;
      need = reader.kitNeeds(release);
    }
  };
  await Promise.all(reader.kitReleases(choice.forest, choice.rocks, choice.ground).map(read));
  if (stopped()) return { forest: false, errors: [] };
  return { forest: reader.hasForest(), errors: reader.kitErrors() };
}

/**
 * The calls the WebGL 2 lane makes to its composition worker, each `MirroredWorld`'s of the same
 * name, numbered in the order they are posted.
 */
export type CompositionCall = { seq: number } & (
  | {
      op: "start";
      /** three-lighting's `webgl2Capabilities(gl)`: the quality profile resolves in Rust. */
      capabilities: Capabilities;
      /** The quality profile whose levels of detail the forests and rocks take. */
      lodProfile: string;
      /** The mirror's batching cell (m, `World::set_mirror_cell`); `Infinity` for none. */
      cell: number;
      /** What the kits' KTX2 maps are transcoded to: `bc7` where the context samples it. */
      encoding: "rgba8" | "bc7";
    }
  | { op: "chunk"; id: number; arrays: ChunkArrays }
  | { op: "drop"; id: number }
  | { op: "far"; parts: FarTerrainPart[] }
  | { op: "clearFar" }
  | { op: "kits"; choice: KitRequest }
  | { op: "meadow"; quality: string; field: string }
  | { op: "light"; json: string }
  | {
      op: "frame";
      eye: [number, number, number];
      forward: [number, number, number];
      fovY: number;
      near: number;
      time: number;
      /** Whether the reply carries the composition's report. */
      report: boolean;
    }
);

/** A call as the lane posts it, before it is numbered. */
export type UnnumberedCall = CompositionCall extends infer C
  ? C extends { seq: number }
    ? Omit<C, "seq">
    : never
  : never;

/** What the composition worker posts back. */
export type CompositionReply =
  | { op: "ready" }
  | { op: "error"; message: string }
  | {
      op: "frame";
      /** The frame call answered: every call before it has run. */
      seq: number;
      /** `World::mirror_frame`'s changes, for `WorldMirror.apply`. */
      commands: string;
      data: Uint8Array;
      work: Record<string, number>;
      /** The worker's milliseconds for the frame (the composition's updates and the changes). */
      ms: number;
      report: string | null;
    }
  | {
      op: "kits";
      /** Whether the forests are drawn from their kits. */
      forest: boolean;
      /** The kits that could not be read, each naming its fetch script (#194). */
      errors: string[];
      /** The rock kits' declared collision meshes (`MirroredWorld.rockCollisions`). */
      rocks: string;
    };
