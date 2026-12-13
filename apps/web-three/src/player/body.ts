/** The player's capsule: half the length of its straight part, and its radius (metres). */
export const CAPSULE_HALF_HEIGHT = 0.55;
export const CAPSULE_RADIUS = 0.35;
/** From the body's centre down to its feet. */
export const CENTRE_ABOVE_FEET = CAPSULE_HALF_HEIGHT + CAPSULE_RADIUS;
/**
 * How far below the spawn's centre Rapier must find collision before the body is let go (#200):
 * its feet plus a few metres, so the ground of the spawn's own chunk, not one far below.
 */
export const GROUND_PROBE = CENTRE_ABOVE_FEET + 4;

/** The body's centre standing on `feet` (`worldgen_core::spawn_point`). */
export function centreAboveFeet([x, y, z]: Iterable<number>): [number, number, number] {
  return [x ?? 0, (y ?? 0) + CENTRE_ABOVE_FEET, z ?? 0];
}

/** What the walk smoke (`scripts/walk-smoke.py`) reads of the player each frame. */
export type PlayerStatus = {
  /** The body's centre. */
  position: [number, number, number];
  /** Held at its spawn until Rapier has collision under it. */
  holding: boolean;
  /** The body's centre at its spawn. */
  spawn: [number, number, number];
  /** How many players have spawned on this page: one more for each new world. */
  spawns: number;
};

export const playerStatus: PlayerStatus = {
  position: [0, 0, 0],
  holding: true,
  spawn: [0, 0, 0],
  spawns: 0,
};

declare global {
  interface Window {
    __worldgenPlayer?: PlayerStatus;
  }
}
