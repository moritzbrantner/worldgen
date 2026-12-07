import { describe, expect, test } from "bun:test";
import {
  addArea,
  findNode,
  formatSeed,
  parseSeedInput,
  regionAreas,
  removeArea,
  sameSpec,
  SEED_SPEC_STORE_KEY,
  SeedSpecStore,
  setLayerPin,
  setNodeSeed,
  type SavedSeedSpec,
  type StorageLike,
} from "../src/seeds/seedSpecs";
import type { SeedSpec } from "../src/seeds/types";

class MemoryStorage implements StorageLike {
  readonly items = new Map<string, string>();
  getItem(key: string): string | null {
    return this.items.get(key) ?? null;
  }
  setItem(key: string, value: string): void {
    this.items.set(key, value);
  }
  removeItem(key: string): void {
    this.items.delete(key);
  }
}

class FullStorage extends MemoryStorage {
  override setItem(): void {
    throw new Error("QuotaExceededError");
  }
}

// The `docs/seeds.md` example, as saved.
const SPEC: SeedSpec = {
  version: 1,
  world: {
    id: "world",
    scale: "world",
    seed: 1592590337,
    children: [
      {
        id: "greyhaven",
        scale: "region",
        seed: "0x00a1b2c3",
        layers: { scatter: 7 },
        bounds: { min: [0, 0], max: [4096, 4096] },
      },
    ],
  },
};

const LEDGER = {
  version: 1,
  artifacts: [{ node: "world", layer: "terrain" as const, fingerprint: "0x0000000000000001" }],
};

function entry(id: string, spec: SeedSpec = SPEC): SavedSeedSpec {
  return { id, name: id, spec, ledger: LEDGER };
}

describe("saved seed specs", () => {
  test("entries round-trip in the saved formats, unchanged", () => {
    const storage = new MemoryStorage();
    const store = new SeedSpecStore(storage);
    store.save(entry("greyhaven"));
    const saved = JSON.parse(storage.getItem(SEED_SPEC_STORE_KEY) ?? "{}");
    expect(saved.version).toBe(1);
    // The spec is stored verbatim: the hex seed string stays a string.
    expect(saved.specs[0].spec).toEqual(SPEC);
    expect(saved.specs[0].ledger).toEqual(LEDGER);

    const reloaded = new SeedSpecStore(storage);
    expect(reloaded.get("greyhaven")?.spec).toEqual(SPEC);
    expect(reloaded.getSnapshot()).toMatchObject({ notices: [], persistent: true });
  });

  test("replacing, removing and fresh ids", () => {
    const store = new SeedSpecStore(new MemoryStorage());
    let notified = 0;
    store.subscribe(() => (notified += 1));
    store.save(entry("b"));
    store.save(entry("a"));
    store.save({ ...entry("b"), name: "renamed" });
    expect(store.getSnapshot().specs.map((spec) => [spec.id, spec.name])).toEqual([
      ["a", "a"],
      ["b", "renamed"],
    ]);
    expect(store.freshId("A")).toBe("a-2");
    expect(store.freshId("Seed “green hills”")).toBe("seed-green-hills");
    expect(store.freshId("!!!")).toBe("spec");
    store.remove("a");
    expect(store.get("a")).toBeUndefined();
    expect(notified).toBe(4);
    expect(() => store.save(entry("Bad Id"))).toThrow();
  });

  test("unreadable or malformed saves are reported, not fatal", () => {
    const storage = new MemoryStorage();
    storage.setItem(SEED_SPEC_STORE_KEY, "{not json");
    expect(new SeedSpecStore(storage).getSnapshot().notices[0]).toContain("unreadable");
    storage.setItem(SEED_SPEC_STORE_KEY, JSON.stringify({ version: 9, specs: [] }));
    expect(new SeedSpecStore(storage).getSnapshot().notices[0]).toContain("version 9");
    storage.setItem(
      SEED_SPEC_STORE_KEY,
      JSON.stringify({ version: 1, specs: [entry("ok"), { id: "broken" }] }),
    );
    const store = new SeedSpecStore(storage);
    expect(store.getSnapshot().specs.map((spec) => spec.id)).toEqual(["ok"]);
    expect(store.getSnapshot().notices).toHaveLength(1);
  });

  test("without usable storage the store keeps specs for the page load", () => {
    const store = new SeedSpecStore(new FullStorage());
    store.save(entry("a"));
    expect(store.get("a")).toBeDefined();
    expect(store.getSnapshot().persistent).toBe(false);
    expect(new SeedSpecStore(null).getSnapshot().persistent).toBe(false);
  });
});

describe("spec edits", () => {
  test("pins and clears node and layer seeds without touching the input", () => {
    const pinned = setLayerPin(setNodeSeed(SPEC, "greyhaven", 42), "greyhaven", "terrain", 9);
    expect(findNode(pinned, "greyhaven")).toMatchObject({
      seed: 42,
      layers: { scatter: 7, terrain: 9 },
    });
    expect(findNode(SPEC, "greyhaven")?.seed).toBe("0x00a1b2c3");

    const cleared = setLayerPin(
      setLayerPin(setNodeSeed(pinned, "greyhaven", undefined), "greyhaven", "terrain", undefined),
      "greyhaven",
      "scatter",
      undefined,
    );
    const node = findNode(cleared, "greyhaven");
    expect(node && "seed" in node).toBe(false);
    expect(node && "layers" in node).toBe(false);
    // The world always keeps its explicit seed.
    expect(setNodeSeed(SPEC, "world", undefined).world.seed).toBe(1592590337);
  });

  test("adds and removes areas", () => {
    const added = addArea(SPEC, "greyhaven", {
      id: "harbour",
      scale: "subregion",
      bounds: { min: [0, 0], max: [256, 256] },
    });
    expect(findNode(added, "harbour")?.scale).toBe("subregion");
    expect(sameSpec(removeArea(added, "harbour"), SPEC)).toBe(true);
    expect(sameSpec(added, SPEC)).toBe(false);
    expect(() => removeArea(SPEC, "world")).toThrow();
  });

  test("seed input accepts decimal and 0x hexadecimal 64-bit values", () => {
    expect(parseSeedInput("0x00A1b2c3")).toBe("0x0000000000a1b2c3");
    expect(parseSeedInput(" 4294967296 ")).toBe("0x0000000100000000");
    expect(parseSeedInput("18446744073709551615")).toBe("0xffffffffffffffff");
    expect(parseSeedInput("0xFFFFFFFFFFFFFFFF")).toBe("0xffffffffffffffff");
    for (const bad of [
      "18446744073709551616",
      "-1",
      "0x",
      "0x1ffffffffffffffff",
      "green",
      "1.5",
      "",
    ]) {
      expect(parseSeedInput(bad)).toBeUndefined();
    }
    expect(formatSeed(7)).toBe("0x0000000000000007");
    expect(formatSeed("0x00a1b2c3")).toBe("0x0000000000a1b2c3");
  });

  test("changed regions become chunk invalidation areas", () => {
    const area = { min: [0, 0] as [number, number], max: [64, 64] as [number, number] };
    expect(
      regionAreas([
        { layer: "terrain", area },
        { layer: "erosion", area: null },
      ]),
    ).toEqual([area, { min: [-2147483648, -2147483648], max: [2147483647, 2147483647] }]);
  });
});
