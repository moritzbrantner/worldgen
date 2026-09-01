import type { ChunkConfig, ChunkCoord, ChunkSnapshot } from "./types";

type PendingRequest = {
  generation: number;
  resolve: (result: ChunkGenerationResult) => void;
  reject: (reason: Error) => void;
};

type WorkerResponse =
  | { type: "chunk"; id: number; generation: number; generationMs: number; chunk: ChunkSnapshot }
  | { type: "error"; id: number; generation: number; message: string };

export class ChunkGenerator {
  readonly worker = new Worker(new URL("./generation.worker.ts", import.meta.url), {
    type: "module",
  });
  private nextId = 0;
  private minimumGeneration = 0;
  private readonly pending = new Map<number, PendingRequest>();

  constructor() {
    this.worker.onmessage = ({ data }: MessageEvent<WorkerResponse>) => {
      const pending = this.pending.get(data.id);
      if (!pending) return;
      this.pending.delete(data.id);
      if (data.generation < this.minimumGeneration) return;
      if (data.type === "chunk")
        pending.resolve({ chunk: data.chunk, generationMs: data.generationMs });
      else pending.reject(new Error(data.message));
    };
  }

  reset(generation: number) {
    this.minimumGeneration = generation;
    for (const [id, pending] of this.pending) {
      if (pending.generation < generation) {
        this.pending.delete(id);
        pending.reject(new Error("Chunk request was superseded by a newer world"));
      }
    }
    this.worker.postMessage({ type: "cancel", generation });
  }

  generate(
    seed: string,
    coordinate: ChunkCoord,
    config: ChunkConfig,
    priority: number,
    generation: number,
  ) {
    const id = this.nextId++;
    return new Promise<ChunkGenerationResult>((resolve, reject) => {
      this.pending.set(id, { generation, resolve, reject });
      this.worker.postMessage({
        type: "generate",
        id,
        generation,
        priority,
        seed,
        coordinate,
        config,
      });
    });
  }

  get queueDepth() {
    return this.pending.size;
  }
}

export type ChunkGenerationResult = { chunk: ChunkSnapshot; generationMs: number };
