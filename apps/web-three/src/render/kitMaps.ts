/** A KTX2 map transcoded off the main thread, as `WorldRenderer.addKitMap` takes it. */
export type KitMap = { encoding: string; width: number; height: number; levels: Uint8Array };

/** `kitMaps.worker.ts`'s calls, and its answers: null for a map it could not transcode. */
export type KitMapCall = { id: number; bytes: Uint8Array; encoding: string };
export type KitMapReply = { id: number; map: KitMap | null };

/** What the pool needs of a `Worker`. */
export type KitMapWorker = Pick<Worker, "postMessage" | "terminate" | "onmessage" | "onerror">;

/**
 * How many workers transcode the kits' maps on WebGPU: `?kitWorkers=`, else two, or one on a
 * machine with few cores. 0 leaves it to the kit reader on the main thread, for comparison.
 */
export function kitWorkers(search: string, cores: number): number {
  const asked = new URLSearchParams(search).get("kitWorkers");
  if (asked !== null && /^\d$/.test(asked)) return Number(asked);
  return cores > 4 ? 2 : 1;
}

/**
 * Workers that transcode the kits' maps while the main thread draws. A map is null where no
 * worker could make it (or the workers are gone); the kit reader then transcodes its file.
 */
export class KitMaps {
  readonly #workers: { worker: KitMapWorker; held: Map<number, (map: KitMap | null) => void> }[];
  #id = 0;

  constructor(count: number, start: () => KitMapWorker) {
    this.#workers = Array.from({ length: count }, () => {
      const entry = { worker: start(), held: new Map<number, (map: KitMap | null) => void>() };
      entry.worker.onmessage = ({ data }: MessageEvent<KitMapReply>) => {
        entry.held.get(data.id)?.(data.map);
        entry.held.delete(data.id);
      };
      entry.worker.onerror = () => this.#drop(entry.worker);
      return entry;
    });
  }

  #drop(worker: KitMapWorker): void {
    const at = this.#workers.findIndex((entry) => entry.worker === worker);
    const entry = this.#workers[at];
    if (!entry) return;
    this.#workers.splice(at, 1);
    worker.terminate();
    for (const resolve of entry.held.values()) resolve(null);
  }

  /** `bytes` (kept by the caller) transcoded to `encoding`, by the worker with the least to do. */
  transcode(bytes: Uint8Array, encoding: string): Promise<KitMap | null> {
    const entry = this.#workers.toSorted((a, b) => a.held.size - b.held.size)[0];
    if (!entry) return Promise.resolve(null);
    const id = this.#id++;
    return new Promise((resolve) => {
      entry.held.set(id, resolve);
      entry.worker.postMessage({ id, bytes, encoding } satisfies KitMapCall);
    });
  }

  dispose(): void {
    for (const { worker } of [...this.#workers]) this.#drop(worker);
  }
}
