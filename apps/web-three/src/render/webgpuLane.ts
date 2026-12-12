import { grassSupport } from "@moritzbrantner/three-lighting/backend";
import { NoToneMapping, SRGBColorSpace, Vector3, type PerspectiveCamera } from "three";
import type { StreamedChunk } from "../world/activeChunks";
import type { FarTerrainPart } from "../world/types";
import { GroundTint, type GrassSource } from "./grassField";
import {
  packInstances,
  ShownChunks,
  terrainDebug,
  uploadLog,
  type LaneReport,
  type LaneState,
  type KitChoice,
  type MeadowChoice,
  type RenderLane,
  type ShowStats,
} from "./lane";
import type { ChunkSnapshot } from "../world/types";
import type { MeadowQuality } from "../world/meadow";
import type { MeadowKit } from "./meadowKit";
import { packBuildings } from "./outpostKit";
import type { SceneLight } from "./sceneLighting";

/** A chunk without meadow patches. */
const NO_MEADOW = new Float32Array();
/** A chunk without a grass field. */
const NO_GRASS = new Uint8Array();
/** A chunk without plants (#155). */
const NO_PLANTS = new Float32Array();
const NO_ROCKS = new Float32Array();

/** The grass field's quality for `meadow`: render-engine draws it on WebGPU (#156). */
function fieldQuality({ quality, source }: MeadowChoice): MeadowQuality | null {
  return quality !== null && source === "field" && grassSupport("webgpu").supported
    ? quality
    : null;
}

type RenderModule = typeof import("../generated/worldgen_web_render/worldgen_web_render.js");
type WorldRenderer =
  import("../generated/worldgen_web_render/worldgen_web_render.js").WorldRenderer;

/** `LaneState` of `apps/web-render`'s `WorldRenderer.frame`. */
const STATES: Record<number, LaneState> = { 1: "drawing", 2: "recovering", 3: "failed" };

let loading: Promise<RenderModule> | undefined;

/** The WebGPU lane's wasm, fetched only when this lane is tried. */
function loadRenderModule(): Promise<RenderModule> {
  loading ??= import("../generated/worldgen_web_render/worldgen_web_render.js").then(
    async (module) => {
      await module.default();
      return module;
    },
  );
  return loading;
}

/**
 * What R3F calls its renderer while render-engine draws: R3F sizes the canvas through it and never
 * draws (the lane's frame callback takes R3F's render over). render-engine-web owns the canvas's
 * WebGPU context, its pixel size (CSS box × device pixel ratio, capped at 2) and the frames.
 */
function standIn(canvas: HTMLCanvasElement, renderer: WorldRenderer) {
  return {
    domElement: canvas,
    outputColorSpace: SRGBColorSpace,
    toneMapping: NoToneMapping,
    setSize(width: number, height: number) {
      canvas.style.width = `${width}px`;
      canvas.style.height = `${height}px`;
    },
    setPixelRatio() {},
    getPixelRatio: () => Math.min(window.devicePixelRatio, 2),
    render() {},
    dispose() {
      renderer.stop();
    },
  };
}

/**
 * How the lane smooths edges (#172): `?aa=msaa` keeps render-engine's 4× MSAA, else its temporal
 * anti-aliasing (the native viewer's `--aa`). WebGL 2 keeps three-lighting's 4× MSAA target.
 */
export function antiAliasing(search: string): "taa" | "msaa" {
  return new URLSearchParams(search).get("aa") === "msaa" ? "msaa" : "taa";
}

/**
 * render-engine on WebGPU (#123): `apps/web-render`'s `WorldRenderer` on the page's canvas. Rejects
 * when the browser has no usable adapter, device or canvas surface, so `selectBackend` falls
 * through to WebGL 2. It draws the grass field from the start where `meadow` asks for it.
 */
