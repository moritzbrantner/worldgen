import { expect, test } from "bun:test";
import {
  ChunkGenerator,
  generationWorkers,
  HELD_CHUNKS,
  type GenerateRequest,
  type GenerationWorker,
} from "../src/world/chunkGenerator";
import type { RuntimePlannedChunk, WorldSource } from "../src/world/types";

const SOURCE: WorldSource = { kind: "text", seed: "test" };

/** Workers that answer when told to, and what each was sent. */
function pool(count: number) {
  const workers: (GenerationWorker & { sent: ({ type: string } & Partial<GenerateRequest>)[] })[] =
    [];
  const chunks = new ChunkGenerator(count, () => {
    const worker = {
      sent: [],
      onmessage: null,
      postMessage(message: never) {
        this.sent.push(message);
      },
    } as unknown as (typeof workers)[number];
    workers.push(worker);
    return worker;
  });
  const asked = (worker: number) =>
    workers[worker].sent.filter((message) => message.type === "generate") as GenerateRequest[];
  const answer = (worker: number, call: number, type = "chunk") => {
    const { id, revision, key } = asked(worker)[call];
    const data = { type, id, revision, generationMs: 1, chunk: { key }, message: "failed" };
    workers[worker].onmessage!.call(null as never, { data } as unknown as MessageEvent);
  };
  /** Asks for chunk `x`, its rejection kept as its value. */
  const generate = (x: number, priority: number, revision = 0) =>
    chunks
      .generate(
        SOURCE,
        { key: { x, z: 0, resolution: 8 }, coord: { x, z: 0 }, priority } as RuntimePlannedChunk,
        revision,
      )
      .then(
        ({ chunk }) => (chunk as unknown as { key: string }).key,
        (error: Error) => error.message,
      );
  return { chunks, workers, asked, answer, generate };
}

const xs = (requests: GenerateRequest[]) => requests.map(({ coordinate }) => coordinate.x);

test("chunks spread over the workers, the most urgent of the rest first", async () => {
  const { chunks, asked, answer, generate } = pool(2);
  const held = 2 * HELD_CHUNKS;
  const results = Array.from({ length: held + 3 }, (_, x) => generate(x, x));
  expect(asked(0).length).toBe(HELD_CHUNKS);
  expect(asked(1).length).toBe(HELD_CHUNKS);
  chunks.reprioritize([{ key: { x: held + 2, z: 0, resolution: 8 }, priority: -1 }], 0);
  // Room at one worker: it gets the one chunk that became the most urgent, and no more.
  answer(1, 0);
  expect(await results[1]).toBe("1:0:8");
  expect(asked(0).length).toBe(HELD_CHUNKS);
  expect(xs(asked(1).slice(HELD_CHUNKS))).toEqual([held + 2]);
  // A chunk that fails makes room too.
  answer(0, 0, "error");
  expect(await results[0]).toBe("failed");
  expect(xs(asked(0).slice(HELD_CHUNKS))).toEqual([held]);
  expect(chunks.queueDepth).toBe(held + 1);
});

test("a cancelled chunk never reaches a worker, or gives its place back", async () => {
  const { chunks, asked, answer, generate } = pool(1);
  const results = Array.from({ length: HELD_CHUNKS + 3 }, (_, x) => generate(x, x));
  const cancel = (x: number) => chunks.cancel([{ x, z: 0, resolution: 8 }], 0);
  cancel(HELD_CHUNKS);
  cancel(1);
  expect(await results[HELD_CHUNKS]).toContain("no longer desired");
  expect(await results[1]).toContain("no longer desired");
  // The worker has not said it dropped the one it held.
  expect(asked(0).length).toBe(HELD_CHUNKS);
  answer(0, 1, "dropped");
  expect(xs(asked(0).slice(HELD_CHUNKS))).toEqual([HELD_CHUNKS + 1]);
});

test("a new revision empties the queue and every worker learns of it and the plants' fit", async () => {
  const { chunks, workers, asked, answer, generate } = pool(2);
  const old = Array.from({ length: 2 * HELD_CHUNKS + 1 }, (_, x) => generate(x, x));
  chunks.setPlantFit(new Float32Array([1]));
  chunks.resetWorld(1);
  expect((await Promise.all(old)).every((message) => message.includes("older"))).toBe(true);
  for (const { sent } of workers) {
    expect(sent.slice(-2).map(({ type }) => type)).toEqual(["plants", "reset"]);
  }
  const fresh = generate(40, 0, 1);
  answer(0, 0, "dropped");
  expect(xs(asked(0).slice(HELD_CHUNKS))).toEqual([40]);
  answer(0, HELD_CHUNKS);
  expect(await fresh).toBe("40:0:8");
});

test("the far terrain is one worker's", () => {
  const { chunks, workers } = pool(3);
  for (let x = 0; x < 3; x++) void chunks.buildFar(SOURCE, { x, z: 0 }, new Int32Array(), false);
  expect(workers.map(({ sent }) => sent.length)).toEqual([3, 0, 0]);
});

test("the workers follow the cores and ?generationWorkers=", () => {
  expect([2, 4, 6, 8, 32].map((cores) => generationWorkers("", cores))).toEqual([1, 1, 2, 3, 3]);
  expect(generationWorkers("?generationWorkers=5", 2)).toBe(5);
  expect(generationWorkers("?generationWorkers=0", 16)).toBe(3);
});
