import type { RapierCollider, RapierContext, RapierRigidBody } from "@react-three/rapier";
import type { Water } from "../world/water";
import { CAPSULE_HALF_HEIGHT, CAPSULE_RADIUS, CENTRE_ABOVE_FEET } from "./body";

/**
 * How the player's Rapier capsule moves and what it feels, without React or the camera: the page's
 * `Player` and the headless roam (`scripts/roam.ts`) drive the same body.
 */

/** What a collider stands for (`RigidBody.userData.solid` of the world's fixed bodies). */
export type Solid = "ground" | "building" | "tree" | "rock";

/** What the world's fixed bodies carry as Rapier `userData`. */
export type SolidData = {
  solid: Solid;
  /** Which model each collider of the body is of, by its handle (`tree:3:1`, `rock:12`). */
  models?: ReadonlyMap<number, string>;
};

/** One place the capsule touches something. */
export type Contact = {
  solid: Solid | "unknown";
  model: string | null;
  /** Out of the thing, towards the player. */
  normal: [number, number, number];
  point: [number, number, number];
  /** How high above the player's feet (m). */
  height: number;
  /** How far the shapes overlap (m); negative for a gap within Rapier's margin. */
  depth: number;
};

export type Rapier = RapierContext["rapier"];
export type PhysicsWorld = RapierContext["world"];

/** Where the player wants to go this frame. */
export type Drive = {
  /** The direction on the ground, at most one long. */
  x: number;
  z: number;
  /** Metres a second. */
  speed: number;
  jump: boolean;
  /** In water: how much of its way goes up or, negative, down; with x and z at most one long. */
  y?: number;
  /** In water: whether it makes for the surface. */
  rise?: boolean;
};

/** Where it swims: at the surface with its head out, or under it. */
export type Swimming = "surface" | "under";

/** Upwards at the start of a jump (m/s). */
export const JUMP_SPEED = 8.8;
/** How quickly the body takes the wanted speed (1/s). */
const RESPONSE = 14;
/**
 * The steepest ground it can stand on and scramble up: 60 degrees, as its normal's upward share.
 * Games stop at 45 to 50, but the generated valleys have walls of 50 to 60 all round.
 */
export const STANDS_ON = Math.cos((60 * Math.PI) / 180);
/**
 * The steepest face it climbs, hands and feet: 82 degrees, as its normal's upward share. Next to
 * no generated ground is steeper than 80, and two more keep one steep triangle from ending a climb.
 */
export const CLIMBS_ON = Math.cos((82 * Math.PI) / 180);
/**
 * Ground flat enough for a climber to walk on again: 50 degrees. Less than it can walk up, so that
 * a slope about that limit is not climbed and run by turns.
 */
const WALKS_AGAIN = Math.cos((50 * Math.PI) / 180);
/** A rise people step up without thinking (m): a stair's tread, a kerb, a door sill. */
export const STEP_HEIGHT = 0.35;
/**
 * How much room a step up needs (m), more than a slope it cannot stand on leaves, and how fast it
 * goes up one (m/s).
 */
const STEP_DEPTH = 0.3;
const LIFT = 4;
/** How far it may go in one step without looking for what it runs into (m). */
const AT_A_TIME = 0.05;
/** How far under the capsule still counts as standing (m), as on the way over a crest. */
const STAND_REACH = 0.2;
/** How fast it comes back down onto ground that falls away (m/s). */
const SNAP = 10;
/** How quickly {@link WalkingBody.pace} follows (1/s): over a few physics steps. */
const PACE = 15;
/** Hung between steep surfaces this long (s), it can push off again as from the ground. */
const PROPPED = 0.25;
/**
 * How long it presses against a face before it takes hold, and climbs over ground flat enough to
 * walk on before it does (s): a lip in a slope is no climb, a ledge in a face no walk.
 */
