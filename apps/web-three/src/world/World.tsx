import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useFrame } from "@react-three/fiber";
import type { BenchmarkRoute } from "../player/benchmarkRoutes";
import { Player, type PlayerRelocation } from "../player/Player";
import { RiverRoute } from "../player/RiverRoute";
import { farTerrainLog, type RenderLane } from "../render/lane";
import { useLane } from "../render/WorldCanvas";
import {
  activeChunkList,
  groundHeightAt,
  integrateCompletedChunk,
  reconcileActiveChunks,
  runtimeChunkKey,
  type StreamedChunk,
} from "./activeChunks";
import { CaveCollider } from "./Caves";
import { SceneryColliders } from "./Scenery";
import { waterLevelIn } from "./waterLevel";
import { PhysicsProbeRunner } from "./PhysicsProbeRunner";
import { TerrainCollider } from "./Terrain";
import {
  cancelChunkRequests,
  farTerrainEnabled,
  getWorldStreamingPlanner,
  loadChunk,
  loadFarTerrain,
  reprioritizeChunkRequests,
  resetChunkRequests,
  type WorldStreamingPlanner,
} from "./loadWorld";
import type {
  ChunkSnapshot,
  FarTerrainPart,
  PhysicsProbeDiagnostics,
  RuntimeDiagnostics,
  WorldDiagnostics,
  WorldRegeneration,
  WorldSource,
} from "./types";

type WorldProps = {
  source: WorldSource;
  /** Changes only when a different world is chosen; a new key restarts streaming. */
  sourceKey: string;
  /** Scoped regenerations of the same world: only chunks in their areas are rebuilt. */
  regeneration?: WorldRegeneration;
  spawn: [number, number, number];
  benchmark: BenchmarkRoute | null;
  /** The camera flies the river route instead of the player walking (#123). */
  riverRoute: boolean;
  physicsProbe: boolean;
  onDiagnostics?: (diagnostics: WorldDiagnostics) => void;
};

const snapshotIds = new WeakMap<ChunkSnapshot, number>();
let nextSnapshotId = 0;

/** A stable identity per generated snapshot. */
function snapshotId(snapshot: ChunkSnapshot): number {
  let id = snapshotIds.get(snapshot);
  if (id === undefined) {
    id = nextSnapshotId++;
    snapshotIds.set(snapshot, id);
  }
  return id;
}

/** A near-field chunk's Rapier colliders; the render lane draws every chunk (#123). */
const ChunkColliders = memo(function ChunkColliders({ chunk }: { chunk: StreamedChunk }) {
  return (
    <>
      <TerrainCollider world={chunk.snapshot} />
      <CaveCollider world={chunk.snapshot} />
      <SceneryColliders world={chunk.snapshot} />
    </>
  );
});

