import { useEffect, useMemo, useRef, useState } from "react";
import { useBeforePhysicsStep, useRapier } from "@react-three/rapier";
import { rockTable, type RockTable } from "../render/rocks";
import { onSceneryMeshes, type SceneryMeshes } from "../render/scenery";
import {
  buildingPlacements,
  NearSolids,
  plantPlacements,
  rockPlacements,
  type Placement,
} from "./sceneryColliders";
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

/** Keeps placements solid near the player. */
function useNearSolids(placements: readonly Placement[]): void {
  const { rapier, world } = useRapier();
  const solids = useRef<NearSolids | null>(null);
  useEffect(() => {
    const near = new NearSolids(rapier, world, placements);
    solids.current = near;
    return () => {
      near.free();
      solids.current = null;
    };
  }, [rapier, world, placements]);
  useBeforePhysicsStep(() => {
    const [x, , z] = playerStatus.position;
    solids.current?.around(x, z);
  });
}

/**
 * A chunk's houses, rocks, trees and dead wood as Rapier takes them. The houses come with the
 * chunk; for the rest there is no provisional geometry while the kit reader is loading.
 */
export function SceneryColliders({ world: chunk }: { world: ChunkSnapshot }) {
  const { table, collisions } = useShapes();
  useNearSolids(useMemo(() => buildingPlacements(chunk), [chunk]));
  useNearSolids(
    useMemo(
      () =>
        collisions && table
          ? [
              ...rockPlacements(chunk.rockPlacements ?? NONE, table, collisions),
              ...plantPlacements(chunk.plants ?? NONE, collisions),
            ]
          : [],
      [chunk, table, collisions],
    ),
  );
  return null;
}
