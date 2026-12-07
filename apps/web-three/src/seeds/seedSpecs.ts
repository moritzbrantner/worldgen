import type {
  Bounds,
  ChangedRegion,
  Layer,
  ReviewLedger,
  Scale,
  SeedNode,
  SeedSpec,
  SeedValue,
} from "./types";

/**
 * Saved seed specs: the one store of hierarchical seeds in the browser. Each
 * entry keeps the spec and its review ledger in the `docs/seeds.md` JSON
 * formats, unchanged. The settings session holds only which entry is active.
 */
export const SEED_SPEC_STORE_KEY = "worldgen.seed_specs";
export const SEED_SPEC_STORE_VERSION = 1;

export type SavedSeedSpec = {
  /** Stable store key; the active-spec setting refers to it. */
  id: string;
  name: string;
  spec: SeedSpec;
  ledger: ReviewLedger;
};

type StoreDocument = { version: number; specs: SavedSeedSpec[] };

export type StorageLike = Pick<Storage, "getItem" | "setItem" | "removeItem">;

export type SeedSpecStoreSnapshot = {
  specs: readonly SavedSeedSpec[];
  notices: readonly string[];
  persistent: boolean;
};

const ID_PATTERN = /^[a-z0-9][a-z0-9_.-]{0,63}$/;

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isSavedSpec(value: unknown): value is SavedSeedSpec {
  return (
    isRecord(value) &&
    typeof value.id === "string" &&
    ID_PATTERN.test(value.id) &&
    typeof value.name === "string" &&
    isRecord(value.spec) &&
    typeof value.spec.version === "number" &&
    isRecord(value.spec.world) &&
    isRecord(value.ledger) &&
    typeof value.ledger.version === "number" &&
    Array.isArray(value.ledger.artifacts)
  );
}

function errorText(reason: unknown): string {
  return reason instanceof Error ? reason.message : String(reason);
}

/** Saved specs in `localStorage`, or in memory when storage is unavailable. */
export class SeedSpecStore {
  #storage: StorageLike | null;
  #specs: SavedSeedSpec[] = [];
  readonly #notices: string[] = [];
  readonly #listeners = new Set<() => void>();
  #snapshot: SeedSpecStoreSnapshot;

  constructor(storage: StorageLike | null) {
    this.#storage = storage;
    this.#load();
    this.#snapshot = this.#read();
  }

  subscribe = (listener: () => void): (() => void) => {
    this.#listeners.add(listener);
    return () => this.#listeners.delete(listener);
  };

  getSnapshot = (): SeedSpecStoreSnapshot => this.#snapshot;

  get(id: string): SavedSeedSpec | undefined {
    return this.#specs.find((entry) => entry.id === id);
  }

  /** Adds or replaces one entry by id. */
  save(entry: SavedSeedSpec): void {
    if (!ID_PATTERN.test(entry.id)) throw new Error(`invalid saved spec id ${entry.id}`);
    const index = this.#specs.findIndex((existing) => existing.id === entry.id);
    if (index < 0) this.#specs.push(entry);
    else this.#specs[index] = entry;
    this.#specs.sort((left, right) => left.id.localeCompare(right.id));
    this.#commit();
  }

  remove(id: string): void {
    this.#specs = this.#specs.filter((entry) => entry.id !== id);
    this.#commit();
  }

  /** A fresh id for `name`, unique in the store. */
  freshId(name: string): string {
    const base =
      name
        .toLowerCase()
        .replace(/[^a-z0-9_.-]+/g, "-")
        .replace(/^[^a-z0-9]+/, "")
        .slice(0, 56)
        .replace(/-+$/, "") || "spec";
    let id = base;
    for (let suffix = 2; this.get(id); suffix += 1) id = `${base}-${suffix}`;
    return id;
  }

  #load(): void {
    if (!this.#storage) {
      this.#notices.push(
        "Browser storage is unavailable; seed specs last for this page load only.",
      );
      return;
    }
    let raw: string | null;
    try {
      raw = this.#storage.getItem(SEED_SPEC_STORE_KEY);
    } catch {
      this.#notices.push("Saved seed specs could not be read.");
      return;
    }
    if (raw === null) return;
    try {
      const document = JSON.parse(raw) as unknown;
      if (!isRecord(document) || document.version !== SEED_SPEC_STORE_VERSION) {
        throw new Error(
          `unsupported store version ${String(isRecord(document) && document.version)}`,
        );
      }
      const specs = Array.isArray(document.specs) ? document.specs : [];
      for (const entry of specs) {
        if (isSavedSpec(entry)) this.#specs.push(entry);
        else this.#notices.push("A saved seed spec was malformed and is ignored.");
      }
    } catch (reason) {
      // Kept on disk untouched until the next save, so nothing is lost by reading it.
      this.#notices.push(`Saved seed specs were unreadable (${errorText(reason)}).`);
    }
  }

  #commit(): void {
    if (this.#storage) {
      const document: StoreDocument = { version: SEED_SPEC_STORE_VERSION, specs: this.#specs };
      try {
        this.#storage.setItem(SEED_SPEC_STORE_KEY, JSON.stringify(document));
      } catch (reason) {
        this.#storage = null;
        this.#notices.push(
          `Saving seed specs failed (${errorText(reason)}); changes last for this page load only.`,
        );
      }
    }
    this.#snapshot = this.#read();
    for (const listener of this.#listeners) listener();
  }

  #read(): SeedSpecStoreSnapshot {
    return {
      specs: [...this.#specs],
      notices: [...this.#notices],
      persistent: this.#storage !== null,
    };
  }
}

