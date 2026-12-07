import { describe, expect, test } from "bun:test";
import {
  benchmarkInput,
  ORBIT_RATE,
  parseBenchmarkRoute,
  SPRINT_SPEED,
  WALK_SPEED,
} from "../src/player/benchmarkRoutes";
import { isBenchmark } from "../src/settings/worldgenSettings";

describe("benchmark routes (#78)", () => {
  test("parse the URL switch; `1` stays the square sprint route", () => {
    expect(parseBenchmarkRoute("1")).toBe("square");
    expect(parseBenchmarkRoute("square")).toBe("square");
    expect(parseBenchmarkRoute("walk")).toBe("walk");
    expect(parseBenchmarkRoute("reverse")).toBe("reverse");
    expect(parseBenchmarkRoute("orbit")).toBe("orbit");
    expect(parseBenchmarkRoute("0")).toBeNull();
    expect(parseBenchmarkRoute(null)).toBeNull();
    expect(isBenchmark("?benchmark=walk")).toBe(true);
    expect(isBenchmark("?benchmark=no")).toBe(false);
  });

  test("square and walk share the square, at sprint and walking speed", () => {
    for (const seconds of [0, 13, 25, 37, 49]) {
      const square = benchmarkInput("square", seconds);
      const walk = benchmarkInput("walk", seconds);
      expect([walk.forward, walk.right]).toEqual([square.forward, square.right]);
      expect(square.speed).toBe(SPRINT_SPEED);
      expect(walk.speed).toBe(WALK_SPEED);
    }
    expect(benchmarkInput("square", 1)).toMatchObject({ forward: 0, right: 1 });
    expect(benchmarkInput("square", 13)).toMatchObject({ forward: 1, right: 0 });
  });

  test("reverse goes back over the same line; orbit only turns", () => {
    expect(benchmarkInput("reverse", 1)).toMatchObject({ forward: 1, right: 0 });
    expect(benchmarkInput("reverse", 7)).toMatchObject({ forward: -1, right: 0 });
    expect(benchmarkInput("reverse", 13).forward).toBe(1);
    const orbit = benchmarkInput("orbit", 4);
    expect(orbit).toMatchObject({ forward: 0, right: 0, speed: 0 });
    expect(orbit.yaw).toBeCloseTo(4 * ORBIT_RATE, 9);
    expect(benchmarkInput("orbit", 8).yaw).toBeCloseTo(Math.PI * 2, 9);
  });
});
