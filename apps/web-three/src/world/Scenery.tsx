import { useEffect, useMemo, useState } from "react";
import { ConvexHullCollider, RigidBody, TrimeshCollider } from "@react-three/rapier";
import { rockTable, type RockTable } from "../render/rocks";
import { onSceneryMeshes, type SceneryMeshes } from "../render/scenery";
import { rockColliders, treeColliders, type PlacedCollider } from "./sceneryColliders";
import type { SolidData } from "../player/movement";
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

/**
 * One kind's colliders on a body of their own, which says what each of them is. The physics adapter
 * builds a collider only when it mounts, so its key is what it stands for, not its place in the
 * list.
 */
function Solids({
  solid,
  colliders,
}: {
  solid: SolidData["solid"];
  colliders: readonly PlacedCollider[];
}) {
  const data = useMemo<SolidData>(
    () => ({ solid, models: colliders.map(({ model }) => model) }),
    [solid, colliders],
  );
  if (!colliders.length) return null;
  return (
    <RigidBody type="fixed" colliders={false} userData={data}>
      {colliders.map((collider) => (
        <Collider key={`${collider.model}#${collider.instance}`} collider={collider} />
      ))}
    </RigidBody>
  );
}

const NONE: readonly PlacedCollider[] = [];

/** No provisional geometry while the kit reader is loading. */
export function SceneryColliders({ world }: { world: ChunkSnapshot }) {
  const { table, collisions } = useShapes();
  const rocks = useMemo(
    () =>
      collisions && table && world.rockPlacements
        ? rockColliders(world.rockPlacements, table, collisions)
        : NONE,
    [world, table, collisions],
  );
  const trees = useMemo(
    () => (collisions && world.plants ? treeColliders(world.plants, collisions) : NONE),
    [world, collisions],
  );
  return (
    <>
      <Solids solid="rock" colliders={rocks} />
      <Solids solid="tree" colliders={trees} />
    </>
  );
}
