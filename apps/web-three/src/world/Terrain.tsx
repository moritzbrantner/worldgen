import { useEffect, useMemo } from "react";
import { RigidBody } from "@react-three/rapier";
import * as THREE from "three/webgpu";
import { attribute } from "three/tsl";
import type { ChunkSnapshot } from "./types";

type TerrainProps = {
  world: ChunkSnapshot;
  collision: boolean;
};

function TerrainSurface({ world }: { world: ChunkSnapshot }) {
  const geometry = useMemo(() => {
    const nextGeometry = new THREE.BufferGeometry();
    const positions = Array.from(world.positions);
    const normals = Array.from(world.normals);
    const colors = Array.from(world.colors);
    const debug = new URLSearchParams(window.location.search).get("debug");
    if (debug) {
      for (let index = 0; index < world.biomes.length; index += 1) {
        const value =
          debug === "temperature"
            ? world.temperatures[index]
            : debug === "moisture"
              ? world.moistures[index]
              : debug === "continentalness"
                ? world.continentalness[index]
                : world.biomes[index];
        const color =
          debug === "biome"
            ? [
                [0.32, 0.52, 0.22],
                [0.12, 0.36, 0.16],
                [0.55, 0.42, 0.18],
                [0.36, 0.38, 0.34],
                [0.42, 0.52, 0.46],
              ][value ?? 0]
            : [((value ?? 0) + 1) / 2, 0.2, 1 - ((value ?? 0) + 1) / 2];
        colors[index * 3] = color?.[0] ?? 0;
        colors[index * 3 + 1] = color?.[1] ?? 0;
        colors[index * 3 + 2] = color?.[2] ?? 0;
      }
    }
    const indices = Array.from(world.indices);
    const verticesPerSide = world.config.resolution + 1;
    const addSkirt = (edge: number[]) => {
      const skirt = edge.map((index) => {
        const source = index * 3;
        const next = positions.length / 3;
        positions.push(
          positions[source] ?? 0,
          (positions[source + 1] ?? 0) - 10,
          positions[source + 2] ?? 0,
        );
        normals.push(normals[source] ?? 0, normals[source + 1] ?? 1, normals[source + 2] ?? 0);
        colors.push(colors[source] ?? 0, colors[source + 1] ?? 0, colors[source + 2] ?? 0);
        return next;
      });
      for (let index = 0; index < edge.length - 1; index += 1) {
        const next = index + 1;
        indices.push(
          edge[index] ?? 0,
          edge[next] ?? 0,
          skirt[next] ?? 0,
          edge[index] ?? 0,
          skirt[next] ?? 0,
          skirt[index] ?? 0,
        );
      }
    };
    addSkirt(Array.from({ length: verticesPerSide }, (_, index) => index));
    addSkirt(
      Array.from(
        { length: verticesPerSide },
        (_, index) => index * verticesPerSide + world.config.resolution,
      ),
    );
    addSkirt(
      Array.from(
        { length: verticesPerSide },
        (_, index) => world.config.resolution * verticesPerSide + world.config.resolution - index,
      ),
    );
    addSkirt(
      Array.from(
        { length: verticesPerSide },
        (_, index) => (world.config.resolution - index) * verticesPerSide,
      ),
    );
    nextGeometry.setAttribute(
      "position",
      new THREE.Float32BufferAttribute(new Float32Array(positions), 3),
    );
    nextGeometry.setAttribute(
      "color",
      new THREE.Float32BufferAttribute(new Float32Array(colors), 3),
    );
    nextGeometry.setAttribute(
      "normal",
      new THREE.Float32BufferAttribute(new Float32Array(normals), 3),
    );
    nextGeometry.setIndex(new THREE.Uint32BufferAttribute(new Uint32Array(indices), 1));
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
