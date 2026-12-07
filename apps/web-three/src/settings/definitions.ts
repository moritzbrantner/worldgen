import type {
  PresentationEntry,
  SettingDefinition,
  SettingValue,
} from "@moritzbrantner/settings-browser";

/**
 * Worldgen-owned setting definitions. Validation, provenance, overlays and
 * persistence belong to the shared settings foundation; this module only
 * declares what Worldgen exposes and how it is labelled.
 */
export const SETTING_IDS = {
  rendererBackend: "graphics.renderer_backend",
  diagnostics: "developer.diagnostics_overlay",
  grassEnabled: "grass.enabled",
  grassDensity: "grass.density",
  grassHeight: "grass.height_cm",
  grassCoverage: "grass.coverage_m",
  grassTransition: "grass.transition_m",
  grassWind: "grass.wind",
  grassDiagnostic: "grass.diagnostic",
  seedSpec: "world.seed_spec",
} as const;

export type SettingId = (typeof SETTING_IDS)[keyof typeof SETTING_IDS];

export const RENDERER_BACKENDS = ["auto", "webgpu", "webgl2"] as const;
export type RendererPreference = (typeof RENDERER_BACKENDS)[number];

export const DEVELOPER_SETTING_IDS: readonly SettingId[] = [SETTING_IDS.diagnostics];
export const GRASS_SETTING_IDS: readonly SettingId[] = [
  SETTING_IDS.grassEnabled,
  SETTING_IDS.grassDensity,
  SETTING_IDS.grassHeight,
  SETTING_IDS.grassCoverage,
  SETTING_IDS.grassTransition,
  SETTING_IDS.grassWind,
  SETTING_IDS.grassDiagnostic,
];

/** Grass Lab presets (#78): conservative bounded values, applied atomically. */
export const GRASS_PRESETS = {
  performance: { density: 12, heightCm: 40, coverage: 30, transition: 8, wind: 3 },
  baseline: { density: 24, heightCm: 45, coverage: 45, transition: 10, wind: 3 },
  quality: { density: 48, heightCm: 50, coverage: 70, transition: 14, wind: 3 },
} as const;
export type GrassPreset = keyof typeof GRASS_PRESETS;
export const GRASS_PRESET_NAMES = Object.keys(GRASS_PRESETS) as GrassPreset[];

export function grassPresetValues(preset: GrassPreset): Record<string, SettingValue> {
  const values = GRASS_PRESETS[preset];
  return {
    [SETTING_IDS.grassDensity]: { type: "number", value: values.density },
    [SETTING_IDS.grassHeight]: { type: "integer", value: values.heightCm },
    [SETTING_IDS.grassCoverage]: { type: "number", value: values.coverage },
    [SETTING_IDS.grassTransition]: { type: "number", value: values.transition },
    [SETTING_IDS.grassWind]: { type: "number", value: values.wind },
  };
}
export const GRAPHICS_SETTING_IDS: readonly SettingId[] = [SETTING_IDS.rendererBackend];
export const WORLD_SETTING_IDS: readonly SettingId[] = [SETTING_IDS.seedSpec];

/** Length limit of a saved seed spec id (`src/seeds/seedSpecs.ts`). */
export const SEED_SPEC_ID_MAX_CHARS = 64;

