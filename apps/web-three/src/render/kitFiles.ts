import pLimit from "p-limit";

/**
 * Where the kits' files come from (#193): the page or worker that reads them ({@link pageFiles}),
 * or workers that also transcode the KTX2 maps ({@link WorkerFiles}), for the WebGPU lane, whose
 * `World` is on the main thread. Kept free of three.js and the page so workers load only this.
 */

/** A KTX2 map transcoded off the main thread, as `WorldRenderer.addKitMap` takes it. */
export type KitMap = { encoding: string; width: number; height: number; levels: Uint8Array };

/** A kit's file as it arrived: its bytes, with its map where a worker transcoded it, or why not. */
export type KitFile = { path: string } & (
  | { bytes: Uint8Array; map: KitMap | null }
  | { failure: string }
);

/** Loads `paths` of `release` from under `base`, handing files on as they come, in any order. */
export type KitFiles = (
  release: string,
  base: string,
  paths: string[],
  deliver: (files: KitFile[]) => void,
) => Promise<void>;

/** Downloads at once, over all releases and workers. One stage can name hundreds of files. */
const DOWNLOADS = 16;

/** Retry interrupted transfers and transient HTTP errors, including a failed body read. */
async function download(url: URL, stopped: () => boolean): Promise<Uint8Array | string> {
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

/** Files downloaded on this thread, their maps left to the kit reader. */
export function pageFiles(stopped: () => boolean, downloads = DOWNLOADS): KitFiles {
  const limit = pLimit(downloads);
  return async (_release, base, paths, deliver) => {
    await Promise.all(
      paths.map(async (path) => {
        const result = await limit(download, new URL(path, base), stopped);
        if (stopped()) return;
        deliver([
          typeof result === "string"
            ? { path, failure: result }
            : { path, bytes: result, map: null },
        ]);
      }),
    );
  };
}

/** A worker's call: files to load, their maps transcoded to `encoding` (null: not at all). */
export type KitFilesCall = {
  id: number;
  base: string;
  paths: string[];
  encoding: string | null;
  downloads: number;
};
/** Some of a call's files. */
export type KitFilesReply = { id: number; files: KitFile[] };

/** What the pool needs of a `Worker`. */
export type KitWorker = Pick<Worker, "postMessage" | "terminate" | "onmessage" | "onerror">;

/**
 * How many workers load the kits' files on WebGPU: `?kitWorkers=`, else two, or one on a machine
 * with few cores. 0 leaves it to the main thread, for comparison.
 */
export function kitWorkers(search: string, cores: number): number {
  const asked = new URLSearchParams(search).get("kitWorkers");
  if (asked !== null && /^\d$/.test(asked)) return Number(asked);
  return cores > 4 ? 2 : 1;
}

type Call = { left: Set<string>; deliver: (files: KitFile[]) => void; settle: () => void };

/**
 * Workers that download the kits' files and transcode their maps while the main thread draws. They
 * answer in batches, so the main thread takes a few messages, not one a file. What a worker that
 * fails still owed is loaded by `here` instead, as is everything where there is none.
 */
export class WorkerFiles {
  #workers: { worker: KitWorker; calls: Map<number, Call> }[];
  readonly #here: KitFiles;
  readonly #encoding: (release: string) => string | undefined;
  readonly #count: number;
  #id = 0;

  constructor(
    count: number,
    start: () => KitWorker,
    encoding: (release: string) => string | undefined,
    here: KitFiles,
  ) {
    this.#count = count;
    this.#encoding = encoding;
    this.#here = here;
    this.#workers = Array.from({ length: count }, () => {
      const entry = { worker: start(), calls: new Map<number, Call>() };
      entry.worker.onmessage = ({ data: { id, files } }: MessageEvent<KitFilesReply>) => {
        const call = entry.calls.get(id);
        if (!call) return;
        for (const { path } of files) call.left.delete(path);
        call.deliver(files);
        if (call.left.size > 0) return;
        entry.calls.delete(id);
        call.settle();
      };
      entry.worker.onerror = () => this.#drop(entry.worker);
      return entry;
    });
  }

  #drop(worker: KitWorker): void {
    const entry = this.#workers.find((e) => e.worker === worker);
    if (!entry) return;
    this.#workers = this.#workers.filter((e) => e !== entry);
    worker.terminate();
    for (const call of entry.calls.values()) call.settle();
  }

  readonly load: KitFiles = async (release, base, paths, deliver) => {
    const workers = this.#workers;
    if (workers.length === 0) return this.#here(release, base, paths, deliver);
    // Dealt out in turn: a stage's maps, the slow part, are spread over the list.
    const shares = workers.map((_, w) => paths.filter((_, i) => i % workers.length === w));
    await Promise.all(
      workers.map(async (entry, w) => {
        const share = shares[w] ?? [];
        if (share.length === 0) return;
        const left = new Set(share);
        const id = this.#id++;
        await new Promise<void>((settle) => {
          entry.calls.set(id, { left, deliver, settle });
          entry.worker.postMessage({
            id,
            base,
            paths: share,
            encoding: this.#encoding(release) ?? null,
            downloads: Math.ceil(DOWNLOADS / this.#count),
          } satisfies KitFilesCall);
        });
        if (left.size > 0) await this.#here(release, base, [...left], deliver);
      }),
    );
  };

  dispose(): void {
    for (const { worker } of [...this.#workers]) this.#drop(worker);
  }
}
