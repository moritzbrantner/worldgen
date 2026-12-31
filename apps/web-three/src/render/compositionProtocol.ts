import pLimit from "p-limit";
import type { Capabilities } from "@moritzbrantner/three-lighting/quality";
import type { FarTerrainPart } from "../world/types";
import type { KitMap } from "./kitMaps";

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
  /** The ways' own surfaces (#266), packed, and their triangles. */
  ways: Float32Array;
  wayIndices: Uint32Array;
  /** A coarse level's normal map (#158) and its frame; empty for none. */
  normalMap: Uint8Array;
  normalMapFrame: Float32Array;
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
    a.ways,
    a.wayIndices,
    a.normalMap,
    a.normalMapFrame,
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
  /** The releases of plants the chunks grow that are not drawn yet. */
  plantReleases(): string[];
  addKitFile(release: string, path: string, bytes: Uint8Array): void;
  kitFileMissing(release: string, path: string): void;
  hasForest(): boolean;
  kitErrors(): string[];
  /** The plants' fit the forests' kits declare (#205), `undefined` until it is known. */
  plantFit(): Float32Array | undefined;
}

/**
 * Kit maps transcoded off the reader's thread (`kitMaps.ts`): a KTX2 file's map, null to leave it
 * to the reader, and the reader's `addKitMap`.
 */
export interface KitMapSource {
  transcode(release: string, bytes: Uint8Array): Promise<KitMap | null>;
  add(release: string, path: string, map: KitMap): void;
}

/** Which kits to read, each release's directory under `root` (an absolute URL). */
export type KitRequest = { root: string; forest: boolean; rocks: boolean; ground: boolean };

/**
 * What reading the kits gave: whether the forests are drawn from their kits, and the kits that
 * could not be read, each naming its `scripts/fetch-*.sh` (#194: the kits are required).
 */
export type KitsRead = { forest: boolean; errors: string[] };

/** Retry interrupted transfers and transient HTTP errors, including a failed body read. */
async function downloadKitFile(url: URL, stopped: () => boolean): Promise<Uint8Array | string> {
  let failure = "Network error";
  for (const delay of [0, 150, 500]) {
    if (delay) await new Promise((resolve) => setTimeout(resolve, delay));
    if (stopped()) break;
    try {
      const response = await fetch(url, { cache: delay ? "reload" : "default" });
      if (response.ok) return new Uint8Array(await response.arrayBuffer());
      failure = "HTTP " + response.status;
      await response.body?.cancel();
      if (response.status < 500 && ![408, 429].includes(response.status)) break;
    } catch (error) {
      failure = error instanceof Error ? error.message : "Network error";
    }
  }
  return failure;
}

/**
 * Fetches the kits a page asks for into `reader` (#193): per release, the files the composition
 * asks for (its manifest, its descriptor, then those its layers draw) from the release's directory
 * under the choice's `root`; the composition reads each kit through render-engine's kit reader and
 * draws each layer once all its kits are here. Of the forests it asks only for the plants the
 * chunks grow, so the page calls {@link more} after each chunk it adds.
 */
export class KitDownloads {
  readonly #reader: KitReader;
  readonly #stopped: () => boolean;
  readonly #onPlantFit: (fit: Float32Array) => void;
  readonly #maps: KitMapSource | undefined;
  /** Shared across releases: one stage can name hundreds of files. */
  readonly #download = pLimit(16);
  readonly #failures = new Map<string, string>();
  /** The releases being read. */
  readonly #active = new Set<string>();
  #root: string | null = null;
  #fitSent = false;

  /**
   * `stopped` says whether the lane is gone. `onPlantFit` gets the plants' fit the forests' kits
   * declare (#205) once, as soon as their manifests and descriptors are read, before their models:
   * the page's generation worker plants by it. It is empty when the forests are not drawn or a
   * forest kit could not be read (an error).
   */
  constructor(
    reader: KitReader,
    stopped: () => boolean,
    onPlantFit: (fit: Float32Array) => void,
    maps?: KitMapSource,
  ) {
    this.#reader = reader;
    this.#stopped = stopped;
    this.#onPlantFit = onPlantFit;
    this.#maps = maps;
  }

