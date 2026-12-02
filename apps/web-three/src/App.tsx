import { startTransition, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { WorldCanvas } from "./render/WorldCanvas";
import { SettingsMenu } from "./settings/SettingsMenu";
import { useWorldgenSettings } from "./settings/useWorldgenSettings";
import { loadWorld } from "./world/loadWorld";
import type { RendererBackend, WorldDiagnostics, WorldSnapshot } from "./world/types";

const DEFAULT_SEED = "green hills";

function createRandomSeed(): string {
  const values = new Uint32Array(2);
  crypto.getRandomValues(values);
  return `${values[0]?.toString(36) ?? "world"}-${values[1]?.toString(36) ?? "seed"}`;
}

function rendererLabel(backend: RendererBackend): string {
  if (backend === "initializing") {
    return "renderer initializing";
  }
  if (backend === "webgpu") {
    return "WebGPU";
  }
  return "WebGL 2 fallback";
}

function physicsProbeLines(diagnostics: WorldDiagnostics | undefined, enabled: boolean): string {
  if (!enabled) {
    return "";
  }
  const probe = diagnostics?.physicsProbe;
  if (!probe) {
    return "\nphysics-engine probe: initializing";
  }
  if (probe.error) {
    return `\nphysics-engine probe: error ${probe.error}`;
  }
  return `\nphysics-engine probe: ${probe.stepMs.toFixed(2)} ms/step\nprobe chunks/fixed/dynamic/sleeping: ${probe.activeChunks}/${probe.fixedBodies}/${probe.dynamicBodies}/${probe.sleepingBodies}\nprobe pairs/narrow/contacts: ${probe.pairTests}/${probe.narrowTests}/${probe.contactPoints}\nprobe integrated/swept: ${probe.integratedBodies}/${probe.sweptContacts}`;
}

export function App() {
  const [seedInput, setSeedInput] = useState(DEFAULT_SEED);
  const [activeSeed, setActiveSeed] = useState(DEFAULT_SEED);
  const [world, setWorld] = useState<WorldSnapshot>();
  const [error, setError] = useState<string>();
  const [loading, setLoading] = useState(true);
  const [backend, setBackend] = useState<RendererBackend>("initializing");
  const [diagnostics, setDiagnostics] = useState<WorldDiagnostics>();
  const [computeStatus, setComputeStatus] = useState("Ground cover initializing");

  const [settingsOpen, setSettingsOpen] = useState(false);
  const settingsButton = useRef<HTMLButtonElement>(null);
  const latestDiagnostics = useRef<WorldDiagnostics>(undefined);

  const query = useMemo(() => new URLSearchParams(window.location.search), []);
  const physicsProbe = query.get("physics") === "probe";
  const benchmark = query.get("benchmark") === "1";
  // URL switches (?renderer=webgl, ?compute=0, ?diagnostics=1) are command-line
  // overlays inside the settings session, above saved and session values.
  const settingsState = useWorldgenSettings();
  const {
    rendererBackend,
    diagnostics: diagnosticsEnabled,
    computeGroundCover,
  } = settingsState.effective;
  const forceWebGl = rendererBackend === "webgl2";
  const settings = settingsState.settings;

  useEffect(() => {
    if (backend === "initializing") return;
    settings?.setRendererCapabilities({ webgpuCompute: backend === "webgpu" });
  }, [backend, settings]);

  useEffect(() => {
    // A renderer preference change restarts the canvas; report the new backend when ready.
    setBackend("initializing");
  }, [rendererBackend]);

  useEffect(() => {
    if (diagnosticsEnabled) setDiagnostics(latestDiagnostics.current);
  }, [diagnosticsEnabled]);

  const openSettings = useCallback(() => {
    if (document.pointerLockElement) document.exitPointerLock();
    setSettingsOpen(true);
  }, []);
  const closeSettings = useCallback(() => {
    setSettingsOpen(false);
    settingsButton.current?.focus();
  }, []);

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    setError(undefined);

    void loadWorld(activeSeed)
      .then((nextWorld) => {
        if (cancelled) {
          return;
        }
        startTransition(() => setWorld(nextWorld));
      })
      .catch((reason: unknown) => {
        if (cancelled) {
          return;
        }
        setError(reason instanceof Error ? reason.message : String(reason));
      })
      .finally(() => {
        if (!cancelled) {
          setLoading(false);
        }
      });

    return () => {
      cancelled = true;
    };
  }, [activeSeed]);

  const handleRendererReady = useCallback(
    (nextBackend: Exclude<RendererBackend, "initializing">) => {
      setBackend(nextBackend);
    },
    [],
  );
  const diagnosticsVisible = useRef(diagnosticsEnabled);
  diagnosticsVisible.current = diagnosticsEnabled;
  const handleDiagnostics = useCallback((next: WorldDiagnostics) => {
    // Kept while hidden so the overlay shows current numbers the moment it is enabled.
    latestDiagnostics.current = { ...next, frameMs: latestDiagnostics.current?.frameMs ?? 0 };
    if (!diagnosticsVisible.current) return;
    setDiagnostics((current) => ({
      ...next,
      frameMs: current?.frameMs ?? next.frameMs,
    }));
  }, []);
  const handleFrameMs = useCallback((frameMs: number) => {
    setDiagnostics((current) => (current ? { ...current, frameMs } : current));
  }, []);

  return (
    <main className="relative h-full w-full overflow-hidden bg-slate-950 text-white">
      {world && settingsState.ready ? (
        <WorldCanvas
          key={`${world.seed}:${rendererBackend}`}
          world={world}
          seed={activeSeed}
          forceWebGl={forceWebGl}
          onRendererReady={handleRendererReady}
          benchmark={benchmark}
          physicsProbe={physicsProbe}
          onDiagnostics={handleDiagnostics}
          onFrameMs={diagnosticsEnabled ? handleFrameMs : undefined}
          computeGroundCover={computeGroundCover}
          onComputeStatus={setComputeStatus}
        />
      ) : (
        <div className="absolute inset-0 bg-[radial-gradient(circle_at_center,_#1e3a5f_0%,_#0b1220_65%)]" />
      )}

      <section className="pointer-events-none absolute inset-x-0 top-0 z-10 flex flex-wrap items-start justify-between gap-3 p-4">
        <div className="pointer-events-auto rounded-xl border border-white/15 bg-slate-950/75 p-3 shadow-lg backdrop-blur-md">
          <div className="mb-2 flex items-center gap-2 text-xs font-medium uppercase tracking-[0.18em] text-slate-300">
            <span>worldgen</span>
            <span className="rounded-full border border-white/15 px-2 py-0.5 normal-case tracking-normal text-slate-200">
              {rendererLabel(backend)}
            </span>
          </div>

          <form
            className="flex flex-wrap items-center gap-2"
            onSubmit={(event) => {
              event.preventDefault();
              const trimmed = seedInput.trim();
              if (trimmed) {
                setActiveSeed(trimmed);
              }
            }}
          >
            <label className="sr-only" htmlFor="seed">
              World seed
            </label>
            <input
              id="seed"
              value={seedInput}
              onChange={(event) => setSeedInput(event.currentTarget.value)}
              className="h-10 w-44 rounded-lg border border-white/15 bg-white/10 px-3 text-sm text-white outline-none transition focus:border-white/40"
              autoComplete="off"
              spellCheck={false}
            />
            <button
              type="submit"
              disabled={loading}
              className="h-10 rounded-lg bg-white px-3 text-sm font-semibold text-slate-950 transition hover:bg-slate-200 disabled:cursor-wait disabled:opacity-60"
            >
              Generate
            </button>
            <button
              type="button"
              onClick={() => {
                const seed = createRandomSeed();
                setSeedInput(seed);
                setActiveSeed(seed);
              }}
              className="h-10 rounded-lg border border-white/15 bg-white/10 px-3 text-sm font-medium transition hover:bg-white/15"
            >
              Random
            </button>
            <button
              ref={settingsButton}
              type="button"
              onClick={openSettings}
              aria-haspopup="dialog"
              aria-expanded={settingsOpen}
              className="h-10 rounded-lg border border-white/15 bg-white/10 px-3 text-sm font-medium transition hover:bg-white/15"
            >
              Settings
            </button>
          </form>

          <p className="mt-2 text-xs text-slate-400">
            WASD · mouse · Shift sprint · Space jump · Esc unlock
          </p>
        </div>

        <div className="rounded-xl border border-white/15 bg-slate-950/70 px-3 py-2 text-right text-xs text-slate-300 backdrop-blur-md">
          <div>{world ? `seed ${world.seed}` : "preparing world"}</div>
          <div>{world ? "streaming Rust → WASM chunks" : "Rust → WASM"}</div>
        </div>
      </section>

      {diagnosticsEnabled && diagnostics && (
        <pre className="pointer-events-none absolute bottom-5 left-4 z-10 rounded-lg border border-white/15 bg-slate-950/80 p-3 text-xs text-slate-200 backdrop-blur">
          {`backend: ${backend}\nchunk: ${diagnostics.playerChunk.x}, ${diagnostics.playerChunk.z}\nframe: ${diagnostics.frameMs.toFixed(1)} ms\nvisible/desired/cache/queue: ${diagnostics.activeChunks}/${diagnostics.desiredChunks}/${diagnostics.cachedChunks}/${diagnostics.queueDepth}\nworker/integration: ${diagnostics.workerGenerationMs.toFixed(1)}/${diagnostics.integrationMs.toFixed(1)} ms\ntriangles: ${diagnostics.triangles}\nterrain colliders: ${diagnostics.terrainColliders}\n${computeStatus}${benchmark ? "\nbenchmark: square route" : ""}${physicsProbeLines(diagnostics, physicsProbe)}`}
        </pre>
      )}

      <div className="pointer-events-none absolute inset-x-0 bottom-5 z-10 flex justify-center">
        <div className="rounded-full border border-white/15 bg-slate-950/65 px-4 py-2 text-xs text-slate-200 backdrop-blur-md">
          Click the world to capture the mouse
        </div>
      </div>

      {loading && (
        <div className="pointer-events-none absolute inset-0 z-20 grid place-items-center bg-slate-950/25">
          <div className="rounded-full border border-white/15 bg-slate-950/80 px-4 py-2 text-sm text-slate-200 backdrop-blur">
            Generating {activeSeed}…
          </div>
        </div>
      )}

      {error && (
        <div className="absolute inset-0 z-30 grid place-items-center bg-slate-950/90 p-6">
          <div className="max-w-lg rounded-2xl border border-red-400/30 bg-red-950/30 p-5">
            <h1 className="font-semibold text-red-100">World generation failed</h1>
            <p className="mt-2 break-words text-sm text-red-200/80">{error}</p>
          </div>
        </div>
      )}

      {settingsOpen && settings && settingsState.snapshot && (
        <SettingsMenu
          settings={settings}
          snapshot={settingsState.snapshot}
          activeBackend={backend}
          onClose={closeSettings}
        />
      )}

      {settingsOpen && !settings && (
        <div
          role="alert"
          className="absolute right-4 top-4 z-40 max-w-sm rounded-xl border border-amber-300/30 bg-slate-950/90 p-3 text-sm text-amber-100"
        >
          {settingsState.error
            ? `Settings could not load (${settingsState.error}); URL switches still apply.`
            : "Settings are loading…"}
          <button type="button" onClick={closeSettings} className="ml-3 underline">
            Close
          </button>
        </div>
      )}
    </main>
  );
}
