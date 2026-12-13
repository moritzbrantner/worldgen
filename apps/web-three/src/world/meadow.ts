/**
 * Grass Lab's meadow (#78, #125) on the page: the qualities the settings offer. Placement is
 * `worldgen-meadow`'s (Rust, in the generation worker, `ChunkSnapshot.meadow`), and the composition
 * (`worldgen_scene::meadow` through `apps/web-render`) draws it on both lanes.
 */

export const MEADOW_QUALITIES = ["low", "medium", "high"] as const;
export type MeadowQuality = (typeof MEADOW_QUALITIES)[number];
