import type { PerspectiveCamera, Scene } from "three";
import type { StreamedChunk } from "../world/activeChunks";
import type { ChunkSnapshot, FarTerrainPart, WorldInstance } from "../world/types";
import type { Attempt, Backend } from "./backend";
import type { MeadowQuality } from "../world/meadow";
import type { GrassSource } from "./grassField";
import type { MeadowKit } from "./meadowKit";
import type { ForestKit } from "./forestKit";
import type { RockKit } from "./rockKit";
import type { OutpostKit } from "./outpostKit";
import type { SceneLight } from "./sceneLighting";
import type { SurfaceDetail } from "./surfaceDetail";
import type { TerrainKit } from "./terrainKit";

/**
 * One way of drawing the world (#123). render-engine draws in both: on WebGPU through
 * `apps/web-render`, on WebGL 2 through three-lighting. The page composes the scene the same way for
 * both: the chunks its streaming shows, the layers of each (terrain, overhang, water, trunks, crowns,
 * shrubs, rocks, meadow, the forests' plants), one material per layer and the light of {@link SceneLight} (#128). React Three Fiber
 * keeps the frame loop, the camera, input and Rapier; it draws nothing itself.
 */
export interface RenderLane {
  readonly backend: Backend;
  /** What R3F takes as its renderer: three's `WebGLRenderer`, or a stand-in on WebGPU. */
  readonly gl: unknown;
  /** Shows exactly `chunks`: uploads the new ones, drops the ones no longer shown. */
  show(chunks: readonly StreamedChunk[]): ShowStats;
  setLighting(light: SceneLight): void;
  /**
   * Draws the simplified far terrain beyond the shown chunks (#150): each of `parts` replaces the
   * part of its index (#152, only the parts that changed); `null` draws none. Returns the main
   * thread's milliseconds to hand them to the renderer.
   */
  setFarTerrain(parts: readonly FarTerrainPart[] | null): number;
  /**
   * Draws Grass Lab's meadow at `quality`, or no grass for `null`: its grass as render-engine's
   * grass field where `source` is `field` and the lane draws one (#156, `grassSupport`), the
   * kit's patches otherwise (#125), and the kit's flowers. Each frame then shows, per tile, the
   * patches the camera's distance keeps. Without `kit` (not loaded yet, or missing) the field still
   * draws. The lane draws its shown chunks' terrain again when the field turns on or off: the
   * ground under it is tinted (`GroundTint`). A lane that reads its kits itself (`readKits`)
   * ignores `kit` and draws its own once it is read.
   */
  setMeadow(kit: MeadowKit | null, quality: MeadowQuality | null, source: GrassSource): void;
  /**
   * Reads asset-tooling's kits itself (#193, `docs/ownership.md`): the WebGPU lane's wasm reads
   * them through render-engine's kit reader (`worldgen-scene`), fetching from `choice.root` the
   * files it asks for, and draws each layer once its kits are here. Such a lane takes none of the
   * page's kits below.
   */
  readKits?(choice: KitChoice): void;
  /**
   * The page's kits, read by its TypeScript loaders, for a lane that does not read its own (the
   * WebGL 2 lane, until it draws `worldgen-scene`'s composition, #193 part 3).
   * The outpost kit's buildings (#126); `null` draws their collision massing.
   */
  setBuildings?(kit: OutpostKit | null): void;
  /**
   * The Greyhaven kits' trees and bushes (#155) with render-engine's foliage treatment, at the
   * levels of detail the camera's distance keeps, cross-faded; `null` (or a kit not fetched) keeps
   * the primitives.
   */
  setForest?(kit: ForestKit | null): void;
  /**
   * The rock kits' pieces (`docs/rocks.md`) at the levels of detail the camera's distance keeps;
   * `null` (or a kit not fetched) keeps each piece's stand-in.
   */
  setRocks?(kit: RockKit | null): void;
  /** asset-tooling's surface-detail maps for the ground, rocks and trunks (#127); `null` keeps none. */
  setSurfaceDetail?(detail: SurfaceDetail | null): void;
  /**
   * asset-tooling's greyhaven-terrain layers for the textured ground (#127); `null` keeps the
   * vertex colours. The lane draws its shown chunks' terrain again when they arrive.
   */
  setTerrainKit?(kit: TerrainKit | null): void;
  /** Draws (WebGL 2) or hands the camera to the next animation frame (WebGPU). */
  frame(scene: Scene, camera: PerspectiveCamera, seconds: number): LaneState;
  /** The last frame's work; cheap enough to read every frame. */
  frameWork(): FrameWork;
  /**
   * Pipelines or programs still compiling in the background (#157): render-engine's async
   * pipelines on WebGPU, three-lighting's declared materials on WebGL 2. The river route waits for 0.
   */
  pipelinesPending(): number;
  /** Counters and device details for the diagnostics, as plain JSON. */
  report(): LaneReport;
  /**
   * Resolves once the lane's background work for the last frame's view is done: three-lighting's
   * grass field workers have placed its blades on WebGL 2 (`GrassField.settled`); at once on WebGPU.
   * The river route waits for it before a still.
   */
  settled(): Promise<void>;
  /** GPU and CPU medians of `frames` frames of the current view, where the lane can time them. */
  measure(frames: number): Promise<Record<string, unknown> | null>;
  /** Loses the device or context as a GPU reset would, for the recovery smoke. */
  loseDevice(): void;
  dispose(): void;
}

