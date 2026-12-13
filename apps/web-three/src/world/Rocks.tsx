import { useEffect, useState } from "react";
import { ConvexHullCollider, RigidBody, TrimeshCollider } from "@react-three/rapier";
import { onRockCollisions, rockTable, type RockCollisions, type RockTable } from "../render/rocks";
import { rockColliders, type RockCollider } from "./rockColliders";
import type { ChunkSnapshot } from "./types";

/**
 * The pieces' table and, once the lane's composition has read the rock kits, their collision
 * meshes, for every chunk's colliders.
 */
function useRockShapes(): { table: RockTable | null; collisions: RockCollisions | null } {
  const [table, setTable] = useState<RockTable | null>(null);
  const [collisions, setCollisions] = useState<RockCollisions | null>(null);
  useEffect(() => {
    let live = true;
    void rockTable().then((table) => {
      if (live) setTable(table);
    });
    const stop = onRockCollisions((read) => {
      if (live) setCollisions(read);
    });
    return () => {
      live = false;
      stop();
    };
  }, []);
  return { table, collisions };
}

function Collider({ collider }: { collider: RockCollider }) {
  // Typed as number arrays; Rapier takes the typed arrays as they are.
  const vertices = collider.vertices as unknown as number[];
  return collider.shape === "hull" ? (
    <ConvexHullCollider args={[vertices]} />
  ) : (
    <TrimeshCollider args={[vertices, collider.indices as unknown as number[]]} />
  );
}

/**
 * A chunk's solid rocks' collision (`docs/terrain-collision.md`, `docs/rocks.md`): each rock's
 * kit piece's declared collision mesh (its convex hull for compact stones, the closed mesh for
 * outcrops and blocks) at the rock's transform, or its collision proxy's hull while its kit is not read.
 * Debris (scree, cobbles, bank stones, gravel, pebbles) is walk-on and has none, as the kits
 * declare. The colliders rebuild once when the kits arrive.
 */
export function RockColliders({ world }: { world: ChunkSnapshot }) {
  const { table, collisions } = useRockShapes();
  if (!table || !world.rockPlacements || world.rockPlacements.length === 0) return null;
  const colliders = rockColliders(world.rockPlacements, table, collisions);
  if (colliders.length === 0) return null;
  return (
    <RigidBody
      key={collisions && collisions.size > 0 ? "kit" : "proxies"}
      type="fixed"
      colliders={false}
    >
      {colliders.map((collider, i) => (
        <Collider key={i} collider={collider} />
      ))}
    </RigidBody>
  );
}
