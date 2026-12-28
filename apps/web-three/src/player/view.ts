import type { RapierRigidBody } from "@react-three/rapier";
import { Vector3, type Quaternion } from "three";
import { parseBenchmarkRoute } from "./benchmarkRoutes";
import { solidOf, type PhysicsWorld, type Rapier } from "./movement";

/**
 * How the player is seen: from behind, as a figure walking the world, or through its own eyes. Not
 * React state: keys change it and frames read it.
 */
export type PlayerView = "behind" | "eyes";

/** The eyes above the capsule's centre, and the point the camera behind turns about (m). */
export const EYES = 0.55;
const PIVOT = 0.65;
/** The camera behind: how far back and how far over the right shoulder (m). */
const BACK = 3.4;
const SHOULDER = 0.35;
/** The space it keeps from walls and ground (m). */
const CAMERA_RADIUS = 0.2;
/** Nearer than this the figure would fill the picture, so it is not drawn (m). */
const FIGURE_NEAR = 0.7;
/** How quickly it moves back out once nothing is behind it (1/s); in, it goes at once. */
const EASE_OUT = 6;

/**
 * The view a page starts with: `?camera=behind` or `?camera=eyes`; without it from behind, but
 * through the eyes where the address fixes the picture (`?view=`, `?look=` and the scripted
 * benchmarks, whose captures and numbers stay comparable; the roam is there to be watched).
 */
export function initialView(search: string): PlayerView {
  const query = new URLSearchParams(search);
  const asked = query.get("camera");
  if (asked === "behind" || asked === "eyes") return asked;
  const route = parseBenchmarkRoute(query.get("benchmark"));
  const fixed = query.has("view") || query.has("look") || (route !== null && route !== "roam");
  return fixed ? "eyes" : "behind";
}

export const playerView = {
  view: (typeof window === "undefined"
    ? "behind"
    : initialView(window.location.search)) as PlayerView,
  /** Whether the collision shapes round the player are drawn over the picture (`?collision=1`). */
  collision:
    typeof window !== "undefined" &&
    new URLSearchParams(window.location.search).get("collision") === "1",
};

/** The camera behind the player, kept out of walls and the ground by casting a ball back to it. */
export class CameraBoom {
  #reach = BACK;
  readonly #back = new Vector3();
  readonly #right = new Vector3();
  readonly #pivot = new Vector3();
  readonly #ball: InstanceType<Rapier["Ball"]>;

  constructor(
    rapier: Rapier,
    readonly world: PhysicsWorld,
  ) {
    this.#ball = new rapier.Ball(CAMERA_RADIUS);
  }

  /**
   * Puts `camera` behind the capsule at `centre`, looking the way it is turned; true while the
   * figure is far enough from it to be drawn.
   */
  place(
    camera: { position: Vector3; quaternion: Quaternion },
    centre: readonly [number, number, number],
    body: RapierRigidBody,
    seconds: number,
  ): boolean {
    this.#pivot.set(centre[0], centre[1] + PIVOT, centre[2]);
    this.#right.set(1, 0, 0).applyQuaternion(camera.quaternion);
    this.#back
      .set(0, 0, 1)
      .applyQuaternion(camera.quaternion)
      .multiplyScalar(BACK)
      .addScaledVector(this.#right, SHOULDER);
    const length = this.#back.length();
    this.#back.divideScalar(length);
    const hit = this.world.castShape(
      this.#pivot,
      { x: 0, y: 0, z: 0, w: 1 },
      this.#back,
      this.#ball,
      0,
      length,
      true,
      undefined,
      undefined,
      undefined,
      body,
      // A trunk passes behind it in a moment; coming in for each would make the picture jump.
      (collider) => solidOf(collider).solid !== "tree",
    );
    const free = hit ? hit.time_of_impact : length;
    this.#reach =
      free < this.#reach ? free : free + (this.#reach - free) * Math.exp(-EASE_OUT * seconds);
    camera.position.copy(this.#pivot).addScaledVector(this.#back, this.#reach);
    return this.#reach > FIGURE_NEAR;
  }
}
