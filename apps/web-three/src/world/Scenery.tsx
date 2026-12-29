import { useEffect, useMemo, useRef, useState } from "react";
import { useBeforePhysicsStep, useRapier } from "@react-three/rapier";
import { rockTable, type RockTable } from "../render/rocks";
import { onSceneryMeshes, type SceneryMeshes } from "../render/scenery";
import { addSolids, NearTrees, rockColliders } from "./sceneryColliders";
import { playerStatus } from "../player/body";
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

/**
 * A chunk's rocks and trees as Rapier takes them: no provisional geometry while the kit reader is
 * loading.
 */
export function SceneryColliders({ world: chunk }: { world: ChunkSnapshot }) {
  const { table, collisions } = useShapes();
  const { rapier, world } = useRapier();
  const rocks = useMemo(
    () =>
      collisions && table && chunk.rockPlacements
        ? rockColliders(chunk.rockPlacements, table, collisions)
        : [],
    [chunk, table, collisions],
  );
  useEffect(() => {
    if (!rocks.length) return;
    const body = addSolids(rapier, world, "rock", rocks);
    return () => {
      // The whole physics world may be gone before its chunks.
      if (world.getRigidBody(body.handle)) world.removeRigidBody(body);
    };
  }, [rapier, world, rocks]);

  const trees = useRef<NearTrees | null>(null);
  useEffect(() => {
    if (!collisions || !chunk.plants) return;
    const near = new NearTrees(rapier, world, collisions, chunk.plants);
    trees.current = near;
    return () => {
      near.free();
      trees.current = null;
    };
  }, [rapier, world, chunk, collisions]);
  useBeforePhysicsStep(() => {
    const [x, , z] = playerStatus.position;
    trees.current?.around(x, z);
  });
  return null;
}
