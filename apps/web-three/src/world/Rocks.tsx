import { useEffect, useState } from "react";
import { ConvexHullCollider, RigidBody, TrimeshCollider } from "@react-three/rapier";
import { sharedRockKit, type RockKit } from "../render/rockKit";
import { rockTable, type RockTable } from "../render/rocks";
import { rockColliders, type RockCollider } from "./rockColliders";
import type { ChunkSnapshot } from "./types";

/** The pieces' table and, once loaded, the rock kits, for every chunk's colliders. */
function useRockShapes(): { table: RockTable | null; kit: RockKit | null } {
  const [shapes, setShapes] = useState<{ table: RockTable | null; kit: RockKit | null }>({
    table: null,
    kit: null,
  });
  useEffect(() => {
    let live = true;
    void rockTable().then((table) => {
      if (live) setShapes((s) => ({ ...s, table }));
      void sharedRockKit().then((kit) => {
        if (live && kit) setShapes({ table, kit });
      });
    });
    return () => {
      live = false;
    };
  }, []);
  return shapes;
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
 * outcrops and blocks) at the rock's transform, or its stand-in's hull while its kit is not here.
 * Debris (scree, cobbles, bank stones, gravel, pebbles) is walk-on and has none, as the kits
 * declare. The colliders rebuild once when the kits arrive.
 */
export function RockColliders({ world }: { world: ChunkSnapshot }) {
  const { table, kit } = useRockShapes();
  if (!table || !world.rockPlacements || world.rockPlacements.length === 0) return null;
  const colliders = rockColliders(world.rockPlacements, table, kit);
  if (colliders.length === 0) return null;
  return (
    <RigidBody key={kit ? "kit" : "stand-ins"} type="fixed" colliders={false}>
      {colliders.map((collider, i) => (
        <Collider key={i} collider={collider} />
      ))}
    </RigidBody>
  );
}
