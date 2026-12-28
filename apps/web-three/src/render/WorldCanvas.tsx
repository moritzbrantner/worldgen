import { createContext, memo, Suspense, useContext, useEffect, useMemo, useRef } from "react";
import { Canvas, useFrame, useThree } from "@react-three/fiber";
import { Physics } from "@react-three/rapier";
import type { Group, PerspectiveCamera } from "three";
import type { BenchmarkRoute } from "../player/benchmarkRoutes";
import { grassBodies, walkers } from "../player/body";
import { MapPose } from "../map/MapPose";
import { World } from "../world/World";
import type {
  WorldDiagnostics,
  WorldRegeneration,
  WorldSnapshot,
  WorldSource,
} from "../world/types";
import {
  NoGraphicsBackendError,
  startBackend,
  type Attempt,
  type RendererPreference,
} from "./backend";
import type { MeadowQuality } from "../world/meadow";
import type { GrassSource } from "./grassField";
import {
  type FrameWork,
  type LaneReport,
  type KitChoice,
  type MeadowChoice,
  type RenderLane,
  type StartedLane,
} from "./lane";
import { forestEnabled, kitsUrl } from "./forest";
import { rocksEnabled } from "./rocks";
import { clockHour, sceneLight, type LightPreset } from "./sceneLighting";
import { startMirrorLane, type MirrorLane } from "./mirrorLane";
import { startWebGpuLane } from "./webgpuLane";
import { farTerrainEnabled } from "../world/loadWorld";

/**
 * The camera's far plane (m): past the far terrain's corners (#150, about 14.5 km), or the streamed
 * ring's reach with margin under `?far=off`.
 */
const CAMERA_FAR =
  typeof window !== "undefined" && !farTerrainEnabled(window.location.search) ? 700 : 16_000;

/** No backend started, or the started one failed for good. */
export type LaneFailure = {
  preference: RendererPreference;
  attempts: readonly Attempt[];
  reason: string;
};

/** The canvas's lane once it started; R3F mounts the scene only after its renderer exists. */
export type LaneHolder = {
  lane: RenderLane | null;
  /** Only the river route's stationary inspection passes override the live clock. */
  stillSeconds?: number;
};

const LaneContext = createContext<LaneHolder>({ lane: null });

/** The lane drawing this canvas, for the world's chunk lifecycle and the route. */
export function useLane(): LaneHolder {
  return useContext(LaneContext);
}

type WorldCanvasProps = {
  world: WorldSnapshot;
  source: WorldSource;
  regeneration?: WorldRegeneration;
  preference: RendererPreference;
  onLane: (started: StartedLane) => void;
  onLaneFailure: (failure: LaneFailure) => void;
  /**
   * Called once the kits have been read, with those that could not be, each naming its `scripts/fetch-*.sh` (#194): the kits are
   * required and nothing stands in for them, so the page shows them as an error.
   */
  onKits: (errors: readonly string[]) => void;
  benchmark: BenchmarkRoute | null;
  /** `?route=river`: the camera flies the river route instead of the player walking (#123). */
  riverRoute: boolean;
  physicsProbe: boolean;
  grass: GrassSettings;
  /** The outdoor light (#128); the page's clock is `?hour=` or `?time=`. */
  light: LightPreset;
  onDiagnostics?: (diagnostics: WorldDiagnostics) => void;
  onFrame?: (frameMs: number, work: FrameWork, report: LaneReport) => void;
};

/**
 * Grass Lab's meadow as the settings ask for it (#125), and what draws its grass (#156,
 * `?grassSource=`).
 */
export type GrassSettings = { enabled: boolean; quality: MeadowQuality; source: GrassSource };

/** What a lane draws for `grass`. */
function meadowChoice(grass: GrassSettings): MeadowChoice {
  return { quality: grass.enabled ? grass.quality : null, source: grass.source };
}

/**
 * The kits the composition reads, as the page's query asks (`KitChoice`): the forests unless
 * `?forest=off`, the rocks unless `?rocks=off` (each draws nothing when off), the textured ground
 * unless `?ground=plain`. A kit not fetched is an error naming its `scripts/fetch-*.sh` (#194).
 */
function kitChoice(search: string): KitChoice {
  return {
    root: kitsUrl(),
    forest: forestEnabled(search),
    rocks: rocksEnabled(search),
    ground: new URLSearchParams(search).get("ground") !== "plain",
  };
}

/** What R3F holds when no backend started: draws nothing, so the page can show why. */
function inert(canvas: HTMLCanvasElement) {
  return {
    domElement: canvas,
    setSize() {},
    setPixelRatio() {},
    render() {},
    dispose() {},
  };
}

/**
 * The lane's frame, after R3F's own frame callbacks (the player, Rapier) moved the camera: the
 * priority takes R3F's render over, so only the lane draws.
 */