  /** The releases being fetched and read now. */
  get pending(): number {
    return this.#active.size;
  }

  /** The first round: everything but plants no chunk has grown yet. Resolves with what it gave. */
  async read(choice: KitRequest): Promise<KitsRead> {
    this.#root = choice.root;
    const releases = this.#reader.kitReleases(choice.forest, choice.rocks, choice.ground);
    this.#sendFit(false);
    await Promise.all(releases.map((release) => this.#release(release, false)));
    this.#sendFit(true);
    if (this.#stopped()) return { forest: false, errors: [] };
    const errors = this.#reader.kitErrors();
    if (errors.length) errors.push(...this.#failures.values());
    return { forest: this.#reader.hasForest(), errors };
  }

  /**
   * Fetches the plants a chunk just added is the first to grow. One that cannot be fetched now
   * (the connection is gone for a moment) is asked for again after the next chunk; the world is
   * drawn without it until then.
   */
  more(): void {
    if (this.#root === null || this.#stopped()) return;
    for (const release of this.#reader.plantReleases()) {
      // One being read asks again before it ends.
      if (!this.#active.has(release)) void this.#release(release, true);
    }
  }

  #sendFit(whatever: boolean): void {
    if (this.#fitSent || this.#stopped()) return;
    const fit = this.#reader.plantFit() ?? (whatever ? new Float32Array() : undefined);
    if (!fit) return;
    this.#fitSent = true;
    this.#onPlantFit(fit);
  }

  /** Reads what `release` needs until it needs no more; a `later` round ends at a failure. */
  async #release(release: string, later: boolean): Promise<void> {
    const base = new URL(`${release}/`, this.#root ?? undefined);
    this.#active.add(release);
    try {
      let need = this.#reader.kitNeeds(release);
      while (need.length > 0 && !this.#stopped()) {
        const read = await Promise.all(need.map((path) => this.#file(release, base, path)));
        if (this.#stopped()) return;
        const failed = need.filter((_, i) => !read[i]);
        if (later && failed.length > 0) {
          console.warn(`kits: ${release}: ${failed.length} files not fetched, asked for again`);
          return;
        }
        for (const path of failed) this.#reader.kitFileMissing(release, path);
        need = this.#reader.kitNeeds(release);
        this.#sendFit(false);
      }
    } finally {
      this.#active.delete(release);
    }
  }

  /** Whether `path` came. */
  async #file(release: string, base: URL, path: string): Promise<boolean> {
    const url = new URL(path, base);
    const result = await this.#download(downloadKitFile, url, this.#stopped);
    if (this.#stopped()) return false;
    if (typeof result === "string") {
      this.#failures.set(result + " · " + release, result + " · " + url.pathname);
      return false;
    }
    const map = path.endsWith(".ktx2") ? await this.#maps?.transcode(release, result) : null;
    if (this.#stopped()) return false;
    if (map) this.#maps?.add(release, path, map);
    this.#reader.addKitFile(release, path, result);
    return true;
  }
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
      /** The bodies moving through the grass field (#254, `RenderLane.frame`). */
      bodies: Float32Array;
      /** The people walking (`RenderLane.frame`). */
      walkers: Float32Array;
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
      /** The kit releases the worker still fetches (`KitDownloads.pending`). */
      kitsPending: number;
    }
  | {
      op: "plantFit";
      /** The plants' fit the forests' kits declare (#205), for the generation worker. */
      fit: Float32Array;
    }
  | {
      op: "kits";
      /** Whether the forests are drawn from their kits. */
      forest: boolean;
      /** The kits that could not be read, each naming its fetch script (#194). */
      errors: string[];
      /** The scenery kits' declared collision meshes (`MirroredWorld.sceneryCollisions`). */
      collisions: string;
    };