const GRIP = 0.15;
/** How squarely it must head for a face to take hold of it: within 60 degrees. */
const HEADS_FOR = 0.5;
/** How far before the capsule a face may be to hold on to (m), and how fast it closes in (m/s). */
const ARM = 0.4;
const CLOSE_IN = 1.5;
/** Pushing off a face: away from it and up (m/s), and how long before it takes hold again (s). */
const PUSH_OFF = 3.5;
const LET_GO = 0.5;
/** Where a climber's hands and feet are along the face from the capsule's centre, and aside (m). */
const HOLDS = { hands: 0.45, feet: -0.65, aside: 0.2 };
/** How quickly the figure takes the slope of the face under its holds (1/s). */
const SETTLE = 10;
/** How far below the capsule the figure's feet reach for the ground, as on a slope (m). */
const FEET_REACH = 0.3;
/**
 * Water, by mmorpg's rules (`mmorpg-core`'s `water.rs`) for a body that is not a server's. A
 * swimmer floats with its feet this far under the surface (m), head and shoulders out. Deeper than
 * the second it swims, and where it touches ground shallower than the third it walks again: apart,
 * so that a bed about that deep is not walked and swum by turns.
 */
const FLOATS = 1.3;
const SWIMS = 1.4;
const WADES = 1.15;
/** This much deeper than it floats, it is under water (m). */
const UNDER = 0.35;
/** At the surface it looks further down than this to dive: 30 degrees, as its way's downward share. */
const DIVES = -0.5;
/** How fast it makes for the surface (m/s), and a diver who does nothing drifts up to it. */
const RISE = 2.4;
const DRIFT = 0.3;
/** How quickly water takes a body's speed and gives it a swimmer's (1/s), and settles it afloat. */
const WATER_RESPONSE = 4;
const BOB = 3;
/** Wading slows it from knee-deep on, to this share where it starts to swim. */
const KNEES = 0.4;
const WADING = 0.45;
/** A climber this deep lets go of the face and swims (m). */
const LETS_IN = 1.7;
/** The current of no water. */
const ASHORE = [0, 0] as const;

const UPRIGHT = { x: 0, y: 0, z: 0, w: 1 };
const DOWN = { x: 0, y: -1, z: 0 };
const UP = { x: 0, y: 1, z: 0 };

type Vector = [number, number, number];

const dot = (a: Readonly<Vector>, b: Readonly<Vector>) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
/** `a`, `share` of `b` on. */
const plus = (a: Readonly<Vector>, b: Readonly<Vector>, share = 1): Vector => [
  a[0] + b[0] * share,
  a[1] + b[1] * share,
  a[2] + b[2] * share,
];
const unit = (a: Vector): Vector => plus([0, 0, 0], a, 1 / Math.hypot(...a));

/** Along a face with this normal: straight up it, and level across it. */
function faceWays([x, y, z]: Readonly<Vector>): { up: Vector; across: Vector } {
  const flat = Math.max(Math.hypot(x, z), 1e-6);
  return { up: [(-x * y) / flat, flat, (-z * y) / flat], across: [z / flat, 0, -x / flat] };
}

/** Whether a surface is one it climbs: ground and rock too steep to walk up, no wall or trunk. */
export function climbable({ solid, normal }: Pick<Contact, "solid" | "normal">): boolean {
  return (solid === "ground" || solid === "rock") && normal[1] < STANDS_ON && normal[1] > CLIMBS_ON;
}

/** How fast it climbs (m/s) at a drive's speed: 0.9 at a stroll, 1.6 at a run, 2.1 at a sprint. */
export function climbSpeed(speed: number): number {
  return Math.min(speed, 0.73 + 0.105 * speed);
}

/** How fast it swims (m/s) at a drive's speed: 1 at a stroll, 2.8 at a run, 4.2 at a sprint. */
export function swimSpeed(speed: number): number {
  return Math.min(speed, 0.55 + 0.28 * speed);
}

/** How fast `body` goes where it goes up and down as well (m/s), climbing or swimming; else 0. */
export function freeSpeed(
  body: Pick<WalkingBody, "climbing" | "swimming">,
  { speed }: Pick<Drive, "speed">,
): number {
  if (body.climbing) return climbSpeed(speed);
  return body.swimming ? swimSpeed(speed) : 0;
}

/** The share of its speed left to a body wading `depth` deep. */
export function wadingShare(depth: number): number {
  const deep = Math.min(Math.max((depth - KNEES) / (SWIMS - KNEES), 0), 1);
  return 1 - deep * (1 - WADING);
}

