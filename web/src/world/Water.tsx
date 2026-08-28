import { useEffect, useMemo } from "react";
import * as THREE from "three/webgpu";
import { color } from "three/tsl";
import type { ChunkSnapshot } from "./types";

export function Water({ world }: { world: ChunkSnapshot }) {
  const geometry = useMemo(() => {
    if (world.waterIndices.length === 0) return undefined;
    const next = new THREE.BufferGeometry();
    next.setAttribute("position", new THREE.Float32BufferAttribute(world.waterPositions, 3));
    next.setIndex(new THREE.Uint32BufferAttribute(world.waterIndices, 1));
    next.computeVertexNormals();
    return next;
  }, [world]);

  useEffect(() => () => geometry?.dispose(), [geometry]);
  const material = useMemo(() => {
    const nextMaterial = new THREE.MeshPhysicalNodeMaterial();
    nextMaterial.colorNode = color("#2d78a0");
    nextMaterial.roughness = 0.18;
    nextMaterial.metalness = 0.08;
    nextMaterial.transparent = true;
    nextMaterial.opacity = 0.76;
    return nextMaterial;
  }, []);
  useEffect(() => () => material.dispose(), [material]);
  if (!geometry) return null;
  return (
    <mesh geometry={geometry} receiveShadow>
      <primitive object={material} attach="material" />
    </mesh>
  );
}
