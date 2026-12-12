import { createContext, memo, Suspense, useContext, useEffect, useMemo, useRef } from "react";
import { Canvas, useFrame, useThree } from "@react-three/fiber";
import { Physics } from "@react-three/rapier";
import type { Group, PerspectiveCamera } from "three";
import type { BenchmarkRoute } from "../player/benchmarkRoutes";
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
import { loadMeadowKit, meadowKitUrl, type MeadowKit } from "./meadowKit";
import { forestEnabled } from "./forest";
import { forestKitsUrl, loadForestKit, type ForestKit } from "./forestKit";
import { sharedRockKit } from "./rockKit";
import { rocksEnabled } from "./rocks";
import { loadOutpostKit, outpostKitUrl, type OutpostKit } from "./outpostKit";
import { loadSurfaceDetail, surfaceDetailUrl, type SurfaceDetail } from "./surfaceDetail";
import { loadTerrainKit, terrainKitUrl, type TerrainKit } from "./terrainKit";
import { clockHour, sceneLight, type LightPreset } from "./sceneLighting";
import { startWebGl2Lane, type WebGl2Lane } from "./webgl2Lane";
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
export type LaneHolder = { lane: RenderLane | null };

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

let kitLoading: Promise<MeadowKit | null> | undefined;
/** The kit once it loaded (null: missing), so a settings change hands it over at once. */
let kitLoaded: MeadowKit | null | undefined;

/**
 * The meadow kit, fetched once per page. Without it (not fetched, or a broken file) the page draws
 * no flowers, and no grass under `?grassSource=kit`, and says why in the console.
 */
function meadowKit(): Promise<MeadowKit | null> {
  kitLoading ??= loadMeadowKit(meadowKitUrl())
    .catch((error: unknown) => {
      console.warn(
        `meadow: no kit (${String(error)}); run apps/web-three/scripts/fetch-meadow-kit.sh`,
      );
      return null;
    })
    .then((kit) => {
      kitLoaded = kit;
      return kit;
    });
  return kitLoading;
}

let outpostLoading: Promise<OutpostKit | null> | undefined;

/**
 * The outpost kit (#126), fetched once per page. Without it (not fetched, or a broken file) the
 * lanes draw the buildings' collision massing and the console says why.
 */
function outpostKit(): Promise<OutpostKit | null> {
  outpostLoading ??= loadOutpostKit(outpostKitUrl()).catch((error: unknown) => {
    console.warn(
      `buildings: massing only (${String(error)}); run apps/web-three/scripts/fetch-outpost-kit.sh`,
    );
    return null;
  });
  return outpostLoading;
}

let forestLoading: Promise<ForestKit | null> | undefined;

/**
 * The Greyhaven tree, pine and nature kits (#155), fetched once per page; `?forest=off` keeps the
 * primitives. A kit not fetched (or a broken file) leaves its plants primitive and the console
 * says why.
 */
function forestKit(): Promise<ForestKit | null> {
  forestLoading ??= forestEnabled(window.location.search)
    ? loadForestKit(forestKitsUrl()).catch((error: unknown) => {
        console.warn(
          `forests: primitives (${String(error)}); run apps/web-three/scripts/fetch-forest-kits.sh`,
        );
        return null;
      })
    : Promise.resolve(null);
  return forestLoading;
}

let surfaceDetailLoading: Promise<SurfaceDetail | null> | undefined;

/**
 * asset-tooling's surface-detail maps (#127), fetched once per page. Without them the ground, rocks
 * and trunks draw without detail normals and the console says why.
 */
function surfaceDetail(): Promise<SurfaceDetail | null> {
  surfaceDetailLoading ??= loadSurfaceDetail(surfaceDetailUrl()).catch((error: unknown) => {
    console.warn(
      `surface detail not drawn (${String(error)}); run apps/web-three/scripts/fetch-surface-detail.sh`,
    );
    return null;
  });
  return surfaceDetailLoading;
}

let terrainKitLoading: Promise<TerrainKit | null> | undefined;

