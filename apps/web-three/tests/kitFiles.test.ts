import { expect, test } from "bun:test";
import { fetchKits, type KitReader } from "../src/render/compositionProtocol";
import {
  WorkerFiles,
  kitWorkers,
  type KitFile,
  type KitFilesCall,
  type KitWorker,
} from "../src/render/kitFiles";

type FakeWorker = KitWorker & { calls: KitFilesCall[]; ended: boolean };

/** Workers that answer when told to, and the paths the page had to load itself. */
function pool(count: number, onCall?: (worker: FakeWorker, call: KitFilesCall) => void) {
  const workers: FakeWorker[] = [];
  const here: string[] = [];
  const files = new WorkerFiles(
    count,
    () => {
      const worker = {
        calls: [] as KitFilesCall[],
        ended: false,
        onmessage: null,
        onerror: null,
        postMessage(call: KitFilesCall) {
          this.calls.push(call);
          onCall?.(worker, call);
        },
        terminate() {
          this.ended = true;
        },
      } as unknown as FakeWorker;
      workers.push(worker);
      return worker;
    },
    (release) => (release === "lost" ? undefined : "bc7"),
    async (_release, _base, paths, deliver) => {
      here.push(...paths);
      deliver(paths.map((path) => ({ path, bytes: new Uint8Array([9]), map: null })));
    },
  );
  return { files, workers, here };
}
/** `worker` answers `call` with `paths`, one message. */
function answer(worker: FakeWorker, call: KitFilesCall, paths: string[]) {
  const files: KitFile[] = paths.map((path) => ({
    path,
    bytes: new Uint8Array([1]),
    map: path.endsWith(".ktx2")
      ? { encoding: call.encoding!, width: 4, height: 4, levels: new Uint8Array(16) }
      : null,
  }));
  worker.onmessage!.call(null as never, { data: { id: call.id, files } } as MessageEvent);
}
const fail = (worker: FakeWorker) => worker.onerror!.call(null as never, {} as ErrorEvent);

test("workers share a stage's files and the page loads none of them", async () => {
  const { files, workers, here } = pool(2);
  const got: string[][] = [];
  const paths = ["a.ktx2", "b.gltf", "c.ktx2", "d.bin", "e.bin"];
  const loaded = files.load("trees", "http://x/trees/", paths, (batch) =>
    got.push(batch.map((file) => file.path)),
  );
  const calls = workers.map((worker) => worker.calls[0]);
  expect(calls.map((call) => call.paths)).toEqual([
    ["a.ktx2", "c.ktx2", "e.bin"],
    ["b.gltf", "d.bin"],
  ]);
  // The limit on downloads holds over the workers together.
  expect(calls.reduce((sum, call) => sum + call.downloads, 0)).toBe(16);
  expect(calls[0]).toMatchObject({ base: "http://x/trees/", encoding: "bc7" });
  answer(workers[0], calls[0], ["c.ktx2", "a.ktx2"]);
  answer(workers[1], calls[1], ["b.gltf", "d.bin"]);
  answer(workers[0], calls[0], ["e.bin"]);
  await loaded;
  expect(got).toEqual([["c.ktx2", "a.ktx2"], ["b.gltf", "d.bin"], ["e.bin"]]);
  expect(here).toEqual([]);
  files.dispose();
  expect(workers.every((worker) => worker.ended)).toBe(true);
});

test("the page loads what a failed worker still owed, and everything without workers", async () => {
  const { files, workers, here } = pool(2);
  const got: string[] = [];
  const take = (batch: KitFile[]) => got.push(...batch.map((file) => file.path));
  const loaded = files.load("trees", "http://x/", ["a", "b", "c", "d"], take);
  answer(workers[0], workers[0].calls[0], ["a"]);
  fail(workers[0]);
  answer(workers[1], workers[1].calls[0], ["b", "d"]);
  await loaded;
  expect(here).toEqual(["c"]);
  expect(got.toSorted()).toEqual(["a", "b", "c", "d"]);
  // The other goes on alone; without a device there is no encoding to ask for.
  const next = files.load("lost", "http://x/", ["e", "f"], take);
  expect(workers[1].calls[1]).toMatchObject({ paths: ["e", "f"], encoding: null });
  fail(workers[1]);
  await next;
  await files.load("trees", "http://x/", ["g"], take);
  expect(here).toEqual(["c", "e", "f", "g"]);
});

test("kits read through workers reach the reader whole, each map before its file", async () => {
  const wanted: Record<string, string[]> = {
    trees: ["manifest.json", "bark.ktx2", "oak.gltf"],
    rocks: ["manifest.json", "gone.bin"],
  };
  const have = new Map<string, Set<string>>(Object.keys(wanted).map((k) => [k, new Set()]));
  const log: string[] = [];
  const reader: KitReader = {
    kitReleases: () => Object.keys(wanted),
    kitNeeds: (release) => {
      const left = wanted[release].filter((path) => !have.get(release)!.has(path));
      return left.includes("manifest.json") ? ["manifest.json"] : left;
    },
    addKitFile: (release, path) => {
      have.get(release)!.add(path);
      log.push(`${release}/${path}`);
    },
    addKitMap: (release, path, encoding) => log.push(`map ${release}/${path} ${encoding}`),
    kitFileMissing: (release, path) => {
      have.get(release)!.add(path);
      log.push(`missing ${release}/${path}`);
    },
    kitErrors: () => ["rocks"],
    plantFit: () => new Float32Array(),
    hasForest: () => true,
  };
  let messages = 0;
  const { files, here } = pool(2, (worker, call) =>
    queueMicrotask(() => {
      messages++;
      const { id, paths } = call;
      if (!paths.includes("gone.bin")) return answer(worker, call, paths);
      const gone: KitFile[] = [{ path: "gone.bin", failure: "HTTP 404" }];
      worker.onmessage!.call(null as never, { data: { id, files: gone } } as MessageEvent);
    }),
  );
  const { forest, errors } = await fetchKits(
    reader,
    { root: "http://x/kits/", forest: true, rocks: true, ground: false },
    () => false,
    () => {},
    files.load,
  );
  expect(forest).toBe(true);
  expect(errors).toEqual(["rocks", "HTTP 404 · /kits/rocks/gone.bin"]);
  expect(here).toEqual([]);
  const map = log.indexOf("map trees/bark.ktx2 bc7");
  expect(map).toBeGreaterThan(-1);
  expect(log[map + 1]).toBe("trees/bark.ktx2");
  expect(log).toContain("missing rocks/gone.bin");
  // A message a worker and stage, not one a file.
  expect(messages).toBeLessThanOrEqual(5);
});

test("the page picks how many workers", () => {
  expect(kitWorkers("", 16)).toBe(2);
  expect(kitWorkers("", 4)).toBe(1);
  expect(kitWorkers("?kitWorkers=0", 16)).toBe(0);
  expect(kitWorkers("?kitWorkers=x", 16)).toBe(2);
});