/** The player's body, as `Player` declares it, for what runs without React. */
export function playerBody(rapier: Rapier): InstanceType<Rapier["RigidBodyDesc"]> {
  return rapier.RigidBodyDesc.dynamic()
    .setCanSleep(false)
    .setCcdEnabled(true)
    .lockRotations()
    .setLinearDamping(0.15);
}

/**
 * The player's collider. It slides: Rapier averages two colliders' friction by default, so the
 * capsule's 0 alone left the ground and every wall and trunk half their hold on it.
 */
export function playerCapsule(rapier: Rapier): InstanceType<Rapier["ColliderDesc"]> {
  return rapier.ColliderDesc.capsule(CAPSULE_HALF_HEIGHT, CAPSULE_RADIUS)
    .setFriction(0)
    .setRestitution(0)
    .setFrictionCombineRule(rapier.CoefficientCombineRule.Min);
}

/** What a collider is, from its body. */
export function solidOf(collider: RapierCollider): Pick<Contact, "solid" | "model"> {
  const data = collider.parent()?.userData as SolidData | undefined;
  if (!data?.solid) return { solid: "unknown", model: null };
  return { solid: data.solid, model: data.models?.get(collider.handle) ?? null };
}

function damp(from: number, to: number, seconds: number, response = RESPONSE): number {
  return to + (from - to) * Math.exp(-response * seconds);
}

export class WalkingBody {
  /** The capsule's centre, and its velocity as Rapier left it (m/s): against a wall, none. */
  position: Vector = [0, 0, 0];
  velocity: Vector = [0, 0, 0];
  /**
   * How it gets on (m/s), from where it was: wedged in a corner, Rapier's velocity flickers while
   * the body stays where it is. What its figure walks by.
   */
  pace: Vector = [0, 0, 0];
  /** Standing on something it can stand on. */
  grounded = false;
  /** The face it climbs, by its normal under the hands and feet; null while it does not. */
  climbing: Vector | null = null;
  /** Where it swims; null while it does not. */
  swimming: Swimming | null = null;
  /** How deep in water its feet are (m); 0 on dry land. */
  depth = 0;
  /** How the water that carries it goes along x and z (m/s): the river's current, while it swims. */
  adrift: readonly [number, number] = ASHORE;
  contacts: Contact[] = [];
  /**
   * Where the figure's feet go: the ground under the capsule when it stands, the foot of its length
   * along the face when it climbs, else the capsule's foot.
   */
  feet: Vector = [0, 0, 0];
  /** The ground it stands on: its normal, and how far under the capsule it is (m). */
  #ground: { normal: Vector; gap: number } | null = null;
  /** On its way up from a jump, when the ground it left is no ground to stand on. */
  #rising = false;
  /** How long it has hung between surfaces too steep to stand on (s). */
  #propped = 0;
  /** The surface it climbs on, as it touches it, and how far before the capsule it is (m). */
  #hold: { normal: Vector; gap: number } | null = null;
  /** From the capsule's centre to the figure's feet on the face. */
  #foot: Vector = [0, 0, 0];
  /** How long it has pressed against a face, or climbed ground flat enough to walk on (s). */
  #pressed = 0;
  #walkable = 0;
  /** How long until it can take hold again (s). */
  #letGo = 0;
  /** Under water by its own will; else it is on its way up. */
  #dives = false;
  /** Where it was when last driven. */
  #was: Vector | null = null;
  readonly #sole: InstanceType<Rapier["Ball"]>;
  readonly #probe: InstanceType<Rapier["Capsule"]>;

  constructor(
    readonly rapier: Rapier,
    readonly world: PhysicsWorld,
    readonly body: RapierRigidBody,
    /** The water at a place, null where there is none. */
    readonly water: (x: number, z: number) => Water | null = () => null,
  ) {
    // Slimmer than the capsule, so that a wall it leans on is no ground.
    this.#sole = new rapier.Ball(CAPSULE_RADIUS * 0.9);
    this.#probe = new rapier.Capsule(CAPSULE_HALF_HEIGHT, CAPSULE_RADIUS * 0.95);
  }

