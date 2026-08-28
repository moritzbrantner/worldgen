import { Suspense } from "react";
import { Canvas, extend, type ThreeToJSXElements, useFrame } from "@react-three/fiber";
import { Physics } from "@react-three/rapier";
import * as THREE from "three/webgpu";
import { World } from "../world/World";
import type { RendererBackend, WorldDiagnostics, WorldSnapshot } from "../world/types";

extend(THREE as never);

declare module "@react-three/fiber" {
  interface ThreeElements extends ThreeToJSXElements<typeof THREE> {}
}

type WorldCanvasProps = {
  world: WorldSnapshot;
  seed: string;
  forceWebGl: boolean;
  onRendererReady: (backend: Exclude<RendererBackend, "initializing">) => void;
  benchmark: boolean;
  onDiagnostics: (diagnostics: WorldDiagnostics) => void;
  onFrameMs: (frameMs: number) => void;
};

type RendererWithBackend = THREE.WebGPURenderer & {
  backend?: {
    constructor?: {
      name?: string;
    };
  };
};

type RendererProps = Pick<THREE.WebGPURendererParameters, "alpha" | "canvas" | "depth" | "stencil">;

function detectBackend(renderer: THREE.WebGPURenderer): Exclude<RendererBackend, "initializing"> {
  const name = (renderer as RendererWithBackend).backend?.constructor?.name ?? "";
  return name.includes("WebGPU") ? "webgpu" : "webgl2";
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
  useFrame((_, delta) => onFrameMs(delta * 1000));
  return null;
}

export function WorldCanvas({
  world,
  seed,
  forceWebGl,
  onRendererReady,
  benchmark,
  onDiagnostics,
  onFrameMs,
}: WorldCanvasProps) {
  return (
    <Canvas
      className="absolute inset-0"
      camera={{ fov: 72, near: 0.1, far: 700, position: world.spawn }}
      dpr={[1, 1.75]}
      shadows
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
      <color attach="background" args={["#9bc8ef"]} />
      <fog attach="fog" args={["#9bc8ef", 95, 310]} />
      <hemisphereLight args={["#dcefff", "#526044", 1.6]} />
      <directionalLight
        castShadow
        position={[65, 85, 35]}
        intensity={3.1}
        shadow-mapSize={[2048, 2048]}
        shadow-camera-left={-90}
        shadow-camera-right={90}
        shadow-camera-top={90}
        shadow-camera-bottom={-90}
        shadow-camera-near={1}
        shadow-camera-far={240}
      />

      <Suspense fallback={null}>
        <Physics gravity={[0, -24, 0]} timeStep={1 / 60} colliders={false}>
          <World
            seed={seed}
            spawn={world.spawn}
            benchmark={benchmark}
            onDiagnostics={onDiagnostics}
          />
          <FrameMetrics onFrameMs={onFrameMs} />
        </Physics>
      </Suspense>
    </Canvas>
  );
}
