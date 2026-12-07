import type { MeadowChunk, MeadowSource } from "./meadowBlades";

export type MeadowBuildRequest = { id: number; key: string; density: number; source: MeadowSource };

export type MeadowBuildResponse =
  | { id: number; chunk: MeadowChunk }
  | { id: number; key: string; error: string };

/**
 * The meadow's worker (#78): expands chunk snapshots into blades off the
 * main thread. The main thread copies only the fields the meadow reads
 * ({@link MeadowSource}); the blades come back transferred. Results are
 * collected as they arrive and taken once per frame, so the caller decides
 * which are still wanted and how many to integrate.
 */
export class MeadowBuilder {
  private readonly worker = new Worker(new URL("./meadow.worker.ts", import.meta.url), {
    type: "module",
  });
  private nextId = 1;
  private completed: MeadowBuildResponse[] = [];

  constructor() {
    this.worker.onmessage = ({ data }: MessageEvent<MeadowBuildResponse>) => {
      this.completed.push(data);
    };
  }

  /** Queues a build and returns its id, which its response carries. */
  request(key: string, density: number, source: MeadowSource): number {
    const id = this.nextId++;
    const message: MeadowBuildRequest = { id, key, density, source };
    this.worker.postMessage(message);
    return id;
  }

  /** Responses received since the last call, in arrival order. */
  take(): MeadowBuildResponse[] {
    const completed = this.completed;
    this.completed = [];
    return completed;
  }

  dispose() {
    this.worker.terminate();
    this.completed = [];
  }
}