  /** Reads where Rapier's last step left the body, what it touches and whether it stands. */
  sense(): void {
    const { x, y, z } = this.body.translation();
    const velocity = this.body.linvel();
    this.position = [x, y, z];
    this.velocity = [velocity.x, velocity.y, velocity.z];
    const sole = y - CENTRE_ABOVE_FEET;
    this.contacts = this.#touches(sole);
    const water = this.water(x, z);
    this.depth = Math.max(0, (water?.level ?? sole) - sole);
    this.adrift = (this.swimming && water?.current) || ASHORE;
    if (velocity.y < JUMP_SPEED / 4) this.#rising = false;
    const ground = this.#rising ? null : this.#standsOn(x, y, z);
    if (ground) this.#propped = 0;
    this.#ground = ground;
    if (this.climbing) {
      this.grounded = false;
      this.feet = plus(this.position, this.#foot);
      return;
    }
    if (this.swimming) {
      this.grounded = false;
      this.feet = [x, sole, z];
      return;
    }
    this.grounded = ground !== null || this.#propped > PROPPED;
    this.feet = [x, ground ? this.#groundAt(x, y, z, sole) : sole, z];
  }

  /**
   * Asks the body to go `drive`'s way for a physics step of `seconds`, as character
   * controllers do (Unity's and Unreal's slope limit, step offset and ground snapping). On ground
   * it can stand on it goes along the ground, without gravity, so it neither creeps down a slope
   * nor flies off a crest. It does not push into what is steeper: pushed at 8 m/s, a cliff would
   * send it up. A rise no higher than {@link STEP_HEIGHT} lifts it, and a face it heads for up to
   * {@link CLIMBS_ON} it climbs. In water too deep to stand in it swims.
   */
  drive(drive: Drive, seconds: number): void {
    this.#measure(seconds);
    if (this.climbing && this.depth > LETS_IN) this.#release(LET_GO);
    const swimming = this.#swimsNow();
    // Under water it swims along a cliff; at the surface it climbs out by one.
    if (swimming !== "under" && this.#takesHold(drive, seconds)) {
      this.swimming = null;
      this.#climb(drive, seconds);
      return;
    }
    // Off a rock or the bank it touches it jumps out of the water, as from the ground.
    const leaps = swimming === "surface" && drive.jump && this.contacts.length > 0;
    if (swimming && !leaps) {
      this.swimming = swimming;
      this.#swim(drive, seconds);
      return;
    }
    // Swum into the shallows it stands at once.
    if (this.swimming) this.grounded = this.#ground !== null;
    this.swimming = null;
    const jumps = drive.jump && (this.grounded || leaps);
    const stands = this.grounded && !jumps;
    const speed = drive.speed * (stands ? wadingShare(this.depth) : 1);
    let [x, z] = [drive.x * speed, drive.z * speed];
    const rise = stands ? this.rise(drive) : 0;
    if (rise === 0) [x, z] = this.#along(x, z);
    /** How fast the ground makes it go up for going `x` and `z` over it. */
    const { normal, gap } = this.#ground ?? { normal: [0, 1, 0], gap: 0 };
    const up = (x: number, z: number) => -(normal[0] * x + normal[2] * z) / normal[1];
    if (stands) {
      // The speed is along the ground: a steep climb takes its time.
      const level = Math.hypot(x, z);
      const share = level > 0 ? level / Math.hypot(level, up(x, z)) : 1;
      [x, z] = [x * share, z * share];
    }
    const velocity = this.body.linvel();
    x = damp(velocity.x, x, seconds);
    z = damp(velocity.z, z, seconds);
    let y = velocity.y;
    if (jumps) {
      y = JUMP_SPEED;
      this.#rising = true;
      this.#propped = 0;
      this.grounded = false;
    } else if (stands) {
      y = up(x, z) - Math.min(gap / seconds, SNAP);
      if (rise > 0) y = Math.max(y, LIFT);
    }
    if (!this.#ground && !jumps) {
      const still = Math.hypot(velocity.x, velocity.y, velocity.z) < 0.5;
      this.#propped = still && this.contacts.length > 0 ? this.#propped + seconds : 0;
    }
    this.body.setGravityScale(stands ? 0 : 1, false);
    [x, y, z] = this.#upTo([x, y, z], seconds);
    this.body.setLinvel({ x, y, z }, true);
  }

  /**
   * A velocity, no faster than to the wall or ceiling before it. A step of a sprint is 22 cm, and
   * Rapier lets a body end that deep in a wall before it pushes it out. What it can walk up or
   * climb it runs into all the same, and keeps its speed or takes hold.
   */
  #upTo([x, y, z]: Vector, seconds: number): Vector {
    const from = { x: this.position[0], y: this.position[1], z: this.position[2] };
    /** How much slimmer than the capsule what is cast is. */
    const slim = CAPSULE_RADIUS - this.#probe.radius;
    let lifted = false;
    // Along the first wall it may meet a second, and a third in a corner.
    for (let pass = 0; pass < 4; pass += 1) {
      // Lifted over what it can walk on, it looks level for a wall behind that.
      const way: Vector = [x, lifted ? 0 : y, z];
      const speed = Math.hypot(...way);
      if (speed * seconds < AT_A_TIME) break;
      const [wx, wy, wz] = unit(way);
      // The slimmer one reaches a wall it runs along later than the capsule.
      const hit = this.#cast(from, { x: wx, y: wy, z: wz }, speed * seconds + 4 * slim);
      if (!hit) break;
      let normal: Vector = [hit.normal1.x, hit.normal1.y, hit.normal1.z];
      normal = plus([0, 0, 0], normal, -Math.sign(dot(normal, way)));
      if (climbable({ ...solidOf(hit.collider), normal })) break;
      const flat = Math.hypot(normal[0], normal[2]);
      const gap = Math.max(0, -dot(normal, [wx, wy, wz]) * hit.time_of_impact - slim) / seconds;
      if (normal[1] >= STANDS_ON) {
        if (lifted) break;
        lifted = true;
        from.y += STEP_HEIGHT;
      } else if (flat < 0.5) {
        // A ceiling.
        if (lifted || y <= gap) break;
        y = gap;
      } else {
        const over = -(x * normal[0] + z * normal[2]) / flat - gap / flat;
        if (over <= 0) break;
        [x, z] = [x + (over * normal[0]) / flat, z + (over * normal[2]) / flat];
      }
    }
    return [x, y, z];
  }

  /** Where it swims in this step, or null where it stands, climbs, or leaps out. */
  #swimsNow(): Swimming | null {
    if (this.climbing || this.#rising) return null;
    if (this.swimming) {
      if (this.depth === 0 || (this.#ground && this.depth < WADES)) return null;
    } else if (this.depth < SWIMS) {
      return null;
    }
    return this.depth > FLOATS + UNDER ? "under" : "surface";
  }

  /**
   * Swims `drive`'s way without gravity: over the water, and once it looks down far enough to
   * dive, under it, up and down as it looks. Water takes the speed of a fall; whoever fell in or
   * ran off a bank and did not dive comes up again. The river carries it on top of its own way.
   */
  #swim(drive: Drive, seconds: number): void {
    const speed = swimSpeed(drive.speed);
    /** How fast it rises to where it floats, or sinks to it (m/s). */
    const afloat = Math.min(Math.max((this.depth - FLOATS) * BOB, -RISE), RISE);
    let [x, y, z] = [drive.x, drive.y ?? 0, drive.z];
    if (y <= DIVES) this.#dives = true;
    else if (this.swimming === "surface" || drive.rise) this.#dives = false;
    if (this.#dives) {
      // Never out of the water by swimming.
      y = Math.min(x === 0 && y === 0 && z === 0 ? DRIFT : y * speed, afloat);
    } else {
      // It goes ahead as fast as it was asked to go, however it looks up or down.
      const [flat, asked] = [Math.hypot(x, z), Math.min(1, Math.hypot(x, y, z))];
      if (flat > 0) [x, z] = [(x / flat) * asked, (z / flat) * asked];
      y = afloat;
    }
    const velocity = this.body.linvel();
    const [east, south] = this.adrift;
    this.body.setGravityScale(0, false);
    this.body.setLinvel(
      {
        x: damp(velocity.x, x * speed + east, seconds, WATER_RESPONSE),
        y: damp(velocity.y, y, seconds, WATER_RESPONSE),
        z: damp(velocity.z, z * speed + south, seconds, WATER_RESPONSE),
      },
      true,
    );
    this.#propped = 0;
    this.grounded = false;
  }

  /** Whether it climbs in this step: takes hold of the face it heads for, or keeps its hold. */
  #takesHold(drive: Drive, seconds: number): boolean {
    this.#letGo = Math.max(0, this.#letGo - seconds);
    if (!this.climbing) {
      const face = this.#letGo > 0 || drive.speed <= 0 ? null : this.#facing(drive, HEADS_FOR);
      // A contact comes and goes from step to step.
      this.#pressed = Math.max(0, this.#pressed + (face ? seconds : -seconds));
      if (!face || this.#pressed < GRIP || this.rise(drive) > 0) return false;
      this.#hold = { normal: face, gap: 0 };
      this.#walkable = 0;
      this.#settle(1);
      return true;
    }
    if (drive.jump) {
      const [x, , z] = this.climbing;
      const flat = Math.hypot(x, z);
      const away = PUSH_OFF / flat;
      this.body.setLinvel({ x: x * away, y: PUSH_OFF, z: z * away }, true);
      this.#release(LET_GO);
      this.grounded = false;
      return false;
    }
    const last = this.#hold?.normal ?? this.climbing;
    const touched = this.#facing(drive, Number.NEGATIVE_INFINITY, last);
    this.#hold = touched ? { normal: touched, gap: 0 } : this.#reachFor(last);
    const normal = this.#hold?.normal;
    const walkable = normal !== undefined && normal[1] >= WALKS_AGAIN;
    this.#walkable = walkable ? this.#walkable + seconds : 0;
    // Down at the foot of it, or up over its edge, it walks on.
    const flat = (this.#ground?.normal[1] ?? 0) >= WALKS_AGAIN;
    const down = flat && drive.x * last[0] + drive.z * last[2] >= 0;
    if (!normal || down || this.#walkable > GRIP) {
      this.#release(0);
      return false;
    }
    this.#settle(1 - Math.exp(-SETTLE * seconds));
    return true;
  }

  #release(wait: number): void {
    this.climbing = null;
    this.#hold = null;
    this.#pressed = 0;
    this.#letGo = wait;
    this.grounded = this.#ground !== null;
  }

  /**
   * The normal of the climbable surface it touches that is most in `drive`'s way, by at least
   * `squarely`; between two alike, the one most like `last`.
   */
  #facing(drive: Pick<Drive, "x" | "z">, squarely: number, last?: Vector): Vector | null {
    let best: { normal: Vector; score: number } | null = null;
    for (const contact of this.contacts) {
      if (!climbable(contact)) continue;
      const { normal } = contact;
      const flat = Math.hypot(normal[0], normal[2]);
      const against = -(normal[0] * drive.x + normal[2] * drive.z) / flat;
      if (against < squarely) continue;
      const score = against + (last ? dot(normal, last) / 2 : 0);
      if (!best || score > best.score) best = { normal, score };
    }
    return best?.normal ?? null;
  }

  /** What is before it within arm's length where it touches no face, as over an edge. */
  #reachFor(last: Vector): { normal: Vector; gap: number } | null {
    const [x, y, z] = this.position;
    const way = { x: -last[0], y: -last[1], z: -last[2] };
    const hit = this.#cast({ x, y, z }, way, ARM);
    if (!hit) return null;
    const { x: nx, y: ny, z: nz } = hit.normal1;
    const side = Math.sign(nx * last[0] + ny * last[1] + nz * last[2]) || 1;
    const normal: Vector = [nx * side, ny * side, nz * side];
    const gap = Math.max(0, hit.time_of_impact - CAPSULE_RADIUS * 0.05);
    // Too steep, or no slope at all to climb along: it stays on what it had.
    const climbs = normal[1] > CLIMBS_ON && Math.hypot(normal[0], normal[2]) > 0.05;
    return { normal: climbs ? normal : last, gap };
  }

