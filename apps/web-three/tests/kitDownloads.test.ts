import { expect, test } from "bun:test";
import { KitDownloads, type KitReader } from "../src/render/compositionProtocol";

const rock = "scenes/limestone-rocks.kit.block-3/lod1.gltf";

test("kit stages share a download limit and recover transient LOD failures", async () => {
  const calls = new Map<string, number>();
  let active = 0;
  let peak = 0;
  const server = Bun.serve({
    hostname: "127.0.0.1",
    port: 0,
    async fetch(request) {
      const path = new URL(request.url).pathname;
      const attempt = (calls.get(path) ?? 0) + 1;
      calls.set(path, attempt);
      active++;
      peak = Math.max(peak, active);
      await Bun.sleep(5);
      active--;
      if (path.endsWith(rock) && attempt === 1) return new Response(null, { status: 503 });
      if (path.endsWith("missing.bin")) return new Response(null, { status: 404 });
      if (path.endsWith("busy.bin")) return new Response(null, { status: 500 });
      return new Response("asset");
    },
  });
  const files = new Set<string>();
  const missing = new Set<string>();
  const reader: KitReader = {
    kitReleases: () => ["limestone-rocks", "greyhaven-trees"],
    plantReleases: () => [],
    kitNeeds(release) {
      const done = (path: string) =>
        files.has(release + "/" + path) || missing.has(release + "/" + path);
      if (!done("manifest.json")) return ["manifest.json"];
      return [
        ...Array.from({ length: 28 }, (_, i) => i + ".bin"),
        ...(release === "limestone-rocks" ? [rock] : ["missing.bin", "busy.bin"]),
      ].filter((path) => !done(path));
    },
    addKitFile: (release, path) => files.add(release + "/" + path),
    kitFileMissing: (release, path) => missing.add(release + "/" + path),
    kitErrors: () => [...missing],
    plantFit: () => new Float32Array(),
    hasForest: () => false,
  };
  try {
    const result = await new KitDownloads(
      reader,
      () => false,
      () => {},
    ).read({ root: server.url.href, forest: true, rocks: true, ground: false });
    expect(files.has("limestone-rocks/" + rock)).toBe(true);
    expect(peak).toBeLessThanOrEqual(16);
    expect(peak).toBeGreaterThan(1);
    expect(calls.get("/limestone-rocks/" + rock)).toBe(2);
    expect(calls.get("/greyhaven-trees/missing.bin")).toBe(1);
    expect(calls.get("/greyhaven-trees/busy.bin")).toBe(3);
    expect(result.errors.join(" ")).toContain("404");
    expect(result.errors.join(" ")).toContain("500");
    expect(missing.size).toBe(2);
  } finally {
    server.stop(true);
  }
});

test("a plant is fetched when a chunk first grows it, and again after a lost connection", async () => {
  const asked: string[] = [];
  let online = true;
  const server = Bun.serve({
    hostname: "127.0.0.1",
    port: 0,
    fetch(request) {
      asked.push(new URL(request.url).pathname);
      return online ? new Response("asset") : new Response(null, { status: 404 });
    },
  });
  const grown: string[] = [];
  const files = new Set<string>();
  const missing: string[] = [];
  const waiting = () => grown.filter((path) => !files.has(path));
  const reader: KitReader = {
    kitReleases: () => ["greyhaven-trees"],
    plantReleases: () => (waiting().length > 0 ? ["greyhaven-trees"] : []),
    kitNeeds: () => ["manifest.json", ...grown].filter((path) => !files.has(path)),
    addKitFile: (_, path) => files.add(path),
    kitFileMissing: (_, path) => missing.push(path),
    kitErrors: () => [],
    plantFit: () => new Float32Array(),
    hasForest: () => true,
  };
  const settled = async (requests: number) => {
    while (asked.length < requests) await Bun.sleep(1);
    await Bun.sleep(10);
  };
  try {
    const kits = new KitDownloads(
      reader,
      () => false,
      () => {},
    );
    kits.more();
    await kits.read({ root: server.url.href, forest: true, rocks: false, ground: false });
    expect(asked).toEqual(["/greyhaven-trees/manifest.json"]);
    kits.more();
    grown.push("oak.gltf");
    kits.more();
    // The next chunk grows another while the first is on its way.
    grown.push("beech.gltf");
    kits.more();
    await settled(3);
    expect(asked.slice(1)).toEqual(["/greyhaven-trees/oak.gltf", "/greyhaven-trees/beech.gltf"]);
    online = false;
    grown.push("spruce.gltf");
    kits.more();
    await settled(4);
    expect(files.has("spruce.gltf")).toBe(false);
    online = true;
    kits.more();
    await settled(5);
    expect(files.has("spruce.gltf")).toBe(true);
    expect(missing).toEqual([]);
  } finally {
    server.stop(true);
  }
});
