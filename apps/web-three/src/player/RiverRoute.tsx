import { useEffect, useRef } from "react";
import { useFrame, useThree } from "@react-three/fiber";
import type { PerspectiveCamera } from "three";
import { farTerrainLog, grassFieldLog, uploadLog, type FrameWork } from "../render/lane";
import { ROUTE_FPS, stillSeconds } from "./riverClock";
import { useLane } from "../render/WorldCanvas";
import { acceptanceViews, reviewView, riverRoute } from "../world/loadWorld";
import { reviewViewParam } from "../world/reviewView";
import type { RuntimeDiagnostics, WorldSource } from "../world/types";

/** Floats per pose: x, y, z, yaw, pitch (`worldgen_core::river_route`). */
const POSE_FLOATS = 5;
/** The native route's stills, by route frame (`worldgen_core::RIVER_ROUTE_STILLS`). */
export const RIVER_STILLS: readonly (readonly [string, number])[] = [
  ["low", 180],
  ["downstream", 720],
  ["rise", 1440],
  ["overview", 1740],
];
/** The scene acceptance route's close views (#129), after the stills (`worldgen_core::ACCEPTANCE_VIEWS`). */
export const ACCEPTANCE_VIEWS: readonly string[] = ["water", "grass", "rock", "house", "landscape"];
/** A review view of one spot (#168, `?view=`), flown last when the page has one. */
export const REVIEW_VIEW = "view";

/** How many stills the route stops at: its own, the acceptance views and a review view. */
export function stillCount(review: boolean): number {
  return RIVER_STILLS.length + ACCEPTANCE_VIEWS.length + (review ? 1 : 0);
}

/** A still's name and the route frame it shows (`null` for an acceptance or review view). */
export function stillAt(index: number): [string, number | null] {
  const still = RIVER_STILLS[index];
  if (still) return [still[0], still[1]];
  const view = index - RIVER_STILLS.length;
  return [ACCEPTANCE_VIEWS[view] ?? (view === ACCEPTANCE_VIEWS.length ? REVIEW_VIEW : ""), null];
}

/**
 * The stills' poses, packed like the route's: its poses at the still frames, then the views, then
 * the review view's (`review`, empty without one).
 */
export function stillPosesOf(
  route: Float32Array,
  views: Float32Array,
  review: Float32Array = new Float32Array(),
): Float32Array {
  const reviewed = review.length >= POSE_FLOATS;
  const packed = new Float32Array(stillCount(reviewed) * POSE_FLOATS);
  RIVER_STILLS.forEach(([, frame], index) => {
    packed.set(route.subarray(frame * POSE_FLOATS, (frame + 1) * POSE_FLOATS), index * POSE_FLOATS);
  });
  packed.set(
    views.subarray(0, ACCEPTANCE_VIEWS.length * POSE_FLOATS),
    RIVER_STILLS.length * POSE_FLOATS,
  );
  if (reviewed) {
    packed.set(
      review.subarray(0, POSE_FLOATS),
      (RIVER_STILLS.length + ACCEPTANCE_VIEWS.length) * POSE_FLOATS,
    );
  }
  return packed;
}

/** Timed frames at each still. */
const STILL_FRAMES = 120;
/**
 * Longest wait for the streaming to settle, at the start and at each still (ms): on WebGL 2 the
 * grass field places a fresh view's blades within 4 ms a frame, which takes up to about half a
 * minute at high (#156).
 */
const SETTLE_LIMIT_MS = 60_000;
/** Frames the streaming must stay settled before the flight or a still begins. */
const SETTLED_FRAMES = 30;

type Quantiles = { p50: number; p95: number; max: number; mean: number };

export function quantiles(values: readonly number[]): Quantiles {
  if (values.length === 0) return { p50: 0, p95: 0, max: 0, mean: 0 };
  const sorted = [...values].sort((a, b) => a - b);
  const at = (q: number) => sorted[Math.min(sorted.length - 1, Math.floor(q * sorted.length))] ?? 0;
  return {
    p50: at(0.5),
    p95: at(0.95),
    max: sorted[sorted.length - 1] ?? 0,
    mean: sorted.reduce((sum, value) => sum + value, 0) / sorted.length,
  };
}