  /** Goes along the face without gravity: up it for the way into it, across it for the rest. */
  #climb(drive: Drive, seconds: number): void {
    if (!this.#hold) return;
    const { normal, gap } = this.#hold;
    const { up, across } = faceWays(normal);
    const flat = Math.hypot(normal[0], normal[2]);
    const into = -(drive.x * normal[0] + drive.z * normal[2]) / flat;
    const aside = drive.x * across[0] + drive.z * across[2];
    const speed = climbSpeed(drive.speed);
    let wanted = plus(plus([0, 0, 0], up, into * speed), across, aside * speed);
    // Walls, trunks and what is steeper stop it; pushed into them, it would slide up them.
    for (const contact of this.contacts) {
      if (contact.normal[1] >= STANDS_ON || climbable(contact)) continue;
      const against = dot(wanted, contact.normal);
      if (against >= -0.1) continue;
      wanted = plus(wanted, contact.normal, -against);
      wanted[1] = Math.min(wanted[1], 0);
    }
    wanted = plus(wanted, normal, -Math.min(gap / seconds, CLOSE_IN));
    const velocity = this.body.linvel();
    this.body.setGravityScale(0, false);
    this.body.setLinvel(
      {
        x: damp(velocity.x, wanted[0], seconds),
        y: damp(velocity.y, wanted[1], seconds),
        z: damp(velocity.z, wanted[2], seconds),
      },
      true,
    );
    this.#propped = 0;
    this.#rising = false;
    this.grounded = false;
  }

