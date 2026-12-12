import type { StorageLike } from "../settings/worldgenSettings";
import type { WorldSource } from "../world/types";
import { chunkKey, chunkOf, ExploredChunks } from "./explored";
import type { MapTileRequest, MapTileResponse } from "./mapTile.worker";
import type { MapPoseState } from "./pose";

/** How many tile requests wait in the worker at once: it draws one while the next waits. */
const IN_FLIGHT = 2;
/** Seconds between saves of the explored chunks. */
const SAVE_EVERY = 2;

/** The explored chunks without a tile and not asked for, nearest to chunk `(x, z)` first. */
export function nextTileRequests(
  missing: Iterable<{ x: number; z: number }>,
  around: { x: number; z: number },
  limit: number,
): Array<{ x: number; z: number }> {
  if (limit <= 0) return [];
  return [...missing]
    .map((coord) => ({
      coord,
      distance: Math.max(Math.abs(coord.x - around.x), Math.abs(coord.z - around.z)),
      ring: Math.hypot(coord.x - around.x, coord.z - around.z),
    }))
    .sort(
      (a, b) =>
        a.distance - b.distance ||
        a.ring - b.ring ||
        a.coord.z - b.coord.z ||
        a.coord.x - b.coord.x,
    )
    .slice(0, limit)
    .map(({ coord }) => coord);
}

/** A tile the page can draw: a `pixels × pixels` canvas of the chunk's map. */
export type MapTileImage = CanvasImageSource;

/**
 * The map of one world (#195): the chunks the player explored, kept per world key, and their tiles,
 * which a worker draws in Rust from the same generation the world streams. The maps draw from it a
 * few times a second; nothing here runs in the 3D frame.
 */
export class WorldMap {
  readonly explored: ExploredChunks;
  chunkSize = 64;
  pixels = 32;
  private ready = false;
  private readonly worker: Worker;
  private readonly tiles = new Map<string, MapTileImage>();
  private readonly asked = new Set<string>();
  private readonly failed = new Set<string>();
  private source: WorldSource;
  /** Counts `setSource`'s edits: answers to an older one are dropped. */
  private revision = 0;
  private sinceSave = 0;
  /** Bumped whenever a tile or explored chunk is added: the maps redraw when it moved. */
  version = 0;
  /** Worker milliseconds per tile, the latest 64 (diagnostics, the PR's cost report). */
  readonly tileMs: number[] = [];

  constructor(
    readonly world: string,
    source: WorldSource,
    storage: StorageLike | null,
    private readonly makeTile: (rgba: Uint8Array, pixels: number) => MapTileImage = canvasTile,
  ) {
    this.source = source;
    this.explored = new ExploredChunks(world, storage);
    this.worker = new Worker(new URL("./mapTile.worker.ts", import.meta.url), { type: "module" });
    this.worker.onmessage = ({ data }: MessageEvent<MapTileResponse>) => this.receive(data);
  }

  /** The same world's source again after a seed edit: its tiles are drawn anew. */
  setSource(source: WorldSource): void {
    if (JSON.stringify(source) === JSON.stringify(this.source)) return;
    this.source = source;
    this.revision++;
    this.tiles.clear();
    this.asked.clear();
    this.failed.clear();
    this.version++;
  }

  tile(x: number, z: number): MapTileImage | undefined {
    return this.tiles.get(chunkKey(x, z));
  }

  get tileCount(): number {
    return this.tiles.size;
  }

  /** Reveals the chunks around the pose, asks for missing tiles and saves now and then. */
  tick(pose: MapPoseState, seconds: number): void {
    if (pose.known && this.ready) {
      const x = chunkOf(pose.x, this.chunkSize);
      const z = chunkOf(pose.z, this.chunkSize);
      if (this.explored.reveal(x, z).length > 0) this.version++;
      this.request({ x, z });
    }
    this.sinceSave += seconds;
    if (this.sinceSave >= SAVE_EVERY) {
      this.sinceSave = 0;
      this.explored.save();
    }
  }

  dispose(): void {
    this.explored.save();
    this.worker.terminate();
  }

  private request(around: { x: number; z: number }): void {
    const missing = [...this.explored.coords()].filter((coord) => {
      const key = chunkKey(coord.x, coord.z);
      return !this.tiles.has(key) && !this.asked.has(key) && !this.failed.has(key);
    });
    for (const coord of nextTileRequests(missing, around, IN_FLIGHT - this.asked.size)) {
      this.asked.add(chunkKey(coord.x, coord.z));
      const request: MapTileRequest = {
        type: "tile",
        revision: this.revision,
        source: this.source,
        x: coord.x,
        z: coord.z,
      };
      this.worker.postMessage(request);
    }
  }

  private receive(data: MapTileResponse): void {
    if (data.type === "ready") {
      this.chunkSize = data.chunkSize;
      this.pixels = data.pixels;
      this.ready = true;
      return;
    }
    // A tile of the source before an edit.
    if (data.revision !== this.revision) return;
    const key = chunkKey(data.x, data.z);
    if (!this.asked.delete(key)) return;
    if (data.type === "error") {
      console.warn(`Map tile ${key} failed`, data.message);
      this.failed.add(key);
      return;
    }
    this.tiles.set(key, this.makeTile(data.rgba, this.pixels));
    this.tileMs.push(data.tileMs);
    if (this.tileMs.length > 64) this.tileMs.shift();
    this.version++;
  }
}

function canvasTile(rgba: Uint8Array, pixels: number): MapTileImage {
  const canvas = document.createElement("canvas");
  canvas.width = pixels;
  canvas.height = pixels;
  const context = canvas.getContext("2d");
  if (context) {
    const image = new ImageData(new Uint8ClampedArray(rgba.buffer as ArrayBuffer), pixels, pixels);
    context.putImageData(image, 0, 0);
  }
  return canvas;
}