/**
 * The meadow a lane starts with (#156): what `setMeadow` will ask for first, so the chunks it shows
 * before then are drawn on the right ground once.
 */
export type MeadowChoice = { quality: MeadowQuality | null; source: GrassSource };

/**
 * Which kits a lane that reads its own reads (`RenderLane.readKits`): the forests unless
 * `?forest=off`, the rocks unless `?rocks=off`, the textured ground unless `?ground=plain`, and
 * always the buildings, surface detail and meadow; each release's directory under `root`.
 */
export type KitChoice = { root: URL; forest: boolean; rocks: boolean; ground: boolean };

export type LaneState = "drawing" | "recovering" | "failed";

export type LaneReport = Record<string, unknown> & { backend: Backend };

/** What {@link RenderLane.show} changed and what the uploads cost the main thread. */
export type ShowStats = { added: number; removed: number; uploadMs: number; uploadBytes: number };

/**
 * One frame's work: the renderer's CPU milliseconds (render-engine's prepare and encode on WebGPU,
 * three-lighting's `render` on WebGL 2), draw calls and triangles. WebGPU separates the main view's
 * triangles from the shadow views'; WebGL 2 counts every pass in `triangles`.
 */
export type FrameWork = {
  cpuMs: number;
  draws: number;
  triangles: number;
  shadowTriangles: number | null;
};

/** A started lane and the backends tried before it. */
export type StartedLane = { lane: RenderLane; attempts: readonly Attempt[] };

/**
 * The chunks a lane shows, each under a stable id for as long as the same snapshot is shown. A
 * regenerated chunk is a new snapshot and gets a new id; a cached LOD standing in for a pending
 * one keeps its id while it stands in.
 */
export class ShownChunks {
  #ids = new Map<ChunkSnapshot, number>();
  #next = 1;

  /** The snapshots to add (with their new ids) and the ids to remove to show exactly `chunks`. */
  diff(chunks: readonly StreamedChunk[]): {
    added: [number, ChunkSnapshot][];
    removed: number[];
  } {
    const wanted = new Set(chunks.map((chunk) => chunk.snapshot));
    const removed: number[] = [];
    for (const [snapshot, id] of this.#ids) {
      if (!wanted.has(snapshot)) {
        removed.push(id);
        this.#ids.delete(snapshot);
      }
    }
    const added: [number, ChunkSnapshot][] = [];
    for (const snapshot of wanted) {
      if (this.#ids.has(snapshot)) continue;
      const id = this.#next++;
      this.#ids.set(snapshot, id);
      added.push([id, snapshot]);
    }
    return { added, removed };
  }

  get size(): number {
    return this.#ids.size;
  }

  /** The snapshots shown, with their ids. */
  entries(): [number, ChunkSnapshot][] {
    return [...this.#ids].map(([snapshot, id]) => [id, snapshot]);
  }

  clear(): void {
    this.#ids.clear();
  }
}

/**
 * Each chunk a lane shows while `enabled`: the main thread's milliseconds to build and hand it to
 * the renderer, and the bytes it uploads. The river route turns it on for its flight.
 */
export const uploadLog = {
  enabled: false,
  entries: [] as { ms: number; bytes: number }[],
};

/**
 * The far terrain's builds (#150): whether one is on its way, the worker's milliseconds per build,
 * the main thread's milliseconds to hand each to the lane, and the triangles drawn. The river
 * route waits for it to settle before a still and reports it.
 */
export const farTerrainLog = {
  pending: false,
  // Builds the worker skipped: nothing the mesh depends on had changed (#152).
  skipped: 0,
  // Parts handed to the lane: only those that changed (#152).
  parts: 0,
  buildMs: [] as number[],
  uploadMs: [] as number[],
  sampled: 0,
  triangles: 0,
};

/**
 * The grass field's placement (#156): squares in view whose blades are still being placed. On WebGL 2
 * three-lighting places them on the main thread within a budget per frame; on WebGPU render-engine's
 * compute pass places every frame, so none wait. The river route waits for none before a still, so
 * its stills show the whole field. `squares` are the squares in view.
 */
export const grassFieldLog = { pending: 0, squares: 0 };

/** Floats per packed scenery instance: x, y, z, rotation, scale. */
export const INSTANCE_FLOATS = 5;

/** Instances packed for the WebGPU lane, {@link INSTANCE_FLOATS} floats each. */
export function packInstances(instances: readonly WorldInstance[]): Float32Array {
  const packed = new Float32Array(instances.length * INSTANCE_FLOATS);
  instances.forEach((instance, index) => {
    const at = index * INSTANCE_FLOATS;
    packed[at] = instance.position[0];
    packed[at + 1] = instance.position[1];
    packed[at + 2] = instance.position[2];
    packed[at + 3] = instance.rotation;
    packed[at + 4] = instance.scale;
  });
  return packed;
}

/** `?debug=` colours terrain by biome or climate channel (`terrainMesh`). */
export function terrainDebug(search: string): string | null {
  return new URLSearchParams(search).get("debug");
}
