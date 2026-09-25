import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Player } from "../player/Player";
import { Caves } from "./Caves";
import { Scenery } from "./Scenery";
import { Terrain } from "./Terrain";
import { Water } from "./Water";
import {
  cancelChunkRequests,
  getWorldStreamingPlanner,
  loadChunk,
  reprioritizeChunkRequests,
  resetChunkRequests,
  type WorldStreamingPlanner,
} from "./loadWorld";
import type {
  ChunkSnapshot,
  RuntimeDiagnostics,
  RuntimePlannedChunk,
  WorldDiagnostics,
  WorldInstance,
} from "./types";

type WorldProps = {
  seed: string;
  spawn: [number, number, number];
  benchmark: boolean;
  onDiagnostics?: (diagnostics: WorldDiagnostics) => void;
};

type StreamedChunk = {
  snapshot: ChunkSnapshot;
  lod: number;
  collision: boolean;
};

function keyString(request: RuntimePlannedChunk) {
  return `${request.key.x}:${request.key.z}:${request.key.resolution}`;
}

export function World({ seed, spawn, benchmark, onDiagnostics }: WorldProps) {
  const cache = useRef(new Map<string, ChunkSnapshot>());
  const planner = useRef<WorldStreamingPlanner | undefined>(undefined);
  const desired = useRef<RuntimePlannedChunk[]>([]);
  const center = useRef({ x: 0, z: 0 });
  const runtimeDiagnostics = useRef<RuntimeDiagnostics>({
    desiredChunks: 0,
    cachedChunks: 0,
    inFlightChunks: 0,
  });
  const workerGenerationMs = useRef(0);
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

  const publishIfComplete = useCallback(() => {
    const requested = desired.current;
    if (requested.length === 0 || requested.some((request) => !cache.current.has(keyString(request)))) {
      return;
    }

    const integrationStartedAt = performance.now();
    const nextChunks = requested.flatMap((request) => {
      const snapshot = cache.current.get(keyString(request));
      return snapshot ? [{ snapshot, lod: request.lod, collision: request.collision }] : [];
    });
    setChunks(nextChunks);

    onDiagnostics?.({
      playerChunk: center.current,
      activeChunks: runtimeDiagnostics.current.desiredChunks,
      cachedChunks: runtimeDiagnostics.current.cachedChunks,
      queueDepth: runtimeDiagnostics.current.inFlightChunks,
      workerGenerationMs: workerGenerationMs.current,
      integrationMs: performance.now() - integrationStartedAt,
      triangles: requested.reduce(
        (total, request) => total + (cache.current.get(keyString(request))?.indices.length ?? 0) / 3,
        0,
      ),
      terrainColliders: requested.filter((request) => request.collision).length,
      frameMs: 0,
    });
  }, [onDiagnostics]);

  const updateChunks = useCallback(
    (position: [number, number, number]) => {
      const currentPlanner = planner.current;
      if (!currentPlanner) return;

      const plan = currentPlanner.planView(position);
      if (!plan.changed) return;

      desired.current = plan.desired;
      center.current = plan.center;
      runtimeDiagnostics.current = plan.diagnostics;
      workerGenerationMs.current = 0;

      cancelChunkRequests(plan.cancel, plan.revision);
      reprioritizeChunkRequests(plan.reprioritize, plan.revision);

      for (const request of plan.requests) {
        void loadChunk(seed, request, plan.revision)
          .then((result) => {
            if (planner.current !== currentPlanner) return;

            const completion = currentPlanner.completeChunk(request.key, plan.revision);
            runtimeDiagnostics.current = completion.diagnostics;
            if (!completion.accepted) return;

            cache.current.set(keyString(request), result.chunk);
            for (const evicted of completion.evict) {
              cache.current.delete(`${evicted.x}:${evicted.z}:${evicted.resolution}`);
            }
            workerGenerationMs.current = Math.max(
              workerGenerationMs.current,
              result.generationMs,
            );
            publishIfComplete();
          })
          .catch(() => {
            if (planner.current === currentPlanner) {
              currentPlanner.failChunk(request.key, plan.revision);
            }
          });
      }

      publishIfComplete();
    },
    [publishIfComplete, seed],
  );

  useEffect(() => {
    let cancelled = false;
    cache.current.clear();
    desired.current = [];
    workerGenerationMs.current = 0;
    setChunks([]);

    void getWorldStreamingPlanner().then((currentPlanner) => {
      if (cancelled) return;

      planner.current = currentPlanner;
      const reset = currentPlanner.resetWorld();
      resetChunkRequests(reset.revision);
      for (const evicted of reset.evict) {
        cache.current.delete(`${evicted.x}:${evicted.z}:${evicted.resolution}`);
      }
      updateChunks(spawn);
    });

    return () => {
      cancelled = true;
      const currentPlanner = planner.current;
      if (currentPlanner) {
        const reset = currentPlanner.resetWorld();
        resetChunkRequests(reset.revision);
      }
      planner.current = undefined;
    };
  }, [seed, spawn, updateChunks]);

  return (
    <group>
      {chunks.map(({ snapshot, lod, collision }) => (
        <group
          key={`${snapshot.coord.x}:${snapshot.coord.z}:${snapshot.config.resolution}`}
          userData={{ lod, coord: snapshot.coord }}
        >
          <Terrain world={snapshot} collision={collision} />
          <Water world={snapshot} />
          <Caves world={snapshot} collision={collision} />
        </group>
      ))}
      <Scenery trees={scenery.trees} shrubs={scenery.shrubs} rocks={scenery.rocks} />
      <Player spawn={spawn} onPosition={updateChunks} benchmark={benchmark} />
    </group>
  );
}