  /**
   * Takes `share` of the way to the face as the figure's hands and feet find it: the plane through
   * four rays, or, where one finds nothing (over an edge), the one it touches.
   */
  #settle(share: number): void {
    if (!this.#hold) return;
    const { position } = this;
    let { normal } = this.#hold;
    const { up, across } = faceWays(normal);
    const reach = CENTRE_ABOVE_FEET + ARM;
    const at = (along: number, aside: number): Vector | null => {
      const [x, y, z] = plus(plus(position, up, along), across, aside);
      const way = { x: -normal[0], y: -normal[1], z: -normal[2] };
      const ray = new this.rapier.Ray({ x, y, z }, way);
      const hit = this.world.castRay(ray, reach, true, undefined, undefined, undefined, this.body);
      return hit && hit.timeOfImpact > 0 ? plus([x, y, z], normal, -hit.timeOfImpact) : null;
    };
    const { hands, feet, aside } = HOLDS;
    const [a, b, c, d] = [at(hands, -aside), at(hands, aside), at(feet, -aside), at(feet, aside)];
    // The capsule's lowest ball lies against the face.
    let away = CAPSULE_RADIUS + CAPSULE_HALF_HEIGHT * normal[1];
    if (a && b && c && d) {
      const rise = plus(plus(a, b), plus(c, d), -1);
      const wide = plus(plus(b, d), plus(a, c), -1);
      const fitted = unit([
        rise[1] * wide[2] - rise[2] * wide[1],
        rise[2] * wide[0] - rise[0] * wide[2],
        rise[0] * wide[1] - rise[1] * wide[0],
      ]);
      const facing = Math.sign(dot(fitted, normal)) || 1;
      const middle = plus(plus(plus(a, b), c), d);
      normal = plus([0, 0, 0], fitted, facing);
      away = dot(plus(position, middle, -1 / 4), normal);
    }
    const foot = plus(plus([0, 0, 0], normal, -away), faceWays(normal).up, -CENTRE_ABOVE_FEET);
    const from = this.climbing ?? normal;
    this.climbing = unit(plus(from, plus(normal, from, -1), share));
    this.#foot = plus(this.#foot, plus(foot, this.#foot, -1), share);
  }

