import { memo, Suspense, useMemo, useRef } from "react";
import type { BenchmarkRoute } from "../player/benchmarkRoutes";
import { Canvas, extend, useFrame, useThree } from "@react-three/fiber";
import { Physics } from "@react-three/rapier";
import * as THREE from "three/webgpu";
import { World } from "../world/World";
import {
  configureLinearCanvas,
  OUTPUT_COLOR_SPACE,
  type CanvasContextLike,
  type ColorMode,
  type ColorOutput,
} from "./colorOutput";
import type { GrassSettings, GrassStats } from "../world/Meadow";
import type {
  RendererBackend,
  WorldDiagnostics,
  WorldRegeneration,
  WorldSnapshot,
  WorldSource,
} from "../world/types";

extend(THREE as never);

type WorldCanvasProps = {
  world: WorldSnapshot;
  source: WorldSource;
  regeneration?: WorldRegeneration;
  forceWebGl: boolean;
  onRendererReady: (backend: Exclude<RendererBackend, "initializing">) => void;
  benchmark: BenchmarkRoute | null;
  physicsProbe: boolean;
  onDiagnostics?: (diagnostics: WorldDiagnostics) => void;
  onFrameMs?: (
    frameMs: number,
    canvasWidth: number,
    canvasHeight: number,
    gpuMs: number | null,
  ) => void;
  grass: GrassSettings;
  onGrassStats?: (stats: GrassStats) => void;
  /** Requested canvas colour path (#66); `default` is the standard one. */
  colorMode: ColorMode;
  onColorOutput: (output: ColorOutput) => void;
  /** A linear path failed after start-up; the app restarts on the default. */
  onColorFallback: (reason: string) => void;
};

type RendererWithBackend = THREE.WebGPURenderer & {
  backend?: {
    isWebGPUBackend?: boolean;
  };
};

type RendererProps = Pick<THREE.WebGPURendererParameters, "alpha" | "canvas" | "depth" | "stencil">;

function detectBackend(renderer: THREE.WebGPURenderer): Exclude<RendererBackend, "initializing"> {
  return (renderer as RendererWithBackend).backend?.isWebGPUBackend === true ? "webgpu" : "webgl2";
}

function createRenderer(
  { canvas, alpha, depth, stencil }: RendererProps,
  forceWebGL: boolean,
  floatCanvas = false,
) {
  return new THREE.WebGPURenderer({
    alpha,
    antialias: true,
    canvas,
    depth,
    forceWebGL,
    stencil,
    // `?gputime=1`: GPU timestamp queries where the backend offers them (#78).
    trackTimestamp: new URLSearchParams(window.location.search).get("gputime") === "1",
    // The public switch to an rgba16float canvas with extended tone mapping (#66).
    ...(floatCanvas ? { outputType: THREE.HalfFloatType } : {}),
  });
}

function FrameMetrics({
  onFrameMs,
}: {
  onFrameMs: (
    frameMs: number,
    canvasWidth: number,
    canvasHeight: number,
    gpuMs: number | null,
  ) => void;
}) {
  const canvas = useThree((state) => state.gl.domElement);
  const renderer = useThree((state) => state.gl) as unknown as THREE.WebGPURenderer & {
    backend?: { trackTimestamp?: boolean };
  };
  const elapsedSinceReport = useRef(0);
  const smoothedFrameMs = useRef(0);
  // GPU time per frame from timestamp queries (`?gputime=1`): each resolve
  // gives the render passes of the latest frame it covers, smoothed here.
  const gpu = useRef({ resolving: false, ms: null as number | null });
  useFrame((_, delta) => {
    if (renderer.backend?.trackTimestamp === true) {
      const state = gpu.current;
      if (!state.resolving) {
        state.resolving = true;
        void renderer
          .resolveTimestampsAsync("render")
          .then((frame) => {
            if (typeof frame !== "number" || frame <= 0) return;
            state.ms = state.ms === null ? frame : THREE.MathUtils.lerp(state.ms, frame, 0.1);
          })
          .catch(() => undefined)
          .finally(() => {
            state.resolving = false;
          });
      }
    }
    const frameMs = delta * 1000;
    smoothedFrameMs.current =
      smoothedFrameMs.current === 0
        ? frameMs
        : THREE.MathUtils.lerp(smoothedFrameMs.current, frameMs, 0.15);
    elapsedSinceReport.current += delta;
    if (elapsedSinceReport.current < 0.25) return;
    elapsedSinceReport.current = 0;
    onFrameMs(smoothedFrameMs.current, canvas.width, canvas.height, gpu.current.ms);
  });
  return null;
}

