import { describe, expect, test } from "bun:test";
import {
  CAPSULE_HALF_HEIGHT,
  CAPSULE_RADIUS,
  CENTRE_ABOVE_FEET,
  GROUND_PROBE,
  centreAboveFeet,
} from "../src/player/body";

describe("the player's spawn (#200)", () => {
  test("the body's centre stands its capsule's half length above the feet", () => {
    expect(CENTRE_ABOVE_FEET).toBeCloseTo(CAPSULE_HALF_HEIGHT + CAPSULE_RADIUS);
    expect(centreAboveFeet(new Float32Array([1, 0.5, -2]))).toEqual([
      1,
      0.5 + CENTRE_ABOVE_FEET,
      -2,
    ]);
  });

  test("the ground probe reaches past the feet but not far below them", () => {
    expect(GROUND_PROBE).toBeGreaterThan(CENTRE_ABOVE_FEET + 1);
    expect(GROUND_PROBE).toBeLessThan(10);
  });
});
