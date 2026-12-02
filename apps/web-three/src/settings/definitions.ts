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
  computeGroundCover: "developer.compute_ground_cover",
  seedSpec: "world.seed_spec",
} as const;

export type SettingId = (typeof SETTING_IDS)[keyof typeof SETTING_IDS];

export const RENDERER_BACKENDS = ["auto", "webgl2"] as const;
export type RendererPreference = (typeof RENDERER_BACKENDS)[number];

/** Capability fact the compute ground-cover experiment needs. */
export const WEBGPU_COMPUTE_CAPABILITY = "renderer.webgpu_compute";

export const DEVELOPER_SETTING_IDS: readonly SettingId[] = [
  SETTING_IDS.diagnostics,
  SETTING_IDS.computeGroundCover,
];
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
  {
    id: SETTING_IDS.computeGroundCover,
    kind: { type: "bool" },
    default: { type: "bool", value: true },
    scope: "session",
    apply_mode: "immediate",
    availability: {
      condition: { op: "capability", id: WEBGPU_COMPUTE_CAPABILITY, expected: true },
      when_unavailable: "disable",
    },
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
    id: SETTING_IDS.computeGroundCover,
    metadata: {
      label_key: "settings.compute_ground_cover.label",
      description_key: "settings.compute_ground_cover.description",
      category_key: CATEGORY_DEVELOPER,
      group_key: "settings.group.experimental_rendering",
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
  [CATEGORY_DEVELOPER]: "Developer / Experiments",
  [CATEGORY_WORLD]: "World",
  "settings.group.world_generation": "World generation",
  "settings.seed_spec.label": "Seed spec",
  "settings.seed_spec.description":
    "The saved hierarchical seed spec that generates the world, or the text seed. Specs are edited in the seed workbench.",
  "settings.group.renderer": "Renderer",
  "settings.group.diagnostics": "Diagnostics",
  "settings.group.experimental_rendering": "Experimental rendering",
  "settings.renderer_backend.label": "Renderer backend",
  "settings.renderer_backend.description":
    "Automatic prefers WebGPU and falls back to WebGL 2. Applying a change restarts the renderer.",
  "settings.renderer_backend.choice.auto": "Automatic (WebGPU, WebGL 2 fallback)",
  "settings.renderer_backend.choice.webgl2": "WebGL 2",
  "settings.diagnostics.label": "Diagnostics overlay",
  "settings.diagnostics.description":
    "Frame time, streaming counts and renderer details. This session only.",
  "settings.compute_ground_cover.label": "Compute ground cover",
  "settings.compute_ground_cover.description":
    "Derive ground-cover offsets with a WebGPU compute job. This session only.",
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
