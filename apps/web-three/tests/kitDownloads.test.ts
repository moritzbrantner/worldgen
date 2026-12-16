import { expect, test } from "bun:test";
import { fetchKits, type KitReader } from "../src/render/compositionProtocol";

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
    const result = await fetchKits(
      reader,
      { root: server.url.href, forest: true, rocks: true, ground: false },
      () => false,
      () => {},
    );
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
