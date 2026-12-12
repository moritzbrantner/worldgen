import type { StorageLike } from "../settings/worldgenSettings";

/** Chunks within this many chunks (Chebyshev) of the player's are explored (#195). */
export const REVEAL_RADIUS = 2;

const STORAGE_PREFIX = "worldgen.map.explored.v1:";

/** The chunk owning world coordinate `value` along one axis, as `worldgen-runtime` streams them. */
export function chunkOf(value: number, chunkSize: number): number {
  return Math.floor((value + chunkSize * 0.5) / chunkSize);
}

export function chunkKey(x: number, z: number): string {
  return `${x},${z}`;
}

export function parseChunkKey(key: string): { x: number; z: number } | null {
  const [x, z, ...rest] = key.split(",").map(Number);
  if (rest.length > 0 || !Number.isInteger(x) || !Number.isInteger(z)) return null;
  return { x: x as number, z: z as number };
}

/**
 * The chunks the player has explored in one world (#195), kept per world key (`seed:…` or
 * `spec:…`) in `localStorage` so a reload keeps them. Not React state: the map reads it when it
 * draws.
 */
export class ExploredChunks {
  private readonly chunks = new Set<string>();
  private dirty = false;

  constructor(
    readonly world: string,
    private readonly storage: StorageLike | null,
  ) {
    const saved = readSaved(storage, world);
    for (const key of saved) this.chunks.add(key);
  }

  get size(): number {
    return this.chunks.size;
  }

  has(x: number, z: number): boolean {
    return this.chunks.has(chunkKey(x, z));
  }

  /** Every explored chunk. */
  *coords(): IterableIterator<{ x: number; z: number }> {
    for (const key of this.chunks) {
      const coord = parseChunkKey(key);
      if (coord) yield coord;
    }
  }

  /** Marks the chunks around chunk `(x, z)` explored; returns the ones that were not. */
  reveal(x: number, z: number, radius = REVEAL_RADIUS): Array<{ x: number; z: number }> {
    const revealed: Array<{ x: number; z: number }> = [];
    for (let dz = -radius; dz <= radius; dz++) {
      for (let dx = -radius; dx <= radius; dx++) {
        const key = chunkKey(x + dx, z + dz);
        if (this.chunks.has(key)) continue;
        this.chunks.add(key);
        revealed.push({ x: x + dx, z: z + dz });
      }
    }
    if (revealed.length > 0) this.dirty = true;
    return revealed;
  }

  /** Writes the explored chunks if they changed since the last save. */
  save(): void {
    if (!this.dirty || !this.storage) return;
    this.dirty = false;
    try {
      this.storage.setItem(STORAGE_PREFIX + this.world, JSON.stringify([...this.chunks]));
    } catch {
      // Storage full or refused: the map still shows this session's exploration.
    }
  }

  /** Forgets the world's exploration, here and in storage. */
  clear(): void {
    this.chunks.clear();
    this.dirty = false;
    try {
      this.storage?.removeItem(STORAGE_PREFIX + this.world);
    } catch {
      // Nothing saved to remove.
    }
  }

  /** The explored chunks' bounds in chunk coordinates, or `null` when none. */
  bounds(): { minX: number; maxX: number; minZ: number; maxZ: number } | null {
    let bounds: { minX: number; maxX: number; minZ: number; maxZ: number } | null = null;
    for (const { x, z } of this.coords()) {
      if (!bounds) bounds = { minX: x, maxX: x, minZ: z, maxZ: z };
      else {
        bounds.minX = Math.min(bounds.minX, x);
        bounds.maxX = Math.max(bounds.maxX, x);
        bounds.minZ = Math.min(bounds.minZ, z);
        bounds.maxZ = Math.max(bounds.maxZ, z);
      }
    }
    return bounds;
  }
}

function readSaved(storage: StorageLike | null, world: string): string[] {
  try {
    const raw = storage?.getItem(STORAGE_PREFIX + world);
    if (!raw) return [];
    const value: unknown = JSON.parse(raw);
    if (!Array.isArray(value)) return [];
    return value.filter(
      (key): key is string => typeof key === "string" && parseChunkKey(key) !== null,
    );
  } catch {
    return [];
  }
}
