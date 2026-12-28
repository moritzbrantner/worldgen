import type { RapierCollider, RapierContext, RapierRigidBody } from "@react-three/rapier";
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
  /** Per collider of the body, in order, which model it is (`tree:3:1`, `rock:12`). */
  models?: readonly string[];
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
};

/** Upwards at the start of a jump (m/s). */
export const JUMP_SPEED = 8.8;
/** How quickly the body takes the wanted speed (1/s). */
const RESPONSE = 14;
/**
 * The steepest ground it can stand on and scramble up: 60 degrees, as its normal's upward share.
 * Games stop at 45 to 50, but the generated valleys have walls of 50 to 60 all round.
 */
export const STANDS_ON = Math.cos((60 * Math.PI) / 180);
/** A rise people step up without thinking (m): a stair's tread, a kerb, a door sill. */
export const STEP_HEIGHT = 0.35;
/**
 * How much room a step up needs (m), more than a slope it cannot stand on leaves, and how fast it
 * goes up one (m/s).
 */
const STEP_DEPTH = 0.3;
const LIFT = 4;
/** How far under the capsule still counts as standing (m), as on the way over a crest. */
const STAND_REACH = 0.2;
/** How fast it comes back down onto ground that falls away (m/s). */
const SNAP = 10;
/** How quickly {@link WalkingBody.pace} follows (1/s): over a few physics steps. */
const PACE = 15;
/** Hung between steep surfaces this long (s), it can push off again as from the ground. */
const PROPPED = 0.25;
/** How far below the capsule the figure's feet reach for the ground, as on a slope (m). */
const FEET_REACH = 0.3;

const UPRIGHT = { x: 0, y: 0, z: 0, w: 1 };
const DOWN = { x: 0, y: -1, z: 0 };
const UP = { x: 0, y: 1, z: 0 };

type Vector = [number, number, number];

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
  const body = collider.parent();
  const data = body?.userData as SolidData | undefined;
  if (!body || !data?.solid) return { solid: "unknown", model: null };
  let model: string | null = null;
  if (data.models) {
    for (let i = 0; i < body.numColliders(); i += 1) {
      if (body.collider(i).handle === collider.handle) model = data.models[i] ?? null;
    }
  }
  return { solid: data.solid, model };
}

function damp(from: number, to: number, seconds: number): number {
  return to + (from - to) * Math.exp(-RESPONSE * seconds);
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
  contacts: Contact[] = [];
  /** Where the figure's feet go: the ground under the capsule when it stands, else its foot. */
  feet: Vector = [0, 0, 0];
  /** The ground it stands on: its normal, and how far under the capsule it is (m). */
  #ground: { normal: Vector; gap: number } | null = null;
  /** On its way up from a jump, when the ground it left is no ground to stand on. */
  #rising = false;
  /** How long it has hung between surfaces too steep to stand on (s). */
  #propped = 0;
  /** Where it was when last driven. */
  #was: Vector | null = null;
  readonly #sole: InstanceType<Rapier["Ball"]>;
  readonly #probe: InstanceType<Rapier["Capsule"]>;

  constructor(
    readonly rapier: Rapier,
    readonly world: PhysicsWorld,
    readonly body: RapierRigidBody,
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
    if (velocity.y < JUMP_SPEED / 4) this.#rising = false;
    const ground = this.#rising ? null : this.#standsOn(x, y, z);
    if (ground) this.#propped = 0;
    this.grounded = ground !== null || this.#propped > PROPPED;
    this.#ground = ground;
    this.feet = [x, ground ? this.#groundAt(x, y, z, sole) : sole, z];
  }

  /**
   * Asks the body to go `drive`'s way for a physics step of `seconds`, as character
   * controllers do (Unity's and Unreal's slope limit, step offset and ground snapping). On ground
   * it can stand on it goes along the ground, without gravity, so it neither creeps down a slope
   * nor flies off a crest. It does not push into what is steeper: pushed at 8 m/s, a cliff would
   * send it up. A rise no higher than {@link STEP_HEIGHT} lifts it.
   */
  drive(drive: Drive, seconds: number): void {
    this.#measure(seconds);
    const jumps = drive.jump && this.grounded;
    const stands = this.grounded && !jumps;
    let [x, z] = [drive.x * drive.speed, drive.z * drive.speed];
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
    this.body.setLinvel({ x, y, z }, true);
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
