import { climbable, STANDS_ON, type Contact, type Drive } from "./movement";

/**
 * Notices when the player wants to go somewhere and does not get there, and says what held it. A
 * wall is as it should be; a step or a climb it did not take, or nothing at all in the way, is a
 * movement rule or a collision shape to look at.
 */

/**
 * What held the player:
 * - `wall`: something it neither walks up nor climbs: a building, a trunk, what is too steep;
 * - `climb`: a face it should have climbed;
 * - `step`: a rise it should have stepped up;
 * - `snag`: nothing that stands against it.
 */
export type StuckKind = "wall" | "climb" | "step" | "snag";

export type StuckEvent = {
  kind: StuckKind;
  /** The capsule's centre. */
  at: [number, number, number];
  /** The direction it wanted, on the ground. */
  wanted: [number, number];
  /** What it touched there that stood against that direction, the most opposed first. */
  against: Contact[];
};

/** How long it must make no way (s), and how much of the asked way is none. */
const PATIENCE = 0.6;
const NO_WAY = 0.15;
/** Facing it: how much a surface's normal points against the wanted direction. */
const OPPOSES = 0.3;
/** Two events closer than this (m) are one place. */
const SAME_PLACE = 1;

/** `rise` is the step before the player, as `WalkingBody.rise` measures it (m). */
export function stuckKind(against: readonly Contact[], rise: number): StuckKind {
  const held = hold(against);
  if (held === 0) return "snag";
  if (rise > 0) return "step";
  return held === 1 ? "climb" : "wall";
}

/**
 * The contacts that stand against going `wanted`, the most opposed first; for a body that climbs
 * also a roof, as under a rock that juts out of a cliff.
 */
export function opposing(
  contacts: readonly Contact[],
  [x, z]: readonly [number, number],
  climbs = false,
): Contact[] {
  const against = ({ normal }: Contact) =>
    Math.max(-(normal[0] * x + normal[2] * z), climbs ? -normal[1] : 0);
  return contacts
    .filter((contact) => against(contact) > OPPOSES)
    .sort((a, b) => against(b) - against(a));
}

/** How much contacts hold it: 2 for what it cannot climb, 1 for what it cannot walk up, else 0. */
function hold(against: readonly Contact[]): number {
  const steep = against.filter(({ normal }) => normal[1] < STANDS_ON);
  return steep.length === 0 ? 0 : steep.every(climbable) ? 1 : 2;
}

export class StuckWatch {
  readonly events: StuckEvent[] = [];
  #asked = 0;
  #seconds = 0;
  #from: [number, number, number] | null = null;
  #heading: [number, number] = [0, 0];
  #climbs = false;
  /**
   * What stood against it most since, the last of its kind: a corner's contacts come and go from
   * step to step.
   */
  #against: Contact[] = [];

  /**
   * After a frame of `seconds` at `drive`: the new event, if it just got stuck. `climbs` is how
   * fast it goes where it climbs (m/s), any way along the face; 0 while it walks.
   */
  step(
    drive: Drive,
    seconds: number,
    position: readonly [number, number, number],
    contacts: readonly Contact[],
    rise: (drive: Drive) => number = () => 0,
    climbs = 0,
  ): StuckEvent | null {
    const length = Math.hypot(drive.x, drive.z);
    if (length < 0.1 || drive.speed <= 0) {
      this.#from = null;
      return null;
    }
    const wanted: [number, number] = [drive.x / length, drive.z / length];
    const turned = this.#heading[0] * wanted[0] + this.#heading[1] * wanted[1] < 0.9;
    if (!this.#from || turned || climbs > 0 !== this.#climbs) {
      this.#climbs = climbs > 0;
      this.#from = [...position];
      this.#heading = wanted;
      this.#asked = 0;
      this.#seconds = 0;
      this.#against = [];
      return null;
    }
    this.#asked += length * (climbs || drive.speed) * seconds;
    this.#seconds += seconds;
    const now = opposing(contacts, wanted, climbs > 0);
    if (now.length > 0 && hold(now) >= hold(this.#against)) this.#against = now;
    if (this.#seconds < PATIENCE) return null;
    const went = position.map((v, i) => v - (this.#from?.[i] ?? v)) as [number, number, number];
    const way = climbs ? Math.hypot(...went) : went[0] * wanted[0] + went[2] * wanted[1];
    const stuck = way < this.#asked * NO_WAY;
    this.#from = null;
    if (!stuck) return null;
    const against = this.#against;
    const event: StuckEvent = {
      kind: stuckKind(against, rise(drive)),
      at: [...position],
      wanted,
      against,
    };
    const known = this.events.some(
      ({ kind, at }) =>
        kind === event.kind &&
        Math.hypot(at[0] - event.at[0], at[1] - event.at[1], at[2] - event.at[2]) < SAME_PLACE,
    );
    if (!known) this.events.push(event);
    return event;
  }
}
