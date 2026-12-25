import {
  startTransition,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { MapOverlay } from "./map/MapOverlay";
import { mapPose, type MapPoseState } from "./map/pose";
import { WorldMap } from "./map/worldMap";
import { parseBenchmarkRoute } from "./player/benchmarkRoutes";
import {
  attemptsText,
  backendFailure,
  retryOnFreshCanvas,
  type Attempt,
  type BackendFailure,
} from "./render/backend";
import { grassSource } from "./render/grassField";
import type { FrameWork, LaneReport, RenderLane, StartedLane } from "./render/lane";
import { WorldCanvas, type LaneFailure } from "./render/WorldCanvas";
import { MainMenu } from "./menu/MainMenu";
import { PageFailure } from "./menu/PageFailure";
import { useLoadStep } from "./menu/useLoadStep";
import { WorldHud } from "./menu/WorldHud";
import { startsAtMenu, type LoadSample } from "./menu/readiness";
import { playerStatus } from "./player/body";
import { playerControl } from "./player/control";
import { useCanWalk } from "./player/input";
import { SeedWorkbench } from "./seeds/SeedWorkbench";
import { SeedSpecStore } from "./seeds/seedSpecs";
import { choiceValue, SETTING_IDS, textValue } from "./settings/definitions";
import { SettingsMenu } from "./settings/SettingsMenu";
import { useWorldgenSettings } from "./settings/useWorldgenSettings";
import { browserStorage, isBenchmark } from "./settings/worldgenSettings";
import { loadWorld } from "./world/loadWorld";
import type {
  RendererBackend,
  WorldBounds,
  WorldDiagnostics,
  WorldRegeneration,
  WorldSnapshot,
  WorldSource,
} from "./world/types";

const DEFAULT_SEED = "green hills";

function createRandomSeed(): string {
  const values = new Uint32Array(2);
  crypto.getRandomValues(values);
  return `${values[0]?.toString(36) ?? "world"}-${values[1]?.toString(36) ?? "seed"}`;
}

declare global {
  interface Window {
    /** The drawing lane, for the backend smoke and route scripts (`scripts/`). */
    __worldgenLane?: { lane: RenderLane; attempts: readonly Attempt[] };
    /** The explored map (#195), for the map smoke script (`scripts/map-smoke.py`). */
    __worldgenMap?: WorldMap;
    /** The camera's ground position and heading the maps draw (#195). */
    __worldgenMapPose?: MapPoseState;
  }
}

/** The lane's backend, device and work, for the diagnostics overlay. */
function laneLines(frame: { work: FrameWork; report: LaneReport } | undefined): string {
  if (!frame) return "";
  const { work, report } = frame;
  const device = (report.device ?? {}) as Record<string, unknown>;
  const scene = (report.scene ?? {}) as Record<string, unknown>;
  const adapter =
    report.backend === "webgpu"
      ? `${String(device.adapter ?? "?")} (${String(device.backend ?? "?")}, ${String(device.colorFormat ?? "?")}, timestamps ${String((device.features as Record<string, unknown> | undefined)?.timestampQuery ?? "?")})`
      : `${String(device.renderer ?? "?")} (${String(device.version ?? "?")})`;
  const triangles =
    work.shadowTriangles === null
      ? `${work.triangles} all passes`
      : `${work.triangles} main + ${work.shadowTriangles} shadow`;
  const degraded = Array.isArray(scene.degradations) && scene.degradations.length > 0;
  return [
    `device: ${adapter}`,
    `lane: ${work.cpuMs.toFixed(2)} ms cpu, ${work.draws} draws, ${triangles} triangles`,
    `lane chunks/uploads: ${String(report.shownChunks ?? 0)}/${String(report.uploads ?? 0)}, last ${Number(report.lastUploadMs ?? 0).toFixed(2)} ms (max ${Number(report.maxUploadMs ?? 0).toFixed(2)})`,
    `quality: ${String(scene.quality ?? "?")}${degraded ? `, degraded: ${JSON.stringify(scene.degradations)}` : ""}`,
    ...(report.lost ? [`lost: ${String(report.lost)}`] : []),
    ...(Number(report.gpuErrors ?? 0) > 0
      ? [`gpu errors: ${String(report.gpuErrors)} (${String(report.lastGpuError)})`]
      : []),
  ].join("\n");
}

/** The meadow the lane drew (#125): its quality and the patches shown last frame. */
function meadowLine(report: LaneReport | undefined): string {
  const meadow = report?.meadow as
    | { quality?: string | null; patches?: number; field?: { quality?: string } | null }
    | undefined;
  // The grass field (#156) draws the grass; the kit its flowers.
  const field = meadow?.field?.quality ? `field ${meadow.field.quality}, ` : "";
  if (!meadow?.quality) return field ? `${field}no kit` : "off";
  return `${field}${meadow.quality}, ${String(meadow.patches ?? 0)} patches`;
}

/** The explored map (#195): tiles drawn of the explored chunks, and the worker's cost per tile. */
function mapLine(map: WorldMap | undefined): string {
  if (!map) return "off";
  const sorted = [...map.tileMs].sort((a, b) => a - b);
  const median = sorted[Math.floor(sorted.length / 2)];
  const cost = median === undefined ? "" : `, ${median.toFixed(1)} ms/tile`;
  return `${map.tileCount}/${map.explored.size} tiles${cost}`;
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
  return `\nphysics-engine probe: ${probe.stepMs.toFixed(2)} ms/step\nprobe chunks/heightfields/overhangs/triangles: ${probe.activeChunks}/${probe.groundHeightfields}/${probe.overhangMeshes}/${probe.terrainTriangles}\nprobe dynamic/sleeping/characters grounded: ${probe.dynamicBodies}/${probe.sleepingBodies}/${probe.groundedCharacters} of ${probe.characters}\nprobe pairs/narrow/contacts: ${probe.pairTests}/${probe.narrowTests}/${probe.contactPoints}\nprobe integrated/swept: ${probe.integratedBodies}/${probe.sweptContacts}\nprobe prepared/reused/compactions: ${probe.preparations}/${probe.preparedReuses}/${probe.compactions}`;
}

export function App() {
  const query = useMemo(() => new URLSearchParams(window.location.search), []);
  const riverRoute = query.get("route") === "river";
  const routeSeed = riverRoute && query.get("seed")?.trim();
  const [seedInput, setSeedInput] = useState(routeSeed || DEFAULT_SEED);
  const [activeSeed, setActiveSeed] = useState(seedInput);
  const [world, setWorld] = useState<WorldSnapshot>();
  const [error, setError] = useState<string>();
  const [backend, setBackend] = useState<RendererBackend>("initializing");
  const [attempts, setAttempts] = useState<readonly Attempt[]>([]);
  const [laneFailure, setLaneFailure] = useState<BackendFailure>();
  /**
   * Once the kits are read, those that could not be (#194): required, so an error rather than
   * stand-ins.
   */
  const [kits, setKits] = useState<readonly string[]>();
  const kitErrors = kits ?? [];
  /** The lane failed after starting, or WebGPU spoiled the canvas: WebGL 2 for this session. */
  const [fallback, setFallback] = useState<{ reason: string; attempts: readonly Attempt[] }>();
  const [diagnostics, setDiagnostics] = useState<WorldDiagnostics>();
  const [laneFrame, setLaneFrame] = useState<{ work: FrameWork; report: LaneReport }>();

  const [menuOpen, setMenuOpen] = useState(() => startsAtMenu(window.location.search));
  /** The world was entered from the menu, or never had one. */
  const [entered, setEntered] = useState(!menuOpen);
  /** The lane drawing the world the page asks for; none while another world is on its way. */
  const currentLane = useRef<RenderLane>(undefined);
  const [settingsOpen, setSettingsOpen] = useState(false);
  /** What had the focus before a dialog opened; it gets the focus back. */
  const opener = useRef<Element>(null);
  const latestDiagnostics = useRef<WorldDiagnostics>(undefined);

  const physicsProbe = query.get("physics") === "probe";
  const benchmark = parseBenchmarkRoute(query.get("benchmark"));
  const canWalk = useCanWalk();
  /** A route or a fixed view (`?view=`, `?look=`) has the camera. */
  const scripted = riverRoute || benchmark !== null || query.has("view") || query.has("look");
  // URL switches (?renderer=webgl2, ?diagnostics=1, …) are command-line
  // overlays inside the settings session, above saved and session values.
  const settingsState = useWorldgenSettings();
  const { rendererBackend, diagnostics: diagnosticsEnabled } = settingsState.effective;
  const preference = fallback ? "webgl2" : rendererBackend;
  const settings = settingsState.settings;
  const { enabled: grassEnabled, quality: grassQuality } = settingsState.effective.grass;
  // What draws the grass (#156): the field, or the kit under `?grassSource=kit`.
  const grass = useMemo(
    () => ({
      enabled: grassEnabled,
      quality: grassQuality,
      source: grassSource(window.location.search),
    }),
    [grassEnabled, grassQuality],
  );

  // Saved seed specs; the settings session holds only which one is active.
  // Benchmark runs never read or write them, like other saved preferences.
  const seedStore = useMemo(
    () => new SeedSpecStore(isBenchmark(window.location.search) ? null : browserStorage()),
    [],
  );
  const seedSpecs = useSyncExternalStore(seedStore.subscribe, seedStore.getSnapshot);
  const [seedsOpen, setSeedsOpen] = useState(false);
  const [regeneration, setRegeneration] = useState<WorldRegeneration>();
  const activeSpec = seedSpecs.specs.find((spec) => spec.id === settingsState.effective.seedSpec);
  const activeSpecJson = useMemo(
    () => (activeSpec ? JSON.stringify(activeSpec.spec) : undefined),
    [activeSpec?.spec],
  );
  const source: WorldSource = useMemo(
    () =>
      activeSpec && activeSpecJson
        ? { kind: "spec", id: activeSpec.id, spec: activeSpecJson }
        : { kind: "text", seed: activeSeed },
    [activeSpec?.id, activeSpecJson, activeSeed],
  );
  // A new key starts a new world; applying an edit to the same spec does not.
  const sourceKey = source.kind === "spec" ? `spec:${source.id}` : `seed:${source.seed}`;
  const worldLabel = activeSpec ? activeSpec.name : activeSeed;

  // The explored map of this world (#195): one per world key, kept in `localStorage` (not in
  // benchmark runs, like the other saved preferences). A seed edit keeps the exploration and
  // draws the tiles again.
  const [worldMap, setWorldMap] = useState<WorldMap>();
  const latestSource = useRef(source);
  latestSource.current = source;
  useEffect(() => {
    const storage = isBenchmark(window.location.search) ? null : browserStorage();
    const next = new WorldMap(sourceKey, latestSource.current, storage);
    setWorldMap(next);
    window.__worldgenMap = next;
    window.__worldgenMapPose = mapPose;
    return () => next.dispose();
  }, [sourceKey]);
  useEffect(() => worldMap?.setSource(source), [worldMap, source]);

  const setActiveSpec = useCallback(
    (id: string) => {
      settings?.set(SETTING_IDS.seedSpec, textValue(id));
      setRegeneration(undefined);
    },
    [settings],
  );
  const handleApplied = useCallback((areas: WorldBounds[]) => {
    setRegeneration((current) => ({ serial: (current?.serial ?? 0) + 1, areas }));
  }, []);
  const openSeeds = useCallback(() => {
    if (document.pointerLockElement) document.exitPointerLock();
    opener.current ??= document.activeElement;
    setSettingsOpen(false);
    setSeedsOpen(true);
  }, []);
  const closeSeeds = useCallback(() => setSeedsOpen(false), []);

  useEffect(() => {
    // A renderer preference change restarts the canvas; report the new backend when ready.
    setBackend("initializing");
    setLaneFailure(undefined);
  }, [preference]);
  useEffect(() => {
    // A chosen preference starts over from the choice, not from an earlier fallback.
    setFallback(undefined);
  }, [rendererBackend]);

  useEffect(() => {
    if (diagnosticsEnabled) setDiagnostics(latestDiagnostics.current);
  }, [diagnosticsEnabled]);

  useEffect(() => {
    playerControl.enabled = !menuOpen;
    // Without a mouse the view keeps turning: nothing else would.
    playerControl.turning =
      ((menuOpen && !entered) || (!canWalk && !scripted)) &&
      !window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    return () => {
      playerControl.enabled = true;
      playerControl.turning = false;
    };
  }, [menuOpen, entered, canWalk, scripted]);
  const openMenu = useCallback(() => {
    if (document.pointerLockElement) document.exitPointerLock();
    setMenuOpen(true);
  }, []);
  const play = useCallback(() => {
    setMenuOpen(false);
    setEntered(true);
    // The browser gives the mouse away only right after a click or key; otherwise a click on the
    // world does it.
    if (canWalk && navigator.userActivation?.isActive) {
      document.querySelector<HTMLCanvasElement>("[data-world-canvas] canvas")?.requestPointerLock();
    }
  }, [canWalk]);
  const chooseSeed = useCallback(
    (seed: string) => {
      setSeedInput(seed);
      setActiveSeed(seed);
      // A typed or random seed generates the single-seed world again.
      setActiveSpec("");
    },
    [setActiveSpec],
  );
  const chooseRandomSeed = useCallback(() => chooseSeed(createRandomSeed()), [chooseSeed]);

  const openSettings = useCallback(() => {
    if (document.pointerLockElement) document.exitPointerLock();
    opener.current ??= document.activeElement;
    setSettingsOpen(true);
  }, []);
  const closeSettings = useCallback(() => setSettingsOpen(false), []);
  const dialogOpen = settingsOpen || seedsOpen;
  useEffect(() => {
    if (dialogOpen) return;
    if (opener.current instanceof HTMLElement) opener.current.focus();
    opener.current = null;
  }, [dialogOpen]);

  useEffect(() => {
    let cancelled = false;
    setError(undefined);

    void loadWorld(sourceKey, latestSource.current)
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
      });

    return () => {
      cancelled = true;
    };
  }, [sourceKey]);

  useEffect(
    () => () => {
      currentLane.current = undefined;
    },
    [sourceKey, preference],
  );
  const kitsRead = useRef(false);
  kitsRead.current = kits !== undefined;
  /** How far the world behind the menu is. */
  const sampleLoad = useCallback((): LoadSample => {
    const lane = currentLane.current;
    const work = lane?.frameWork();
    return {
      lane: lane !== undefined,
      land: work !== undefined && work.triangles > 0 && !playerStatus.holding,
      kits: kitsRead.current,
      draws: work?.draws ?? 0,
      leftOut: work?.leftOut ?? 0,
    };
  }, []);

  const load = useLoadStep(`${sourceKey}:${preference}`, sampleLoad, menuOpen || !scripted);

  const handleLane = useCallback(
    ({ lane, attempts: tried }: StartedLane) => {
      window.__worldgenLane = {
        lane,
        attempts: fallback ? [...fallback.attempts, ...tried] : tried,
      };
      currentLane.current = lane;
      setKits(undefined);
      setBackend(lane.backend);
      setAttempts(fallback ? [...fallback.attempts, ...tried] : tried);
    },
    [fallback],
  );
  const handleLaneFailure = useCallback(
    (failure: LaneFailure) => {
      console.warn("Render lane failed", failure.reason);
      const started = window.__worldgenLane?.lane;
      // WebGPU failed for good after starting, or spoiled the canvas before WebGL 2 could try:
      // start again on WebGL 2 with a fresh canvas.
      if (
        failure.preference !== "webgl2" &&
        rendererBackend === "auto" &&
        (retryOnFreshCanvas(failure.preference, failure.attempts) || started?.backend === "webgpu")
      ) {
        setFallback({ reason: failure.reason, attempts: failure.attempts });
        return;
      }
      setLaneFailure(
        backendFailure(
          fallback ? "auto" : failure.preference,
          fallback ? [...fallback.attempts, ...failure.attempts] : failure.attempts,
          failure.reason,
          currentLane.current !== undefined,
        ),
      );
    },
    [rendererBackend, fallback],
  );
  /** Leaves a renderer chosen in the settings or the address for the automatic one. */
  const chooseAutomatic = () => {
    const url = new URL(window.location.href);
    if (url.searchParams.has("renderer") || !settings) {
      url.searchParams.delete("renderer");
      window.location.assign(url);
      return;
    }
    settings.stage(SETTING_IDS.rendererBackend, choiceValue("auto"));
    settings.applyStaged();
  };
  const failed = error !== undefined || laneFailure !== undefined || kitErrors.length > 0;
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
  const handleFrame = useCallback((frameMs: number, work: FrameWork, report: LaneReport) => {
    setDiagnostics((current) => (current ? { ...current, frameMs } : current));
    setLaneFrame({ work, report });
  }, []);

  return (
    <main className="relative h-full w-full overflow-hidden bg-slate-950 text-white">
      {world && settingsState.ready ? (
        <WorldCanvas
          key={`${world.seed}:${preference}`}
          world={world}
          source={source}
          regeneration={regeneration}
          preference={preference}
          onLane={handleLane}
          onLaneFailure={handleLaneFailure}
          onKits={setKits}
          benchmark={benchmark}
          riverRoute={riverRoute}
          physicsProbe={physicsProbe}
          grass={grass}
          light={settingsState.effective.light}
          onDiagnostics={handleDiagnostics}
          onFrame={diagnosticsEnabled ? handleFrame : undefined}
        />
      ) : (
        <div className="absolute inset-0 bg-[radial-gradient(circle_at_center,_#1e3a5f_0%,_#0b1220_65%)]" />
      )}

      {!menuOpen && !failed && (
        <WorldHud
          worldLabel={worldLabel}
          load={scripted ? null : load}
          canWalk={canWalk}
          inert={dialogOpen}
          seedInput={seedInput}
          onSeedInput={setSeedInput}
          onSeed={chooseSeed}
          onRandomSeed={chooseRandomSeed}
          onOpenSeeds={openSeeds}
          onOpenMenu={openMenu}
          onOpenSettings={openSettings}
        />
      )}

      {diagnosticsEnabled && diagnostics && (
        <pre className="pointer-events-none absolute bottom-5 left-4 z-10 max-w-[calc(100vw-2rem)] whitespace-pre-wrap break-words rounded-lg border border-white/15 bg-slate-950/80 p-3 text-xs text-slate-200 backdrop-blur">
          {`backend: ${backend} (asked ${preference}${fallback ? `, after: ${fallback.reason}` : ""})${attempts.length > 0 ? `\nnot started: ${attemptsText(attempts)}` : ""}\n${laneLines(laneFrame)}\nchunk: ${diagnostics.playerChunk.x}, ${diagnostics.playerChunk.z}\nframe: ${diagnostics.frameMs.toFixed(1)} ms\nvisible/desired/cache/queue: ${diagnostics.activeChunks}/${diagnostics.desiredChunks}/${diagnostics.cachedChunks}/${diagnostics.queueDepth}\nlod fallback/missing: ${diagnostics.fallbackChunks}/${diagnostics.missingChunks}\nworker/integration/upload: ${diagnostics.workerGenerationMs.toFixed(1)}/${diagnostics.integrationMs.toFixed(1)}/${diagnostics.uploadMs.toFixed(1)} ms\ntriangles: ${diagnostics.triangles}\nterrain colliders: ${diagnostics.terrainColliders}\ngrass: ${meadowLine(laneFrame?.report)}\nmap: ${mapLine(worldMap)}${benchmark ? `\nbenchmark: ${benchmark} route` : ""}${riverRoute ? "\nroute: river" : ""}${physicsProbeLines(diagnostics, physicsProbe)}`}
        </pre>
      )}

      {!menuOpen && !failed && world && worldMap?.world === sourceKey && (
        <MapOverlay map={worldMap} worldLabel={worldLabel} />
      )}

      {menuOpen && !failed && (
        <MainMenu
          load={load}
          canWalk={canWalk}
          inert={dialogOpen}
          worldLabel={worldLabel}
          fromSpec={activeSpec !== undefined}
          seed={activeSeed}
          onSeed={chooseSeed}
          onRandomSeed={chooseRandomSeed}
          resumed={entered}
          settings={settings}
          snapshot={settingsState.snapshot}
          onOpenSettings={openSettings}
          onOpenSeeds={openSeeds}
          onPlay={play}
        />
      )}

      {error !== undefined ? (
        <PageFailure
          kind="generation"
          title="The world could not be generated"
          text="The world generator did not load or did not finish."
          steps={[
            "Check your connection, then reload.",
            "If it fails again, open the page in a current version of Chrome, Edge, Firefox or Safari.",
          ]}
          details={[error]}
        />
      ) : laneFailure ? (
        <PageFailure
          kind="render"
          title={laneFailure.title}
          text={laneFailure.text}
          steps={laneFailure.steps}
          details={laneFailure.details}
          action={
            rendererBackend === "auto"
              ? undefined
              : { label: "Use the automatic renderer", run: chooseAutomatic }
          }
        />
      ) : (
        kitErrors.length > 0 && (
          <PageFailure
            kind="kit"
            title="Some of the world did not download"
            text="Models or textures the world needs are missing. Check your connection, then reload."
            details={kitErrors}
          />
        )
      )}

      {settingsOpen && settings && settingsState.snapshot && (
        <SettingsMenu
          settings={settings}
          snapshot={settingsState.snapshot}
          activeBackend={backend}
          seedSpecs={seedSpecs.specs}
          textSeed={activeSeed}
          onOpenSeeds={openSeeds}
          onClose={closeSettings}
        />
      )}

      {seedsOpen && (
        <SeedWorkbench
          store={seedStore}
          snapshot={seedSpecs}
          activeId={activeSpec?.id ?? ""}
          textSeed={activeSeed}
          onActivate={setActiveSpec}
          onApplied={handleApplied}
          onClose={closeSeeds}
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
