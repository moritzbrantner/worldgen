import type {
  ChunkSnapshot,
  FarTerrainMesh,
  RuntimeChunkKey,
  RuntimePlannedChunk,
  RuntimePriorityUpdate,
  WorldSource,
} from "./types";

type PendingRequest = {
  revision: number;
  key: string;
  resolve: (result: ChunkGenerationResult) => void;
  reject: (reason: Error) => void;
};

type WorkerResponse =
  | { type: "chunk"; id: number; revision: number; generationMs: number; chunk: ChunkSnapshot }
  | { type: "error"; id: number; revision: number; message: string }
  | { type: "far"; id: number; buildMs: number; mesh: FarTerrainMesh | null }
  | { type: "farError"; id: number; message: string };

/** A far terrain build (#150) and the worker's milliseconds for it. */
/** `mesh` is `null` when nothing it depends on changed since the last build (#152). */
export type FarTerrainResult = { mesh: FarTerrainMesh | null; buildMs: number };

function keyString({ x, z, resolution }: RuntimeChunkKey) {
  return `${x}:${z}:${resolution}`;
}

export class ChunkGenerator {
  readonly worker = new Worker(new URL("./generation.worker.ts", import.meta.url), {
    type: "module",
  });
  private nextId = 0;
  private minimumRevision = 0;
  private readonly pending = new Map<number, PendingRequest>();
  /** The mesh of a replaced build that arrived after its replacement was asked for. */
  private stale: FarTerrainMesh | null = null;
  /** The latest far terrain request; the worker skips the ones it replaced. */
  private far:
    | {
        id: number;
        resolve: (result: FarTerrainResult | null) => void;
        reject: (reason: Error) => void;
      }
    | undefined;

  constructor() {
    this.worker.onmessage = ({ data }: MessageEvent<WorkerResponse>) => {
      if (data.type === "far" || data.type === "farError") {
        const far = this.far;
        if (far?.id !== data.id) {
          // A build a newer request replaced: the worker builds in order and sends only the parts
          // that changed since the last one, so its parts still have to be drawn (#152).
          if (data.type === "far" && data.mesh) this.stale = mergeFar(this.stale, data.mesh);
          return;
        }
        this.far = undefined;
        const stale = this.stale;
        this.stale = null;
        if (data.type === "farError") far.reject(new Error(data.message));
        else far.resolve({ mesh: mergeFar(stale, data.mesh), buildMs: data.buildMs });
        return;
      }
      const pending = this.pending.get(data.id);
      if (!pending) return;
      this.pending.delete(data.id);
      if (data.revision < this.minimumRevision) return;
      if (data.type === "chunk") {
        pending.resolve({ chunk: data.chunk, generationMs: data.generationMs });
      } else {
        pending.reject(new Error(data.message));
      }
    };
  }

  resetWorld(revision: number) {
    this.minimumRevision = Math.max(this.minimumRevision, revision);
    for (const [id, pending] of this.pending) {
      if (pending.revision < this.minimumRevision) {
        this.pending.delete(id);
        pending.reject(new Error("Chunk request belongs to an older world revision"));
      }
    }
    this.worker.postMessage({ type: "reset", revision: this.minimumRevision });
  }

  cancel(keys: RuntimeChunkKey[], revision: number) {
    if (keys.length === 0) return;
    const requestedKeys = new Set(keys.map(keyString));
    for (const [id, pending] of this.pending) {
      if (pending.revision === revision && requestedKeys.has(pending.key)) {
        this.pending.delete(id);
        pending.reject(new Error("Chunk request is no longer desired"));
      }
    }
    this.worker.postMessage({
      type: "cancel",
      revision,
      keys: [...requestedKeys],
    });
  }

  /**
   * The plants' fit the forests' kits declare (#205, `plantFit.ts`): the worker generates no
   * chunk before it has one, and plants by the latest.
   */
  setPlantFit(fit: Float32Array) {
    this.worker.postMessage({ type: "plants", fit });
  }

  reprioritize(updates: RuntimePriorityUpdate[], revision: number) {
    if (updates.length === 0) return;
    this.worker.postMessage({
      type: "reprioritize",
      revision,
      updates: updates.map((update) => ({
        key: keyString(update.key),
        priority: update.priority,
      })),
    });
  }

  generate(source: WorldSource, request: RuntimePlannedChunk, revision: number) {
    const id = this.nextId++;
    const key = keyString(request.key);
    return new Promise<ChunkGenerationResult>((resolve, reject) => {
      this.pending.set(id, { revision, key, resolve, reject });
      this.worker.postMessage({
        type: "generate",
        id,
        key,
        revision,
        priority: request.priority,
        source,
        coordinate: request.coord,
        config: request.config,
      });
    });
  }

  /**
   * The far terrain (#150) around chunk `center` with a hole for `shown` (x, z, resolution each),
   * built in the worker ahead of the next chunk. A newer request replaces it: it then resolves
   * `null`. `fresh` builds even when nothing changed since the worker's last build.
   */
  buildFar(
    source: WorldSource,
    center: { x: number; z: number },
    shown: Int32Array,
    fresh: boolean,
  ) {
    const id = this.nextId++;
    this.far?.resolve(null);
    // A fresh build is drawn whole: what an older one left over goes.
    if (fresh) this.stale = null;
    return new Promise<FarTerrainResult | null>((resolve, reject) => {
      this.far = { id, resolve, reject };
      this.worker.postMessage({ type: "far", id, source, x: center.x, z: center.z, shown, fresh }, [
        shown.buffer,
      ]);
    });
  }

  get queueDepth() {
    return this.pending.size;
  }
}

export type ChunkGenerationResult = { chunk: ChunkSnapshot; generationMs: number };

/** `newer`'s parts over `older`'s: what to draw when both arrived (#152). */
function mergeFar(
  older: FarTerrainMesh | null | undefined,
  newer: FarTerrainMesh | null,
): FarTerrainMesh | null {
  if (!older) return newer;
  if (!newer) return older;
  const parts = new Map(older.parts.map((part) => [part.index, part]));
  for (const part of newer.parts) parts.set(part.index, part);
  return { ...newer, parts: [...parts.values()] };
}