export const SETTING_DEFINITIONS: readonly SettingDefinition[] = [
  {
    id: SETTING_IDS.rendererBackend,
    kind: { type: "choice", options: [...RENDERER_BACKENDS] },
    default: { type: "choice", value: "auto" },
    // A durable device preference: it survives reloads on this browser.
    scope: "device",
    // The renderer is created once per canvas, so a change restarts it.
    apply_mode: "restart",
  },
  {
    id: SETTING_IDS.diagnostics,
    kind: { type: "bool" },
    default: { type: "bool", value: false },
    // Developer experiments are session-scoped: never saved.
    scope: "session",
    apply_mode: "immediate",
  },
  // Grass Lab (#78): session-only experiments. The density rebuilds every
  // chunk's blades, so it is staged until Apply; the rest are live uniforms
  // or incremental builds.
  {
    id: SETTING_IDS.grassEnabled,
    kind: { type: "bool" },
    default: { type: "bool", value: true },
    scope: "session",
    apply_mode: "immediate",
  },
  {
    id: SETTING_IDS.grassDensity,
    kind: { type: "number", min: 2, max: 64 },
    default: { type: "number", value: GRASS_PRESETS.baseline.density },
    scope: "session",
    apply_mode: "apply",
  },
  {
    id: SETTING_IDS.grassHeight,
    kind: { type: "integer", min: 10, max: 120 },
    default: { type: "integer", value: GRASS_PRESETS.baseline.heightCm },
    scope: "session",
    apply_mode: "immediate",
  },
  {
    id: SETTING_IDS.grassCoverage,
    kind: { type: "number", min: 12, max: 90 },
    default: { type: "number", value: GRASS_PRESETS.baseline.coverage },
    scope: "session",
    apply_mode: "immediate",
  },
  {
    id: SETTING_IDS.grassTransition,
    kind: { type: "number", min: 2, max: 30 },
    default: { type: "number", value: GRASS_PRESETS.baseline.transition },
    scope: "session",
    apply_mode: "immediate",
  },
  {
    id: SETTING_IDS.grassWind,
    kind: { type: "number", min: 0, max: 15 },
    default: { type: "number", value: GRASS_PRESETS.baseline.wind },
    scope: "session",
    apply_mode: "immediate",
  },
  {
    id: SETTING_IDS.grassDiagnostic,
    kind: { type: "bool" },
    default: { type: "bool", value: false },
    scope: "session",
    apply_mode: "immediate",
  },
  {
    // Which saved seed spec generates the world; empty generates from the text
    // seed. Only a reference: the specs themselves live in the seed spec store.
    id: SETTING_IDS.seedSpec,
    kind: { type: "text", min_chars: 0, max_chars: SEED_SPEC_ID_MAX_CHARS },
    default: { type: "text", value: "" },
    scope: "device",
    apply_mode: "immediate",
  },
];

export const CATEGORY_GRAPHICS = "settings.category.graphics";
export const CATEGORY_DEVELOPER = "settings.category.developer";
export const CATEGORY_WORLD = "settings.category.world";
export const CATEGORY_GRASS = "settings.category.grass_lab";

export const SETTING_PRESENTATION: readonly PresentationEntry[] = [
  {
    id: SETTING_IDS.rendererBackend,
    metadata: {
      label_key: "settings.renderer_backend.label",
      description_key: "settings.renderer_backend.description",
      category_key: CATEGORY_GRAPHICS,
      group_key: "settings.group.renderer",
      order: 0,
      discoverability: "primary",
    },
  },
  {
    id: SETTING_IDS.diagnostics,
    metadata: {
      label_key: "settings.diagnostics.label",
      description_key: "settings.diagnostics.description",
      category_key: CATEGORY_DEVELOPER,
      group_key: "settings.group.diagnostics",
      order: 0,
      discoverability: "advanced",
    },
  },
  {
    id: SETTING_IDS.grassEnabled,
    metadata: {
      label_key: "settings.grass_enabled.label",
      description_key: "settings.grass_enabled.description",
      category_key: CATEGORY_GRASS,
      group_key: "settings.group.grass_lab",
      order: 0,
      discoverability: "advanced",
    },
  },
  {
    id: SETTING_IDS.grassDensity,
    metadata: {
      label_key: "settings.grass_density.label",
      description_key: "settings.grass_density.description",
      category_key: CATEGORY_GRASS,
      group_key: "settings.group.grass_lab",
      order: 1,
      discoverability: "advanced",
    },
  },
  {
    id: SETTING_IDS.grassHeight,
    metadata: {
      label_key: "settings.grass_height.label",
      description_key: "settings.grass_height.description",
      category_key: CATEGORY_GRASS,
      group_key: "settings.group.grass_lab",
      order: 2,
      discoverability: "advanced",
    },
  },
  {
    id: SETTING_IDS.grassCoverage,
    metadata: {
      label_key: "settings.grass_coverage.label",
      description_key: "settings.grass_coverage.description",
      category_key: CATEGORY_GRASS,
      group_key: "settings.group.grass_lab",
      order: 3,
      discoverability: "advanced",
    },
  },
  {
    id: SETTING_IDS.grassTransition,
    metadata: {
      label_key: "settings.grass_transition.label",
      description_key: "settings.grass_transition.description",
      category_key: CATEGORY_GRASS,
      group_key: "settings.group.grass_lab",
      order: 4,
      discoverability: "advanced",
    },
  },
  {
    id: SETTING_IDS.grassWind,
    metadata: {
      label_key: "settings.grass_wind.label",
      description_key: "settings.grass_wind.description",
      category_key: CATEGORY_GRASS,
      group_key: "settings.group.grass_lab",
      order: 5,
      discoverability: "advanced",
    },
  },
  {
    id: SETTING_IDS.grassDiagnostic,
    metadata: {
      label_key: "settings.grass_diagnostic.label",
      description_key: "settings.grass_diagnostic.description",
      category_key: CATEGORY_GRASS,
      group_key: "settings.group.grass_lab",
      order: 6,
      discoverability: "advanced",
    },
  },
  {
    id: SETTING_IDS.seedSpec,
    metadata: {
      label_key: "settings.seed_spec.label",
      description_key: "settings.seed_spec.description",
      category_key: CATEGORY_WORLD,
      group_key: "settings.group.world_generation",
      order: 0,
      discoverability: "primary",
    },
  },
];

