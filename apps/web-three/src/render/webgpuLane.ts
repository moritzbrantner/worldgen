import { NoToneMapping, SRGBColorSpace, Vector3, type PerspectiveCamera } from "three";
import type { FarTerrainPart } from "../world/types";
import { composedLane, type CompositionSink } from "./composition";
import { KitDownloads, payloadOf, type RenderModule } from "./compositionProtocol";
import { KitMaps, kitWorkers } from "./kitMaps";
import { publishPlantFit } from "../world/plantFit";
import { publishSceneryMeshes } from "./scenery";
import type { LaneReport, LaneState, MeadowChoice, RenderLane } from "./lane";

type WorldRenderer =
  import("../generated/worldgen_web_render/worldgen_web_render.js").WorldRenderer;

/** `LaneState` of `apps/web-render`'s `WorldRenderer.frame`. */
const STATES: Record<number, LaneState> = { 1: "drawing", 2: "recovering", 3: "failed" };

let loading: Promise<RenderModule> | undefined;

/** The composition's wasm, fetched only when this lane is tried. */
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
 * render-engine on WebGPU (#123): `apps/web-render`'s `WorldRenderer` on the page's canvas, drawing
 * the one composition (`composition.ts`). Rejects when the browser has no usable adapter, device or
 * canvas surface, so `selectBackend` falls through to WebGL 2. It draws the grass field from the
 * start where `meadow` asks for it.
 */
export async function startWebGpuLane(
  canvas: HTMLCanvasElement,
  meadow: MeadowChoice,
): Promise<RenderLane> {
  const module = await loadRenderModule();
  const renderer = await module.WorldRenderer.start(canvas);
  // render-engine's temporal anti-aliasing in place of 4× MSAA (#172), unless `?aa=msaa`.
  renderer.setAntiAliasing(antiAliasing(window.location.search));
  const forward = new Vector3();
  let disposed = false;

  // render-engine's kit reader reads every kit in the wasm (#193), its KTX2 maps transcoded
  // in workers (render-engine#559), which stay for the plants later chunks grow.
  let workers: KitMaps | null = null;
  const kits = new KitDownloads(renderer, () => disposed, publishPlantFit, {
    transcode: async (release, bytes) => {
      const encoding = renderer.kitEncoding(release);
      return encoding ? ((await workers?.transcode(bytes, encoding)) ?? null) : null;
    },
    add: (release, path, map) =>
      renderer.addKitMap(release, path, map.encoding, map.width, map.height, map.levels),
  });

  const sink: CompositionSink = {
    addChunk(id, arrays) {
      const before = renderer.uploadBytes();
      renderer.addChunk(id, payloadOf(module, arrays));
      const bytes = renderer.uploadBytes() - before;
      kits.more();
      return bytes;
    },
    removeChunk(id) {
      renderer.removeChunk(id);
    },
    setFarParts(parts: readonly FarTerrainPart[]) {
      let ms = 0;
      for (const part of parts) {
        ms += renderer.setFarPart(
          part.index,
          part.positions,
          part.normals,
          part.colors,
          part.indices,
          part.quantum,
          part.normalMap,
          part.normalMapFrame,
        );
      }
      return ms;
    },
    clearFarTerrain: () => renderer.clearFarTerrain(),
    async readKits(choice) {
      const count = kitWorkers(window.location.search, navigator.hardwareConcurrency);
      workers = new KitMaps(
        count,
        () => new Worker(new URL("./kitMaps.worker.ts", import.meta.url), { type: "module" }),
      );
      const read = await kits.read({ ...choice, root: choice.root.href });
      if (!disposed) publishSceneryMeshes(renderer.sceneryCollisions());
      return read;
    },
    setMeadow(quality, field) {
      renderer.setMeadow(quality, field);
    },
    setLighting(json) {
      renderer.setLighting(json);
    },
  };
  const composed = composedLane("webgpu", sink, meadow);

  return {
    backend: "webgpu",
    gl: standIn(canvas, renderer),
    show: composed.show,
    setFarTerrain: composed.setFarTerrain,
    readKits: composed.readKits,
    setMeadow: composed.setMeadow,
    setLighting: composed.setLighting,
    frame(
      _scene,
      camera: PerspectiveCamera,
      seconds: number,
      bodies: Float32Array,
      walkers: Float32Array,
    ): LaneState {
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
        bodies,
        walkers,
      );
      return STATES[state] ?? "drawing";
    },
    frameWork() {
      const [
        draws = 0,
        triangles = 0,
        shadowTriangles = 0,
        ,
        composeMs,
        prepareMs,
        encodeMs,
        instanceUploads,
        uploadBytes,
        leftOut = 0,
      ] = renderer.frameWork();
      return {
        cpuMs: renderer.frameCpuMs(),
        draws,
        triangles,
        shadowTriangles,
        composeMs,
        prepareMs,
        encodeMs,
        instanceUploads,
        uploadBytes,
        leftOut,
      };
    },
    settled() {
      return Promise.resolve();
    },
    pipelinesPending() {
      return renderer.pipelinesCompiling() + kits.pending;
    },
    report(): LaneReport {
      return { backend: "webgpu", ...(JSON.parse(renderer.report()) as Record<string, unknown>) };
    },
    async measure(frames: number) {
      const probe = new URLSearchParams(window.location.search).get("grassProbe") === "1";
      return JSON.parse((await renderer.measure(frames, probe)) as string) as Record<
        string,
        unknown
      >;
    },
    loseDevice() {
      renderer.loseDevice();
    },
    dispose() {
      if (disposed) return;
      disposed = true;
      workers?.dispose();
      composed.dispose();
      renderer.stop();
    },
  };
}
