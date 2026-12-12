import init, {
  map_chunk_size,
  map_tile,
  map_tile_pixels,
  SeededChunkGenerator,
} from "../generated/worldgen_wasm/worldgen_wasm.js";
import type { WorldSource } from "../world/types";

/** One chunk's map tile (#195), drawn in Rust (`worldgen_core::MapTile`). */
/** `revision` counts the world's seed edits; the answer echoes it. */
export type MapTileRequest = {
  type: "tile";
  revision: number;
  source: WorldSource;
  x: number;
  z: number;
};

export type MapTileResponse =
  | { type: "ready"; chunkSize: number; pixels: number }
  | {
      type: "tile";
      revision: number;
      x: number;
      z: number;
      rgba: Uint8Array;
      tileMs: number;
    }
  | { type: "error"; revision: number; x: number; z: number; message: string };

function send(message: MapTileResponse, transfer: Transferable[] = []) {
  (
    globalThis as unknown as { postMessage: (value: unknown, items: Transferable[]) => void }
  ).postMessage(message, transfer);
}

const ready = init().then(() => {
  send({ type: "ready", chunkSize: map_chunk_size(), pixels: map_tile_pixels() });
});

// One resolved seed tree, kept while consecutive requests share its spec.
let seeded: { spec: string; generator: SeededChunkGenerator } | undefined;

function tile(source: WorldSource, x: number, z: number): Uint8Array {
  const size = map_chunk_size();
  const pixels = map_tile_pixels();
  if (source.kind === "text") return map_tile(source.seed, x, z, size, pixels);
  if (seeded?.spec !== source.spec) {
    seeded?.generator.free();
    seeded = { spec: source.spec, generator: new SeededChunkGenerator(source.spec) };
  }
  return seeded.generator.map_tile(x, z, size, pixels);
}

globalThis.onmessage = ({ data }: MessageEvent<MapTileRequest>) => {
  if (data.type !== "tile") return;
  void ready.then(() => {
    try {
      const startedAt = performance.now();
      const rgba = tile(data.source, data.x, data.z);
      const tileMs = performance.now() - startedAt;
      send({ type: "tile", revision: data.revision, x: data.x, z: data.z, rgba, tileMs }, [
        rgba.buffer,
      ]);
    } catch (reason) {
      send({
        type: "error",
        revision: data.revision,
        x: data.x,
        z: data.z,
        message: String(reason),
      });
    }
  });
};
