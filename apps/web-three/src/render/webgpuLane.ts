import { NoToneMapping, SRGBColorSpace, Vector3, type PerspectiveCamera } from "three";
import { terrainMesh } from "../world/terrainMesh";
import type { StreamedChunk } from "../world/activeChunks";
import type { FarTerrainPart } from "../world/types";
import {
  packInstances,
  ShownChunks,
  terrainDebug,
  uploadLog,
  type LaneReport,
  type LaneState,
  type RenderLane,
  type ShowStats,
} from "./lane";
import type { MeadowQuality } from "../world/meadow";
import type { MeadowKit } from "./meadowKit";
import { packBuildings, type OutpostKit } from "./outpostKit";
import type { SceneLight } from "./sceneLighting";
import type { SurfaceDetail } from "./surfaceDetail";

/** A chunk without meadow patches. */
const NO_MEADOW = new Float32Array();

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
 * render-engine on WebGPU (#123): `apps/web-render`'s `WorldRenderer` on the page's canvas. Rejects
 * when the browser has no usable adapter, device or canvas surface, so `selectBackend` falls
 * through to WebGL 2.
 */
export async function startWebGpuLane(canvas: HTMLCanvasElement): Promise<RenderLane> {
  const module = await loadRenderModule();
  const renderer = await module.WorldRenderer.start(canvas);
  const shown = new ShownChunks();
  const debug = terrainDebug(window.location.search);
  const forward = new Vector3();
  let uploadedBytes = 0;
  let disposed = false;
  let meadowKit: MeadowKit | null = null;
  let outpostKit: OutpostKit | null = null;

  return {
    backend: "webgpu",
    gl: standIn(canvas, renderer),
    show(chunks: readonly StreamedChunk[]): ShowStats {
      const started = performance.now();
      const { added, removed } = shown.diff(chunks);
      const bytesBefore = uploadedBytes;
      for (const id of removed) renderer.removeChunk(id);
      for (const [id, snapshot] of added) {
        const chunkStarted = performance.now();
        const terrain = terrainMesh(snapshot, debug);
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
          packInstances(snapshot.rocks),
          snapshot.meadow ?? NO_MEADOW,
          packBuildings(snapshot.buildings),
        );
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
      if (!parts) return renderer.clearFarTerrain();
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
    },
    setSurfaceDetail(detail: SurfaceDetail | null) {
      if (!detail) return;
      for (const [name, map] of Object.entries(detail.maps)) {
        const texels = new Uint8Array(map.levels.reduce((sum, level) => sum + level.length, 0));
        let offset = 0;
        for (const level of map.levels) {
          texels.set(level, offset);
          offset += level.length;
        }
        renderer.setSurfaceDetail(
          name,
          map.width,
          map.height,
          texels,
          map.tileMetres,
          map.strength,
          detail.fade[0],
          detail.fade[1],
        );
      }
    },
    setBuildings(kit: OutpostKit | null) {
      // The kit goes over once; render-engine-web keeps it for a new device and adds the shown
      // chunks again with their buildings (#126).
      if (!kit || kit === outpostKit) return;
      outpostKit = kit;
      renderer.setOutpostDescriptor(kit.descriptor);
      for (const texture of kit.textures) {
        const texels = new Uint8Array(texture.levels.reduce((sum, level) => sum + level.length, 0));
        let at = 0;
        for (const level of texture.levels) {
          texels.set(level, at);
          at += level.length;
        }
        renderer.addOutpostTexture(texture.width, texture.height, texture.srgb, texels);
      }
      for (const material of kit.materials) {
        renderer.addOutpostMaterial(
          material.name,
          new Float32Array(material.baseColor),
          material.baseColorTexture ?? -1,
          material.normalTexture ?? -1,
          material.metallicRoughnessTexture ?? -1,
          material.metallic,
          material.roughness,
        );
      }
      for (const [module, primitives] of kit.modules) {
        const [key = "", variant = "default"] = module.split("|");
        for (const primitive of primitives) {
          renderer.addOutpostPrimitive(
            key,
            variant,
            primitive.material,
            primitive.positions,
            primitive.normals,
            primitive.uvs,
            primitive.tangents,
            primitive.indices,
          );
        }
      }
      renderer.finishOutpostKit();
    },
    setMeadow(kit: MeadowKit | null, quality: MeadowQuality | null) {
      // The kit goes over once; render-engine-web keeps it for a new device.
      if (kit && kit !== meadowKit) {
        meadowKit = kit;
        kit.meshes.forEach((pair, species) => {
          pair.forEach((mesh, variant) => {
            renderer.setMeadowPiece(
              species,
              variant,
              mesh.positions,
              mesh.normals,
              mesh.uvs,
              mesh.colors,
              mesh.indices,
            );
          });
        });
        const { width, height, levels } = kit.atlas;
        const texels = new Uint8Array(levels.reduce((sum, level) => sum + level.length, 0));
        let at = 0;
        for (const level of levels) {
          texels.set(level, at);
          at += level.length;
        }
        renderer.setMeadowAtlas(width, height, texels);
      }
      renderer.setMeadowQuality(kit && quality ? quality : "off");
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
      renderer.stop();
    },
  };
}
