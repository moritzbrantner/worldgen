import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useThree } from "@react-three/fiber";
import * as THREE from "three/webgpu";
import { Fn, float, instanceIndex, instancedArray, positionLocal, sin, vec3 } from "three/tsl";

const COUNT = 384;

type GroundCoverProps = { enabled: boolean; onStatus: (status: string) => void };

function FallbackGroundCover() {
  const ref = useRef<THREE.InstancedMesh>(null);
  useLayoutEffect(() => {
    const mesh = ref.current;
    if (!mesh) return;
    const transform = new THREE.Object3D();
    for (let index = 0; index < COUNT; index += 1) {
      const angle = index * 2.399963;
      const radius = 12 + Math.sqrt(index / COUNT) * 66;
      transform.position.set(Math.cos(angle) * radius, 0.2, Math.sin(angle) * radius);
      transform.rotation.set(0, angle, 0);
      transform.scale.set(0.12, 0.75 + (index % 5) * 0.08, 0.12);
      transform.updateMatrix();
      mesh.setMatrixAt(index, transform.matrix);
    }
    mesh.instanceMatrix.needsUpdate = true;
  }, []);
  return (
    <instancedMesh ref={ref} args={[undefined, undefined, COUNT]}>
      <coneGeometry args={[1, 1, 3]} />
      <meshStandardMaterial color="#4b8b36" roughness={1} />
    </instancedMesh>
  );
}

function ComputeGroundCover({ onStatus }: Pick<GroundCoverProps, "onStatus">) {
  const renderer = useThree((state) => state.gl) as unknown as THREE.WebGPURenderer;
  const offsets = useMemo(() => instancedArray(COUNT, "vec3"), []);
  const computeNode = useMemo(
    () =>
      Fn(() => {
        const index = float(instanceIndex);
        const angle = index.mul(2.399963);
        const radius = index.div(COUNT).sqrt().mul(66).add(12);
        offsets
          .element(instanceIndex)
          .assign(
            vec3(
              angle.cos().mul(radius),
              sin(index.mul(0.73)).mul(0.12).add(0.22),
              angle.sin().mul(radius),
            ),
          );
      })().compute(COUNT),
    [offsets],
  );
  const material = useMemo(() => {
    const next = new THREE.MeshBasicNodeMaterial();
    next.color = new THREE.Color("#5f9d42");
    next.positionNode = positionLocal.add(offsets.element(instanceIndex));
    return next;
  }, [offsets]);

  useEffect(() => {
    const startedAt = performance.now();
    void renderer
      .computeAsync(computeNode)
      .then(() =>
        onStatus(`WebGPU compute ground cover ${(performance.now() - startedAt).toFixed(1)} ms`),
      )
      .catch(() => onStatus("WebGPU compute unavailable; using fallback"));
  }, [computeNode, onStatus, renderer]);
  useEffect(() => () => material.dispose(), [material]);
  return (
    <instancedMesh args={[undefined, undefined, COUNT]}>
      <coneGeometry args={[0.7, 1, 3]} />
      <primitive object={material} attach="material" />
    </instancedMesh>
  );
}

export function GroundCover({ enabled, onStatus }: GroundCoverProps) {
  const renderer = useThree((state) => state.gl) as unknown as THREE.WebGPURenderer & {
    backend?: { isWebGPUBackend?: boolean };
  };
  // A flag, not the class name: minified production builds rename classes.
  const webGpu = renderer.backend?.isWebGPUBackend === true;
  const [useCompute, setUseCompute] = useState(false);
  useEffect(() => {
    const active = enabled && webGpu;
    setUseCompute(active);
    if (!active)
      onStatus(
        enabled
          ? "WebGPU compute unsupported; instanced fallback"
          : "Ground cover instanced fallback",
      );
  }, [enabled, onStatus, webGpu]);
  return useCompute ? <ComputeGroundCover onStatus={onStatus} /> : <FallbackGroundCover />;
}
