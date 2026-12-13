/**
 * The forests (#155, `docs/forests.md`) as the page still sees them: the composition
 * (`crates/worldgen-scene`'s forest layer through `apps/web-render`) draws the Greyhaven kits'
 * plants on both lanes; the page tints the ground under their crowns with leaf litter
 * (`GroundTint`) and serves the kits.
 */

/** Leaf litter under the crowns (`worldgen_forest::litter`): linear RGB and its strength. */
export const LITTER = { color: [0.075, 0.05, 0.028], strength: 0.88 } as const;

/**
 * Tints `colors` (`stride` floats a vertex, RGB first) towards the litter by each vertex's `canopy`
 * (0–255), as `worldgen_forest::litter` does.
 */
export function tintLitter(colors: Float32Array, canopy: Uint8Array, stride = 4): void {
  const vertices = Math.min(canopy.length, Math.floor(colors.length / stride));
  for (let vertex = 0; vertex < vertices; vertex += 1) {
    const c = canopy[vertex] ?? 0;
    if (c === 0) continue;
    const t = (c / 255) * LITTER.strength;
    const at = vertex * stride;
    for (let i = 0; i < 3; i += 1) {
      const value = colors[at + i] ?? 0;
      colors[at + i] = value + ((LITTER.color[i] ?? 0) - value) * t;
    }
  }
}

/** `?forest=off` draws the trees and shrubs as the primitives, as the native viewer's `--no-forest`. */
export function forestEnabled(search: string): boolean {
  return new URLSearchParams(search).get("forest") !== "off";
}

/**
 * Where the page serves asset-tooling's kits, one directory per release under its base path
 * (`scripts/fetch-*.sh`); the composition fetches from here (`RenderLane.readKits`).
 */
export function kitsUrl(): URL {
  return new URL(`${import.meta.env.BASE_URL}kits/`, window.location.href);
}
