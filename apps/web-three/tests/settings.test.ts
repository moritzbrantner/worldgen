import { describe, expect, test } from "bun:test";
import {
  GRASS_PRESETS,
  SETTING_IDS,
  boolValue,
  choiceValue,
  numberValue,
  textValue,
} from "../src/settings/definitions";
import {
  DEVICE_STORAGE_KEY,
  fallbackEffective,
  urlOverlays,
  WorldgenSettings,
  type StorageLike,
} from "../src/settings/worldgenSettings";

class MemoryStorage implements StorageLike {
  readonly items = new Map<string, string>();
  getItem(key: string): string | null {
    return this.items.get(key) ?? null;
  }
  setItem(key: string, value: string): void {
    this.items.set(key, value);
  }
  removeItem(key: string): void {
    this.items.delete(key);
  }
}

class FullStorage extends MemoryStorage {
  override setItem(): void {
    throw new Error("QuotaExceededError");
  }
}

const DEFAULT_GRASS = {
  enabled: true,
  density: 24,
  heightCm: 45,
  coverage: 45,
  transition: 10,
  wind: 3,
  diagnostic: false,
};
const GRASS_OFF = { ...DEFAULT_GRASS, enabled: false };

async function open(search = "", storage: StorageLike | null = new MemoryStorage()) {
  return WorldgenSettings.create({ search, storage });
}

async function chooseWebGl(settings: WorldgenSettings) {
  expect(settings.stage(SETTING_IDS.rendererBackend, choiceValue("webgl2"))).toBeUndefined();
  settings.applyStaged();
}

