import type {
  PresentationEntry,
  SettingDefinition,
  SettingValue,
} from "@moritzbrantner/settings-browser";
import { MEADOW_QUALITIES, type MeadowQuality } from "../world/meadow";
import { LIGHT_PRESETS } from "../render/lightPresets";

/**
 * Worldgen-owned setting definitions. Validation, provenance, overlays and
 * persistence belong to the shared settings foundation; this module only
 * declares what Worldgen exposes and how it is labelled.
 */
export const SETTING_IDS = {
  rendererBackend: "graphics.renderer_backend",
  lightPreset: "graphics.light_preset",
  diagnostics: "developer.diagnostics_overlay",
  grassEnabled: "grass.enabled",
  grassQuality: "grass.quality",
  seedSpec: "world.seed_spec",
} as const;

export type SettingId = (typeof SETTING_IDS)[keyof typeof SETTING_IDS];

export const RENDERER_BACKENDS = ["auto", "webgpu", "webgl2"] as const;
export type RendererPreference = (typeof RENDERER_BACKENDS)[number];

export const DEVELOPER_SETTING_IDS: readonly SettingId[] = [SETTING_IDS.diagnostics];
export const GRASS_SETTING_IDS: readonly SettingId[] = [
  SETTING_IDS.grassEnabled,
  SETTING_IDS.grassQuality,
];

/**
 * The meadow's quality ladder (#125, `worldgen_meadow::Quality`): asset-tooling
 * #960's tiers, low (680M 720p/30), medium (GTX 1660 1080p/60) and high (RTX
 * 3060 Ti 1080p/60).
 */
export const GRASS_QUALITIES = MEADOW_QUALITIES;
/** Grass Lab's former presets, still accepted by `?grass=`. */
export const GRASS_PRESET_ALIASES: Record<string, MeadowQuality> = {
  performance: "low",
  baseline: "medium",
  quality: "high",
};
export const GRAPHICS_SETTING_IDS: readonly SettingId[] = [
  SETTING_IDS.rendererBackend,
  SETTING_IDS.lightPreset,
];
export { LIGHT_PRESETS };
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
  // The outdoor light (#128): session-only, applied at once; the page keeps its own clock.
  {
    id: SETTING_IDS.lightPreset,
    kind: { type: "choice", options: [...LIGHT_PRESETS] },
    default: { type: "choice", value: "daylight" },
    scope: "session",
    apply_mode: "immediate",
  },
  {
    id: SETTING_IDS.diagnostics,
    kind: { type: "bool" },
    default: { type: "bool", value: false },
    // Developer experiments are session-scoped: never saved.
    scope: "session",
    apply_mode: "immediate",
  },
  // Grass Lab (#78, #125): session-only. Both apply at once: the lanes keep
  // every shown chunk's patches and only change which they draw.
  {
    id: SETTING_IDS.grassEnabled,
    kind: { type: "bool" },
    default: { type: "bool", value: true },
    scope: "session",
    apply_mode: "immediate",
  },
  {
    id: SETTING_IDS.grassQuality,
    kind: { type: "choice", options: [...GRASS_QUALITIES] },
    default: { type: "choice", value: "medium" },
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
    id: SETTING_IDS.lightPreset,
    metadata: {
      label_key: "settings.light_preset.label",
      description_key: "settings.light_preset.description",
      category_key: CATEGORY_GRAPHICS,
      group_key: "settings.group.light",
      order: 1,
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
    id: SETTING_IDS.grassQuality,
    metadata: {
      label_key: "settings.grass_quality.label",
      description_key: "settings.grass_quality.description",
      category_key: CATEGORY_GRASS,
      group_key: "settings.group.grass_lab",
      order: 1,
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
  [CATEGORY_DEVELOPER]: "Developer",
  [CATEGORY_WORLD]: "World",
  "settings.group.world_generation": "World generation",
  "settings.seed_spec.label": "Seed spec",
  "settings.seed_spec.description":
    "What generates the world: the text seed, or a saved seed spec, which can give each region its own seeds. Make and edit specs in the seed workbench.",
  "settings.group.renderer": "Renderer",
  "settings.group.diagnostics": "Diagnostics",
  "settings.renderer_backend.label": "Renderer",
  "settings.renderer_backend.description":
    "How the browser draws the world. WebGPU shows the most detail; WebGL 2 works in more browsers. Automatic takes WebGPU where it starts. A change restarts the renderer and puts you back at the start.",
  "settings.renderer_backend.choice.auto": "Automatic (WebGPU, or WebGL 2 without it)",
  "settings.renderer_backend.choice.webgpu": "WebGPU only",
  "settings.renderer_backend.choice.webgl2": "WebGL 2",
  "settings.group.light": "Light",
  "settings.light_preset.label": "Outdoor light",
  "settings.light_preset.description": "The sun and the sky. Changes at once.",
  "settings.light_preset.choice.daylight": "Daylight: clear morning, high sun",
  "settings.light_preset.choice.golden-hour":
    "Golden hour: clear evening, low sun and long shadows",
  "settings.light_preset.choice.overcast": "Overcast: grey sky, no shadows from the sun",
  "settings.diagnostics.label": "Diagnostics overlay",
  "settings.diagnostics.description":
    "Shows frame time (ms), loaded terrain and renderer details over the world. Off again after a reload.",
  [CATEGORY_GRASS]: "Grass",
  "settings.group.grass_lab": "Meadow",
  "settings.grass_enabled.label": "Show grass and flowers",
  "settings.grass_enabled.description":
    "Turn it off for a faster picture. On again after a reload.",
  "settings.grass_quality.label": "Grass quality",
  "settings.grass_quality.description":
    "How dense the grass is and how far it reaches: 60 m on low, 90 m on medium, 120 m on high. Lower is faster.",
  "settings.grass_quality.choice.low": "Low: for integrated graphics",
  "settings.grass_quality.choice.medium": "Medium: for a mid-range card (GTX 1660 class)",
  "settings.grass_quality.choice.high": "High: for a fast card (RTX 3060 Ti class)",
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

export function definitionOf(id: string): SettingDefinition | undefined {
  return SETTING_DEFINITIONS.find((definition) => definition.id === id);
}

export function presentationOf(id: string) {
  return SETTING_PRESENTATION.find((entry) => entry.id === id)?.metadata;
}
