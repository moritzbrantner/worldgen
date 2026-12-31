import type { PerspectiveCamera, Scene } from "three";
import type { StreamedChunk } from "../world/activeChunks";
import type { ChunkSnapshot, FarTerrainPart } from "../world/types";
import type { Attempt, Backend } from "./backend";
import type { MeadowQuality } from "../world/meadow";
import type { GrassSource } from "./grassField";
import type { SceneLight } from "./sceneLighting";

/**
 * One way of drawing the world (#123, #193). render-engine draws in both, and both draw one scene
 * composition, written once in Rust (`crates/worldgen-scene` through `apps/web-render`): on WebGPU
 * render-engine draws its `World` (`webgpuLane.ts`), on WebGL 2 three-lighting draws the same
 * `World`, mirrored (`mirrorLane.ts`, `WorldMirror`). The page hands both the chunks its streaming
 * shows, the far terrain, the kits' files, the meadow and the light ({@link SceneLight}, #128) the
 * same way (`composition.ts`). React Three Fiber keeps the frame loop, the camera, input and Rapier;
 * it draws nothing itself.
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
   * kit's patches otherwise (#125), and the kit's flowers, once the composition has read the kit
   * (`readKits`). The lane draws its shown chunks' terrain again when the field turns on or off:
   * the ground under it is tinted (`GroundTint`).
   */
  setMeadow(quality: MeadowQuality | null, source: GrassSource): void;
  /**
   * Reads asset-tooling's kits (#193, `docs/ownership.md`): the composition reads them through
   * render-engine's kit reader in the wasm, fetching from `choice.root` the files it asks for,
   * and draws each layer once its kits are here. The kits are required (#194): resolves with
   * those that could not be read, each naming its `scripts/fetch-*.sh` (none when all were);
   * nothing stands in for them.
   */
  readKits(choice: KitChoice): Promise<readonly string[]>;
  /**
   * Draws (WebGL 2) or hands the camera to the next animation frame (WebGPU), with the bodies
   * moving through the grass field (#254): packed `worldgen_scene::trample::BODY_FLOATS` floats
   * each (`src/player/body.ts`'s `grassBodies`), which the composition hands render-engine. They
   * push the blades aside and leave a trail. `walkers` are the people walking, packed
   * `worldgen_scene::figure::WALKER_FLOATS` floats each (`walkers`), drawn as animated figures.
   * Rendering only: nothing feeds back into Rapier.
   */
  frame(
    scene: Scene,
    camera: PerspectiveCamera,
    seconds: number,
    bodies: Float32Array,
    walkers: Float32Array,
  ): LaneState;
  /** The last frame's work; cheap enough to read every frame. */
  frameWork(): FrameWork;
  /**
   * Work still on its way to the screen (#157): render-engine's async pipelines compiling on
   * WebGPU; on WebGL 2 the composition worker's calls not yet mirrored and three-lighting's
   * programs compiling in the background; on both the kits still being fetched. The river route
   * waits for 0.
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
 * Which kits the composition reads (`RenderLane.readKits`): the forests unless
 * `?forest=off`, the rocks unless `?rocks=off` (each draws nothing when off, #194), the textured
 * ground unless `?ground=plain`, and always the buildings, surface detail and meadow; each
 * release's directory under `root`.
 */
export type KitChoice = { root: URL; forest: boolean; rocks: boolean; ground: boolean };

export type LaneState = "drawing" | "recovering" | "failed";

export type LaneReport = Record<string, unknown> & { backend: Backend };

/** What {@link RenderLane.show} changed and what the uploads cost the main thread. */
export type ShowStats = { added: number; removed: number; uploadMs: number; uploadBytes: number };

/**
 * One frame's work: the renderer's CPU milliseconds (render-engine's prepare and encode on WebGPU;
 * on WebGL 2 `WorldMirror.apply`, `prepare` and three-lighting's `render`), draw calls and
 * triangles. WebGPU separates the main view's triangles from the shadow views'; WebGL 2 counts every
 * pass in `triangles`, and its `applyMs` is the part of `cpuMs` that applied the composition's
 * changes (the streaming's cost on the main thread), `prepareMs` the mirror's `prepare` (with the
 * programs it started compiling, `compiles`, and the bytes it uploaded for held batches,
 * `heldUploadBytes`) and `renderMs` three-lighting's `render`.
 */
export type FrameWork = {
  cpuMs: number;
  draws: number;
  triangles: number;
  shadowTriangles: number | null;
  /** What the frame should have shown but could not yet: its shaders are still compiling. */
  leftOut: number;
  /** Sun passes actually rendered on WebGL 2. Bit zero is the nearest cascade. */
  sunCascadeMask?: number;
  /** WebGPU separates scene composition, renderer preparation and encode with submit. */
  composeMs?: number;
  encodeMs?: number;
  instanceUploads?: number;
  uploadBytes?: number;
  applyMs?: number;
  prepareMs?: number;
  renderMs?: number;
  compiles?: number;
  heldUploadBytes?: number;
  /** The context's linked programs after the frame (WebGL 2). */
  programs?: number;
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
 * the composition, and the bytes it uploads (WebGPU) or posts to the composition worker (WebGL 2,
 * whose `WorldMirror.apply` cost is the frame's, `FrameWork.applyMs`). The river route turns it on
 * for its flight.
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

/** `?debug=` colours terrain by biome or climate channel (`terrainMesh`). */
export function terrainDebug(search: string): string | null {
  return new URLSearchParams(search).get("debug");
}
