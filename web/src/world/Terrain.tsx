import { useEffect, useMemo } from "react";
import { RigidBody } from "@react-three/rapier";
import * as THREE from "three/webgpu";
import type { WorldSnapshot } from "./types";

type TerrainProps = {
  world: WorldSnapshot;
};

export function Terrain({ world }: TerrainProps) {
  const geometry = useMemo(() => {
    const nextGeometry = new THREE.BufferGeometry();
    nextGeometry.setAttribute(
      "position",
      new THREE.Float32BufferAttribute(new Float32Array(world.positions), 3),
    );
    nextGeometry.setAttribute(
      "color",
      new THREE.Float32BufferAttribute(new Float32Array(world.colors), 3),
    );
    nextGeometry.setIndex(new THREE.Uint32BufferAttribute(new Uint32Array(world.indices), 1));
    nextGeometry.computeVertexNormals();
    nextGeometry.computeBoundingBox();
    nextGeometry.computeBoundingSphere();
    return nextGeometry;
  }, [world]);

  useEffect(() => () => geometry.dispose(), [geometry]);

  return (
    <RigidBody type="fixed" colliders="trimesh">
      <mesh geometry={geometry} receiveShadow>
        <meshStandardMaterial vertexColors roughness={0.96} metalness={0} />
      </mesh>
    </RigidBody>
  );
}
