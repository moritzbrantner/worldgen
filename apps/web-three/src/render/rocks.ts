import { loadWasm } from "../world/loadWorld";

/**
 * The rocks (`docs/rocks.md`): worldgen-core's rocks drawn from asset-tooling's rock kits, as
 * `crates/worldgen-rocks` draws them natively and on WebGPU. The page's generation worker places
 * each chunk's rocks (`worldgen-wasm` packs `ChunkSnapshot.rockPlacements`); the pieces' table
 * (kit, key, footprint, collision, stand-in) is `worldgen_rocks::pieces_json`, read from the
 * adapter, so neither lane nor the Rapier colliders repeat it.
 */

/** One kit piece (`worldgen_rocks::PIECES`), by index. */
export type RockPiece = {
  release: string;
  key: string;
  kind: string;
  variant: number;
  /** Half its footprint along its x and z, and its height, at scale 1 (m). */
  half: [number, number];
  height: number;
  solid: boolean;
  /** Whether its levels draw their baked variants (object-space normal maps). */
  baked: boolean;
  /** Whether its stone takes the moss treatment on its tops. */
  mossy: boolean;
  /** The collision Rapier builds from it (`worldgen_rocks::Collider`). */
  collider: "hull" | "mesh" | "none";
  /** Its stand-in where its kit was not fetched, in its frame. */
  primitive: { positions: number[]; normals: number[]; indices: number[] };
};

export type RockTable = { rockFloats: number; switch: number[]; pieces: RockPiece[] };

let table: Promise<RockTable> | undefined;

/** The pieces' table, read once from the adapter. */
export function rockTable(): Promise<RockTable> {
  table ??= loadWasm().then((wasm) => JSON.parse(wasm.rock_pieces()) as RockTable);
  return table;
}

/** Floats per packed rock (`worldgen_rocks::ROCK_FLOATS`). */
export const ROCK_FLOATS = 22;

/** One packed rock: where its row starts, its index in the chunk's `rocks`, piece and scale. */
export type PackedRock = { at: number; index: number; piece: number; scale: number };

/** `worldgen_rocks::unpack`: a chunk's packed rocks, rows naming no piece left out. */
export function unpackRocks(packed: Float32Array, pieces: number): PackedRock[] {
  const rocks: PackedRock[] = [];
  for (let at = 0; at + ROCK_FLOATS <= packed.length; at += ROCK_FLOATS) {
    const piece = packed[at + 1] ?? -1;
    if (!(piece >= 0 && piece < pieces)) continue;
    rocks.push({ at, index: packed[at] ?? 0, piece, scale: packed[at + 2] ?? 1 });
  }
  return rocks;
}

/** A packed rock's origin, where its levels of detail are measured from. */
export function rockOrigin(packed: Float32Array, rock: PackedRock): [number, number, number] {
  return [packed[rock.at + 3] ?? 0, packed[rock.at + 4] ?? 0, packed[rock.at + 5] ?? 0];
}

/** A packed rock's column-major transform (16 floats). */
export function rockMatrix(packed: Float32Array, rock: PackedRock): Float32Array {
  return packed.subarray(rock.at + 6, rock.at + 22);
}

/**
 * `worldgen_rocks::render::level_at`: the level of a piece drawn `distance` from the eye for an
 * unscaled instance, the first whose switch lies beyond it, else the last.
 */
export function rockLevel(switches: readonly number[], levels: number, distance: number): number {
  const index = switches.findIndex((end) => distance < end);
  return Math.min(index < 0 ? switches.length : index, Math.max(levels - 1, 0));
}

/** Whether the page draws the rocks from their kits; `?rocks=off` keeps the stand-ins. */
export function rocksEnabled(search: string): boolean {
  return new URLSearchParams(search).get("rocks") !== "off";
}
