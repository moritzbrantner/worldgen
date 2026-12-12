/**
 * asset-tooling's greyhaven-terrain set (#127): scanned ground materials in KTX2 (colour, normal
 * and ARM per layer, transcoded to RGBA8 data with their mip chains) and the terrain descriptor's
 * tile size and mean colour of each. Both lanes blend four of them on the ground as render-engine
 * layers, as the native viewer does (`apps/wgpu-viewer/src/terrain_kit.rs`, `scene.rs`'s
 * `GroundLayers`). Fetch it with `apps/web-three/scripts/fetch-terrain-kit.sh`; without it the
 * ground keeps its vertex colours.
 */

import { fetchOk, transcode } from "./outpostKit";

/** The layers the ground blends, in blend order: grass, then litter, gravel and rock over it. */
export const TERRAIN_LAYERS = ["grass", "forest", "gravel", "rock"] as const;

export type TerrainTexture = {
  width: number;
  height: number;
  /** RGBA8 data, level 0 first. */
  levels: Uint8Array[];
};

export type TerrainLayer = {
  /** sRGB colour (height in alpha, unread). */
  color: TerrainTexture;
  /** Tangent-space normal map (+Y up), as data. */
  normal: TerrainTexture;
  /** Metres one repeat covers. */
  tileMetres: number;
  /** The mean of its ARM map's roughness. */
  roughness: number;
  /** Its colour's mean, linear RGB. */
  mean: [number, number, number];
};

/** The layers of {@link TERRAIN_LAYERS}, in its order. */
export type TerrainKit = { layers: TerrainLayer[] };

type Descriptor = {
  layers: { key: string; layer: string; tileMetres: number; meanColor: number[] }[];
};

export function terrainKitUrl(): URL {
  return new URL(`${import.meta.env.BASE_URL}kits/greyhaven-terrain/`, window.location.href);
}

/** The mean of channel `channel` of `texture`, from its smallest mip. */
function meanChannel(texture: TerrainTexture, channel: number): number {
  const level = texture.levels.at(-1);
  if (!level || level.length < 4) return 0.95;
  let sum = 0;
  for (let index = channel; index < level.length; index += 4) sum += level[index] ?? 0;
  return sum / (level.length / 4) / 255;
}

export async function loadTerrainKit(base: URL): Promise<TerrainKit> {
  const descriptor = (await (await fetchOk(new URL("descriptor.json", base))).json()) as Descriptor;
  const layers = await Promise.all(
    TERRAIN_LAYERS.map(async (name) => {
      const entry = descriptor.layers.find((layer) => layer.layer === name);
      if (!entry) throw new Error(`no ${name} layer`);
      const scene = new URL(`scenes/${entry.key}/default.gltf`, base);
      const gltf = (await (await fetchOk(scene)).json()) as {
        images?: { name?: string; uri?: string }[];
      };
      const image = async (suffix: string) => {
        const uri = gltf.images?.find((image) => image.name === `${name}-${suffix}`)?.uri;
        if (!uri) throw new Error(`${entry.key}: no ${suffix} image`);
        return transcode(await (await fetchOk(new URL(uri, scene))).arrayBuffer());
      };
      const [color, normal, arm] = await Promise.all([
        image("base"),
        image("normal"),
        image("arm"),
      ]);
      const [r = 0, g = 0, b = 0] = entry.meanColor;
      return {
        color,
        normal,
        tileMetres: entry.tileMetres,
        roughness: meanChannel(arm, 1),
        mean: [r, g, b],
      } satisfies TerrainLayer;
    }),
  );
  return { layers };
}

/**
 * `colors` (RGBA, 4 floats a vertex) as the layers' tints (`GroundLayers::tint`): each colour over
 * the mean colour the blend has at its vertex, so the textured ground keeps its colour on average
 * and meets the far terrain, which draws the colours alone. The overlays cover by their mask
 * channel alone (litter by red, gravel by blue, rock by green), so this is render-engine's
 * `LayeredSurface::shares` for them.
 */
export function groundTints(
  colors: Float32Array,
  mask: Uint8Array,
  means: readonly (readonly [number, number, number])[],
): Float32Array {
  const tinted = new Float32Array(colors);
  const [grass, forest, gravel, rock] = means;
  if (!grass || !forest || !gravel || !rock) return tinted;
  for (let vertex = 0; vertex * 4 < colors.length; vertex += 1) {
    const litter = (mask[vertex * 4] ?? 0) / 255;
    const stone = (mask[vertex * 4 + 1] ?? 0) / 255;
    const bank = (mask[vertex * 4 + 2] ?? 0) / 255;
    // Laid on in order: litter, then gravel, then rock, each covering its share of what is below.
    const shares = [
      (1 - litter) * (1 - bank) * (1 - stone),
      litter * (1 - bank) * (1 - stone),
      bank * (1 - stone),
      stone,
    ];
    for (let channel = 0; channel < 3; channel += 1) {
      const mean =
        (shares[0] ?? 0) * (grass[channel] ?? 0) +
        (shares[1] ?? 0) * (forest[channel] ?? 0) +
        (shares[2] ?? 0) * (gravel[channel] ?? 0) +
        (shares[3] ?? 0) * (rock[channel] ?? 0);
      tinted[vertex * 4 + channel] = (colors[vertex * 4 + channel] ?? 0) / Math.max(mean, 0.01);
    }
  }
  return tinted;
}
