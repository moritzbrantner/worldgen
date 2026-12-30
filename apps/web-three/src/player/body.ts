import type { Contact, Swimming } from "./movement";
import type { RoamReport } from "./roam";
import type { StuckEvent } from "./stuck";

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
/** The same over water, whose bed is up to 30 m down. */
export const BED_PROBE = GROUND_PROBE + 60;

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
  /** How it moves (m/s), whether it stands, and where its figure's feet are. */
  velocity: [number, number, number];
  grounded: boolean;
  feet: [number, number, number];
  /** The normal of the face it climbs; null while it does not. */
  climbing: [number, number, number] | null;
  /** Where it swims, and how deep in water its feet are (m). */
  swimming: Swimming | null;
  depth: number;
  /** The current that carries it while it swims, along x and z (m/s). */
  adrift: readonly [number, number];
  /** What the capsule touches now. */
  contacts: readonly Contact[];
  /** Whether its figure is drawn: seen from behind, and not too near. */
  seen: boolean;
  /** Where it did not get on, each place once (`stuck.ts`). */
  stuck: readonly StuckEvent[];
  /** Falls out of the world. */
  falls: number;
  /** The roam's waypoints and traps (`?benchmark=roam`). */
  roam: RoamReport | null;
};

export const playerStatus: PlayerStatus = {
  position: [0, 0, 0],
  holding: true,
  spawn: [0, 0, 0],
  spawns: 0,
  velocity: [0, 0, 0],
  grounded: false,
  feet: [0, 0, 0],
  climbing: null,
  swimming: null,
  depth: 0,
  adrift: [0, 0],
  contacts: [],
  seen: false,
  stuck: [],
  falls: 0,
  roam: null,
};

/** Floats per body the composition takes (`worldgen_scene::trample::BODY_FLOATS`). */
export const BODY_FLOATS = 5;
const NO_BODIES = new Float32Array(0);
const playerBody = new Float32Array(BODY_FLOATS);

/**
 * The bodies moving through the grass field this frame (#254): the player's Rapier capsule packed
 * as `worldgen_scene::trample::unpack_bodies` reads it (centre, half height, radius) while it
 * walks; none while it is held at its spawn or no player walks (the river route). The composition
 * hands them to render-engine, which bends and flattens the blades they reach and lets them
 * recover; rendering only, nothing feeds back into Rapier. The buffer is reused every call.
 */
export function grassBodies(): Float32Array {
  if (playerStatus.holding) return NO_BODIES;
  const [x, y, z] = playerStatus.position;
  playerBody.set([x, y, z, CAPSULE_HALF_HEIGHT, CAPSULE_RADIUS]);
  return playerBody;
}

/** Floats per walker the composition takes (`worldgen_scene::figure::WALKER_FLOATS`). */
export const WALKER_FLOATS = 11;
const NO_WALKERS = new Float32Array(0);
const playerWalker = new Float32Array(WALKER_FLOATS);

/**
 * The people walking this frame (`docs/player.md`): the player, packed as
 * `worldgen_scene::figure::unpack_walkers` reads it (feet, velocity, grounded, the normal of the face it climbs or
 * zeros, 1 where it swims at the surface and 2 under it), while it is seen from outside; none while it is held at its spawn or looks through its own eyes. The composition
 * draws and animates a figure for each; nothing feeds back into Rapier. The buffer is reused every
 * call.
 */
export function walkers(): Float32Array {
  const { holding, seen, feet, grounded, climbing, swimming, adrift } = playerStatus;
  if (holding || !seen) return NO_WALKERS;
  const swims = swimming === "under" ? 2 : swimming === "surface" ? 1 : 0;
  // Its strokes and the water it throws up go by its way through the water, not over the bed.
  const [vx, vy, vz] = playerStatus.velocity;
  const through = [vx - adrift[0], vy, vz - adrift[1]];
  playerWalker.set([...feet, ...through, grounded ? 1 : 0, ...(climbing ?? [0, 0, 0]), swims]);
  return playerWalker;
}

declare global {
  interface Window {
    __worldgenPlayer?: PlayerStatus;
  }
}
