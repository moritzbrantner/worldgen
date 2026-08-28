import { useCallback, useEffect, useRef, useState } from "react";
import { Player } from "../player/Player";
import { Scenery } from "./Scenery";
import { Terrain } from "./Terrain";
import { loadChunk } from "./loadWorld";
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
  const [chunks, setChunks] = useState<ChunkSnapshot[]>([]);

  const updateChunks = useCallback(
    (position: [number, number, number]) => {
      const center = {
        x: Math.floor((position[0] + CHUNK_CONFIG.size / 2) / CHUNK_CONFIG.size),
        z: Math.floor((position[2] + CHUNK_CONFIG.size / 2) / CHUNK_CONFIG.size),
      };
      const centerKey = key(center);
      if (activeCenter.current === centerKey) return;
      activeCenter.current = centerKey;
      const requested: ChunkCoord[] = [];
      for (let z = center.z - ACTIVE_RADIUS; z <= center.z + ACTIVE_RADIUS; z += 1)
        for (let x = center.x - ACTIVE_RADIUS; x <= center.x + ACTIVE_RADIUS; x += 1)
          requested.push({ x, z });
      const requestedKeys = new Set(requested.map(key));
      const requestGeneration = generation.current;
      void Promise.all(
        requested.map(async (coord) => {
          const chunkKey = key(coord);
          if (!cache.current.has(chunkKey))
            cache.current.set(chunkKey, await loadChunk(seed, coord, CHUNK_CONFIG));
        }),
      ).then(() => {
        if (requestGeneration !== generation.current) return;
        while (cache.current.size > CACHE_LIMIT) {
          const stale = [...cache.current.keys()].find((chunkKey) => !requestedKeys.has(chunkKey));
          if (!stale) break;
          cache.current.delete(stale);
        }
        setChunks(
          requested
            .map((coord) => cache.current.get(key(coord)))
            .filter((chunk): chunk is ChunkSnapshot => Boolean(chunk)),
        );
      });
    },
    [seed],
  );

  useEffect(() => {
    generation.current += 1;
    cache.current.clear();
    activeCenter.current = undefined;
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
