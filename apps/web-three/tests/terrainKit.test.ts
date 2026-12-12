import { describe, expect, test } from "bun:test";
import { layerShares, type LayeredSurface } from "@moritzbrantner/three-lighting";
import type { Texture } from "three";
import { groundTints } from "../src/render/terrainKit";

const MEANS = [
  [0.29, 0.25, 0.12],
  [0.3, 0.18, 0.06],
  [0.18, 0.13, 0.08],
  [0.23, 0.14, 0.08],
] as const;

/** The webgl2 lane's ground surface (`groundSurface`): litter by red, gravel by blue, rock by green. */
function surface(): LayeredSurface {
  const layer = { color: {} as Texture, metresPerTile: 1 };
  return {
    base: layer,
    overlays: [
      { layer, cover: { mask: "r" } },
      { layer, cover: { mask: "b" } },
      { layer, cover: { mask: "g" } },
    ],
    projection: "world",
  };
}

describe("textured ground (#127)", () => {
  test("the tints divide by render-engine's blend of the layers' means", () => {
    const masks = [
      [0, 0, 0, 0],
      [255, 0, 0, 0],
      [0, 255, 0, 0],
      [0, 0, 255, 0],
      [128, 64, 200, 0],
      [30, 220, 90, 0],
    ];
    const color = [0.3, 0.5, 0.2, 0.7];
    const colors = new Float32Array(masks.flatMap(() => color));
    const tinted = groundTints(colors, Uint8Array.from(masks.flat()), MEANS);
    masks.forEach((mask, vertex) => {
      const { shares } = layerShares(
        surface(),
        mask.map((m) => m / 255),
        [0, 1, 0],
      );
      for (let channel = 0; channel < 3; channel += 1) {
        const mean = shares.reduce((sum, share, layer) => sum + share * MEANS[layer]![channel]!, 0);
        expect(tinted[vertex * 4 + channel]).toBeCloseTo(color[channel]! / mean, 5);
      }
      // The wetness stays.
      expect(tinted[vertex * 4 + 3]).toBeCloseTo(0.7, 6);
    });
  });
});