  #measure(seconds: number): void {
    const [now, was] = [this.position, this.#was ?? this.position];
    this.#was = now;
    if (seconds <= 0) return;
    const went = now.map((v, i) => v - (was[i] ?? v));
    // Put somewhere else, it did not run there.
    if (Math.hypot(...went) > 2) return;
    const share = 1 - Math.exp(-PACE * seconds);
    this.pace = this.pace.map((v, i) => v + ((went[i] ?? 0) / seconds - v) * share) as Vector;
  }

  /**
   * How high it would have to step to go on `drive`'s way (m): 0 where nothing low is before it,
   * or more than a step.
   */
  rise(drive: Pick<Drive, "x" | "z">): number {
    const length = Math.hypot(drive.x, drive.z);
    if (length < 0.1) return 0;
    const [dx, dz] = [drive.x / length, drive.z / length];
    const low = this.contacts.some(
      ({ normal, height }) =>
        normal[1] < STANDS_ON && height < STEP_HEIGHT && normal[0] * dx + normal[2] * dz < -0.1,
    );
    if (!low) return 0;
    const [x, y, z] = this.position;
    if (this.#cast({ x, y, z }, UP, STEP_HEIGHT)) return 0;
    const over = { x, y: y + STEP_HEIGHT, z };
    if (this.#cast(over, { x: dx, y: 0, z: dz }, STEP_DEPTH)) return 0;
    const top = this.#cast(
      { ...over, x: x + dx * STEP_DEPTH, z: z + dz * STEP_DEPTH },
      DOWN,
      STEP_HEIGHT,
    );
    if (!top || Math.abs(top.normal1.y) < STANDS_ON) return 0;
    const rise = STEP_HEIGHT - top.time_of_impact;
    return rise > 0.02 ? rise : 0;
  }

  /** The velocity without what goes into surfaces too steep to stand on. */
  #along(x: number, z: number): [number, number] {
    // Twice: the second of two walls may turn it back into the first.
    for (let pass = 0; pass < 2; pass += 1) {
      for (const { normal } of this.contacts) {
        const flat = Math.hypot(normal[0], normal[2]);
        if (normal[1] >= STANDS_ON || flat < 0.1) continue;
        const [nx, nz] = [normal[0] / flat, normal[2] / flat];
        const into = x * nx + z * nz;
        if (into < 0) [x, z] = [x - into * nx, z - into * nz];
      }
    }
    return [x, z];
  }

