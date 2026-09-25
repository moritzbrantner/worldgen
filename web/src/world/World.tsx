import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Player } from "../player/Player";
import { Caves } from "./Caves";
import { PhysicsProbeRunner } from "./PhysicsProbeRunner";
import { Scenery } from "./Scenery";
import { Terrain } from "./Terrain";
import { Water } from "./Water";
import { cancelStaleChunkRequests, getChunkQueueDepth, loadChunk } from "./loadWorld";
import type {
  ChunkConfig,
  ChunkCoord,
  ChunkSnapshot,
  PhysicsProbeDiagnostics,
  WorldDiagnostics,
  WorldInstance,
} from "./types";

type WorldProps = {
  seed: string;
  spawn: [number, number, number];
  benchmark: boolean;
  physicsProbe: boolean;
  onDiagnostics?: (diagnostics: WorldDiagnostics) => void;
};
type LodChoice = { config: ChunkConfig; lod: number; collision: boolean };
type StreamedChunk = { snapshot: ChunkSnapshot; lod: number; collision: boolean };
type RequestedChunk = ChunkCoord & LodChoice & { distance: number };

const CHUNK_SIZE = 64;
const ACTIVE_RADIUS = 3;
const CACHE_LIMIT = 96;
const LOD_LEVELS = [
  { maximumDistance: 1, resolution: 32, collision: true },
  { maximumDistance: 2, resolution: 16, collision: false },
  { maximumDistance: Number.POSITIVE_INFINITY, resolution: 8, collision: false },
] as const;

function coordKey({ x, z }: ChunkCoord) {
  return `${x}:${z}`;
}

function cacheKey(coord: ChunkCoord, resolution: number) {
  return `${coordKey(coord)}:${resolution}`;
}

function lodForDistance(distance: number): LodChoice {
  const lod = LOD_LEVELS.findIndex((level) => distance <= level.maximumDistance);
  const level = LOD_LEVELS[lod];
  if (!level) {
    throw new Error("Terrain LOD configuration must cover every distance");
  }
  return {
    config: { size: CHUNK_SIZE, resolution: level.resolution },
    lod,
    collision: level.collision,
  };
}

