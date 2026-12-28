import type { Drive } from "./movement";
import type { StuckEvent } from "./stuck";

/**
 * A bot that walks the world to find where the player gets stuck (`?benchmark=roam`, and headless
 * in `scripts/roam.ts`): from waypoint to waypoint along a square spiral round its start, so it
 * crosses woods, rocks, water, slopes and settlements as they come. Held up, it tries round the
 * obstacle as a player would; if no direction frees it, that is a trap.
 */

/** The same drive as the keys', at the run the world is walked at. */
export type Roaming = Drive & {
  /** Set once where no direction got it out: the caller puts it on at the next waypoint. */
  trapped: boolean;
};

export type RoamReport = {
  reached: number;
  /** Waypoints given up, and why. */
  missed: { waypoint: [number, number]; from: [number, number, number]; why: "blocked" | "slow" }[];
  /** Where no direction freed it. */
  traps: [number, number, number][];
};

/** Between the spiral's arms and its waypoints (m). */
const SPACING = 16;
/** Close enough to a waypoint (m). */
const REACHED = 3;
/** Longest try for one waypoint (s). */
const LONGEST = 25;
/** How long it goes round an obstacle before it heads on (s), and how often per waypoint. */
const DETOUR = 0.9;
const DETOURS = 10;
/** The escape test: each of eight directions for this long (s), free once this far (m). */
const ESCAPE = 0.5;
const FREE = 0.6;

/** Waypoint `index` of the spiral round the origin, in steps: right, down, left, up, wider. */
export function spiral(index: number): [number, number] {
  let [x, z, dx, dz] = [0, 0, 1, 0];
  let [run, done, turns] = [1, 0, 0];
  for (let i = 0; i <= index; i += 1) {
    x += dx;
    z += dz;
    done += 1;
    if (done < run) continue;
    done = 0;
    [dx, dz] = [-dz, dx];
    turns += 1;
    if (turns % 2 === 0) run += 1;
  }
  return [x, z];
}

type State =
  | { at: "heading" }
  | { at: "detour"; angle: number; left: number }
  | { at: "escape"; direction: number; left: number; from: [number, number, number] };

export class Roamer {
  readonly report: RoamReport = { reached: 0, missed: [], traps: [] };
  #index = 0;
  #seconds = 0;
  #detours = 0;
  #state: State = { at: "heading" };

  constructor(
    readonly start: readonly [number, number],
    readonly speed: number,
    readonly spacing = SPACING,
  ) {}

  /** The waypoint it heads for (world x, z). */
  get waypoint(): [number, number] {
    const [x, z] = spiral(this.#index);
    return [this.start[0] + x * this.spacing, this.start[1] + z * this.spacing];
  }

  /** The next frame's drive from `position`, `stuck` as the watch saw the last one. */
  step(
    position: readonly [number, number, number],
    stuck: StuckEvent | null,
    seconds: number,
  ): Roaming {
    this.#seconds += seconds;
    const [x, z] = this.waypoint;
    const [dx, dz] = [x - position[0], z - position[2]];
    const away = Math.hypot(dx, dz);
    if (away < REACHED) {
      this.report.reached += 1;
      this.#next();
      return this.#drive(0, 0);
    }
    if (this.#seconds > LONGEST) {
      this.#miss(position, "slow");
      return this.#drive(0, 0);
    }
    const heading = Math.atan2(dz, dx);
    const state = this.#state;
    switch (state.at) {
      case "heading":
        if (stuck) {
          this.#detours += 1;
          if (this.#detours > DETOURS) {
            this.#state = { at: "escape", direction: 0, left: ESCAPE, from: [...position] };
          } else {
            // Left, right, wider left, wider right.
            const side = this.#detours % 2 === 0 ? 1 : -1;
            const wide = 0.9 + 0.35 * Math.floor((this.#detours - 1) / 2);
            this.#state = { at: "detour", angle: side * Math.min(wide, 2.4), left: DETOUR };
          }
        }
        return this.#along(heading);
      case "detour":
        state.left -= seconds;
        if (state.left <= 0) this.#state = { at: "heading" };
        return this.#along(heading + state.angle);
      case "escape": {
        const moved = Math.hypot(position[0] - state.from[0], position[2] - state.from[2]);
        if (moved > FREE) {
          // It can move, only not on to the waypoint.
          this.#miss(position, "blocked");
          return this.#drive(0, 0);
        }
        state.left -= seconds;
        if (state.left <= 0) {
          state.direction += 1;
          state.left = ESCAPE;
        }
        if (state.direction >= 8) {
          this.report.traps.push([...position]);
          this.#next();
          return { ...this.#drive(0, 0), trapped: true };
        }
        return this.#along(state.direction * (Math.PI / 4));
      }
    }
  }

  #miss(from: readonly [number, number, number], why: "blocked" | "slow"): void {
    this.report.missed.push({ waypoint: this.waypoint, from: [...from], why });
    this.#next();
  }

  #next(): void {
    this.#index += 1;
    this.#seconds = 0;
    this.#detours = 0;
    this.#state = { at: "heading" };
  }

  #along(angle: number): Roaming {
    return this.#drive(Math.cos(angle), Math.sin(angle));
  }

  #drive(x: number, z: number): Roaming {
    return { x, z, speed: this.speed, jump: false, trapped: false };
  }
}
