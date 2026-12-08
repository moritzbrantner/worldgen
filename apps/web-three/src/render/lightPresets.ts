/** The outdoor light presets (#128, `worldgen_light::Preset`). */
export const LIGHT_PRESETS = ["daylight", "golden-hour", "overcast"] as const;
export type LightPreset = (typeof LIGHT_PRESETS)[number];
