import { Lighting, loadToneMappingLuts } from "@moritzbrantner/three-lighting";
import { webgl2Capabilities } from "@moritzbrantner/three-lighting/quality";
import {
  sceneLightingOptions,
  WorldMirror,
  type MirrorChanges,
} from "@moritzbrantner/three-lighting/world";
import {
  InstancedMesh,
  Mesh,
  Scene as ThreeScene,
  Vector3,
  WebGLRenderer,
  type Group,
  type Material,
  type PerspectiveCamera,
  type Scene,
} from "three";
import { composedLane, arraysBytes, type CompositionSink } from "./composition";
import type {
  CompositionCall,
  CompositionReply,
  KitsRead,
  UnnumberedCall,
} from "./compositionProtocol";
import {
  grassFieldLog,
  type LaneReport,
  type LaneState,
  type MeadowChoice,
  type RenderLane,
} from "./lane";
import { publishPlantFit } from "../world/plantFit";
import { publishRockCollisions } from "./rocks";

/**
 * The forests' and rocks' levels of detail on WebGL 2 (#155): the medium profile's switch distances.
 * The fallback has no masked depth prepass, and on the river route's flight at the high profile's
 * distances its frames took 9.7 ms (p50, 33.8 p95) against 2.5 with the primitives; at these, 6.0
 * (21.3 p95).
 */
const LOD_PROFILE = "medium";

/** The mirror's batching cell (m): `?mirrorCell=` (`inf` for none), else {@link MIRROR_CELL}. */
export function mirrorCell(search: string): number {
  const asked = new URLSearchParams(search).get("mirrorCell");
  if (asked === "inf") return Number.POSITIVE_INFINITY;
  const metres = Number(asked);
  return asked !== null && metres > 0 ? metres : MIRROR_CELL;
}

/**
 * The mirror's default batching cell (m): none, so each mesh, material, fade and shadow casting
 * is one batch (`World::set_mirror_cell(INFINITY)`). On the river route render-engine's 64 m cells
 * drew 2403 batches a frame (p50) against 992 without, and took 25.7 ms a frame against 7.4 (p50);
 * three-lighting culls each instance in the shadow views either way (render-engine#560).
 */
const MIRROR_CELL = Number.POSITIVE_INFINITY;

/** Frames between two reports from the composition worker (the diagnostics read them). */
const REPORT_FRAMES = 15;

/** The WEBGL_debug_renderer_info strings, where the browser gives them. */
function contextInfo(gl: WebGL2RenderingContext): Record<string, string | null> {
  const debug = gl.getExtension("WEBGL_debug_renderer_info");
  return {
    vendor: debug ? String(gl.getParameter(debug.UNMASKED_VENDOR_WEBGL)) : null,
    renderer: debug ? String(gl.getParameter(debug.UNMASKED_RENDERER_WEBGL)) : null,
    version: String(gl.getParameter(gl.VERSION)),
  };
}

/**
 * render-engine on WebGL 2 (#193, render-engine#551): the one composition (`crates/worldgen-scene`
 * through `apps/web-render`'s `MirroredWorld`) builds a mirrored render-engine `World` in a worker
 * (`composition.worker.ts`: kits read and transcoded, chunks built off the main thread), and each
 * frame its changes go to three-lighting's `WorldMirror`, which keeps the three.js objects in step;
 * `WorldMirror.prepare` sets `Lighting` to the frame's scene and view settings, and
 * `Lighting.render` draws on three's `WebGLRenderer`. The batches live under one group that R3F's
 * scene holds ({@link MirrorLane.root}).
 */
export type MirrorLane = RenderLane & { readonly root: Group };