/** One flown frame. */
type FrameSample = {
  frame: number;
  /** Since the previous animation frame. */
  intervalMs: number;
  /** Desired chunks with nothing resident to show. */
  missing: number;
  /** Browser snapshot counts, independent of the planner's residency counters. */
  activeSnapshots: number;
  cachedSnapshots: number;
  fallbackChunks: number;
  /** The grass field's squares in view, and those still waiting for their blades (#156, WebGL 2). */
  grassSquares: number;
  grassPending: number;
} & FrameWork;

type Still = {
  cameraPose: number[];
  name: string;
  /** The route frame it shows; `null` for an acceptance view. */
  frame: number | null;
  sceneSeconds: number;
  settledMs: number;
  measure: Record<string, unknown> | null;
  /** The lane's meadow at the still (#125): its quality and the patches it showed. */
  meadow?: unknown;
  /** The trees and shrubs drawn (#155): from the kits or none, plants per level. */
  forest?: unknown;
};

/** What `window.__worldgenRoute` shows the evidence script (`scripts/river-route.py`). */
export type RouteStatus = {
  phase: "loading" | "settling" | "flying" | "still" | "done" | "error";
  frame: number;
  /** The still waiting for its capture, under `?routeHold=1`. */
  still: string | null;
  /** Lets a held still go on after its capture. */
  resume: () => void;
  error: string | null;
  report: Record<string, unknown> | null;
};

declare global {
  interface Window {
    __worldgenRoute?: RouteStatus;
  }
}

type Phase =
  | { kind: "loading" }
  | {
      kind: "settling";
      from: Float32Array;
      pose: number;
      since: number;
      settled: number;
      next: Phase;
    }
  | { kind: "flying"; frame: number }
  | { kind: "measuring" }
  | { kind: "holding" }
  | { kind: "stills"; index: number }
  | { kind: "done" };

function place(
  camera: PerspectiveCamera,
  poses: Float32Array,
  frame: number,
): [number, number, number] {
  const at = frame * POSE_FLOATS;
  const x = poses[at] ?? 0;
  const y = poses[at + 1] ?? 0;
  const z = poses[at + 2] ?? 0;
  const yaw = poses[at + 3] ?? 0;
  const pitch = poses[at + 4] ?? 0;
  camera.position.set(x, y, z);
  camera.lookAt(
    x + Math.cos(yaw) * Math.cos(pitch),
    y + Math.sin(pitch),
    z + Math.sin(yaw) * Math.cos(pitch),
  );
  camera.updateMatrixWorld();
  return [x, y, z];
}

/**
 * `?route=river` (#123): the camera flies the river route, the same poses as the native viewer's
 * `--route --river`, one route frame per animation frame, then stops at its four stills, the
 * acceptance views and a `?view=` review view (#168) to time them (`RenderLane.measure`) and, under
 * `?routeHold=1`, to wait for a capture. The world streams around the camera as it would around the
 * player. The report lands in `window.__worldgenRoute`.
 */