describe("worldgen settings", () => {
  test("defaults keep automatic renderer, the baseline meadow and diagnostics off", async () => {
    const settings = await open();
    expect(settings.getSnapshot().effective).toEqual({
      rendererBackend: "auto",
      diagnostics: false,
      grass: DEFAULT_GRASS,
      seedSpec: "",
    });
    expect(settings.getSnapshot().persistence).toBe("local");
  });

  test("toggles change the effective values the app maps to renderer behavior", async () => {
    const settings = await open();
    let notified = 0;
    settings.subscribe(() => (notified += 1));
    settings.set(SETTING_IDS.diagnostics, boolValue(true));
    settings.set(SETTING_IDS.grassEnabled, boolValue(false));
    expect(settings.getSnapshot().effective).toMatchObject({
      diagnostics: true,
      grass: GRASS_OFF,
      seedSpec: "",
    });
    expect(notified).toBe(2);
  });

  test("the renderer preference waits for an explicit apply", async () => {
    const settings = await open();
    settings.stage(SETTING_IDS.rendererBackend, choiceValue("webgl2"));
    expect(settings.getSnapshot().effective.rendererBackend).toBe("auto");
    expect(settings.getSnapshot().staged.map((change) => change.apply_mode)).toEqual(["restart"]);
    settings.cancelStaged();
    expect(settings.getSnapshot().staged).toEqual([]);
    await chooseWebGl(settings);
    expect(settings.getSnapshot().effective.rendererBackend).toBe("webgl2");
  });

  test("invalid and non-finite values are rejected and change nothing", async () => {
    const settings = await open();
    expect(settings.set(SETTING_IDS.rendererBackend, choiceValue("vulkan"))).toContain("vulkan");
    expect(
      settings.set(SETTING_IDS.diagnostics, { type: "number", value: Number.NaN }),
    ).toBeString();
    expect(settings.getSnapshot().effective).toEqual(fallbackEffective(""));
  });

  test("URL switches outrank saved values and keep the saved choice underneath", async () => {
    const storage = new MemoryStorage();
    await chooseWebGl(await open("", storage));

    const overridden = await open("?renderer=auto&grass=off&diagnostics=1", storage);
    const snapshot = overridden.getSnapshot();
    expect(snapshot.effective).toEqual({
      rendererBackend: "auto",
      diagnostics: true,
      grass: GRASS_OFF,
      seedSpec: "",
    });
    const renderer = snapshot.states.get(SETTING_IDS.rendererBackend);
    expect(renderer?.provenance.type).toBe("command_line_override");
    expect(renderer?.durable_value).toEqual(choiceValue("webgl2"));

    // A menu change under a URL switch is kept but does not win.
    overridden.set(SETTING_IDS.diagnostics, boolValue(false));
    expect(overridden.getSnapshot().effective.diagnostics).toBe(true);
  });

  test("the original query switches still apply", async () => {
    expect(fallbackEffective("?renderer=webgl")).toMatchObject({ rendererBackend: "webgl2" });
    expect(fallbackEffective("?grass=off")).toMatchObject({ grass: GRASS_OFF });
    expect(fallbackEffective("?physics=probe")).toMatchObject({ diagnostics: true });
    expect(urlOverlays("?renderer=vulkan&grass=maybe").ignored).toEqual([
      "renderer=vulkan",
      "grass=maybe",
    ]);
    const settings = await open("?renderer=webgl&grass=off&diagnostics=1");
    expect(settings.getSnapshot().effective).toEqual({
      rendererBackend: "webgl2",
      diagnostics: true,
      grass: GRASS_OFF,
      seedSpec: "",
    });
  });

  test("only the device preference persists; developer experiments are session-scoped", async () => {
    const storage = new MemoryStorage();
    const first = await open("", storage);
    await chooseWebGl(first);
    first.set(SETTING_IDS.diagnostics, boolValue(true));
    first.set(SETTING_IDS.grassEnabled, boolValue(false));
    const saved = JSON.parse(storage.getItem(DEVICE_STORAGE_KEY) ?? "{}");
    expect(Object.keys(saved.overrides)).toEqual([SETTING_IDS.rendererBackend]);

    const reloaded = await open("", storage);
    expect(reloaded.getSnapshot().effective).toEqual({
      rendererBackend: "webgl2",
      diagnostics: false,
      grass: DEFAULT_GRASS,
      seedSpec: "",
    });
  });

  test("section and global reset remove overrides and the saved snapshot", async () => {
    const storage = new MemoryStorage();
    const settings = await open("?grass=off", storage);
    await chooseWebGl(settings);
    settings.set(SETTING_IDS.diagnostics, boolValue(true));

    settings.reset([SETTING_IDS.diagnostics, SETTING_IDS.grassEnabled]);
    expect(settings.getSnapshot().effective).toMatchObject({
      rendererBackend: "webgl2",
      diagnostics: false,
      // URL switches survive resets.
      grass: GRASS_OFF,
      seedSpec: "",
    });

    settings.resetAll();
    expect(settings.getSnapshot().effective.rendererBackend).toBe("auto");
    expect(storage.getItem(DEVICE_STORAGE_KEY)).toBeNull();
  });

  test("a corrupted snapshot falls back to defaults with a notice", async () => {
    const storage = new MemoryStorage();
    storage.setItem(DEVICE_STORAGE_KEY, "{not json");
    const settings = await open("", storage);
    expect(settings.getSnapshot().effective.rendererBackend).toBe("auto");
    expect(settings.getSnapshot().notices.join(" ")).toContain("unreadable");
    expect(storage.getItem(DEVICE_STORAGE_KEY)).toBeNull();
  });

  test("an invalid saved value is rejected while the rest loads", async () => {
    const storage = new MemoryStorage();
    storage.setItem(
      DEVICE_STORAGE_KEY,
      JSON.stringify({
        schema_version: 2,
        scope: "device",
        overrides: { [SETTING_IDS.rendererBackend]: { type: "choice", value: "vulkan" } },
      }),
    );
    const settings = await open("", storage);
    expect(settings.getSnapshot().effective.rendererBackend).toBe("auto");
    expect(settings.getSnapshot().notices.join(" ")).toContain(SETTING_IDS.rendererBackend);
  });

  test("missing or failing storage keeps settings in memory", async () => {
    const memory = await open("", null);
    expect(memory.getSnapshot().persistence).toBe("memory");
    await chooseWebGl(memory);
    expect(memory.getSnapshot().effective.rendererBackend).toBe("webgl2");

    const full = await open("", new FullStorage());
    await chooseWebGl(full);
    expect(full.getSnapshot().effective.rendererBackend).toBe("webgl2");
    expect(full.getSnapshot().notices.join(" ")).toContain("Saving settings failed");
  });

  test("benchmark mode neither loads nor saves preferences", async () => {
    const storage = new MemoryStorage();
    await chooseWebGl(await open("", storage));
    const saved = storage.getItem(DEVICE_STORAGE_KEY);

    const benchmark = await open("?benchmark=1", storage);
    expect(benchmark.getSnapshot().persistence).toBe("benchmark");
    expect(benchmark.getSnapshot().effective.rendererBackend).toBe("auto");
    benchmark.resetAll();
    expect(storage.getItem(DEVICE_STORAGE_KEY)).toBe(saved);
  });

  test("Grass Lab: density waits for Apply; live values apply at once", async () => {
    const settings = await open();
    settings.set(SETTING_IDS.grassWind, numberValue(8));
    expect(settings.getSnapshot().effective.grass.wind).toBe(8);
    settings.stage(SETTING_IDS.grassDensity, numberValue(40));
    expect(settings.getSnapshot().effective.grass.density).toBe(24);
    expect(settings.getSnapshot().staged.map((change) => change.apply_mode)).toEqual(["apply"]);
    settings.applyStaged();
    expect(settings.getSnapshot().effective.grass.density).toBe(40);
    // Bounded: out-of-range values are refused.
    expect(settings.set(SETTING_IDS.grassCoverage, numberValue(500))).toBeString();
    expect(settings.getSnapshot().effective.grass.coverage).toBe(45);
  });

  test("Grass Lab presets apply atomically and stay in the session", async () => {
    const storage = new MemoryStorage();
    const settings = await open("", storage);
    expect(settings.applyGrassPreset("quality")).toBeUndefined();
    const quality = GRASS_PRESETS.quality;
    expect(settings.getSnapshot().effective.grass).toEqual({
      ...DEFAULT_GRASS,
      density: quality.density,
      heightCm: quality.heightCm,
      coverage: quality.coverage,
      transition: quality.transition,
      wind: quality.wind,
    });
    expect(settings.getSnapshot().states.get(SETTING_IDS.grassDensity)?.provenance.type).toBe(
      "preset",
    );
    expect(storage.getItem(DEVICE_STORAGE_KEY)).toBeNull();
    expect((await open("", storage)).getSnapshot().effective.grass).toEqual(DEFAULT_GRASS);
  });

  test("?grass= pins a preset, the diagnostic view or the meadow off", () => {
    expect(fallbackEffective("?grass=performance").grass).toMatchObject({
      density: GRASS_PRESETS.performance.density,
      coverage: GRASS_PRESETS.performance.coverage,
    });
    expect(fallbackEffective("?grass=diagnostic").grass.diagnostic).toBe(true);
    expect(fallbackEffective("?grass=0").grass.enabled).toBe(false);
    expect(fallbackEffective("?grass=on").grass).toEqual(DEFAULT_GRASS);
  });
});

describe("seed spec reference", () => {
  test("the setting holds only the active spec id and persists on the device", async () => {
    const storage = new MemoryStorage();
    const settings = await open("", storage);
    expect(settings.set(SETTING_IDS.seedSpec, textValue("green-hills"))).toBeUndefined();
    expect(settings.getSnapshot().effective.seedSpec).toBe("green-hills");
    const saved = JSON.parse(storage.getItem(DEVICE_STORAGE_KEY) ?? "{}");
    expect(saved.overrides[SETTING_IDS.seedSpec]).toEqual({ type: "text", value: "green-hills" });

    const reloaded = await open("", storage);
    expect(reloaded.getSnapshot().effective.seedSpec).toBe("green-hills");
    reloaded.set(SETTING_IDS.seedSpec, textValue(""));
    expect(reloaded.getSnapshot().effective.seedSpec).toBe("");
    expect(settings.set(SETTING_IDS.seedSpec, textValue("x".repeat(65)))).toBeString();
  });
});
