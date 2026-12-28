/**
 * Scripted benchmark routes (`?benchmark=`), so Grass Lab (#78) can measure
 * walking, sprinting, reversing and turning on their own:
 *
 * - `square` (also `1`): a square at sprint speed, 12 s per side, turning at
 *   the corners. It crosses chunk edges at speed.
 * - `walk`: the same square at walking speed.
 * - `reverse`: sprint 6 s forward, then 6 s back over the same ground, so
 *   the meadow's fields must follow a sudden reversal.
 * - `orbit`: standing still while the camera turns a full circle every 8 s.
 *   The fields follow the player, so nothing drawn may change.
 *
 * - `roam`: a bot (`roam.ts`) runs a spiral round the spawn and reports where
 *   the player gets stuck (`docs/player.md`). It picks its own way, so
 *   {@link benchmarkInput} has none for it.
 *
 * The others' inputs are relative to the camera's view direction, as with the keys.
 */
export type BenchmarkRoute = "square" | "walk" | "reverse" | "orbit" | "roam";

export const WALK_SPEED = 8;
export const SPRINT_SPEED = 13;
/** A stroll, as people walk (`C`): the walk cycle's own pace, where the others run. */
export const STROLL_SPEED = 1.6;
/** Camera turn rate of the orbit route (radians per second). */
export const ORBIT_RATE = (Math.PI * 2) / 8;

export function parseBenchmarkRoute(value: string | null): BenchmarkRoute | null {
  if (value === "1" || value === "square") return "square";
  if (value === "walk" || value === "reverse" || value === "orbit" || value === "roam") {
    return value;
  }
  return null;
}

export type BenchmarkInput = {
  /** Forward and rightward input in [-1, 1]. */
  forward: number;
  right: number;
  speed: number;
  /** Camera yaw turned since the route started (radians). */
  yaw: number;
};

const SQUARE: ReadonlyArray<readonly [number, number]> = [
  [1, 0],
  [0, 1],
  [-1, 0],
  [0, -1],
];

/** The route's input `seconds` after it started; standing still for the roam. */
export function benchmarkInput(route: BenchmarkRoute, seconds: number): BenchmarkInput {
  if (route === "orbit") return { forward: 0, right: 0, speed: 0, yaw: seconds * ORBIT_RATE };
  if (route === "roam") return { forward: 0, right: 0, speed: 0, yaw: 0 };
  if (route === "reverse") {
    const forward = Math.floor(seconds / 6) % 2 === 0 ? 1 : -1;
    return { forward, right: 0, speed: SPRINT_SPEED, yaw: 0 };
  }
  const [right, forward] = SQUARE[Math.floor(seconds / 12) % 4] ?? [0, 0];
  return { forward, right, speed: route === "walk" ? WALK_SPEED : SPRINT_SPEED, yaw: 0 };
}
