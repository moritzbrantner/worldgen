import { expect, test } from "bun:test";
import {
  nextStep,
  progress,
  showsWorld,
  startsAtMenu,
  type LoadSample,
  type LoadStep,
} from "../src/menu/readiness";

const nothing: LoadSample = { lane: false, land: false, kits: false, draws: 100, leftOut: 0 };

test("a first visit loads step by step", () => {
  const samples: [LoadSample, LoadStep][] = [
    [nothing, "world"],
    [{ ...nothing, lane: true }, "world"],
    [{ lane: true, land: true, kits: true, draws: 20, leftOut: 700 }, "shaders"],
    [{ lane: true, land: true, kits: false, draws: 100, leftOut: 12 }, "shaders"],
    [{ lane: true, land: true, kits: false, draws: 100, leftOut: 0 }, "scenery"],
    [{ lane: true, land: true, kits: true, draws: 100, leftOut: 30 }, "scenery"],
    [{ lane: true, land: true, kits: true, draws: 100, leftOut: 4 }, "ready"],
  ];
  let step: LoadStep = "world";
  let before = -1;
  for (const [sample, expected] of samples) {
    step = nextStep(step, sample);
    expect(step).toBe(expected);
    expect(progress(step)).toBeGreaterThanOrEqual(before);
    before = progress(step);
  }
  expect(before).toBe(1);
});

test("a step reached is kept while more chunks and shaders arrive", () => {
  expect(nextStep("ready", { lane: true, land: true, kits: true, draws: 100, leftOut: 50 })).toBe(
    "ready",
  );
  expect(
    nextStep("scenery", { lane: true, land: true, kits: false, draws: 100, leftOut: 50 }),
  ).toBe("scenery");
});

test("an empty frame before the land arrives leaves nothing out, and is not ready", () => {
  expect(nextStep("world", { lane: true, land: false, kits: true, draws: 100, leftOut: 0 })).toBe(
    "world",
  );
});

test("the world stands behind the menu once its land is drawn", () => {
  expect((["world", "shaders", "scenery", "ready"] as const).map(showsWorld)).toEqual([
    false,
    false,
    true,
    true,
  ]);
});

test("captures, tests and benchmarks go straight in", () => {
  expect(startsAtMenu("")).toBe(true);
  for (const search of ["?benchmark=walk", "?route=river", "?view=1,2,3", "?renderer=webgl2"]) {
    expect(startsAtMenu(search)).toBe(false);
    expect(startsAtMenu(`${search}&menu=on`)).toBe(true);
  }
  expect(startsAtMenu("?menu=off")).toBe(false);
});
