import { useLayoutEffect, useRef } from "react";
import * as THREE from "three/webgpu";
import type { WorldInstance } from "./types";

type SceneryProps = {
  trees: WorldInstance[];
  shrubs: WorldInstance[];
  rocks: WorldInstance[];
};

function TreeInstances({ instances }: { instances: WorldInstance[] }) {
  const trunkRef = useRef<THREE.InstancedMesh>(null);
  const crownRef = useRef<THREE.InstancedMesh>(null);

  useLayoutEffect(() => {
    const trunk = trunkRef.current;
    const crown = crownRef.current;
    if (!trunk || !crown) return;

    const transform = new THREE.Object3D();

    instances.forEach((instance, index) => {
      const [x, y, z] = instance.position;

      transform.position.set(x, y + 1.05 * instance.scale, z);
      transform.rotation.set(0, instance.rotation, 0);
      transform.scale.set(instance.scale, instance.scale, instance.scale);
      transform.updateMatrix();
      trunk.setMatrixAt(index, transform.matrix);

      transform.position.set(x, y + 2.5 * instance.scale, z);
      transform.rotation.set(0, instance.rotation, 0);
      transform.scale.set(instance.scale, instance.scale, instance.scale);
      transform.updateMatrix();
      crown.setMatrixAt(index, transform.matrix);
    });

    trunk.instanceMatrix.needsUpdate = true;
    crown.instanceMatrix.needsUpdate = true;
    trunk.computeBoundingSphere();
    crown.computeBoundingSphere();
  }, [instances]);

  if (instances.length === 0) return null;

  return (
    <>
      <instancedMesh ref={trunkRef} args={[undefined, undefined, instances.length]} castShadow>
        <cylinderGeometry args={[0.18, 0.28, 2.1, 7]} />
        <meshStandardMaterial color="#5a3b22" roughness={1} />
      </instancedMesh>
      <instancedMesh
        ref={crownRef}
        args={[undefined, undefined, instances.length]}
        castShadow
        receiveShadow
      >
        <coneGeometry args={[1.05, 2.9, 8]} />
        <meshStandardMaterial color="#245b2c" roughness={0.94} />
      </instancedMesh>
    </>
  );
}

function RockInstances({ instances }: { instances: WorldInstance[] }) {
  const ref = useRef<THREE.InstancedMesh>(null);

  useLayoutEffect(() => {
    const mesh = ref.current;
    if (!mesh) return;

    const transform = new THREE.Object3D();

    instances.forEach((instance, index) => {
      const [x, y, z] = instance.position;
      transform.position.set(x, y, z);
      transform.rotation.set(instance.rotation * 0.17, instance.rotation, instance.rotation * 0.31);
      transform.scale.set(instance.scale * 1.2, instance.scale * 0.68, instance.scale);
      transform.updateMatrix();
      mesh.setMatrixAt(index, transform.matrix);
    });

    mesh.instanceMatrix.needsUpdate = true;
    mesh.computeBoundingSphere();
  }, [instances]);

  if (instances.length === 0) return null;

  return (
    <instancedMesh
      ref={ref}
      args={[undefined, undefined, instances.length]}
      castShadow
      receiveShadow
    >
      <dodecahedronGeometry args={[0.72, 0]} />
      <meshStandardMaterial color="#77756f" roughness={0.98} />
    </instancedMesh>
  );
}

function ShrubInstances({ instances }: { instances: WorldInstance[] }) {
  const ref = useRef<THREE.InstancedMesh>(null);
  useLayoutEffect(() => {
    const mesh = ref.current;
    if (!mesh) return;
    const transform = new THREE.Object3D();
    instances.forEach((instance, index) => {
      transform.position.set(...instance.position);
      transform.rotation.set(0, instance.rotation, 0);
      transform.scale.setScalar(instance.scale);
      transform.updateMatrix();
      mesh.setMatrixAt(index, transform.matrix);
    });
    mesh.instanceMatrix.needsUpdate = true;
    mesh.computeBoundingSphere();
  }, [instances]);
  if (instances.length === 0) return null;
  return (
    <instancedMesh ref={ref} args={[undefined, undefined, instances.length]}>
      <sphereGeometry args={[1, 6, 5]} />
      <meshStandardMaterial color="#3e6f2e" roughness={1} />
    </instancedMesh>
  );
}

export function Scenery({ trees, shrubs, rocks }: SceneryProps) {
  return (
    <group>
      <TreeInstances instances={trees} />
      <ShrubInstances instances={shrubs} />
      <RockInstances instances={rocks} />
    </group>
  );
}
