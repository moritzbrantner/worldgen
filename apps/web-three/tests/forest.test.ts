import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { forestEnabled, LITTER, tintLitter } from "../src/render/forest";

/** `worldgen-forest`'s values, which its own test keeps in step with the Rust (#155). */
const fixture = JSON.parse(
  readFileSync(
    new URL("../../../crates/worldgen-forest/fixtures/forest.json", import.meta.url),
    "utf8",
  ),
) as {
  litter: { color: number[]; strength: number; samples: { canopy: number; tinted: number[] }[] };
};

describe("the forests in the page (#155)", () => {
  test("lays the crate's leaf litter", () => {
    LITTER.color.forEach((c, i) => expect(c).toBeCloseTo(fixture.litter.color[i] ?? NaN, 6));
    expect(LITTER.strength).toBeCloseTo(fixture.litter.strength, 6);
    for (const { canopy, tinted } of fixture.litter.samples) {
      const colors = new Float32Array([0.3, 0.4, 0.2, 1]);
      tintLitter(colors, new Uint8Array([canopy]));
      tinted.forEach((c, i) => expect(colors[i] ?? NaN).toBeCloseTo(c, 5));
      expect(colors[3]).toBe(1);
    }
  });

  test("?forest=off draws no trees or shrubs", () => {
    expect(forestEnabled("?forest=off")).toBe(false);
    expect(forestEnabled("?grassSource=kit")).toBe(true);
  });
});
