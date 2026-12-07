import { useMemo } from "react";
import { HeightfieldCollider, RigidBody } from "@react-three/rapier";
import { terrainHeightfield } from "./terrainHeightfield";
import type { ChunkSnapshot } from "./types";

/**
 * The ground's collision: a heightfield on the drawn triangles (#29). The render lane draws the
 * ground (#123); Rapier owns its collision.
 */
export function TerrainCollider({ world }: { world: ChunkSnapshot }) {
  const field = useMemo(() => terrainHeightfield(world), [world]);
  return (
    <RigidBody type="fixed" colliders={false}>
      <HeightfieldCollider
        // `@react-three/rapier` types the heights as `number[]` but hands them
        // to Rapier unchanged, which takes a `Float32Array`.
        args={[field.rows, field.columns, field.heights as unknown as number[], { ...field.scale }]}
        position={field.position}
      />
    </RigidBody>
  );
}