// Spec edits. Pure: each returns a new spec and leaves its input unchanged.

export function findNode(spec: SeedSpec, id: string): SeedNode | undefined {
  const visit = (node: SeedNode): SeedNode | undefined =>
    node.id === id ? node : node.children?.map(visit).find(Boolean);
  return visit(spec.world);
}

function editNode(spec: SeedSpec, id: string, change: (node: SeedNode) => void): SeedSpec {
  const next = structuredClone(spec);
  const node = findNode(next, id);
  if (!node) throw new Error(`unknown seed node ${id}`);
  change(node);
  return next;
}

/** Pins the node seed, or clears the pin with `undefined`. The world keeps its seed. */
export function setNodeSeed(spec: SeedSpec, id: string, seed: SeedValue | undefined): SeedSpec {
  return editNode(spec, id, (node) => {
    if (seed !== undefined) node.seed = seed;
    else if (node.scale !== "world") delete node.seed;
  });
}

/** Pins one layer's seed, or clears the pin with `undefined`. */
export function setLayerPin(
  spec: SeedSpec,
  id: string,
  layer: Layer,
  seed: SeedValue | undefined,
): SeedSpec {
  return editNode(spec, id, (node) => {
    const layers: Partial<Record<Layer, SeedValue>> = { ...node.layers };
    if (seed !== undefined) layers[layer] = seed;
    else delete layers[layer];
    if (Object.keys(layers).length > 0) node.layers = layers;
    else delete node.layers;
  });
}

export function addArea(
  spec: SeedSpec,
  parent: string,
  area: { id: string; scale: Scale; bounds: Bounds },
): SeedSpec {
  return editNode(spec, parent, (node) => {
    node.children = [...(node.children ?? []), { ...area }];
  });
}

export function removeArea(spec: SeedSpec, id: string): SeedSpec {
  if (spec.world.id === id) throw new Error("the world cannot be removed");
  const next = structuredClone(spec);
  const prune = (node: SeedNode) => {
    if (!node.children) return;
    node.children = node.children.filter((child) => child.id !== id);
    if (node.children.length === 0) delete node.children;
    else node.children.forEach(prune);
  };
  prune(next.world);
  return next;
}

/** Whether two specs are the same document, ignoring key order. */
export function sameSpec(left: SeedSpec, right: SeedSpec): boolean {
  return canonicalJson(left) === canonicalJson(right);
}

function canonicalJson(value: unknown): string {
  if (Array.isArray(value)) return `[${value.map(canonicalJson).join(",")}]`;
  if (isRecord(value)) {
    return `{${Object.keys(value)
      .filter((key) => value[key] !== undefined)
      .sort()
      .map((key) => `${JSON.stringify(key)}:${canonicalJson(value[key])}`)
      .join(",")}}`;
  }
  return JSON.stringify(value);
}

const SEED_MAX = (1n << 64n) - 1n;

/**
 * Reads a seed typed by the author: decimal or `0x` hexadecimal, 64 bits. Returns the
 * canonical `"0x…"` form (16 hexadecimal digits) worldgen writes, since JavaScript numbers
 * cannot hold every 64-bit key.
 */
export function parseSeedInput(text: string): string | undefined {
  const trimmed = text.trim();
  if (!/^(0x[0-9a-f]{1,16}|\d{1,20})$/i.test(trimmed)) return undefined;
  const value = BigInt(trimmed);
  return value <= SEED_MAX ? `0x${value.toString(16).padStart(16, "0")}` : undefined;
}

/** A saved or resolved seed in the canonical `"0x…"` form. */
export function formatSeed(value: SeedValue): string {
  return parseSeedInput(String(value)) ?? String(value);
}

const EVERYWHERE: Bounds = { min: [-2147483648, -2147483648], max: [2147483647, 2147483647] };

/** The world-space areas a review regenerates, for chunk invalidation. */
export function regionAreas(regions: readonly ChangedRegion[]): Bounds[] {
  return regions.map((region) => region.area ?? EVERYWHERE);
}

/** A short description of one changed area. */
export function describeArea(area: Bounds | null): string {
  if (!area) return "whole world";
  const span = (min: number, max: number) =>
    min <= -2147483648 && max >= 2147483647 ? "all" : `${min}…${max}`;
  return `x ${span(area.min[0], area.max[0])}, z ${span(area.min[1], area.max[1])}`;
}
