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
import { PhysicsProbeRunner } from "./PhysicsProbeRunner";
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
  PhysicsProbeDiagnostics,
  RuntimeDiagnostics,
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

const StreamedChunkView = memo(function StreamedChunkView({ chunk }: { chunk: StreamedChunk }) {
  const { snapshot, lod, collision } = chunk;
  return (
    <group userData={{ lod, coord: snapshot.coord }}>
      <Terrain world={snapshot} collision={collision} />
      <Water world={snapshot} />
      <Caves world={snapshot} collision={collision} />
    </group>
  );
});

export function World({ seed, spawn, benchmark, physicsProbe, onDiagnostics }: WorldProps) {
  const cache = useRef(new Map<string, ChunkSnapshot>());
  const activeChunks = useRef<ReadonlyMap<string, StreamedChunk>>(new Map());
  const planner = useRef<WorldStreamingPlanner | undefined>(undefined);
  const center = useRef({ x: 0, z: 0 });
  const runtimeDiagnostics = useRef<RuntimeDiagnostics>({
    desiredChunks: 0,
    cachedChunks: 0,
    inFlightChunks: 0,
  });
  const workerGenerationMs = useRef(0);
  const playerPosition = useRef<[number, number, number]>(spawn);
  const latestDiagnostics = useRef<WorldDiagnostics | undefined>(undefined);
  const physicsDiagnostics = useRef<PhysicsProbeDiagnostics | null>(null);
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

  const collisionChunks = useMemo(
    () => chunks.filter((chunk) => chunk.collision).map((chunk) => chunk.snapshot),
    [chunks],
  );

  const publishActive = useCallback(
    (next: ReadonlyMap<string, StreamedChunk>, integrationStartedAt: number) => {
      const nextChunks = activeChunkList(next);
      const changed = next !== activeChunks.current;
      activeChunks.current = next;
      if (changed) {
        setChunks(nextChunks);
      }

      const nextDiagnostics: WorldDiagnostics = {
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
        physicsProbe: physicsDiagnostics.current,
      };
      latestDiagnostics.current = nextDiagnostics;
      onDiagnostics?.(nextDiagnostics);
    },
    [onDiagnostics],
  );

  const updateChunks = useCallback(
    (position: [number, number, number]) => {
      const currentPlanner = planner.current;
      if (!currentPlanner) return;

      const plan = currentPlanner.planView(position);
      if (!plan.changed) return;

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
            workerGenerationMs.current = Math.max(workerGenerationMs.current, result.generationMs);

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
      if (!current) return;
      const next = { ...current, physicsProbe: diagnostics };
      latestDiagnostics.current = next;
      onDiagnostics?.(next);
    },
    [onDiagnostics],
  );

  useEffect(() => {
    let cancelled = false;
    playerPosition.current = spawn;
    latestDiagnostics.current = undefined;
    physicsDiagnostics.current = null;
    cache.current.clear();
    activeChunks.current = new Map();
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
