import { parseBenchmarkRoute } from "../player/benchmarkRoutes";
import {
  createSettingsSession,
  type BrowserSettingsSession,
  type SettingChange,
  type SettingState,
  type SettingValue,
} from "@moritzbrantner/settings-browser";
import {
  boolValue,
  choiceValue,
  RENDERER_BACKENDS,
  SETTING_DEFINITIONS,
  SETTING_IDS,
  SETTING_PRESENTATION,
  GRASS_PRESET_ALIASES,
  GRASS_QUALITIES,
  LIGHT_PRESETS,
  type RendererPreference,
  type SettingId,
} from "./definitions";

import type { MeadowQuality } from "../world/meadow";
import type { LightPreset } from "../render/lightPresets";

export const DEVICE_STORAGE_KEY = "worldgen.settings.device";

export type StorageLike = Pick<Storage, "getItem" | "setItem" | "removeItem">;

/** Where durable settings live for this page load. */
export type PersistenceMode = "local" | "memory" | "benchmark";

/** The validated values the application maps to renderer and world behavior. */
export type EffectiveSettings = {
  rendererBackend: RendererPreference;
  /** The outdoor light (#128). */
  light: LightPreset;
  diagnostics: boolean;
  /** Grass Lab's meadow (#78, #125): drawn or not, and at which rung of its ladder. */
  grass: {
    enabled: boolean;
    quality: MeadowQuality;
  };
  /** Id of the saved seed spec generating the world; empty for the text seed. */
  seedSpec: string;
};

export type SettingsSnapshot = {
  effective: EffectiveSettings;
  states: ReadonlyMap<string, SettingState>;
  staged: readonly SettingChange[];
  notices: readonly string[];
  persistence: PersistenceMode;
};

export type WorldgenSettingsOptions = {
  /** `window.location.search`; its switches become command-line overlays. */
  search: string;
  /** `null` when the browser has no usable storage. */
  storage: StorageLike | null;
};

type UrlOverlay = { id: SettingId; value: SettingValue };

function parseBoolSwitch(raw: string): boolean | undefined {
  if (raw === "1") return true;
  if (raw === "0") return false;
  return undefined;
}

/**
 * Existing URL switches stay authoritative for one page load: they become
 * command-line overlays, which rank above every saved or session value.
 */
export function urlOverlays(search: string): { overlays: UrlOverlay[]; ignored: string[] } {
  const query = new URLSearchParams(search);
  const overlays: UrlOverlay[] = [];
  const ignored: string[] = [];

  const renderer = query.get("renderer");
  if (renderer !== null) {
    if (renderer === "webgl" || renderer === "webgl2") {
      overlays.push({ id: SETTING_IDS.rendererBackend, value: choiceValue("webgl2") });
    } else if (renderer === "auto" || renderer === "webgpu") {
      overlays.push({ id: SETTING_IDS.rendererBackend, value: choiceValue(renderer) });
    } else {
      ignored.push(`renderer=${renderer}`);
    }
  }

  // ?light=daylight|golden-hour|overcast: captures pin the outdoor light (#128).
  const light = query.get("light");
  if (light !== null) {
    if ((LIGHT_PRESETS as readonly string[]).includes(light)) {
      overlays.push({ id: SETTING_IDS.lightPreset, value: choiceValue(light) });
    } else {
      ignored.push(`light=${light}`);
    }
  }

  // ?grass=off|on|low|medium|high: captures and benchmarks pin the meadow
  // without touching the session's choices. Grass Lab's former presets
  // (performance, baseline, quality) name the rungs too.
  const grass = query.get("grass");
  if (grass !== null) {
    const quality = (GRASS_QUALITIES as readonly string[]).includes(grass)
      ? grass
      : GRASS_PRESET_ALIASES[grass];
    if (grass === "off" || grass === "0") {
      overlays.push({ id: SETTING_IDS.grassEnabled, value: boolValue(false) });
    } else if (grass === "on" || grass === "1") {
      overlays.push({ id: SETTING_IDS.grassEnabled, value: boolValue(true) });
    } else if (quality !== undefined) {
      overlays.push({ id: SETTING_IDS.grassEnabled, value: boolValue(true) });
      overlays.push({ id: SETTING_IDS.grassQuality, value: choiceValue(quality) });
    } else {
      ignored.push(`grass=${grass}`);
    }
  }

  // The physics probe reports through the diagnostics overlay, so it forces it on.
  const diagnostics =
    query.get("physics") === "probe" ? "1" : (query.get("diagnostics") ?? undefined);
  if (diagnostics !== undefined) {
    const value = parseBoolSwitch(diagnostics);
    if (value === undefined) ignored.push(`diagnostics=${diagnostics}`);
    else overlays.push({ id: SETTING_IDS.diagnostics, value: boolValue(value) });
  }

  return { overlays, ignored };
}