export function RiverRoute({
  source,
  onPosition,
  streaming,
}: {
  source: WorldSource;
  onPosition: (position: [number, number, number]) => void;
  streaming: () => RuntimeDiagnostics & { activeSnapshots: number; cachedSnapshots: number };
}) {
  const camera = useThree((state) => state.camera) as PerspectiveCamera;
  const size = useThree((state) => state.size);
  const dpr = useThree((state) => state.viewport.dpr);
  const holder = useLane();
  const poses = useRef<Float32Array | null>(null);
  /** The stills' poses: the route's at each still frame, then the acceptance views'. */
  const stillPoses = useRef<Float32Array>(new Float32Array());
  const phase = useRef<Phase>({ kind: "loading" });
  const samples = useRef<FrameSample[]>([]);
  /** Every animation frame's interval during the flight: what the frame rate would be uncapped. */
  const intervals = useRef<number[]>([]);
  const stills = useRef<Still[]>([]);
  const started = useRef({ settleMs: 0, flightStarted: 0 });
  const hold = new URLSearchParams(window.location.search).get("routeHold") === "1";

  useEffect(() => {
    const status: RouteStatus = {
      phase: "loading",
      frame: 0,
      still: null,
      resume: () => undefined,
      error: null,
      report: null,
    };
    window.__worldgenRoute = status;
    if (source.kind !== "text") {
      status.phase = "error";
      status.error = "the river route flies a text seed's world";
      return;
    }
    let cancelled = false;
    const view = reviewViewParam(window.location.search);
    void Promise.all([
      riverRoute(source.seed),
      acceptanceViews(source.seed),
      view ? reviewView(source.seed, view) : new Float32Array(),
    ]).then(
      ([route, views, review]) => {
        if (cancelled) return;
        poses.current = route;
        stillPoses.current = stillPosesOf(route, views, review);
        phase.current = {
          kind: "settling",
          from: route,
          pose: 0,
          since: performance.now(),
          settled: 0,
          next: { kind: "flying", frame: 0 },
        };
      },
      (error: unknown) => {
        status.phase = "error";
        status.error = String(error);
      },
    );
    return () => {
      delete holder.stillSeconds;
      cancelled = true;
      uploadLog.enabled = false;
    };
  }, [source, holder]);

  useFrame((_, delta) => {
    const route = poses.current;
    const lane = holder.lane;
    const status = window.__worldgenRoute;
    const current = phase.current;
    if (!route || !lane || !status) return;
    switch (current.kind) {
      case "settling": {
        status.phase = current.next.kind === "flying" ? "settling" : "still";
        onPosition(place(camera, current.from, current.pose));
        const { missingChunks, inFlightChunks } = streaming();
        // Every chunk shown, the far terrain (#150) built around them, no pipeline still compiling
        // (#157) and, on WebGL 2, the grass field's blades placed (#156). The detail maps (#127) need
        // no wait: their materials are warmed up.
        const settled =
          missingChunks === 0 &&
          inFlightChunks === 0 &&
          !farTerrainLog.pending &&
          lane.pipelinesPending() === 0 &&
          grassFieldLog.pending === 0;
        current.settled = settled ? current.settled + 1 : 0;
        const waited = performance.now() - current.since;
        if (current.settled < SETTLED_FRAMES) {
          if (waited < SETTLE_LIMIT_MS) return;
          status.phase = "error";
          status.error = "Streaming or renderer did not settle before the route deadline";
          phase.current = { kind: "done" };
          return;
        }
        if (current.next.kind === "flying") {
          started.current = { settleMs: waited, flightStarted: performance.now() };
          uploadLog.entries = [];
          uploadLog.enabled = true;
          phase.current = current.next;
          return;
        }
        // A still: time it, then hold it for its capture.
        const index = current.next.kind === "stills" ? current.next.index : 0;
        const [name, frame] = stillAt(index);
        const cameraPose = Array.from(
          stillPoses.current.subarray(index * POSE_FLOATS, (index + 1) * POSE_FLOATS),
        );
        const sceneSeconds = stillSeconds(frame, route.length / POSE_FLOATS);
        phase.current = { kind: "measuring" };
        // The grass field's workers have placed what the view needs (WebGL 2, render-engine#338).
        void lane
          .settled()
          .then(() => lane.measure(STILL_FRAMES))
          .then(
            (measure) => {
              stills.current.push({
                name,
                frame,
                sceneSeconds,
                cameraPose,
                settledMs: waited,
                measure,
                meadow: lane.report().meadow ?? null,
                forest:
                  lane.report().forest ??
                  (lane.report().scene as { forest?: unknown } | undefined)?.forest ??
                  null,
              });
              const next = (): void => {
                status.still = null;
                phase.current = { kind: "stills", index: index + 1 };
              };
              if (hold) {
                status.still = name;
                status.resume = next;
                phase.current = { kind: "holding" };
              } else {
                next();
              }
            },
            (error: unknown) => {
              stills.current.push({
                name,
                frame,
                sceneSeconds,
                cameraPose,
                settledMs: waited,
                measure: { error: String(error) },
              });
              phase.current = { kind: "stills", index: index + 1 };
            },
          );
        return;
      }
      case "flying": {
        status.phase = "flying";
        status.frame = current.frame;
        if (current.frame > 0) intervals.current.push(delta * 1000);
        // Paced like the native route: frame `i` shows at `i / 60` s, never skipped; the
        // animation frames in between draw the same pose.
        const due = started.current.flightStarted + (current.frame * 1000) / ROUTE_FPS;
        if (performance.now() < due) return;
        if (current.frame > 0) {
          // The work of the last frame drawn at the previous pose.
          const residency = streaming();
          samples.current.push({
            frame: current.frame - 1,
            intervalMs: delta * 1000,
            missing: residency.missingChunks,
            activeSnapshots: residency.activeSnapshots,
            cachedSnapshots: residency.cachedSnapshots,
            fallbackChunks: residency.fallbackChunks,
            grassSquares: grassFieldLog.squares,
            grassPending: grassFieldLog.pending,
            ...lane.frameWork(),
          });
        }
        if (current.frame * POSE_FLOATS >= route.length) {
          uploadLog.enabled = false;
          phase.current = { kind: "stills", index: 0 };
          return;
        }
        onPosition(place(camera, route, current.frame));
        current.frame += 1;
        return;
      }
      case "stills": {
        if (current.index * POSE_FLOATS >= stillPoses.current.length) {
          phase.current = { kind: "done" };
          delete holder.stillSeconds;
          status.phase = "done";
          status.report = report();
          return;
        }
        holder.stillSeconds = stillSeconds(stillAt(current.index)[1], route.length / POSE_FLOATS);
        phase.current = {
          kind: "settling",
          from: stillPoses.current,
          pose: current.index,
          since: performance.now(),
          settled: 0,
          next: { kind: "stills", index: current.index },
        };
        return;
      }
      default:
        return;
    }
  });

  function report(): Record<string, unknown> {
    const lane = holder.lane;
    const frames = samples.current;
    const pick = (key: "cpuMs" | "draws" | "triangles") =>
      quantiles(frames.map((sample) => sample[key]));
    const shadow = frames
      .map((sample) => sample.shadowTriangles)
      .filter((value): value is number => value !== null);
    const uploads = uploadLog.entries;
    const laneReport = lane?.report();
    return {
      backend: lane?.backend ?? null,
      seed: source.kind === "text" ? source.seed : null,
      viewport: [Math.round(size.width * dpr), Math.round(size.height * dpr)],
      pixelRatio: dpr,
      settleMs: started.current.settleMs,
      flightMs: intervals.current.reduce((sum, interval) => sum + interval, 0),
      animationFrames: intervals.current.length,
      frames: frames.length,
      // Every animation frame of the flight, uncapped: the frame rate headroom at the route's pace.
      intervalMs: quantiles(intervals.current),
      cpuMs: pick("cpuMs"),
      draws: pick("draws"),
      triangles: pick("triangles"),
      shadowTriangles: shadow.length > 0 ? quantiles(shadow) : null,
      framesMissingChunks: frames.filter((sample) => sample.missing > 0).length,
      longFrames: intervals.current.filter((interval) => interval > 50).length,
      uploads: {
        chunks: uploads.length,
        ms: quantiles(uploads.map((upload) => upload.ms)),
        meanBytes:
          uploads.length > 0
            ? uploads.reduce((sum, upload) => sum + upload.bytes, 0) / uploads.length
            : 0,
      },
      farTerrain: {
        builds: farTerrainLog.buildMs.length,
        skipped: farTerrainLog.skipped,
        parts: farTerrainLog.parts,
        buildMs: quantiles(farTerrainLog.buildMs),
        uploadMs: quantiles(farTerrainLog.uploadMs),
        sampled: farTerrainLog.sampled,
        triangles: farTerrainLog.triangles,
      },
      stills: stills.current,
      lane: laneReport ?? null,
      samples: frames,
    };
  }

  return null;
}
