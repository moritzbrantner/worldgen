import { describe, expect, test } from "bun:test";
import {
  backendFailure,
  backendOrder,
  NoGraphicsBackendError,
  retryOnFreshCanvas,
  startBackend,
} from "../src/render/backend";
import { ShownChunks } from "../src/render/lane";
import { clockHour, linearFromHex } from "../src/render/sceneLighting";
import type { StreamedChunk } from "../src/world/activeChunks";
import type { ChunkSnapshot } from "../src/world/types";

/** A WebGL 2 probe canvas with the extensions the port needs, or none at all. */
function canvas(webgl2: boolean) {
  return () =>
    ({
      getContext: () =>
        webgl2
          ? {
              getExtension: (name: string) =>
                name === "WEBGL_lose_context" ? { loseContext() {} } : {},
            }
          : null,
    }) as unknown as HTMLCanvasElement;
}

const lanes = {
  webgpu: async () => "render-engine on WebGPU",
  webgl2: async () => "three-lighting on WebGL 2",
};

describe("backend selection (#123)", () => {
  test("auto tries WebGPU, then WebGL 2", () => {
    expect(backendOrder("auto")).toEqual(["webgpu", "webgl2"]);
    expect(backendOrder("webgpu")).toEqual(["webgpu"]);
    expect(backendOrder("webgl2")).toEqual(["webgl2"]);
  });

  test("automatic selection avoids corrupt geometry on Windows Firefox only", async () => {
    const windows =
      "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:159.0) Gecko/20100101 Firefox/159.0";
    const gpu = { requestAdapter: async () => ({}) };
    const probes = { navigator: { userAgent: windows, gpu }, createCanvas: canvas(true) };
    expect((await startBackend("auto", lanes, probes)).backend).toBe("webgl2");
    expect((await startBackend("webgpu", lanes, probes)).backend).toBe("webgpu");
    const fallback = await startBackend("auto", lanes, { ...probes, createCanvas: canvas(false) });
    expect(fallback.backend).toBe("webgpu");
    expect(fallback.attempts[0]?.backend).toBe("webgl2");
    for (const userAgent of [
      "Mozilla/5.0 (X11; Linux x86_64; rv:159.0) Gecko/20100101 Firefox/159.0",
      "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/159.0.0.0 Safari/537.36",
    ]) {
      const other = { ...probes, navigator: { userAgent, gpu } };
      expect((await startBackend("auto", lanes, other)).backend).toBe("webgpu");
    }
  });

  test("WebGPU starts where the browser has an adapter", async () => {
    const started = await startBackend("auto", lanes, {
      navigator: { gpu: { requestAdapter: async () => ({}) } },
      createCanvas: canvas(true),
    });
    expect(started.backend).toBe("webgpu");
    expect(started.attempts).toEqual([]);
  });

  test("without WebGPU, auto falls back to WebGL 2 and keeps the reason", async () => {
    const started = await startBackend("auto", lanes, {
      navigator: {},
      createCanvas: canvas(true),
    });
    expect(started.backend).toBe("webgl2");
    expect(started.value).toBe("three-lighting on WebGL 2");
    expect(started.attempts).toHaveLength(1);
    expect(started.attempts[0]?.backend).toBe("webgpu");
    expect(started.attempts[0]?.reason).toContain("navigator.gpu");
  });

  test("a WebGPU lane that throws while starting falls back too", async () => {
    const started = await startBackend(
      "auto",
      {
        webgpu: async () => {
          throw new Error("WebGPU device request failed: lost");
        },
        webgl2: lanes.webgl2,
      },
      { navigator: { gpu: { requestAdapter: async () => ({}) } }, createCanvas: canvas(true) },
    );
    expect(started.backend).toBe("webgl2");
    expect(started.attempts[0]?.reason).toContain("device request failed");
  });

  test("webgpu alone fails with every reason when WebGPU is missing", async () => {
    const failure = await startBackend("webgpu", lanes, {
      navigator: {},
      createCanvas: canvas(true),
    }).catch((error: unknown) => error);
    expect(failure).toBeInstanceOf(NoGraphicsBackendError);
    const attempts = (failure as NoGraphicsBackendError).attempts;
    expect(attempts.map((attempt) => attempt.backend)).toEqual(["webgpu"]);
    const shown = backendFailure("webgpu", attempts, "", false);
    expect(shown.title).toBe("WebGPU did not start");
    expect(shown.steps.join()).toContain("automatic renderer");
    expect(shown.details.join()).toContain(attempts[0]!.reason);
  });

  test("a failure tells a browser without graphics from graphics lost while drawing", () => {
    const attempts = [
      { backend: "webgpu" as const, reason: "no WebGPU adapter" },
      { backend: "webgl2" as const, reason: "no WebGL 2 context" },
    ];
    const none = backendFailure("auto", attempts, "", false);
    expect(none.steps.join()).toContain("hardware acceleration");
    expect(none.details).toEqual(["WebGPU: no WebGPU adapter; WebGL 2: no WebGL 2 context"]);
    const lost = backendFailure("auto", [], "context lost", true);
    expect(lost.title).not.toBe(none.title);
    expect(lost.details).toEqual(["context lost"]);
  });

  test("a spoiled canvas asks for a fresh one on auto only", () => {
    const spoiled = [{ backend: "webgpu" as const, reason: "canvas surface: configure failed" }];
    expect(retryOnFreshCanvas("auto", spoiled)).toBe(true);
    expect(retryOnFreshCanvas("webgpu", spoiled)).toBe(false);
    expect(retryOnFreshCanvas("auto", [{ backend: "webgpu", reason: "no WebGPU adapter" }])).toBe(
      false,
    );
  });
});

function chunk(x: number): StreamedChunk {
  return {
    snapshot: { coord: { x, z: 0 } } as unknown as ChunkSnapshot,
    lod: 0,
    collision: false,
  };
}

describe("shown chunks", () => {
  test("ids live as long as the same snapshot is shown", () => {
    const shown = new ShownChunks();
    const [a, b, c] = [chunk(0), chunk(1), chunk(2)];
    const first = shown.diff([a, b]);
    expect(first.added.map(([id]) => id)).toEqual([1, 2]);
    expect(first.removed).toEqual([]);
    const second = shown.diff([b, c]);
    expect(second.removed).toEqual([1]);
    expect(second.added.map(([id, snapshot]) => [id, snapshot])).toEqual([[3, c.snapshot]]);
    // Unchanged: nothing to do.
    expect(shown.diff([c, b])).toEqual({ added: [], removed: [] });
    // A regenerated chunk is a new snapshot: a new id.
    const regenerated = chunk(1);
    const third = shown.diff([regenerated, c]);
    expect(third.removed).toEqual([2]);
    expect(third.added.map(([id]) => id)).toEqual([4]);
    expect(shown.size).toBe(2);
  });
});

describe("scene lighting", () => {
  test("the page's clock is ?hour= or ?time=, else the preset's own hour", () => {
    expect(clockHour("")).toBeNaN();
    expect(clockHour("?hour=17.5")).toBe(17.5);
    expect(clockHour("?time=1.25")).toBe(6);
    expect(clockHour("?hour=x&time=0.5")).toBe(12);
    expect(linearFromHex(0xffffff)).toEqual([1, 1, 1]);
    expect(linearFromHex(0x000000)).toEqual([0, 0, 0]);
  });
});