const STRINGS: Record<string, string> = {
  [CATEGORY_GRAPHICS]: "Graphics",
  [CATEGORY_DEVELOPER]: "Developer / Experiments",
  [CATEGORY_WORLD]: "World",
  "settings.group.world_generation": "World generation",
  "settings.seed_spec.label": "Seed spec",
  "settings.seed_spec.description":
    "The saved hierarchical seed spec that generates the world, or the text seed. Specs are edited in the seed workbench.",
  "settings.group.renderer": "Renderer",
  "settings.group.diagnostics": "Diagnostics",
  "settings.renderer_backend.label": "Renderer backend",
  "settings.renderer_backend.description":
    "render-engine draws the world on WebGPU, or its three-lighting port on WebGL 2. Automatic prefers WebGPU and falls back to WebGL 2. Applying a change restarts the renderer.",
  "settings.renderer_backend.choice.auto": "Automatic (WebGPU, WebGL 2 fallback)",
  "settings.renderer_backend.choice.webgpu": "WebGPU only",
  "settings.renderer_backend.choice.webgl2": "WebGL 2",
  "settings.diagnostics.label": "Diagnostics overlay",
  "settings.diagnostics.description":
    "Frame time, streaming counts and renderer details. This session only.",
  [CATEGORY_GRASS]: "Grass Lab",
  "settings.group.grass_lab": "Meadow",
  "settings.grass_enabled.label": "Grass",
  "settings.grass_enabled.description":
    "A terrain-following meadow expanded from the streamed chunks. This session only.",
  "settings.grass_density.label": "Blade density (blades/m²)",
  "settings.grass_density.description":
    "Blades per square metre in the near field, in tufts of four. Applying rebuilds every chunk's blades.",
  "settings.grass_height.label": "Blade height (cm)",
  "settings.grass_height.description": "Average blade height; each blade varies ±30 %.",
  "settings.grass_coverage.label": "Coverage distance (m)",
  "settings.grass_coverage.description":
    "Distance from the player where the far field ends. Near and mid fields end at 35 % and 70 % of it.",
  "settings.grass_transition.label": "LOD transition width (m)",
  "settings.grass_transition.description":
    "Width of each near → mid → far → none transition, over which blades dissolve one by one.",
  "settings.grass_wind.label": "Wind (m/s)",
  "settings.grass_wind.description": "Wind speed bending the blades; 0 is still air.",
  "settings.grass_diagnostic.label": "Diagnostic view",
  "settings.grass_diagnostic.description":
    "Freezes the wind and colours blades by field (near green, mid yellow, far red) for repeatable captures.",
};

export function localize(key: string): string {
  return STRINGS[key] ?? key;
}

export function boolValue(value: boolean): SettingValue {
  return { type: "bool", value };
}

export function choiceValue(value: string): SettingValue {
  return { type: "choice", value };
}

export function textValue(value: string): SettingValue {
  return { type: "text", value };
}

export function numberValue(value: number): SettingValue {
  return { type: "number", value };
}