/**
 * asset-tooling's greyhaven-terrain layers (#127), fetched once per page. Without them the ground
 * keeps its vertex colours and the console says why. `?ground=plain` keeps them too, for before
 * and after captures.
 */
function terrainKit(): Promise<TerrainKit | null> {
  if (new URLSearchParams(window.location.search).get("ground") === "plain") {
    return Promise.resolve(null);
  }
  terrainKitLoading ??= loadTerrainKit(terrainKitUrl()).catch((error: unknown) => {
    console.warn(
      `textured ground not drawn (${String(error)}); run apps/web-three/scripts/fetch-terrain-kit.sh`,
    );
    return null;
  });
  return terrainKitLoading;
}

/** The kits a lane that reads its own reads, as the page's query asks (`KitChoice`). */
function kitChoice(search: string): KitChoice {
  return {
    root: forestKitsUrl(),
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
  grass,
  light,
}: {
  onFrame?: WorldCanvasProps["onFrame"];
  onFailure: (reason: string) => void;
  grass: GrassSettings;
  light: LightPreset;
}) {
  const holder = useLane();
  const failed = useRef(false);
  const sinceReport = useRef(0);
  const smoothed = useRef(0);
  const lit = useRef<{ lane: RenderLane; light: LightPreset } | null>(null);
  const meadow = useRef<{ lane: RenderLane; grass: GrassSettings } | null>(null);
  const buildings = useRef<RenderLane | null>(null);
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
    if (buildings.current !== lane) {
      buildings.current = lane;
      if (lane.readKits) {
        // The lane reads its kits itself, in the wasm through render-engine's kit reader (#193).
        lane.readKits(kitChoice(window.location.search));
      } else {
        void outpostKit().then((kit) => {
          if (buildings.current === lane) lane.setBuildings?.(kit);
        });
        void forestKit().then((kit) => {
          if (buildings.current === lane) lane.setForest?.(kit);
        });
        void sharedRockKit().then((kit) => {
          if (buildings.current === lane) lane.setRocks?.(kit);
        });
        void surfaceDetail().then((detail) => {
          if (buildings.current === lane) lane.setSurfaceDetail?.(detail);
        });
        void terrainKit().then((kit) => {
          if (buildings.current === lane) lane.setTerrainKit?.(kit);
        });
      }
    }
    if (meadow.current?.lane !== lane || meadow.current.grass !== grass) {
      const asked = { lane, grass };
      meadow.current = asked;
      const { quality, source } = meadowChoice(grass);
      // The grass field draws at once (#156); the kit's flowers (or its grass) once it loaded.
      lane.setMeadow(kitLoaded ?? null, quality, source);
      if (kitLoaded === undefined && !lane.readKits) {
        void meadowKit().then((kit) => {
          if (meadow.current === asked) lane.setMeadow(kit, quality, source);
        });
      }
    }
    const laneState = lane.frame(
      state.scene,
      state.camera as PerspectiveCamera,
      state.clock.elapsedTime,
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

/** The WebGL 2 lane's chunks live in R3F's scene, which three-lighting draws. */
function LaneObjects() {
  const holder = useLane();
  const scene = useThree((state) => state.scene);
  const added = useRef<Group | null>(null);
  useFrame(() => {
    const lane = holder.lane;
    if (lane?.backend !== "webgl2" || added.current) return;
    added.current = (lane as WebGl2Lane).root;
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
      className="absolute inset-0"
      data-world-canvas
      camera={{ fov: 72, near: 0.1, far: CAMERA_FAR, position: world.spawn }}
      dpr={[1, 1.75]}
      gl={async ({ canvas }) => {
        if (!(canvas instanceof HTMLCanvasElement)) {
          throw new Error("WorldCanvas requires an HTML canvas");
        }
        try {
          const started = await startBackend(preference, {
            webgpu: () => startWebGpuLane(canvas, meadowChoice(grass)),
            webgl2: () => startWebGl2Lane(canvas, meadowChoice(grass)),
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
