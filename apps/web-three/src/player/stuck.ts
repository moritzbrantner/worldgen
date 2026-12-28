import { STANDS_ON, type Contact, type Drive } from "./movement";

/**
 * Notices when the player wants to go somewhere and does not get there, and says what held it. A
 * wall or a cliff is as it should be; a step it did not take, or nothing at all in the way, is a
 * movement rule or a collision shape to look at.
 */

/**
 * What held the player:
 * - `wall`: something upright before it;
 * - `cliff`: a slope too steep to walk up;
 * - `step`: a rise it should have stepped up;
 * - `snag`: nothing that stands against it.
 */
export type StuckKind = "wall" | "cliff" | "step" | "snag";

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
/** Steeper than this, as the upward share of its normal, a surface is a wall: 80 degrees. */
const UPRIGHT = 0.17;
/** Two events closer than this (m) are one place. */
const SAME_PLACE = 1;

/** `rise` is the step before the player, as `WalkingBody.rise` measures it (m). */
export function stuckKind(against: readonly Contact[], rise: number): StuckKind {
  const [first] = against;
  if (!first) return "snag";
  if (rise > 0) return "step";
  return first.normal[1] > UPRIGHT && first.normal[1] < STANDS_ON ? "cliff" : "wall";
}

/** The contacts that stand against going `wanted`, the most opposed first. */
export function opposing(
  contacts: readonly Contact[],
  [x, z]: readonly [number, number],
): Contact[] {
  const against = ({ normal }: Contact) => -(normal[0] * x + normal[2] * z);
  return contacts
    .filter((contact) => against(contact) > OPPOSES)
    .sort((a, b) => against(b) - against(a));
}

export class StuckWatch {
  readonly events: StuckEvent[] = [];
  #asked = 0;
  #seconds = 0;
  #from: [number, number, number] | null = null;
  #heading: [number, number] = [0, 0];
  /** What stood against it since: a corner's contacts come and go from step to step. */
  #against: Contact[] = [];

  /** After a frame of `seconds` at `drive`: the new event, if it just got stuck. */
  step(
    drive: Drive,
    seconds: number,
    position: readonly [number, number, number],
    contacts: readonly Contact[],
    rise: (drive: Drive) => number = () => 0,
  ): StuckEvent | null {
    const length = Math.hypot(drive.x, drive.z);
    if (length < 0.1 || drive.speed <= 0) {
      this.#from = null;
      return null;
    }
    const wanted: [number, number] = [drive.x / length, drive.z / length];
    const turned = this.#heading[0] * wanted[0] + this.#heading[1] * wanted[1] < 0.9;
    if (!this.#from || turned) {
      this.#from = [...position];
      this.#heading = wanted;
      this.#asked = 0;
      this.#seconds = 0;
      this.#against = [];
      return null;
    }
    this.#asked += length * drive.speed * seconds;
    this.#seconds += seconds;
    const now = opposing(contacts, wanted);
    if (now.length > 0) this.#against = now;
    if (this.#seconds < PATIENCE) return null;
    const way =
      (position[0] - this.#from[0]) * wanted[0] + (position[2] - this.#from[2]) * wanted[1];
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