function LaneFrame({
  onFrame,
  onFailure,
  onKits,
  grass,
  light,
}: {
  onFrame?: WorldCanvasProps["onFrame"];
  onFailure: (reason: string) => void;
  onKits: (errors: readonly string[]) => void;
  grass: GrassSettings;
  light: LightPreset;
}) {
  const holder = useLane();
  const failed = useRef(false);
  const sinceReport = useRef(0);
  const smoothed = useRef(0);
  const lit = useRef<{ lane: RenderLane; light: LightPreset } | null>(null);
  const meadow = useRef<{ lane: RenderLane; grass: GrassSettings } | null>(null);
  const kits = useRef<RenderLane | null>(null);
  useFrame((state, delta) => {
    const lane = holder.lane;
    if (!lane) return;
    if (lit.current?.lane !== lane || lit.current.light !== light) {
      const asked = { lane, light };
      lit.current = asked;
      void sceneLight(light, clockHour(window.location.search)).then((values) => {
        if (lit.current === asked) lane.setLighting(values);
      });
    }
    if (kits.current !== lane) {
      kits.current = lane;
      // The composition reads the kits in the wasm through render-engine's kit reader (#193).
      void lane.readKits(kitChoice(window.location.search)).then((errors) => {
        if (kits.current === lane) onKits(errors);
      });
    }
    if (meadow.current?.lane !== lane || meadow.current.grass !== grass) {
      meadow.current = { lane, grass };
      const { quality, source } = meadowChoice(grass);
      // The grass field draws at once (#156); the kit's flowers (or its grass) once it is read.
      lane.setMeadow(quality, source);
    }
    const laneState = lane.frame(
      state.scene,
      state.camera as PerspectiveCamera,
      holder.stillSeconds ?? state.clock.elapsedTime,
      // The player's capsule pushes the grass aside (#254); the player moved it this frame.
      grassBodies(),
      walkers(),
    );
    if (laneState === "failed" && !failed.current) {
      failed.current = true;
      onFailure(String(lane.report().failed ?? "the WebGPU device could not be recreated"));
    }
    if (!onFrame) return;
    const frameMs = delta * 1000;
    smoothed.current =
      smoothed.current === 0 ? frameMs : smoothed.current + (frameMs - smoothed.current) * 0.15;
    sinceReport.current += delta;
    if (sinceReport.current < 0.25) return;
    sinceReport.current = 0;
    onFrame(smoothed.current, lane.frameWork(), lane.report());
  }, 1);
  return null;
}

/** The WebGL 2 lane's mirrored world lives in R3F's scene, which three-lighting draws. */
function LaneObjects() {
  const holder = useLane();
  const scene = useThree((state) => state.scene);
  const added = useRef<Group | null>(null);
  useFrame(() => {
    const lane = holder.lane;
    if (lane?.backend !== "webgl2" || added.current) return;
    added.current = (lane as MirrorLane).root;
    scene.add(added.current);
  });
  useEffect(
    () => () => {
      if (added.current) scene.remove(added.current);
      added.current = null;
    },
    [scene],
  );
  return null;
}

export const WorldCanvas = memo(function WorldCanvas({
  world,
  source,
  regeneration,
  preference,
  onLane,
  onLaneFailure,
  onKits,
  benchmark,
  riverRoute,
  physicsProbe,
  grass,
  light,
  onDiagnostics,
  onFrame,
}: WorldCanvasProps) {
  const holder = useMemo<LaneHolder>(() => ({ lane: null }), []);
  useEffect(
    () => () => {
      holder.lane?.dispose();
      holder.lane = null;
    },
    [holder],
  );
  return (
    <Canvas
      onCreated={({ scene }) => {
        // Each shadow or main pass is a complete three.js scene render. Hand its
        // commands to the GPU while the CPU prepares the next pass (#245).
        if (holder.lane?.backend === "webgl2") {
          scene.onAfterRender = (renderer) => renderer.getContext().flush();
        }
      }}
      className="absolute inset-0"
      data-world-canvas
      camera={{
        fov: 72,
        near: 0.1,
        far: CAMERA_FAR,
        position: world.spawn,
        // Level with the horizon. Without a rotation R3F looks at the origin, the ground below the
        // spawn; the benchmark routes keep that start, so their runs stay comparable.
        ...(benchmark ? {} : { rotation: [0, 0, 0] as const }),
      }}
      dpr={[1, 1.75]}
      gl={async ({ canvas }) => {
        if (!(canvas instanceof HTMLCanvasElement)) {
          throw new Error("WorldCanvas requires an HTML canvas");
        }
        try {
          const started = await startBackend(preference, {
            webgpu: () => startWebGpuLane(canvas, meadowChoice(grass)),
            webgl2: () => startMirrorLane(canvas, meadowChoice(grass)),
          });
          holder.lane = started.value;
          onLane({ lane: started.value, attempts: started.attempts });
          return started.value.gl as never;
        } catch (error) {
          const attempts = error instanceof NoGraphicsBackendError ? error.attempts : [];
          onLaneFailure({
            preference,
            attempts,
            reason: error instanceof Error ? error.message : String(error),
          });
          return inert(canvas) as never;
        }
      }}
    >
      <LaneContext.Provider value={holder}>
        <LaneObjects />
        <MapPose />
        <Suspense fallback={null}>
          <Physics gravity={[0, -24, 0]} timeStep={1 / 60} colliders={false}>
            <World
              source={source}
              sourceKey={world.seed}
              regeneration={regeneration}
              spawn={world.spawn}
              benchmark={benchmark}
              riverRoute={riverRoute}
              physicsProbe={physicsProbe}
              onDiagnostics={onDiagnostics}
            />
          </Physics>
        </Suspense>
        <LaneFrame
          grass={grass}
          light={light}
          onFrame={onFrame}
          onKits={onKits}
          onFailure={(reason) => {
            const lane = holder.lane;
            onLaneFailure({
              preference,
              attempts: lane ? [{ backend: lane.backend, reason }] : [],
              reason,
            });
          }}
        />
      </LaneContext.Provider>
    </Canvas>
  );
});