  #touches(sole: number): Contact[] {
    const own = this.body.collider(0);
    const contacts: Contact[] = [];
    this.world.contactPairsWith(own, (other) => {
      const what = solidOf(other);
      this.world.contactPair(own, other, (manifold, flipped) => {
        const normal = manifold.normal();
        // Rapier's normal points from the first shape to the second.
        const out = flipped ? 1 : -1;
        for (let i = 0; i < manifold.numSolverContacts(); i += 1) {
          const point = manifold.solverContactPoint(i);
          contacts.push({
            ...what,
            normal: [normal.x * out, normal.y * out, normal.z * out],
            point: [point.x, point.y, point.z],
            height: point.y - sole,
            depth: -manifold.solverContactDist(i),
          });
        }
      });
    });
    return contacts;
  }

  /** The flattest ground it touches or has just under it, if it can stand on it. */
  #standsOn(x: number, y: number, z: number): { normal: Vector; gap: number } | null {
    let best: Vector | null = null;
    for (const { normal } of this.contacts) {
      if (normal[1] >= STANDS_ON && normal[1] > (best?.[1] ?? 0)) best = normal;
    }
    if (best) return { normal: best, gap: 0 };
    const reach = STAND_REACH + CAPSULE_RADIUS * 0.1;
    const from = { x, y: y - CAPSULE_HALF_HEIGHT, z };
    const hit = this.#cast(from, DOWN, reach, this.#sole);
    if (!hit) return null;
    const { x: nx, y: ny, z: nz } = hit.normal1;
    const up = Math.sign(ny);
    if (Math.abs(ny) < STANDS_ON) return null;
    const gap = Math.max(0, hit.time_of_impact - CAPSULE_RADIUS * 0.1);
    return { normal: [nx * up, ny * up, nz * up], gap };
  }

  /** What the capsule (or `shape`) meets within `reach`, itself aside. */
  #cast(
    from: { x: number; y: number; z: number },
    way: { x: number; y: number; z: number },
    reach: number,
    shape: InstanceType<Rapier["Ball"]> | InstanceType<Rapier["Capsule"]> = this.#probe,
  ) {
    return this.world.castShape(
      from,
      UPRIGHT,
      way,
      shape,
      0,
      reach,
      true,
      undefined,
      undefined,
      undefined,
      this.body,
    );
  }

  #groundAt(x: number, y: number, z: number, sole: number): number {
    const ray = new this.rapier.Ray({ x, y, z }, DOWN);
    const reach = CENTRE_ABOVE_FEET + FEET_REACH;
    const hit = this.world.castRay(ray, reach, true, undefined, undefined, undefined, this.body);
    return hit ? y - hit.timeOfImpact : sole;
  }
}