/**
 * The defaults under the URL switches, used until the settings session has
 * loaded and if it cannot load at all, so the switches keep working.
 */
export function fallbackEffective(search: string): EffectiveSettings {
  const values: Record<string, SettingValue> = {};
  for (const definition of SETTING_DEFINITIONS) values[definition.id] = definition.default;
  for (const { id, value } of urlOverlays(search).overlays) values[id] = value;
  return toEffective(values);
}

/** Benchmark runs stay reproducible: no saved preference is loaded or written. */
export function isBenchmark(search: string): boolean {
  return parseBenchmarkRoute(new URLSearchParams(search).get("benchmark")) !== null;
}

/** `localStorage`, or `null` when it is missing or refuses writes. */
export function browserStorage(): StorageLike | null {
  try {
    const storage = window.localStorage;
    const probe = `${DEVICE_STORAGE_KEY}.probe`;
    storage.setItem(probe, "1");
    storage.removeItem(probe);
    return storage;
  } catch {
    return null;
  }
}

function errorText(reason: unknown): string {
  return reason instanceof Error ? reason.message : String(reason);
}

function toEffective(values: Record<string, SettingValue>): EffectiveSettings {
  const renderer = values[SETTING_IDS.rendererBackend];
  const diagnostics = values[SETTING_IDS.diagnostics];
  const quality = values[SETTING_IDS.grassQuality];
  const light = values[SETTING_IDS.lightPreset];
  const bool = (id: SettingId, fallback: boolean) => {
    const value = values[id];
    return value?.type === "bool" ? value.value : fallback;
  };
  const seedSpec = values[SETTING_IDS.seedSpec];
  return {
    rendererBackend:
      renderer?.type === "choice" &&
      (RENDERER_BACKENDS as readonly string[]).includes(renderer.value)
        ? (renderer.value as RendererPreference)
        : "auto",
    light:
      light?.type === "choice" && (LIGHT_PRESETS as readonly string[]).includes(light.value)
        ? (light.value as LightPreset)
        : "daylight",
    diagnostics: diagnostics?.type === "bool" ? diagnostics.value : false,
    grass: {
      enabled: bool(SETTING_IDS.grassEnabled, true),
      quality:
        quality?.type === "choice" && (GRASS_QUALITIES as readonly string[]).includes(quality.value)
          ? (quality.value as MeadowQuality)
          : "medium",
    },
    seedSpec: seedSpec?.type === "text" ? seedSpec.value : "",
  };
}

/**
 * Worldgen's settings adapter over one `BrowserSettingsSession`. React reads
 * it through `subscribe`/`getSnapshot`; frame state never passes through it.
 */
export class WorldgenSettings {
  readonly #session: BrowserSettingsSession;
  #storage: StorageLike | null;
  readonly #persistence: PersistenceMode;
  readonly #notices: string[];
  readonly #listeners = new Set<() => void>();
  #snapshot: SettingsSnapshot;

  private constructor(
    session: BrowserSettingsSession,
    storage: StorageLike | null,
    persistence: PersistenceMode,
    notices: string[],
  ) {
    this.#session = session;
    this.#storage = storage;
    this.#persistence = persistence;
    this.#notices = notices;
    this.#snapshot = this.#read();
  }

