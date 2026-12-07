import { describe, expect, test } from "bun:test";
import {
  backendFailureText,
  backendOrder,
  NoGraphicsBackendError,
  retryOnFreshCanvas,
  startBackend,
} from "../src/render/backend";
import { INSTANCE_FLOATS, packInstances, ShownChunks } from "../src/render/lane";
import { linearFromHex, sceneLighting, timeOfDay } from "../src/render/sceneLighting";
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
    expect(backendFailureText("webgpu", attempts)).toContain("?renderer=webgl2");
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

  test("scenery packs five floats an instance", () => {
    const packed = packInstances([
      { position: [1, 2, 3], rotation: 0.5, scale: 1.5 },
      { position: [4, 5, 6], rotation: 1, scale: 2 },
    ]);
    expect(packed.length).toBe(2 * INSTANCE_FLOATS);
    expect([...packed]).toEqual([1, 2, 3, 0.5, 1.5, 4, 5, 6, 1, 2]);
  });
});

describe("scene lighting", () => {
  test("both lanes get one composition from the time of day", () => {
    expect(timeOfDay("")).toBe(0.35);
    expect(timeOfDay("?time=1.25")).toBe(0.25);
    const noon = sceneLighting(0.25);
    expect(noon.toSun[1]).toBeGreaterThan(0.7);
    expect(Math.hypot(...noon.toSun)).toBeCloseTo(1, 6);
    // Never below 0.12 of its height: the world stays lit.
    expect(sceneLighting(0.75).toSun[1]).toBeGreaterThan(0.1);
    expect(sceneLighting(0.75).sunIlluminance).toBeLessThan(noon.sunIlluminance);
    expect(linearFromHex(0xffffff)).toEqual([1, 1, 1]);
    expect(linearFromHex(0x000000)).toEqual([0, 0, 0]);
  });
});
