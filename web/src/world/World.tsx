import { useCallback, useEffect, useRef, useState } from "react";
import { Player } from "../player/Player";
import { Scenery } from "./Scenery";
import { Terrain } from "./Terrain";
import { cancelStaleChunkRequests, loadChunk } from "./loadWorld";
import type { ChunkCoord, ChunkSnapshot } from "./types";

type WorldProps = {
  seed: string;
  spawn: [number, number, number];
};

const CHUNK_CONFIG = { size: 64, resolution: 32 };
const ACTIVE_RADIUS = 2;
const CACHE_LIMIT = 24;

function key({ x, z }: ChunkCoord) {
  return `${x}:${z}`;
}

export function World({ seed, spawn }: WorldProps) {
  const cache = useRef(new Map<string, ChunkSnapshot>());
  const activeCenter = useRef<string | undefined>(undefined);
  const generation = useRef(0);
  const lastPosition = useRef<[number, number, number] | undefined>(undefined);
  const [chunks, setChunks] = useState<ChunkSnapshot[]>([]);

  const updateChunks = useCallback(
    (position: [number, number, number]) => {
      const priorPosition = lastPosition.current;
      lastPosition.current = position;
      const movementX = position[0] - (priorPosition?.[0] ?? position[0]);
      const movementZ = position[2] - (priorPosition?.[2] ?? position[2]);
      const movementLength = Math.hypot(movementX, movementZ);
      const direction =
        movementLength > 0
          ? { x: movementX / movementLength, z: movementZ / movementLength }
          : { x: 0, z: 0 };
      const center = {
        x: Math.floor((position[0] + CHUNK_CONFIG.size / 2) / CHUNK_CONFIG.size),
        z: Math.floor((position[2] + CHUNK_CONFIG.size / 2) / CHUNK_CONFIG.size),
      };
      const centerKey = key(center);
      if (activeCenter.current === centerKey) return;
      activeCenter.current = centerKey;
      generation.current += 1;
      const requestGeneration = generation.current;
      cancelStaleChunkRequests(requestGeneration);
      const requested: ChunkCoord[] = [];
      for (let z = center.z - ACTIVE_RADIUS; z <= center.z + ACTIVE_RADIUS; z += 1)
        for (let x = center.x - ACTIVE_RADIUS; x <= center.x + ACTIVE_RADIUS; x += 1)
          requested.push({ x, z });
      const requestedKeys = new Set(requested.map(key));
      void Promise.all(
        requested.map(async (coord) => {
          const chunkKey = key(coord);
          if (!cache.current.has(chunkKey))
            cache.current.set(
              chunkKey,
              await loadChunk(
                seed,
                coord,
                CHUNK_CONFIG,
                Math.abs(coord.x - center.x) +
                  Math.abs(coord.z - center.z) -
                  ((coord.x - center.x) * direction.x + (coord.z - center.z) * direction.z) * 0.25,
                requestGeneration,
              ),
            );
        }),
      )
        .then(() => {
          if (requestGeneration !== generation.current) return;
          while (cache.current.size > CACHE_LIMIT) {
            const stale = [...cache.current.keys()].find(
              (chunkKey) => !requestedKeys.has(chunkKey),
            );
            if (!stale) break;
            cache.current.delete(stale);
          }
          setChunks(
            requested
              .map((coord) => cache.current.get(key(coord)))
              .filter((chunk): chunk is ChunkSnapshot => Boolean(chunk)),
          );
        })
        .catch(() => {
          // Cancellation is expected when a newer player position supersedes this ring.
        });
    },
    [seed],
  );

  useEffect(() => {
    cache.current.clear();
    activeCenter.current = undefined;
    lastPosition.current = undefined;
    updateChunks(spawn);
  }, [seed, spawn, updateChunks]);

  return (
    <group>
      {chunks.map((chunk) => (
        <group key={key(chunk.coord)}>
          <Terrain world={chunk} />
          <Scenery trees={chunk.trees} rocks={chunk.rocks} />
        </group>
      ))}
      <Player spawn={spawn} onPosition={updateChunks} />
    </group>
  );
}
