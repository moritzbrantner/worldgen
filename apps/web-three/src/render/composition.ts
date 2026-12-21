import { grassSupport, type Backend } from "@moritzbrantner/three-lighting/backend";
import type { StreamedChunk } from "../world/activeChunks";
import type { MeadowQuality } from "../world/meadow";
import type { ChunkSnapshot, FarTerrainPart } from "../world/types";
import type { ChunkArrays, KitsRead } from "./compositionProtocol";
import { GroundTint, type GrassSource } from "./grassField";
import {
  ShownChunks,
  terrainDebug,
  uploadLog,
  type KitChoice,
  type MeadowChoice,
  type RenderLane,
  type ShowStats,
} from "./lane";
import type { SceneLight } from "./sceneLighting";

/**
 * The page's half of the one scene composition (#193, `docs/ownership.md`). The composition itself
 * is Rust: `crates/worldgen-scene` through `apps/web-render`, drawn by render-engine on WebGPU
 * (`WorldRenderer`) and by three-lighting's `WorldMirror` on WebGL 2 (`MirroredWorld`, a mirrored
 * `World`). Both wasm classes take the same calls; this module hands them the page's chunks, the far
 * terrain, the kits, the meadow and the light, the same way for both lanes. The page keeps only
 * what it owns: the chunk ids of what its streaming shows and the ground tint under the grass and
 * the forests' litter (`GroundTint`).
 */

const NO_FLOATS = new Float32Array();
const NO_BYTES = new Uint8Array();
const NO_INDICES = new Uint32Array();

/** The plans and roofs in `worldgen_core::BuildingPlan` and `RoofVariant` order. */
const PLANS = ["house", "farmhouse", "smithy"] as const;

/** Floats per packed building (`worldgen_outpost::BUILDING_FLOATS`). */
export const BUILDING_FLOATS = 9;

/** A chunk's buildings packed as `worldgen_outpost::pack` packs them. */
export function packBuildings(buildings: ChunkSnapshot["buildings"]): Float32Array {
  const packed = new Float32Array(buildings.length * BUILDING_FLOATS);
  buildings.forEach((building, index) => {
    const plan = Math.max(0, PLANS.indexOf(building.plan as (typeof PLANS)[number]));
    packed.set(
      [
        ...building.position,
        building.yaw,
        plan,
        building.roof === "slate" ? 1 : 0,
        building.foundation,
        building.groundRise,
        building.doorDrop ?? 0,
      ],
      index * BUILDING_FLOATS,
    );
  });
  return packed;
}

/**
 * Chunk `id`'s arrays: its terrain as `ground` tints it, its water and its kit content packed.
 * The buildings' collision massing (`caveIndices`) stays with Rapier; it is not drawn (#194).
 */
export function chunkArrays(
  id: number,
  snapshot: ChunkSnapshot,
  ground: GroundTint,
  debug: string | null,
): ChunkArrays {
  const terrain = ground.terrain(id, snapshot, debug);
  return {
    positions: terrain.positions,
    normals: terrain.normals,
    colors: terrain.colors,
    indices: terrain.indices,
    waterPositions: snapshot.waterPositions,
    waterDepths: snapshot.waterDepths,
    waterAttributes: snapshot.waterAttributes,
    waterIndices: snapshot.waterIndices,
    rocks: snapshot.rockPlacements ?? NO_FLOATS,
    meadow: snapshot.meadow ?? NO_FLOATS,
    buildings: packBuildings(snapshot.buildings),
    plants: snapshot.plants ?? NO_FLOATS,
    grass: (snapshot.grassField && snapshot.grassCover) || NO_BYTES,
    // The textured ground's masks (#127).
    surfaceMask: terrain.surfaceMask,
    // The ways' own surfaces (#266).
    ways: snapshot.ways ?? NO_FLOATS,
    wayIndices: snapshot.wayIndices ?? NO_INDICES,
    // A coarse level's normal map (#158).
    normalMap: snapshot.normalMap ?? NO_BYTES,
    normalMapFrame: snapshot.normalMapFrame ?? NO_FLOATS,
    x: snapshot.coord.x,
    z: snapshot.coord.z,
    size: snapshot.config.size,
    resolution: snapshot.config.resolution,
  };
}

/** The bytes of a chunk's arrays, as the lane hands them over. */
export function arraysBytes(arrays: ChunkArrays): number {
  let bytes = 0;
  for (const value of Object.values(arrays)) {
    if (ArrayBuffer.isView(value)) bytes += value.byteLength;
  }
  return bytes;
}

