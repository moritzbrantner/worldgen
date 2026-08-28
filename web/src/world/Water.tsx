import { useEffect, useMemo } from "react";
import * as THREE from "three/webgpu";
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
  if (!geometry) return null;
  return (
    <mesh geometry={geometry} receiveShadow>
      <meshStandardMaterial
        color="#2d78a0"
        roughness={0.24}
        metalness={0.05}
        transparent
        opacity={0.78}
      />
    </mesh>
  );
}
