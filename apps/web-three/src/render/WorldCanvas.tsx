import { memo, Suspense, useMemo, useRef } from "react";
import { Canvas, extend, useFrame } from "@react-three/fiber";
import { Physics } from "@react-three/rapier";
import * as THREE from "three/webgpu";
import { World } from "../world/World";
import { GroundCover } from "./GroundCover";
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
  benchmark: boolean;
  physicsProbe: boolean;
  onDiagnostics?: (diagnostics: WorldDiagnostics) => void;
  onFrameMs?: (frameMs: number) => void;
  computeGroundCover: boolean;
  onComputeStatus: (status: string) => void;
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

function createRenderer({ canvas, alpha, depth, stencil }: RendererProps, forceWebGL: boolean) {
  return new THREE.WebGPURenderer({
    alpha,
    antialias: true,
    canvas,
    depth,
    forceWebGL,
    stencil,
  });
}

function FrameMetrics({ onFrameMs }: { onFrameMs: (frameMs: number) => void }) {
  const elapsedSinceReport = useRef(0);
  const smoothedFrameMs = useRef(0);
  useFrame((_, delta) => {
    const frameMs = delta * 1000;
    smoothedFrameMs.current =
      smoothedFrameMs.current === 0
        ? frameMs
        : THREE.MathUtils.lerp(smoothedFrameMs.current, frameMs, 0.15);
    elapsedSinceReport.current += delta;
    if (elapsedSinceReport.current < 0.25) return;
    elapsedSinceReport.current = 0;
    onFrameMs(smoothedFrameMs.current);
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
  computeGroundCover,
  onComputeStatus,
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
        let renderer = createRenderer(rendererProps, forceWebGl);

        try {
          await renderer.init();
        } catch (error) {
          if (forceWebGl) throw error;

          renderer.dispose();
          console.warn("WebGPU initialization failed; retrying with WebGL 2", error);
          renderer = createRenderer(rendererProps, true);
          await renderer.init();
        }

        renderer.toneMapping = THREE.ACESFilmicToneMapping;
        renderer.toneMappingExposure = 1.05;
        renderer.outputColorSpace = THREE.SRGBColorSpace;
        onRendererReady(detectBackend(renderer));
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
          />
          <GroundCover enabled={computeGroundCover} onStatus={onComputeStatus} />
          {onFrameMs && <FrameMetrics onFrameMs={onFrameMs} />}
        </Physics>
      </Suspense>
    </Canvas>
  );
});
