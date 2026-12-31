import { expect, test } from "bun:test";
import { KitDownloads, type KitReader } from "../src/render/compositionProtocol";
import { KitMaps, kitWorkers, type KitMapCall, type KitMapWorker } from "../src/render/kitMaps";

/** Workers that answer when told to, and what each was sent. */
function pool(count: number) {
  const workers: (KitMapWorker & { calls: KitMapCall[]; ended: boolean })[] = [];
  const maps = new KitMaps(count, () => {
    const worker = {
      calls: [] as KitMapCall[],
      ended: false,
      onmessage: null,
      onerror: null,
      postMessage(call: KitMapCall) {
        this.calls.push(call);
      },
      terminate() {
        this.ended = true;
      },
    } as unknown as (typeof workers)[number];
    workers.push(worker);
    return worker;
  });
  const answer = (worker: number, call: number) => {
    const { id, encoding } = workers[worker].calls[call];
    const map = { encoding, width: 4, height: 4, levels: new Uint8Array([id]) };
    workers[worker].onmessage!.call(null as never, { data: { id, map } } as MessageEvent);
  };
  return { maps, workers, answer };
}

test("maps spread over the workers and a failed worker's fall back to the reader", async () => {
  const { maps, workers, answer } = pool(2);
  const sent = [1, 2, 3].map((n) => maps.transcode(new Uint8Array([n]), "bc7"));
  expect(workers.map((w) => w.calls.length)).toEqual([2, 1]);
  answer(1, 0);
  expect((await sent[1])!.levels).toEqual(new Uint8Array([1]));
  answer(0, 1);
  workers[0].onerror!.call(null as never, {} as ErrorEvent);
  expect([await sent[0], (await sent[2])!.levels[0]]).toEqual([null, 2]);
  // The other goes on; with none left, the reader does it.
  const next = maps.transcode(new Uint8Array(), "bc7");
  answer(1, 1);
  expect(await next).not.toBeNull();
  maps.dispose();
  expect(workers.every((w) => w.ended)).toBe(true);
  expect(await maps.transcode(new Uint8Array(), "bc7")).toBeNull();
});

test("a kit's KTX2 files reach the reader with their maps, before the kit is whole", async () => {
  const server = Bun.serve({ hostname: "127.0.0.1", port: 0, fetch: () => new Response("file") });
  const log: string[] = [];
  const files = new Set<string>();
  const wanted = ["manifest.json", "a.ktx2", "broken.ktx2", "b.png"];
  const reader: KitReader = {
    kitReleases: () => ["kit"],
    plantReleases: () => [],
    kitNeeds: () => wanted.filter((path) => !files.has(path)),
    addKitFile(_, path, bytes) {
      expect(bytes.length).toBe(4);
      files.add(path);
      log.push(path);
    },
    kitFileMissing: () => {},
    kitErrors: () => [],
    plantFit: () => new Float32Array(),
    hasForest: () => false,
  };
  let calls = 0;
  try {
    await new KitDownloads(
      reader,
      () => false,
      () => {},
      {
        transcode: async () =>
          calls++ ? null : { encoding: "bc7", width: 4, height: 4, levels: new Uint8Array(16) },
        add: (release, path) => log.push(`map ${release}/${path}`),
      },
    ).read({ root: server.url.href, forest: false, rocks: false, ground: false });
  } finally {
    server.stop(true);
  }
  expect(calls).toBe(2);
  expect(log.toSorted()).toHaveLength(5);
  const map = log.findIndex((entry) => entry.startsWith("map "));
  expect(log[map + 1]).toBe(log[map].slice("map kit/".length));
});

test("the page picks how many workers", () => {
  expect(kitWorkers("", 16)).toBe(2);
  expect(kitWorkers("", 4)).toBe(1);
  expect(kitWorkers("?kitWorkers=0", 16)).toBe(0);
  expect(kitWorkers("?kitWorkers=x", 16)).toBe(2);
});