export function World({
  source,
  sourceKey,
  regeneration,
  spawn,
  benchmark,
  riverRoute,
  physicsProbe,
  onDiagnostics,
}: WorldProps) {
  const holder = useLane();
  /** The lane that last showed the chunks, so a lane that starts late shows them too. */
  const shownBy = useRef<RenderLane | null>(null);
  const upload = useRef({ ms: 0, bytes: 0 });
  // Read when a request is sent, so a scoped regeneration uses the applied spec.
  const sourceRef = useRef(source);
  sourceRef.current = source;
  const cache = useRef(new Map<string, ChunkSnapshot>());
  const activeChunks = useRef<ReadonlyMap<string, StreamedChunk>>(new Map());
  const planner = useRef<WorldStreamingPlanner | undefined>(undefined);
  const center = useRef({ x: 0, z: 0 });
  const runtimeDiagnostics = useRef<RuntimeDiagnostics>({
    desiredChunks: 0,
    cachedChunks: 0,
    inFlightChunks: 0,
    fallbackChunks: 0,
    missingChunks: 0,
  });
  const workerGenerationMs = useRef(0);
  const playerPosition = useRef<[number, number, number]>(spawn);
  const latestDiagnostics = useRef<WorldDiagnostics | undefined>(undefined);
  const physicsDiagnostics = useRef<PhysicsProbeDiagnostics | null>(null);
  const [chunks, setChunks] = useState<StreamedChunk[]>([]);
  // Set while a scoped regeneration rebuilds the ground under the player.
  const regrounding = useRef(false);
  const [relocation, setRelocation] = useState<PlayerRelocation>();

  const collisionChunks = useMemo(() => chunks.filter((chunk) => chunk.collision), [chunks]);
  const probeChunks = useMemo(
    () => collisionChunks.map((chunk) => chunk.snapshot),
    [collisionChunks],
  );
  /** What the player swims in: the water of the chunks it collides with. */
  const nearChunks = useRef(probeChunks);
  nearChunks.current = probeChunks;
  const waterAt = useCallback((x: number, z: number) => waterLevelIn(nearChunks.current, x, z), []);

  // The simplified far terrain beyond the shown chunks (#150): the request last sent and the mesh
  // last built, which a lane that starts late draws too.
  const farEnabled = useMemo(() => farTerrainEnabled(window.location.search), []);
  const farAsked = useRef("");
  const farParts = useRef(new Map<number, FarTerrainPart>());

  /** Asks the worker for the far terrain around the centre chunk with a hole for `shown`. */
  const requestFar = useCallback(
    (shown: readonly StreamedChunk[]) => {
      if (!farEnabled || shown.length === 0) return;
      const packed = new Int32Array(shown.length * 3);
      shown.forEach(({ snapshot }, index) => {
        packed[index * 3] = snapshot.coord.x;
        packed[index * 3 + 1] = snapshot.coord.z;
        packed[index * 3 + 2] = snapshot.config.resolution;
      });
      const { x, z } = center.current;
      const source = sourceRef.current;
      const world = source.kind === "text" ? source.seed : source.spec;
      const key = `${world}|${x}:${z}|${packed.join(",")}`;
      if (key === farAsked.current) return;
      farAsked.current = key;
      farTerrainLog.pending = true;
      // Without a mesh drawn, the worker builds even an unchanged one.
      void loadFarTerrain(source, { x, z }, packed, farParts.current.size === 0).then(
        (result) => {
          if (!result || farAsked.current !== key) return;
          farTerrainLog.pending = false;
          if (!result.mesh) {
            farTerrainLog.skipped += 1;
            return;
          }
          for (const part of result.mesh.parts) farParts.current.set(part.index, part);
          farTerrainLog.buildMs.push(result.buildMs);
          farTerrainLog.sampled += result.mesh.sampled;
          farTerrainLog.triangles = result.mesh.triangles;
          farTerrainLog.parts += result.mesh.parts.length;
          const lane = holder.lane;
          if (lane) farTerrainLog.uploadMs.push(lane.setFarTerrain(result.mesh.parts));
        },
        () => {
          if (farAsked.current === key) farTerrainLog.pending = false;
        },
      );
    },
    [farEnabled, holder],
  );

  /** Hands the shown chunks to the lane: it uploads the new ones and drops the rest. */
  const showChunks = useCallback(
    (shown: readonly StreamedChunk[]) => {
      const lane = holder.lane;
      const newLane = lane !== shownBy.current;
      shownBy.current = lane;
      if (!lane) return;
      const stats = lane.show(shown);
      if (stats.added > 0 || stats.removed > 0) {
        upload.current = { ms: stats.uploadMs, bytes: stats.uploadBytes };
      }
      if (newLane && farParts.current.size > 0) lane.setFarTerrain([...farParts.current.values()]);
      requestFar(shown);
    },
    [holder, requestFar],
  );
  useFrame(() => {
    if (holder.lane !== shownBy.current) showChunks(activeChunkList(activeChunks.current));
  });

  const publishActive = useCallback(
    (next: ReadonlyMap<string, StreamedChunk>, integrationStartedAt: number) => {
      const nextChunks = activeChunkList(next);
      const changed = next !== activeChunks.current;
      activeChunks.current = next;
      if (changed) {
        showChunks(nextChunks);
        setChunks(nextChunks);
      }

      const nextDiagnostics: WorldDiagnostics = {
        playerChunk: center.current,
        activeChunks: nextChunks.length,
        desiredChunks: runtimeDiagnostics.current.desiredChunks,
        cachedChunks: runtimeDiagnostics.current.cachedChunks,
        queueDepth: runtimeDiagnostics.current.inFlightChunks,
        fallbackChunks: runtimeDiagnostics.current.fallbackChunks,
        missingChunks: runtimeDiagnostics.current.missingChunks,
        workerGenerationMs: workerGenerationMs.current,
        integrationMs: performance.now() - integrationStartedAt,
        uploadMs: upload.current.ms,
        uploadBytes: upload.current.bytes,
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
    [onDiagnostics, showChunks],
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
        void loadChunk(sourceRef.current, request, plan.revision)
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

            // A request can cross the active boundary in either direction while running.
            if (completion.cacheOnly) {
              const current = latestDiagnostics.current;
              if (current) {
                const next = {
                  ...current,
                  cachedChunks: completion.diagnostics.cachedChunks,
                  queueDepth: completion.diagnostics.inFlightChunks,
                  workerGenerationMs: workerGenerationMs.current,
                };
                latestDiagnostics.current = next;
                onDiagnostics?.(next);
              }
              return;
            }
            const chunkIntegrationStartedAt = performance.now();
            const next = integrateCompletedChunk(activeChunks.current, request, result.chunk);
            publishActive(next, chunkIntegrationStartedAt);

            if (regrounding.current && request.collision) {
              const [x, y, z] = playerPosition.current;
              const ground = groundHeightAt(result.chunk, x, z);
              if (ground !== undefined) {
                // The body may rest asleep on the old ground; stand it on the new one.
                regrounding.current = false;
                setRelocation((current) => ({
                  serial: (current?.serial ?? 0) + 1,
                  position: [x, Math.max(y, ground + 1.2), z],
                }));
              }
            }
          })
          .catch(() => {
            if (planner.current === currentPlanner) {
              currentPlanner.failChunk(request.key, plan.revision);
            }
          });
      }
    },
    [onDiagnostics, publishActive],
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
    regrounding.current = false;
    latestDiagnostics.current = undefined;
    physicsDiagnostics.current = null;
    cache.current.clear();
    activeChunks.current = new Map();
    runtimeDiagnostics.current = {
      desiredChunks: 0,
      cachedChunks: 0,
      inFlightChunks: 0,
      fallbackChunks: 0,
      missingChunks: 0,
    };
    workerGenerationMs.current = 0;
    setChunks([]);
    // The old world's far terrain goes with it.
    farAsked.current = "";
    farParts.current.clear();
    farTerrainLog.pending = false;
    holder.lane?.setFarTerrain(null);
    showChunks([]);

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
  }, [sourceKey, spawn, updateChunks, showChunks, holder]);

  const regenerated = useRef(regeneration?.serial ?? 0);
  useEffect(() => {
    if (!regeneration || regeneration.serial === regenerated.current) return;
    regenerated.current = regeneration.serial;
    const currentPlanner = planner.current;
    if (!currentPlanner) return;
    // Chunks outside the changed areas generate identically, so they stay;
    // the rest keep showing until their replacements arrive.
    const [x, , z] = playerPosition.current;
    regrounding.current = regeneration.areas.some(
      ({ min, max }) => min[0] <= x && x <= max[0] && min[1] <= z && z <= max[1],
    );
    const reset = currentPlanner.invalidate(regeneration.areas);
    resetChunkRequests(reset.revision);
    for (const evicted of reset.evict) {
      cache.current.delete(runtimeChunkKey(evicted));
    }
    updateChunks(playerPosition.current);
  }, [regeneration, updateChunks]);

  return (
    <group>
      {collisionChunks.map((chunk) => (
        <ChunkColliders
          // A regenerated chunk is a new snapshot under the same key; remounting
          // it rebuilds its collider, which the physics adapter builds only on mount.
          key={`${runtimeChunkKey({
            ...chunk.snapshot.coord,
            resolution: chunk.snapshot.config.resolution,
          })}#${snapshotId(chunk.snapshot)}`}
          chunk={chunk}
        />
      ))}
      {physicsProbe && (
        <PhysicsProbeRunner
          chunks={probeChunks}
          focus={playerPosition}
          onDiagnostics={handlePhysicsDiagnostics}
        />
      )}
      {riverRoute ? (
        <RiverRoute
          source={source}
          onPosition={handlePlayerPosition}
          streaming={() => ({
            ...runtimeDiagnostics.current,
            activeSnapshots: activeChunks.current.size,
            cachedSnapshots: cache.current.size,
          })}
        />
      ) : (
        <Player
          spawn={spawn}
          onPosition={handlePlayerPosition}
          benchmark={benchmark}
          relocate={relocation}
          water={waterAt}
        />
      )}
    </group>
  );
}