  static async create({ search, storage }: WorldgenSettingsOptions): Promise<WorldgenSettings> {
    const session = await createSettingsSession(SETTING_DEFINITIONS, SETTING_PRESENTATION);
    const notices: string[] = [];
    const benchmark = isBenchmark(search);
    const usable = benchmark ? null : storage;
    const persistence: PersistenceMode = benchmark ? "benchmark" : storage ? "local" : "memory";

    if (persistence === "memory") {
      notices.push("Browser storage is unavailable; settings last for this page load only.");
    }
    if (usable) loadDeviceScope(session, usable, notices);

    const { overlays, ignored } = urlOverlays(search);
    for (const { id, value } of overlays) session.setOverlay("command_line", id, value);
    for (const each of ignored) notices.push(`Ignored unknown URL switch ?${each}.`);

    return new WorldgenSettings(session, usable, persistence, notices);
  }

  subscribe = (listener: () => void): (() => void) => {
    this.#listeners.add(listener);
    return () => this.#listeners.delete(listener);
  };

  getSnapshot = (): SettingsSnapshot => this.#snapshot;

  /** Commit one value; returns the rejection message when the foundation refuses it. */
  set(id: SettingId, value: SettingValue): string | undefined {
    try {
      this.#session.set(id, value);
    } catch (reason) {
      return errorText(reason);
    }
    this.#commit();
    return undefined;
  }

  /** Stage one value until `applyStaged` (used for restart-mode settings). */
  stage(id: SettingId, value: SettingValue): string | undefined {
    try {
      this.#session.stageSet(id, value);
    } catch (reason) {
      return errorText(reason);
    }
    this.#changed();
    return undefined;
  }

  applyStaged(): SettingChange[] {
    const changes = this.#session.applyStaged();
    this.#commit();
    return changes;
  }

  cancelStaged(): void {
    this.#session.cancelStaged();
    this.#changed();
  }

  /** Remove the listed settings' saved and session overrides; URL overlays stay. */
  reset(ids: readonly SettingId[]): void {
    this.#session.resetMany(ids);
    this.#commit();
  }

  resetAll(): void {
    this.#session.resetAll();
    this.#commit();
  }

  dispose(): void {
    this.#listeners.clear();
    this.#session.dispose();
  }

  #commit(): void {
    this.#save();
    this.#changed();
  }

  #save(): void {
    if (!this.#storage) return;
    try {
      const snapshot = this.#session.exportScope("device");
      const overrides = (JSON.parse(snapshot) as { overrides?: Record<string, unknown> }).overrides;
      if (overrides && Object.keys(overrides).length > 0) {
        this.#storage.setItem(DEVICE_STORAGE_KEY, snapshot);
      } else {
        this.#storage.removeItem(DEVICE_STORAGE_KEY);
      }
    } catch (reason) {
      this.#storage = null;
      this.#notices.push(
        `Saving settings failed (${errorText(reason)}); changes last for this page load only.`,
      );
    }
  }

  #changed(): void {
    this.#snapshot = this.#read();
    for (const listener of this.#listeners) listener();
  }

  #read(): SettingsSnapshot {
    return {
      effective: toEffective(this.#session.effectiveValues()),
      states: new Map(this.#session.settingStates().map((state) => [state.id, state])),
      staged: this.#session.stagedChanges(),
      notices: [...this.#notices],
      persistence: this.#persistence,
    };
  }
}

function loadDeviceScope(
  session: BrowserSettingsSession,
  storage: StorageLike,
  notices: string[],
): void {
  let saved: string | null;
  try {
    saved = storage.getItem(DEVICE_STORAGE_KEY);
  } catch {
    notices.push("Saved settings could not be read; using defaults.");
    return;
  }
  if (saved === null) return;
  try {
    const report = session.importScopeReport("device", saved);
    for (const diagnostic of report.diagnostics) {
      if (diagnostic.type === "invalid_value" || diagnostic.type === "corrupt_value") {
        notices.push(`Saved ${diagnostic.id} was rejected (${diagnostic.reason}); using default.`);
      }
    }
  } catch (reason) {
    notices.push(`Saved settings were unreadable (${errorText(reason)}); using defaults.`);
    try {
      storage.removeItem(DEVICE_STORAGE_KEY);
    } catch {
      // Storage refusing removal leaves the unreadable snapshot ignored next time too.
    }
  }
}
