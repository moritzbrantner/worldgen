import type {
  ChunkConfig,
  ChunkCoord,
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

/** A chunk as a worker is asked for it. */
export type GenerateRequest = {
  type: "generate";
  id: number;
  key: string;
  revision: number;
  priority: number;
  source: WorldSource;
  coordinate: ChunkCoord;
  config: ChunkConfig;
};

/** Every `generate` gets exactly one of the first three. */
export type WorkerResponse =
  | { type: "chunk"; id: number; revision: number; generationMs: number; chunk: ChunkSnapshot }
  | { type: "error"; id: number; revision: number; message: string }
  /** Cancelled or of an older revision, and not begun. */
  | { type: "dropped"; id: number }
  | { type: "far"; id: number; buildMs: number; mesh: FarTerrainMesh | null }
  | { type: "farError"; id: number; message: string };

/** What the pool needs of a `Worker`. */
export type GenerationWorker = Pick<Worker, "postMessage" | "onmessage">;

/** A far terrain build (#150) and the worker's milliseconds for it. */
/** `mesh` is `null` when nothing it depends on changed since the last build (#152). */
export type FarTerrainResult = { mesh: FarTerrainMesh | null; buildMs: number };

/**
 * The chunks a worker holds at a time, the one it generates included: enough to stay busy while a
 * long frame keeps the page from handing on more, few enough that the queue decides the order.
 */
export const HELD_CHUNKS = 8;

/**
 * How many workers generate chunks: `?generationWorkers=`, else three, fewer on a machine with few
 * cores. Each has a wasm memory of its own and plans the settlements around the player itself.
 */
export function generationWorkers(search: string, cores: number): number {
  const asked = new URLSearchParams(search).get("generationWorkers");
  if (asked !== null && /^[1-9]$/.test(asked)) return Number(asked);
  return cores >= 8 ? 3 : cores > 4 ? 2 : 1;
}

function keyString({ x, z, resolution }: RuntimeChunkKey) {
  return `${x}:${z}:${resolution}`;
}

/** Most urgent first. */
export function byUrgency(left: GenerateRequest, right: GenerateRequest): number {
  return left.priority - right.priority || left.key.localeCompare(right.key) || left.id - right.id;
}

/**
 * The page's end of the generation workers (`generation.worker.ts`). The planner decides what is
 * wanted and how urgently; the queue here only holds that, and hands the most urgent chunk to the
 * worker with the least to do. A chunk depends on its request alone, so neither the worker nor the
 * order they arrive in changes it. The far terrain is the first worker's: each of its builds
 * continues from the last.
 */
export class ChunkGenerator {
  readonly #workers: { worker: GenerationWorker; held: Set<number> }[];
  /** The requests no worker has yet, by id. */
  readonly #queue = new Map<number, GenerateRequest>();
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

  constructor(count: number, start: () => GenerationWorker) {
    this.#workers = Array.from({ length: count }, () => {
      const entry = { worker: start(), held: new Set<number>() };
      entry.worker.onmessage = ({ data }: MessageEvent<WorkerResponse>) => {
        if (entry.held.delete(data.id)) this.#deal();
        this.#answer(data);
      };
      return entry;
    });
  }

  /** Hands out the most urgent chunks while a worker has room. */
  #deal() {
    if (this.#queue.size === 0) return;
    const urgent = [...this.#queue.values()].sort(byUrgency);
    for (const request of urgent) {
      const idlest = this.#workers.reduce((a, b) => (b.held.size < a.held.size ? b : a));
      if (idlest.held.size >= HELD_CHUNKS) return;
      this.#queue.delete(request.id);
      idlest.held.add(request.id);
      idlest.worker.postMessage(request);
    }
  }

  #post(message: unknown) {
    for (const { worker } of this.#workers) worker.postMessage(message);
  }

  #answer(data: WorkerResponse) {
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
    if (data.type === "dropped") return;
    const pending = this.pending.get(data.id);
    if (!pending) return;
    this.pending.delete(data.id);
    if (data.revision < this.minimumRevision) return;
    if (data.type === "chunk") {
      pending.resolve({ chunk: data.chunk, generationMs: data.generationMs });
    } else {
      pending.reject(new Error(data.message));
    }
  }

  #reject(id: number, reason: string) {
    const pending = this.pending.get(id);
    this.pending.delete(id);
    this.#queue.delete(id);
    pending?.reject(new Error(reason));
  }

  resetWorld(revision: number) {
    this.minimumRevision = Math.max(this.minimumRevision, revision);
    for (const [id, pending] of this.pending) {
      if (pending.revision < this.minimumRevision) {
        this.#reject(id, "Chunk request belongs to an older world revision");
      }
    }
    this.#post({ type: "reset", revision: this.minimumRevision });
  }

  cancel(keys: RuntimeChunkKey[], revision: number) {
    if (keys.length === 0) return;
    const requestedKeys = new Set(keys.map(keyString));
    for (const [id, pending] of this.pending) {
      if (pending.revision === revision && requestedKeys.has(pending.key)) {
        this.#reject(id, "Chunk request is no longer desired");
      }
    }
    this.#post({ type: "cancel", revision, keys: [...requestedKeys] });
  }

  /**
   * The plants' fit the forests' kits declare (#205, `plantFit.ts`): the workers generate no
   * chunk before they have one, and plant by the latest.
   */
  setPlantFit(fit: Float32Array) {
    this.#post({ type: "plants", fit });
  }

  reprioritize(updates: RuntimePriorityUpdate[], revision: number) {
    if (updates.length === 0) return;
    const priorities = new Map(updates.map(({ key, priority }) => [keyString(key), priority]));
    for (const request of this.#queue.values()) {
      if (request.revision !== revision) continue;
      request.priority = priorities.get(request.key) ?? request.priority;
    }
    this.#post({
      type: "reprioritize",
      revision,
      updates: Array.from(priorities, ([key, priority]) => ({ key, priority })),
    });
  }

  generate(source: WorldSource, request: RuntimePlannedChunk, revision: number) {
    const id = this.nextId++;
    const key = keyString(request.key);
    return new Promise<ChunkGenerationResult>((resolve, reject) => {
      this.pending.set(id, { revision, key, resolve, reject });
      this.#queue.set(id, {
        type: "generate",
        id,
        key,
        revision,
        priority: request.priority,
        source,
        coordinate: request.coord,
        config: request.config,
      });
      this.#deal();
    });
  }

  /**
   * The far terrain (#150) around chunk `center` with a hole for `shown` (x, z, resolution each),
   * built in the worker once the chunks it holds are done. A newer request replaces it: it then resolves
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
      this.#workers[0]?.worker.postMessage(
        { type: "far", id, source, x: center.x, z: center.z, shown, fresh },
        [shown.buffer],
      );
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