export const WorldCanvas = memo(function WorldCanvas({
  world,
  source,
  regeneration,
  forceWebGl,
  onRendererReady,
  benchmark,
  physicsProbe,
  onDiagnostics,
  onFrameMs,
  grass,
  onGrassStats,
  colorMode,
  onColorOutput,
  onColorFallback,
}: WorldCanvasProps) {
  const timeOfDay = useMemo(() => {
    const requested = Number(new URLSearchParams(window.location.search).get("time"));
    return Number.isFinite(requested) ? requested - Math.floor(requested) : 0.35;
  }, []);
  const sunAngle = timeOfDay * Math.PI * 2;
  const sunHeight = Math.max(0.12, Math.sin(sunAngle));
  return (
    <Canvas
      className="absolute inset-0"
      data-world-canvas
      camera={{ fov: 72, near: 0.1, far: 700, position: world.spawn }}
      dpr={[1, 1.75]}
      gl={async (props) => {
        const canvas = props.canvas;
        if (!(canvas instanceof HTMLCanvasElement)) {
          throw new Error("WorldCanvas requires an HTML canvas");
        }

        const rendererProps: RendererProps = {
          alpha: props.alpha,
          canvas,
          depth: props.depth,
          stencil: props.stencil,
        };
        const linearRequested = colorMode !== "default" && !forceWebGl;
        let renderer = createRenderer(rendererProps, forceWebGl, linearRequested);

        try {
          await renderer.init();
        } catch (error) {
          if (forceWebGl) throw error;

          renderer.dispose();
          console.warn("WebGPU initialization failed; retrying with WebGL 2", error);
          renderer = createRenderer(rendererProps, true);
          await renderer.init();
        }

        const backend = detectBackend(renderer);
        let color: ColorOutput;
        if (backend === "webgpu") {
          color = configureLinearCanvas(
            renderer.getContext() as unknown as CanvasContextLike,
            colorMode,
          );
          if (linearRequested && color.active === "default") {
            // Back to exactly the standard path: preferred format, srgb canvas.
            console.warn("Linear canvas output unavailable; using the default", color.fallback);
            renderer.dispose();
            renderer = createRenderer(rendererProps, false);
            await renderer.init();
            const standard = configureLinearCanvas(
              renderer.getContext() as unknown as CanvasContextLike,
              "default",
            );
            color = { ...standard, requested: colorMode, fallback: color.fallback };
          }
        } else {
          color = {
            requested: colorMode,
            active: "default",
            format: "webgl2 drawing buffer",
            colorSpace: "srgb",
            fallback: forceWebGl ? "WebGL 2 is forced" : "WebGPU is unavailable",
          };
        }
        if (color.active !== "default") {
          // A lost device while linear: report it so the app restarts on the
          // default path instead of leaving a dead canvas.
          const onDeviceLost = renderer.onDeviceLost.bind(renderer);
          renderer.onDeviceLost = (info) => {
            onDeviceLost(info);
            onColorFallback(`device lost (${info.reason ?? info.message})`);
          };
        }

        renderer.toneMapping = THREE.ACESFilmicToneMapping;
        renderer.toneMappingExposure = 1.05;
        renderer.outputColorSpace =
          color.active === "default" ? THREE.SRGBColorSpace : OUTPUT_COLOR_SPACE[color.active];
        onColorOutput(color);
        onRendererReady(backend);
        return renderer;
      }}
    >
      <color attach="background" args={[sunHeight > 0.35 ? "#78b7df" : "#27375d"]} />
      <fog attach="fog" args={[sunHeight > 0.35 ? "#8ec3df" : "#455271", 90, 330]} />
      <hemisphereLight args={["#dcefff", "#526044", 1.6]} />
      <directionalLight
        position={[Math.cos(sunAngle) * 120, sunHeight * 130, Math.sin(sunAngle) * 120]}
        intensity={1.2 + sunHeight * 2.4}
      />

      <Suspense fallback={null}>
        <Physics gravity={[0, -24, 0]} timeStep={1 / 60} colliders={false}>
          <World
            source={source}
            sourceKey={world.seed}
            regeneration={regeneration}
            spawn={world.spawn}
            benchmark={benchmark}
            physicsProbe={physicsProbe}
            onDiagnostics={onDiagnostics}
            grass={grass}
            onGrassStats={onGrassStats}
          />
          {onFrameMs && <FrameMetrics onFrameMs={onFrameMs} />}
        </Physics>
      </Suspense>
    </Canvas>
  );
});
