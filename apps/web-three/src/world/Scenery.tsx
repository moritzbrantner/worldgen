import { useEffect, useRef, useState } from "react";
import { useBeforePhysicsStep, useRapier } from "@react-three/rapier";
import { rockTable, type RockTable } from "../render/rocks";
import { onSceneryMeshes, type SceneryMeshes } from "../render/scenery";
import { NearSolids, plantPlacements, rockPlacements } from "./sceneryColliders";
import { playerStatus } from "../player/body";
import type { ChunkSnapshot } from "./types";

const NONE = new Float32Array();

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
 * A chunk's rocks, trees and dead wood as Rapier takes them: no provisional geometry while the kit
 * reader is loading.
 */
export function SceneryColliders({ world: chunk }: { world: ChunkSnapshot }) {
  const { table, collisions } = useShapes();
  const { rapier, world } = useRapier();
  const solids = useRef<NearSolids | null>(null);
  useEffect(() => {
    if (!collisions || !table) return;
    const near = new NearSolids(rapier, world, [
      ...rockPlacements(chunk.rockPlacements ?? NONE, table, collisions),
      ...plantPlacements(chunk.plants ?? NONE, collisions),
    ]);
    solids.current = near;
    return () => {
      near.free();
      solids.current = null;
    };
  }, [rapier, world, chunk, table, collisions]);
  useBeforePhysicsStep(() => {
    const [x, , z] = playerStatus.position;
    solids.current?.around(x, z);
  });
  return null;
}
