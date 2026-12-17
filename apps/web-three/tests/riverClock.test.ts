import { expect, test } from "bun:test";
import { stillSeconds } from "../src/player/riverClock";

test("flight stills sample the native pose time, including frame zero", () => {
  expect(stillSeconds(0, 1800)).toBe(0);
  expect(stillSeconds(720, 1800)).toBe(12);
});

test("close and custom views use the end of the actual flight", () => {
  expect(stillSeconds(null, 1800)).toBe(30);
  expect(stillSeconds(null, 900)).toBe(15);
});
