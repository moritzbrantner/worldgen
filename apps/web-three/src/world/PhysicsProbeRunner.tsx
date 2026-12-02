import { useCallback, useEffect, useRef, useState } from "react";
import { useFrame } from "@react-three/fiber";
import type { ChunkSnapshot, PhysicsProbeDiagnostics } from "./types";
import { createPhysicsProbe, type PhysicsProbeHandle } from "./physicsProbe";

type PositionRef = {
  readonly current: [number, number, number];
};

type PhysicsProbeRunnerProps = {
  chunks: readonly ChunkSnapshot[];
  focus: PositionRef;
  onDiagnostics?: (diagnostics: PhysicsProbeDiagnostics) => void;
};

type RawPhysicsProbeDiagnostics = Omit<PhysicsProbeDiagnostics, "stepMs" | "error">;

function chunkKey(chunk: ChunkSnapshot): string {
  return `${chunk.coord.x}:${chunk.coord.z}`;
}

function failureDiagnostics(reason: unknown): PhysicsProbeDiagnostics {
  return {
    stepIndex: 0,
    activeChunks: 0,
    fixedBodies: 0,
    groundHeightfields: 0,
    overhangMeshes: 0,
    terrainTriangles: 0,
    dynamicBodies: 0,
    sleepingBodies: 0,
    characters: 0,
    groundedCharacters: 0,
    pairTests: 0,
    narrowTests: 0,
    contactPoints: 0,
    integratedBodies: 0,
    sweptContacts: 0,
    preparations: 0,
    preparedReuses: 0,
    compactions: 0,
    retiredHeightfields: 0,
    stepMs: 0,
    error: reason instanceof Error ? reason.message : String(reason),
  };
}

export function PhysicsProbeRunner({ chunks, focus, onDiagnostics }: PhysicsProbeRunnerProps) {
  const probe = useRef<PhysicsProbeHandle | undefined>(undefined);
  const syncedChunks = useRef(new Map<string, ChunkSnapshot>());
  const failed = useRef(false);
  const smoothedStepMs = useRef(0);
  const elapsedSinceReport = useRef(0);
  const [ready, setReady] = useState(false);

  const fail = useCallback(
    (reason: unknown) => {
      if (failed.current) {
        return;
      }
      failed.current = true;
      console.error("physics-engine probe failed", reason);
      onDiagnostics?.(failureDiagnostics(reason));
    },
    [onDiagnostics],
  );

  useEffect(() => {
    let cancelled = false;
    let created: PhysicsProbeHandle | undefined;

    void createPhysicsProbe()
      .then((nextProbe) => {
        if (cancelled) {
          nextProbe.free();
          return;
        }
        created = nextProbe;
        probe.current = nextProbe;
        setReady(true);
      })
      .catch((reason: unknown) => {
        if (!cancelled) {
          fail(reason);
        }
      });

    return () => {
      cancelled = true;
      created?.free();
      if (probe.current === created) {
        probe.current = undefined;
      }
      syncedChunks.current.clear();
    };
  }, [fail]);

  useEffect(() => {
    const current = probe.current;
    if (!ready || failed.current || !current) {
      return;
    }

    const requested = new Map(chunks.map((chunk) => [chunkKey(chunk), chunk]));
    try {
      for (const [key, chunk] of syncedChunks.current) {
        if (!requested.has(key)) {
          current.removeChunk(chunk.coord.x, chunk.coord.z);
        }
      }

      for (const [key, chunk] of requested) {
        if (syncedChunks.current.get(key) !== chunk) {
          current.replaceChunk(
            chunk.coord.x,
            chunk.coord.z,
            chunk.config.resolution,
            chunk.positions,
            chunk.cavePositions,
            chunk.caveIndices,
          );
        }
      }

      syncedChunks.current = requested;
      const [x, y, z] = focus.current;
      current.recenter(x, y, z);
    } catch (reason) {
      fail(reason);
    }
  }, [chunks, fail, focus, ready]);

  useFrame((_, delta) => {
    const current = probe.current;
    if (!ready || failed.current || !current) {
      return;
    }

    try {
      const startedAt = performance.now();
      const report = current.step() as RawPhysicsProbeDiagnostics;
      const stepMs = performance.now() - startedAt;
      smoothedStepMs.current =
        smoothedStepMs.current === 0
          ? stepMs
          : smoothedStepMs.current + (stepMs - smoothedStepMs.current) * 0.15;
      elapsedSinceReport.current += delta;
      if (elapsedSinceReport.current < 0.25) {
        return;
      }
      elapsedSinceReport.current = 0;
      onDiagnostics?.({
        ...report,
        stepMs: smoothedStepMs.current,
        error: null,
      });
    } catch (reason) {
      fail(reason);
    }
  });

  return null;
}
