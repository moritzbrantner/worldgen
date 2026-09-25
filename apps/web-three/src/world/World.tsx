import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Player } from "../player/Player";
import {
  activeChunkList,
  integrateCompletedChunk,
  reconcileActiveChunks,
  runtimeChunkKey,
  type StreamedChunk,
} from "./activeChunks";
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

const StreamedChunkView = memo(function StreamedChunkView({
  chunk,
}: {
  chunk: StreamedChunk;
}) {
  const { snapshot, lod, collision } = chunk;
  return (
    <group
      userData={{ lod, coord: snapshot.coord }}
    >
      <Terrain world={snapshot} collision={collision} />
      <Water world={snapshot} />
      <Caves world={snapshot} collision={collision} />
    </group>
  );
});

export function World({ seed, spawn, benchmark, onDiagnostics }: WorldProps) {
  const cache = useRef(new Map<string, ChunkSnapshot>());
  const activeChunks = useRef<ReadonlyMap<string, StreamedChunk>>(new Map());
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

  // TODO(#29): retain the global three-draw-call scenery layout while updating only changed
  // chunk instance slots instead of re-flattening every visible chunk on each publication.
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

  const publishActive = useCallback(
    (next: ReadonlyMap<string, StreamedChunk>, integrationStartedAt: number) => {
      const nextChunks = activeChunkList(next);
      const changed = next !== activeChunks.current;
      activeChunks.current = next;
      if (changed) {
        setChunks(nextChunks);
      }

      onDiagnostics?.({
        playerChunk: center.current,
        activeChunks: nextChunks.length,
        desiredChunks: runtimeDiagnostics.current.desiredChunks,
        cachedChunks: runtimeDiagnostics.current.cachedChunks,
        queueDepth: runtimeDiagnostics.current.inFlightChunks,
        workerGenerationMs: workerGenerationMs.current,
        integrationMs: performance.now() - integrationStartedAt,
        triangles: nextChunks.reduce(
          (total, chunk) => total + chunk.snapshot.indices.length / 3,
          0,
        ),
        terrainColliders: nextChunks.filter((chunk) => chunk.collision).length,
        frameMs: 0,
      });
    },
    [onDiagnostics],
  );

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

      const integrationStartedAt = performance.now();
      const reconciled = reconcileActiveChunks(activeChunks.current, plan.desired, cache.current);
      publishActive(reconciled, integrationStartedAt);

      for (const request of plan.requests) {
        void loadChunk(seed, request, plan.revision)
          .then((result) => {
            if (planner.current !== currentPlanner) return;

            const completion = currentPlanner.completeChunk(request.key, plan.revision);
            runtimeDiagnostics.current = completion.diagnostics;
            if (!completion.accepted) return;

            cache.current.set(runtimeChunkKey(request.key), result.chunk);
            for (const evicted of completion.evict) {
              cache.current.delete(runtimeChunkKey(evicted));
            }
            workerGenerationMs.current = Math.max(
              workerGenerationMs.current,
              result.generationMs,
            );

            const chunkIntegrationStartedAt = performance.now();
            const next = integrateCompletedChunk(activeChunks.current, request, result.chunk);
            publishActive(next, chunkIntegrationStartedAt);
          })
          .catch(() => {
            if (planner.current === currentPlanner) {
              currentPlanner.failChunk(request.key, plan.revision);
            }
          });
      }
    },
    [publishActive, seed],
  );

  useEffect(() => {
    let cancelled = false;
    cache.current.clear();
    activeChunks.current = new Map();
    desired.current = [];
    runtimeDiagnostics.current = {
      desiredChunks: 0,
      cachedChunks: 0,
      inFlightChunks: 0,
    };
    workerGenerationMs.current = 0;
    setChunks([]);

    void getWorldStreamingPlanner().then((currentPlanner) => {
      if (cancelled) return;

      planner.current = currentPlanner;
      const reset = currentPlanner.resetWorld();
      resetChunkRequests(reset.revision);
      for (const evicted of reset.evict) {
        cache.current.delete(runtimeChunkKey(evicted));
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
      {chunks.map((chunk) => (
        <StreamedChunkView
          key={runtimeChunkKey({
            ...chunk.snapshot.coord,
            resolution: chunk.snapshot.config.resolution,
          })}
          chunk={chunk}
        />
      ))}
      <Scenery trees={scenery.trees} shrubs={scenery.shrubs} rocks={scenery.rocks} />
      <Player spawn={spawn} onPosition={updateChunks} benchmark={benchmark} />
    </group>
  );
}