/**
 * Where a lane's composition runs: the calls the page makes, each the wasm composition's of the
 * same name (on the main thread on WebGPU, in the composition worker on WebGL 2).
 */
export interface CompositionSink {
  /** Shows `arrays` under `id`, replacing what `id` showed; the bytes it handed over. */
  addChunk(id: number, arrays: ChunkArrays): number;
  removeChunk(id: number): void;
  /** Draws far terrain parts; the main thread's milliseconds. */
  setFarParts(parts: readonly FarTerrainPart[]): number;
  clearFarTerrain(): number;
  /** Reads the kits; resolves with whether the forests are drawn from them and the kit errors. */
  readKits(choice: KitChoice): Promise<KitsRead>;
  /** The meadow kit's quality and the grass field's, each a quality name or `off`. */
  setMeadow(quality: string, field: string): void;
  setLighting(json: string): void;
}

/** The grass field's quality for `meadow` on `backend`: where render-engine draws it (#156). */
export function fieldQuality(
  backend: Backend,
  { quality, source }: MeadowChoice,
): MeadowQuality | null {
  return quality !== null && source === "field" && grassSupport(backend).supported ? quality : null;
}

/** The part of a lane the composition answers, the same on both lanes. */
export type ComposedLane = Pick<
  RenderLane,
  "show" | "setFarTerrain" | "readKits" | "setMeadow" | "setLighting"
> & {
  /** The shown chunks. */
  readonly shown: ShownChunks;
  dispose(): void;
};

/**
 * The page's chunk lifecycle over a composition (`src/render/lane.ts`'s `ShownChunks`): new
 * snapshots handed over under their ids, those no longer shown dropped; the ground under the grass
 * and the litter under the kits' trees tinted here (`GroundTint`), the shown chunks and the far
 * terrain handed over again when that changes.
 */
export function composedLane(
  backend: Backend,
  sink: CompositionSink,
  meadow: MeadowChoice,
): ComposedLane {
  let field = fieldQuality(backend, meadow);
  const ground = new GroundTint(field !== null);
  const shown = new ShownChunks();
  const debug = terrainDebug(window.location.search);
  let disposed = false;

  const add = (id: number, snapshot: ChunkSnapshot): number =>
    sink.addChunk(id, chunkArrays(id, snapshot, ground, debug));
  const again = () => {
    for (const [id, snapshot] of shown.entries()) add(id, snapshot);
  };

  // The grass field from the start, so the first chunks are drawn on the right ground once.
  sink.setMeadow("off", field ?? "off");

  return {
    shown,
    show(chunks: readonly StreamedChunk[]): ShowStats {
      const started = performance.now();
      const { added, removed } = shown.diff(chunks);
      for (const id of removed) {
        sink.removeChunk(id);
        ground.forget(id);
      }
      let uploadBytes = 0;
      for (const [id, snapshot] of added) {
        const chunkStarted = performance.now();
        const bytes = add(id, snapshot);
        uploadBytes += bytes;
        if (uploadLog.enabled) {
          uploadLog.entries.push({ ms: performance.now() - chunkStarted, bytes });
        }
      }
      return {
        added: added.length,
        removed: removed.length,
        uploadMs: performance.now() - started,
        uploadBytes,
      };
    },
    setFarTerrain(parts: readonly FarTerrainPart[] | null): number {
      if (!parts) {
        ground.clearFar();
        return sink.clearFarTerrain();
      }
      // Where it meets a chunk, the colour that chunk drew (#150), tinted under the grass.
      return sink.setFarParts(ground.far(parts));
    },
    async readKits(choice: KitChoice) {
      const { forest, errors } = await sink.readKits(choice);
      // Leaf litter under the kits' trees (#155): the shown chunks' ground again.
      if (!disposed && forest && ground.setLitter(true)) again();
      return errors;
    },
    setMeadow(quality: MeadowQuality | null, source: GrassSource) {
      field = fieldQuality(backend, { quality, source });
      sink.setMeadow(quality ?? "off", field ?? "off");
      // The ground under the grass: the shown chunks and the far terrain again.
      if (ground.set(field !== null)) {
        again();
        sink.setFarParts(ground.allFar());
      }
    },
    setLighting(light: SceneLight) {
      // `worldgen_light::SceneLight`, bound by `worldgen_light::render` in the wasm on both lanes.
      sink.setLighting(JSON.stringify(light));
    },
    dispose() {
      disposed = true;
      shown.clear();
      ground.clear();
    },
  };
}
