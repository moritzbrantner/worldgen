import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import {
  BUSH_SWITCH,
  FADE_BAND,
  FADE_STEPS,
  FOLIAGE,
  FOREST_ENTRIES,
  forestEnabled,
  levelDraws,
  levelsAt,
  LITTER,
  tintLitter,
  lodScale,
  modelKey,
  PLANT_FLOATS,
  TREE_SWITCH,
  unpackPlants,
} from "../src/render/forest";

/** `worldgen-forest`'s values, which its own test keeps in step with the Rust (#155). */
const fixture = JSON.parse(
  readFileSync(
    new URL("../../../crates/worldgen-forest/fixtures/forest.json", import.meta.url),
    "utf8",
  ),
) as {
  entries: { kit: string; key: string; individuals: number }[];
  plantFloats: number;
  fade: { band: number; steps: number };
  switch: { tree: number[]; bush: number[] };
  lodScale: [string, number][];
  foliage: {
    swayPerMetre: number;
    branch: number;
    flutter: number;
    barkDetailRepeats: number;
    barkDetailStrength: number;
    barkDetailFade: number[];
    barkMoss: number[];
  };
  switchAt: number[];
  litter: { color: number[]; strength: number; samples: { canopy: number; tinted: number[] }[] };
  levels: {
    levels: number;
    distance: number;
    state: [number, number];
    draws: [number, number][];
  }[];
};

describe("the forests' mirror of worldgen-forest (#155)", () => {
  test("names the crate's kit entries, plant layout and switch distances", () => {
    expect(FOREST_ENTRIES.map((e) => ({ ...e }))).toEqual(fixture.entries);
    expect(PLANT_FLOATS).toBe(fixture.plantFloats);
    expect(FADE_BAND).toBeCloseTo(fixture.fade.band, 6);
    expect(FADE_STEPS).toBe(fixture.fade.steps);
    expect([...TREE_SWITCH]).toEqual(fixture.switch.tree);
    expect([...BUSH_SWITCH]).toEqual(fixture.switch.bush);
    for (const [profile, scale] of fixture.lodScale)
      expect(lodScale(profile)).toBeCloseTo(scale, 6);
  });

  test("switches levels and cross-fades them as the crate does", () => {
    for (const { levels, distance, state, draws } of fixture.levels) {
      const actual = levelsAt(fixture.switchAt, levels, distance);
      expect([actual.level, actual.step]).toEqual(state);
      const fades = levelDraws(actual);
      expect(fades.length).toBe(draws.length);
      fades.forEach(([level, fade], i) => {
        expect(level).toBe(draws[i]?.[0] ?? NaN);
        expect(fade).toBeCloseTo(draws[i]?.[1] ?? NaN, 5);
      });
    }
  });

  test("draws the foliage with the crate's values", () => {
    const f = fixture.foliage;
    expect(FOLIAGE.swayPerMetre).toBeCloseTo(f.swayPerMetre, 6);
    expect(FOLIAGE.branch).toBeCloseTo(f.branch, 6);
    expect(FOLIAGE.flutter).toBeCloseTo(f.flutter, 6);
    expect(FOLIAGE.barkDetailRepeats).toBeCloseTo(f.barkDetailRepeats, 4);
    expect(FOLIAGE.barkDetailStrength).toBeCloseTo(f.barkDetailStrength, 6);
    expect([...FOLIAGE.barkDetailFade]).toEqual(f.barkDetailFade);
    const moss = FOLIAGE.barkMoss;
    [moss.amount, moss.facing, moss.softness].forEach((v, i) =>
      expect(v).toBeCloseTo(f.barkMoss[i] ?? NaN, 6),
    );
  });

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

  test("names individuals and unpacks the worker's plants", () => {
    expect(modelKey(0, 1)).toBe("greyhaven-trees.kit.oak");
    expect(modelKey(8, 3)).toBe("greyhaven-pines.kit.spruce-3");
    const packed = new Float32Array(PLANT_FLOATS * 2);
    packed.set([0, 4, 2, 3, 1.1], 0);
    packed.set([1, 0, 11, 1, 0.9], PLANT_FLOATS);
    const plants = unpackPlants(packed);
    expect(plants.map((p) => [p.source, p.index, p.entry, p.individual, p.at])).toEqual([
      [0, 4, 2, 3, 0],
      [1, 0, 11, 1, PLANT_FLOATS],
    ]);
    expect(plants[0]?.scale).toBeCloseTo(1.1, 6);
    expect(forestEnabled("?forest=off")).toBe(false);
    expect(forestEnabled("?grassSource=kit")).toBe(true);
  });
});