export async function startMirrorLane(
  canvas: HTMLCanvasElement,
  meadow: MeadowChoice,
): Promise<MirrorLane> {
  // Lighting resolves the frame into an MSAA HDR target and tone maps it itself.
  const renderer = new WebGLRenderer({
    canvas,
    antialias: false,
    powerPreference: "high-performance",
  });
  const gl = renderer.getContext();
  if (!(gl instanceof WebGL2RenderingContext)) {
    renderer.dispose();
    throw new Error("three.js did not create a WebGL 2 context");
  }
  renderer.info.autoReset = false;
  // The LUTs ship with three-lighting; the build emits them as assets.
  const luts = await loadToneMappingLuts();
  const capabilities = webgl2Capabilities(gl);
  const device = { ...contextInfo(gl), capabilities };

  const worker = new Worker(new URL("./composition.worker.ts", import.meta.url), {
    type: "module",
  });
  let seq = 0;
  /** The last call that changed what the world holds, and the last call the worker has run. */
  let lastChange = 0;
  let caughtUp = 0;
  const waiting: { seq: number; resolve: () => void }[] = [];
  const call = (body: UnnumberedCall, change = true): number => {
    seq += 1;
    if (change) lastChange = seq;
    worker.postMessage({ ...body, seq } as CompositionCall);
    return seq;
  };
  /** Resolves once the worker has run every call posted so far and the page applied its frame. */
  const allApplied = (): Promise<void> =>
    caughtUp >= lastChange
      ? Promise.resolve()
      : new Promise((resolve) => waiting.push({ seq: lastChange, resolve }));

  // The frames the worker answered, applied in order at the next animation frame.
  const frames: (MirrorChanges & { commands: string; seq: number; ms: number })[] = [];
  let inFlight = false;
  let failure: string | null = null;
  /** Answers `readKits` once the worker has read the kits. */
  let kitsRead: ((read: KitsRead) => void) | null = null;
  let workerReport: Record<string, unknown> = {};
  const workerFrame = { ms: 0, maxMs: 0 };

  const started = new Promise<void>((resolve, reject) => {
    worker.onmessage = (event: MessageEvent<CompositionReply>) => {
      const reply = event.data;
      switch (reply.op) {
        case "ready":
          resolve();
          break;
        case "error":
          console.error(`composition: ${reply.message}`);
          failure ??= reply.message;
          reject(new Error(reply.message));
          break;
        case "frame":
          inFlight = false;
          frames.push({ commands: reply.commands, data: reply.data, seq: reply.seq, ms: reply.ms });
          workerFrame.ms = reply.ms;
          workerFrame.maxMs = Math.max(workerFrame.maxMs, reply.ms);
          if (reply.report) workerReport = JSON.parse(reply.report) as Record<string, unknown>;
          break;
        case "plantFit":
          publishPlantFit(reply.fit);
          break;
        case "kits":
          publishRockCollisions(reply.rocks);
          kitsRead?.({ forest: reply.forest, errors: reply.errors });
          break;
      }
    };
    worker.onerror = (event) => reject(new Error(`composition worker: ${event.message}`));
  });
  call({
    op: "start",
    capabilities,
    lodProfile: LOD_PROFILE,
    cell: mirrorCell(window.location.search),
    // The kits' maps as BC7 where the context samples it, as three's KTX2Loader chose before
    // (#193): a quarter of RGBA8's memory and upload.
    encoding: gl.getExtension("EXT_texture_compression_bptc") ? "bc7" : "rgba8",
  });
  await started;

  const sink: CompositionSink = {
    addChunk(id, arrays) {
      call({ op: "chunk", id, arrays });
      return arraysBytes(arrays);
    },
    removeChunk(id) {
      call({ op: "drop", id });
    },
    setFarParts(parts) {
      const posted = performance.now();
      call({ op: "far", parts: [...parts] });
      return performance.now() - posted;
    },
    clearFarTerrain() {
      call({ op: "clearFar" });
      return 0;
    },
    readKits(choice) {
      return new Promise((resolve) => {
        kitsRead = resolve;
        call({ op: "kits", choice: { ...choice, root: choice.root.href } }, false);
      });
    },
    setMeadow(quality, field) {
      call({ op: "meadow", quality, field });
    },
    setLighting(json) {
      call({ op: "light", json });
    },
  };
  const composed = composedLane("webgl2", sink, meadow);

  const mirror = new WorldMirror();
  mirror.root.name = "worldgen world";
  let lighting: Lighting | null = null;
  let shadowMaps = "";
  const forward = new Vector3();
  const stats = { frames: 0, frameMs: 0, applyMs: 0, maxApplyMs: 0, applied: 0, uploadBytes: 0 };
  let slowest = { ms: 0, frame: 0, applyMs: 0, prepareMs: 0, renderMs: 0, programs: 0 };
  /** The last frame's scene and camera, which `measure` draws again. */
  let last: { scene: Scene; camera: PerspectiveCamera } | null = null;
  let disposed = false;

  /**
   * Bridge until `WorldMirror` compiles a batch's programs before it draws it (render-engine#558):
   * a batch whose material has no programs yet is hidden while three-lighting compiles them in the
   * background (`Lighting.prepare` on a stand-in sharing its geometry, material, tint and shadow
   * casting, so the programs are the batch's own), then shown, as the old lane declared its
   * materials ahead (#157). Without it the frame that first draws a kit's batches compiled every
   * program on the main thread (6.0 s at startup on the river route).
   */
  const programs = new WeakMap<Material, Promise<unknown>>();
  const compilingMaterials = new WeakSet<Material>();
  let compiling = 0;
  const holdUncompiled = (camera: PerspectiveCamera) => {
    if (!lighting) return;
    const stage = new ThreeScene();
    const held: Mesh[] = [];
    const fresh = new Set<Material>();
    for (const child of mirror.root.children) {
      const mesh = child as Mesh;
      if (!mesh.isMesh) continue;
      const materials = Array.isArray(mesh.material) ? mesh.material : [mesh.material];
      const unknown = materials.filter((material) => !programs.has(material));
      if (unknown.length > 0) {
        const instanced = mesh as InstancedMesh;
        const standIn = instanced.isInstancedMesh
          ? new InstancedMesh(mesh.geometry, mesh.material, 1)
          : new Mesh(mesh.geometry, mesh.material);
        if (instanced.isInstancedMesh && instanced.instanceColor) {
          (standIn as InstancedMesh).instanceColor = instanced.instanceColor;
        }
        standIn.castShadow = mesh.castShadow;
        standIn.receiveShadow = mesh.receiveShadow;
        standIn.userData = mesh.userData;
        standIn.frustumCulled = false;
        stage.add(standIn);
        for (const material of unknown) fresh.add(material);
      }
      if (materials.some((m) => unknown.includes(m) || compilingMaterials.has(m))) {
        mesh.visible = false;
        held.push(mesh);
      }
    }
    if (fresh.size > 0) {
      compiling += 1;
      const done = lighting
        .prepare(renderer, stage, camera)
        .catch((error: unknown) => console.warn(`mirror: programs not prepared (${String(error)})`))
        .finally(() => {
          compiling -= 1;
          for (const material of fresh) compilingMaterials.delete(material);
        });
      for (const material of fresh) {
        programs.set(material, done);
        compilingMaterials.add(material);
      }
    }
    for (const mesh of held) {
      const materials = Array.isArray(mesh.material) ? mesh.material : [mesh.material];
      void Promise.all(materials.map((m) => programs.get(m))).then(() => {
        const now = Array.isArray(mesh.material) ? mesh.material : [mesh.material];
        if (!now.some((m) => compilingMaterials.has(m) || !programs.has(m))) mesh.visible = true;
      });
    }
  };

  /** Batches or materials arrived since the last check for programs to compile. */
  let newMaterials = false;

  /** Applies the frames the worker answered, in order; the milliseconds. */
  const apply = (): number => {
    const begun = performance.now();
    for (let frame = frames.shift(); frame; frame = frames.shift()) {
      const work = mirror.apply(frame);
      stats.applied += 1;
      stats.uploadBytes += work.uploadBytes;
      caughtUp = frame.seq;
      // A batch names its material, a material command sets one: either may need programs.
      newMaterials ||= work.batches > 0 || frame.commands.includes('"material"');
    }
    for (let i = waiting.length - 1; i >= 0; i -= 1) {
      const wait = waiting[i];
      if (wait && wait.seq <= caughtUp) {
        waiting.splice(i, 1);
        wait.resolve();
      }
    }
    return performance.now() - begun;
  };

  return {
    backend: "webgl2",
    gl: renderer,
    root: mirror.root,
    show: composed.show,
    setFarTerrain: composed.setFarTerrain,
    readKits: composed.readKits,
    setMeadow: composed.setMeadow,
    setLighting: composed.setLighting,
    frame(scene: Scene, camera: PerspectiveCamera, seconds: number): LaneState {
      if (failure) return "failed";
      if (gl.isContextLost()) return "recovering";
      const begun = performance.now();
      const applyMs = apply();
      stats.applyMs = applyMs;
      stats.maxApplyMs = Math.max(stats.maxApplyMs, applyMs);
      // The next frame's composition, from this camera: one in flight at a time.
      if (!inFlight) {
        inFlight = true;
        camera.getWorldDirection(forward);
        call(
          {
            op: "frame",
            eye: [camera.position.x, camera.position.y, camera.position.z],
            forward: [forward.x, forward.y, forward.z],
            fovY: (camera.fov * Math.PI) / 180,
            near: camera.near,
            time: seconds,
            report: stats.frames % REPORT_FRAMES === 0,
          },
          false,
        );
      }
      const frameScene = mirror.scene;
      if (!frameScene) {
        renderer.clear();
        return "drawing";
      }
      // `Lighting`'s shadow map sizes are its constructor's: a new one when the profile's change.
      const options = sceneLightingOptions(frameScene);
      const sizes = `${options.shadowMapSize}/${options.pointShadowMapSize}`;
      if (!lighting || sizes !== shadowMaps) {
        lighting?.dispose();
        lighting = new Lighting(luts, options);
        shadowMaps = sizes;
      }
      if (newMaterials) {
        newMaterials = false;
        holdUncompiled(camera);
      }
      const prepareBegun = performance.now();
      mirror.prepare(lighting, camera, gl.drawingBufferHeight);
      const grass = mirror.grass;
      grassFieldLog.pending = grass?.visible ? grass.work.pending : 0;
      grassFieldLog.squares = grass?.visible ? grass.work.squares : 0;
      renderer.info.reset();
      const renderBegun = performance.now();
      lighting.render(renderer, scene, camera);
      const ended = performance.now();
      stats.frames += 1;
      stats.frameMs = ended - begun;
      // The slowest frame so far, in its parts: what a hitch was made of.
      if (stats.frameMs > slowest.ms) {
        slowest = {
          ms: stats.frameMs,
          frame: stats.frames,
          applyMs,
          prepareMs: renderBegun - prepareBegun,
          renderMs: ended - renderBegun,
          programs: renderer.info.programs?.length ?? 0,
        };
      }
      last = { scene, camera };
      return "drawing";
    },
    frameWork() {
      return {
        cpuMs: stats.frameMs,
        applyMs: stats.applyMs,
        draws: renderer.info.render.calls,
        triangles: renderer.info.render.triangles,
        shadowTriangles: null,
      };
    },
    pipelinesPending() {
      // The composition's calls not yet mirrored on the page, and programs compiling.
      return (caughtUp >= lastChange ? 0 : 1) + compiling;
    },
    async settled() {
      await allApplied();
      const grass = mirror.grass;
      if (grass?.visible) await grass.settled();
    },
    report(): LaneReport {
      const grass = mirror.grass;
      return {
        ...workerReport,
        backend: "webgl2",
        frames: stats.frames,
        renderMs: stats.frameMs,
        applyMs: stats.applyMs,
        maxApplyMs: stats.maxApplyMs,
        slowestFrame: slowest,
        appliedFrames: stats.applied,
        mirroredBytes: stats.uploadBytes,
        batches: mirror.batchCount,
        composition: { frameMs: workerFrame.ms, maxFrameMs: workerFrame.maxMs },
        draws: renderer.info.render.calls,
        drawnTriangles: renderer.info.render.triangles,
        passes: lighting?.frameWork.passes ?? 0,
        shownChunks: composed.shown.size,
        grass: grass ? { visible: grass.visible, ...grass.work } : null,
        device,
        lost: gl.isContextLost() ? "context lost" : null,
        failed: failure,
      };
    },
    /**
     * WebGL 2 has no GPU timestamps here, so the frame is timed whole: `frames` draws of the last
     * frame, each waited for by a one-pixel read-back, as the median wall time per frame (CPU and
     * GPU in series, so an upper bound on either).
     */
    async measure(frames: number) {
      if (!last || !lighting || gl.isContextLost()) return null;
      const pixel = new Uint8Array(4);
      const times: number[] = [];
      const cpu: number[] = [];
      for (let frame = 0; frame < frames + 10; frame += 1) {
        const begun = performance.now();
        lighting.render(renderer, last.scene, last.camera);
        const drawn = performance.now();
        gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, pixel);
        // The first frames compile and warm up.
        if (frame >= 10) {
          times.push(performance.now() - begun);
          cpu.push(drawn - begun);
        }
      }
      const median = (values: number[]) =>
        [...values].sort((a, b) => a - b)[Math.floor(values.length / 2)] ?? 0;
      return { frames, gpuMs: null, cpuMs: median(cpu), wallMs: median(times) };
    },
    loseDevice() {
      const extension = gl.getExtension("WEBGL_lose_context");
      extension?.loseContext();
      // three restores its resources when the context comes back.
      window.setTimeout(() => extension?.restoreContext(), 500);
    },
    dispose() {
      if (disposed) return;
      disposed = true;
      worker.terminate();
      composed.dispose();
      mirror.dispose();
      lighting?.dispose();
      renderer.dispose();
    },
  };
}
