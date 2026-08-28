import { useEffect, useMemo } from "react";
import { RigidBody } from "@react-three/rapier";
import * as THREE from "three/webgpu";
import type { ChunkSnapshot } from "./types";

export function Caves({ world, collision }: { world: ChunkSnapshot; collision: boolean }) {
  const geometry = useMemo(() => {
    if (world.caveIndices.length === 0) return undefined;
    const next = new THREE.BufferGeometry();
    next.setAttribute("position", new THREE.Float32BufferAttribute(world.cavePositions, 3));
    next.setIndex(new THREE.Uint32BufferAttribute(world.caveIndices, 1));
    next.computeVertexNormals();
    return next;
  }, [world]);
  useEffect(() => () => geometry?.dispose(), [geometry]);
  if (!geometry) return null;
  const mesh = (
    <mesh geometry={geometry} castShadow receiveShadow>
      <meshStandardMaterial color="#4b4a45" roughness={0.98} />
    </mesh>
  );
  return collision ? (
    <RigidBody type="fixed" colliders="trimesh">
      {mesh}
    </RigidBody>
  ) : (
    mesh
  );
}
