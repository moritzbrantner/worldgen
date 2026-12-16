import { useEffect, useMemo, useState } from "react";
import { ConvexHullCollider, RigidBody, TrimeshCollider } from "@react-three/rapier";
import { rockTable, type RockTable } from "../render/rocks";
import { onSceneryMeshes, type SceneryMeshes } from "../render/scenery";
import { rockColliders, treeColliders, type PlacedCollider } from "./sceneryColliders";
import type { ChunkSnapshot } from "./types";

function useShapes(): { table: RockTable | null; collisions: SceneryMeshes | null } {
  const [table, setTable] = useState<RockTable | null>(null);
  const [collisions, setCollisions] = useState<SceneryMeshes | null>(null);
  useEffect(() => {
    let live = true;
    void rockTable().then((table) => {
      if (live) setTable(table);
    });
    const stop = onSceneryMeshes((read) => {
      if (live) setCollisions(read);
    });
    return () => {
      live = false;
      stop();
    };
  }, []);
  return { table, collisions };
}

function Collider({ collider }: { collider: PlacedCollider }) {
  // Typed as number arrays; Rapier takes the typed arrays as they are.
  const vertices = collider.vertices as unknown as number[];
  return collider.shape === "hull" ? (
    <ConvexHullCollider args={[vertices]} />
  ) : (
    <TrimeshCollider args={[vertices, collider.indices as unknown as number[]]} />
  );
}

/** No provisional geometry while the kit reader is loading. */
export function SceneryColliders({ world }: { world: ChunkSnapshot }) {
  const { table, collisions } = useShapes();
  const colliders = useMemo(
    () =>
      !collisions
        ? []
        : [
            ...(world.rockPlacements && table
              ? rockColliders(world.rockPlacements, table, collisions)
              : []),
            ...(world.plants ? treeColliders(world.plants, collisions) : []),
          ],
    [world, table, collisions],
  );
  if (!colliders.length) return null;
  return (
    <RigidBody type="fixed" colliders={false}>
      {colliders.map((collider, i) => (
        <Collider key={i} collider={collider} />
      ))}
    </RigidBody>
  );
}