export async function startWebGpuLane(
  canvas: HTMLCanvasElement,
  meadow: MeadowChoice,
): Promise<RenderLane> {
  const module = await loadRenderModule();
  const renderer = await module.WorldRenderer.start(canvas);
  // The grass field (#156) and the ground under it.
  let field = fieldQuality(meadow);
  renderer.setGrassField(field ?? "off");
  // render-engine's temporal anti-aliasing in place of 4× MSAA (#172), unless `?aa=msaa`.
  renderer.setAntiAliasing(antiAliasing(window.location.search));
  const ground = new GroundTint(field !== null);
  const shown = new ShownChunks();
  const debug = terrainDebug(window.location.search);
  const forward = new Vector3();
  let uploadedBytes = 0;
  let disposed = false;

  /** Hands a chunk over under `id`, replacing what `id` showed. */
  const add = (id: number, snapshot: ChunkSnapshot) => {
    const terrain = ground.terrain(id, snapshot, debug);
    renderer.addChunk(
      id,
      terrain.positions,
      terrain.normals,
      terrain.colors,
      terrain.indices,
      snapshot.waterPositions,
      snapshot.waterDepths,
      snapshot.waterAttributes,
      snapshot.waterIndices,
      snapshot.cavePositions,
      snapshot.caveIndices,
      packInstances(snapshot.trees),
      packInstances(snapshot.shrubs),
      snapshot.rockPlacements ?? NO_ROCKS,
      snapshot.meadow ?? NO_MEADOW,
      packBuildings(snapshot.buildings),
      snapshot.plants ?? NO_PLANTS,
      (snapshot.grassField && snapshot.grassCover) || NO_GRASS,
      // The textured ground's masks (#127).
      terrain.surfaceMask,
      snapshot.coord.x,
      snapshot.coord.z,
      snapshot.config.size,
      snapshot.config.resolution,
    );
  };

  /** Draws far terrain parts as they are to be drawn; the main thread's milliseconds. */
  const drawFar = (parts: readonly FarTerrainPart[]): number => {
    let ms = 0;
    for (const part of parts) {
      ms += renderer.setFarPart(
        part.index,
        part.positions,
        part.normals,
        part.colors,
        part.indices,
        part.quantum,
      );
    }
    return ms;
  };

  return {
    backend: "webgpu",
    gl: standIn(canvas, renderer),
    show(chunks: readonly StreamedChunk[]): ShowStats {
      const started = performance.now();
      const { added, removed } = shown.diff(chunks);
      const bytesBefore = uploadedBytes;
      for (const id of removed) {
        renderer.removeChunk(id);
        ground.forget(id);
      }
      for (const [id, snapshot] of added) {
        const chunkStarted = performance.now();
        add(id, snapshot);
        if (uploadLog.enabled) {
          const bytes = renderer.uploadBytes();
          uploadLog.entries.push({
            ms: performance.now() - chunkStarted,
            bytes: bytes - uploadedBytes,
          });
          uploadedBytes = bytes;
        }
      }
      if (added.length > 0) uploadedBytes = renderer.uploadBytes();
      return {
        added: added.length,
        removed: removed.length,
        uploadMs: performance.now() - started,
        uploadBytes: uploadedBytes - bytesBefore,
      };
    },
    setFarTerrain(parts: readonly FarTerrainPart[] | null): number {
      if (!parts) {
        ground.clearFar();
        return renderer.clearFarTerrain();
      }
      // Where it meets a chunk, the colour that chunk drew (#150), tinted under the grass.
      return drawFar(ground.far(parts));
    },
    readKits(choice: KitChoice) {
      // render-engine's kit reader reads every kit in the wasm (#193): per release, the files it
      // asks for (its manifest, its descriptor, then those its layers draw), fetched from the
      // release's directory; it draws each layer once all its kits are here, and keeps them for a
      // new device.
      const read = async (release: string) => {
        const base = new URL(`${release}/`, choice.root);
        let need = renderer.kitNeeds(release);
        while (need.length > 0 && !disposed) {
          await Promise.all(
            need.map(async (path) => {
              const response = await fetch(new URL(path, base)).catch(() => null);
              if (disposed) return;
              if (response?.ok) {
                renderer.addKitFile(release, path, new Uint8Array(await response.arrayBuffer()));
              } else {
                renderer.kitFileMissing(release, path);
              }
            }),
          );
          if (disposed) return;
          need = renderer.kitNeeds(release);
        }
      };
      const releases = renderer.kitReleases(choice.forest, choice.rocks, choice.ground);
      void Promise.all(releases.map(read)).then(() => {
        // Leaf litter under the kits' trees (#155): the shown chunks' ground again.
        if (!disposed && renderer.hasForest() && ground.setLitter(true)) {
          for (const [id, snapshot] of shown.entries()) add(id, snapshot);
        }
      });
    },
    setMeadow(_kit: MeadowKit | null, quality: MeadowQuality | null, source: GrassSource) {
      // The grass field (#156): render-engine keeps each chunk's tile and shows them while on.
      const next = fieldQuality({ quality, source });
      if (next !== field) {
        field = next;
        renderer.setGrassField(field ?? "off");
      }
      // The ground under the grass: the shown chunks and the far terrain again.
      if (ground.set(field !== null)) {
        for (const [id, snapshot] of shown.entries()) add(id, snapshot);
        drawFar(ground.allFar());
      }
      // The kit's patches once the wasm has read it (`readKits`).
      renderer.setMeadowQuality(quality ?? "off");
    },
    setLighting(light: SceneLight) {
      // The same values as the WebGL 2 lane, bound by `worldgen_light::render` in the wasm.
      renderer.setLighting(JSON.stringify(light));
    },
    frame(_scene, camera: PerspectiveCamera, seconds: number): LaneState {
      camera.getWorldDirection(forward);
      const eye = camera.position;
      const state = renderer.frame(
        eye.x,
        eye.y,
        eye.z,
        forward.x,
        forward.y,
        forward.z,
        (camera.fov * Math.PI) / 180,
        camera.near,
        seconds,
      );
      return STATES[state] ?? "drawing";
    },
    frameWork() {
      const [draws = 0, triangles = 0, shadowTriangles = 0] = renderer.frameWork();
      return { cpuMs: renderer.frameCpuMs(), draws, triangles, shadowTriangles };
    },
    settled() {
      return Promise.resolve();
    },
    pipelinesPending() {
      return renderer.pipelinesCompiling();
    },
    report(): LaneReport {
      return { backend: "webgpu", ...(JSON.parse(renderer.report()) as Record<string, unknown>) };
    },
    async measure(frames: number) {
      return JSON.parse((await renderer.measure(frames)) as string) as Record<string, unknown>;
    },
    loseDevice() {
      renderer.loseDevice();
    },
    dispose() {
      if (disposed) return;
      disposed = true;
      shown.clear();
      ground.clear();
      renderer.stop();
    },
  };
}