export function World({
  seed,
  spawn,
  benchmark,
  physicsProbe,
  onDiagnostics,
}: WorldProps) {
  const cache = useRef(new Map<string, ChunkSnapshot>());
  const activeCenter = useRef<string | undefined>(undefined);
  const generation = useRef(0);
  const lastPosition = useRef<[number, number, number] | undefined>(undefined);
  const playerPosition = useRef<[number, number, number]>(spawn);
  const latestDiagnostics = useRef<WorldDiagnostics | undefined>(undefined);
  const physicsDiagnostics = useRef<PhysicsProbeDiagnostics | null>(null);
  const [chunks, setChunks] = useState<StreamedChunk[]>([]);

  const scenery = useMemo(() => {
    const trees: WorldInstance[] = [];
    const shrubs: WorldInstance[] = [];
    const rocks: WorldInstance[] = [];
    for (const { snapshot } of chunks) {
      trees.push(...snapshot.trees);
      shrubs.push(...snapshot.shrubs);
      rocks.push(...snapshot.rocks);
    }
    return { trees, shrubs, rocks };
  }, [chunks]);

  const collisionChunks = useMemo(
    () => chunks.filter((chunk) => chunk.collision).map((chunk) => chunk.snapshot),
    [chunks],
  );

  const updateChunks = useCallback(
    (position: [number, number, number]) => {
      const prior = lastPosition.current;
      lastPosition.current = position;
      const dx = position[0] - (prior?.[0] ?? position[0]);
      const dz = position[2] - (prior?.[2] ?? position[2]);
      const length = Math.hypot(dx, dz);
      const direction = length ? { x: dx / length, z: dz / length } : { x: 0, z: 0 };
      const center = {
        x: Math.floor((position[0] + CHUNK_SIZE / 2) / CHUNK_SIZE),
        z: Math.floor((position[2] + CHUNK_SIZE / 2) / CHUNK_SIZE),
      };
      if (activeCenter.current === coordKey(center)) {
        return;
      }
      activeCenter.current = coordKey(center);
      const requestGeneration = ++generation.current;
      cancelStaleChunkRequests(requestGeneration);
      const requested: RequestedChunk[] = [];
      for (let z = center.z - ACTIVE_RADIUS; z <= center.z + ACTIVE_RADIUS; z += 1) {
        for (let x = center.x - ACTIVE_RADIUS; x <= center.x + ACTIVE_RADIUS; x += 1) {
          const distance = Math.max(Math.abs(x - center.x), Math.abs(z - center.z));
          requested.push({ x, z, distance, ...lodForDistance(distance) });
        }
      }
      const requestedKeys = new Set(
        requested.map((request) => cacheKey(request, request.config.resolution)),
      );
      const integrationStartedAt = performance.now();
      let workerGenerationMs = 0;
      void Promise.all(
        requested.map(async (request) => {
          const key = cacheKey(request, request.config.resolution);
          if (!cache.current.has(key)) {
            const result = await loadChunk(
              seed,
              request,
              request.config,
              request.distance -
                ((request.x - center.x) * direction.x + (request.z - center.z) * direction.z) *
                  0.25,
              requestGeneration,
            );
            workerGenerationMs = Math.max(workerGenerationMs, result.generationMs);
            cache.current.set(key, result.chunk);
          }
        }),
      )
        .then(() => {
          if (requestGeneration !== generation.current) {
            return;
          }
          while (cache.current.size > CACHE_LIMIT) {
            const stale = [...cache.current.keys()].find((key) => !requestedKeys.has(key));
            if (!stale) {
              break;
            }
            cache.current.delete(stale);
          }
          setChunks(
            requested.flatMap((request) => {
              const snapshot = cache.current.get(cacheKey(request, request.config.resolution));
              return snapshot ? [{ snapshot, lod: request.lod, collision: request.collision }] : [];
            }),
          );
          const nextDiagnostics: WorldDiagnostics = {
            playerChunk: center,
            activeChunks: requested.length,
            cachedChunks: cache.current.size,
            queueDepth: getChunkQueueDepth(),
            workerGenerationMs,
            integrationMs: performance.now() - integrationStartedAt,
            triangles: requested.reduce(
              (total, request) =>
                total +
                (cache.current.get(cacheKey(request, request.config.resolution))?.indices.length ??
                  0) /
                  3,
              0,
            ),
            terrainColliders: requested.filter((request) => request.collision).length,
            frameMs: 0,
            physicsProbe: physicsDiagnostics.current,
          };
          latestDiagnostics.current = nextDiagnostics;
          onDiagnostics?.(nextDiagnostics);
        })
        .catch(() => {});
    },
    [onDiagnostics, seed],
  );

  const handlePlayerPosition = useCallback(
    (position: [number, number, number]) => {
      playerPosition.current = position;
      updateChunks(position);
    },
    [updateChunks],
  );

  const handlePhysicsDiagnostics = useCallback(
    (diagnostics: PhysicsProbeDiagnostics) => {
      physicsDiagnostics.current = diagnostics;
      const current = latestDiagnostics.current;
      if (!current) {
        return;
      }
      const next = { ...current, physicsProbe: diagnostics };
      latestDiagnostics.current = next;
      onDiagnostics?.(next);
    },
    [onDiagnostics],
  );

  useEffect(() => {
    cache.current.clear();
    activeCenter.current = undefined;
    lastPosition.current = undefined;
    playerPosition.current = spawn;
    latestDiagnostics.current = undefined;
    physicsDiagnostics.current = null;
    updateChunks(spawn);
  }, [seed, spawn, updateChunks]);

  return (
    <group>
      {chunks.map(({ snapshot, lod, collision }) => (
        <group
          key={cacheKey(snapshot.coord, snapshot.config.resolution)}
          userData={{ lod, coord: snapshot.coord }}
        >
          <Terrain world={snapshot} collision={collision} />
          <Water world={snapshot} />
          <Caves world={snapshot} collision={collision} />
        </group>
      ))}
      <Scenery trees={scenery.trees} shrubs={scenery.shrubs} rocks={scenery.rocks} />
      {physicsProbe && (
        <PhysicsProbeRunner
          chunks={collisionChunks}
          focus={playerPosition}
          onDiagnostics={handlePhysicsDiagnostics}
        />
      )}
      <Player spawn={spawn} onPosition={handlePlayerPosition} benchmark={benchmark} />
    </group>
  );
}
