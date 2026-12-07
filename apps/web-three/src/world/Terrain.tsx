import { useEffect, useMemo } from "react";
import { RigidBody } from "@react-three/rapier";
import * as THREE from "three/webgpu";
import { attribute } from "three/tsl";
import { terrainMesh } from "./terrainMesh";
import type { ChunkSnapshot } from "./types";

type TerrainProps = {
  world: ChunkSnapshot;
  collision: boolean;
};

function TerrainSurface({ world }: { world: ChunkSnapshot }) {
  const geometry = useMemo(() => {
    const nextGeometry = new THREE.BufferGeometry();
    const debug = new URLSearchParams(window.location.search).get("debug");
    const mesh = terrainMesh(world, debug);
    nextGeometry.setAttribute("position", new THREE.BufferAttribute(mesh.positions, 3));
    nextGeometry.setAttribute("color", new THREE.BufferAttribute(mesh.colors, 3));
    nextGeometry.setAttribute("normal", new THREE.BufferAttribute(mesh.normals, 3));
    nextGeometry.setIndex(new THREE.BufferAttribute(mesh.indices, 1));
    nextGeometry.computeBoundingBox();
    nextGeometry.computeBoundingSphere();
    return nextGeometry;
  }, [world]);

  useEffect(() => () => geometry.dispose(), [geometry]);
  const material = useMemo(() => {
    const nextMaterial = new THREE.MeshStandardNodeMaterial();
    nextMaterial.colorNode = attribute("color", "vec3");
    nextMaterial.roughness = 0.92;
    nextMaterial.metalness = 0;
    return nextMaterial;
  }, []);
  useEffect(() => () => material.dispose(), [material]);

  return (
    <mesh geometry={geometry}>
      <primitive object={material} attach="material" />
    </mesh>
  );
}

export function Terrain({ world, collision }: TerrainProps) {
  if (!collision) return <TerrainSurface world={world} />;
  return (
    <RigidBody type="fixed" colliders="trimesh">
      <TerrainSurface world={world} />
    </RigidBody>
  );
}
