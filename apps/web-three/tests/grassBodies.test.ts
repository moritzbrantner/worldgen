import { afterEach, describe, expect, test } from "bun:test";
import {
  BODY_FLOATS,
  CAPSULE_HALF_HEIGHT,
  CAPSULE_RADIUS,
  grassBodies,
  playerStatus,
} from "../src/player/body";

describe("grassBodies (#254)", () => {
  afterEach(() => {
    playerStatus.holding = true;
  });

  test("none while the player is held at its spawn", () => {
    playerStatus.holding = true;
    expect(grassBodies().length).toBe(0);
  });

  test("the walking player's Rapier capsule, packed as worldgen_scene::trample reads it", () => {
    playerStatus.holding = false;
    playerStatus.position = [2, 11.45, -3];
    const bodies = grassBodies();
    expect(bodies.length).toBe(BODY_FLOATS);
    expect(Array.from(bodies)).toEqual(
      [2, 11.45, -3, CAPSULE_HALF_HEIGHT, CAPSULE_RADIUS].map((v) => Math.fround(v)),
    );
  });
});
