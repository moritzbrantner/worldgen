import { useEffect, useMemo, useRef } from "react";
import { PointerLockControls } from "@react-three/drei";
import { useFrame, useThree } from "@react-three/fiber";
import {
  CapsuleCollider,
  CoefficientCombineRule,
  RigidBody,
  useBeforePhysicsStep,
  useRapier,
  type RapierRigidBody,
} from "@react-three/rapier";
import * as THREE from "three";
import {
  benchmarkInput,
  SPRINT_SPEED,
  STROLL_SPEED,
  WALK_SPEED,
  type BenchmarkRoute,
} from "./benchmarkRoutes";
import { BED_PROBE, CAPSULE_HALF_HEIGHT, CAPSULE_RADIUS, GROUND_PROBE, playerStatus } from "./body";
import { CollisionView } from "./CollisionView";
import { MENU_TURN, playerControl } from "./control";
import { useCanWalk } from "./input";
import { freeSpeed, WalkingBody, type Drive } from "./movement";
import { Roamer } from "./roam";
import { StuckWatch, type StuckEvent } from "./stuck";
import { CameraBoom, EYES, playerView } from "./view";
import { reviewViewParam, reviewViewRotation } from "../world/reviewView";
import type { Water } from "../world/water";

type PlayerProps = {
  spawn: [number, number, number];
  onPosition: (position: [number, number, number]) => void;
  /** A scripted route that replaces the keys (`?benchmark=`), or none. */
  benchmark: BenchmarkRoute | null;
  /** Moves the player once per serial: a scoped regeneration rebuilt the ground under it. */
  relocate?: PlayerRelocation;
  /** The water at a place, null where there is none. The same function for good. */
  water: (x: number, z: number) => Water | null;
};

export type PlayerRelocation = { serial: number; position: [number, number, number] };

type KeyState = {
  forward: boolean;
  backward: boolean;
  left: boolean;
  right: boolean;
  sprint: boolean;
  stroll: boolean;
  /** Space held: in water it rises. */
  rise: boolean;
};

const INITIAL_KEYS: KeyState = {
  forward: false,
  backward: false,
  left: false,
  right: false,
  sprint: false,
  stroll: false,
  rise: false,
};

/** How far the roam's camera looks down on it (radians). */
const ROAM_PITCH = -0.25;

function isEditableTarget(target: EventTarget | null): boolean {
  return (
    target instanceof HTMLInputElement ||
    target instanceof HTMLTextAreaElement ||
    // Keys pressed inside the settings menu operate its controls, not the player.
    (target instanceof Element &&
      target.closest("[data-settings-menu], [data-seed-workbench]") !== null)
  );
}

export function Player({ spawn, onPosition, benchmark, relocate, water }: PlayerProps) {
  const rigidBody = useRef<RapierRigidBody>(null);
  /** Without a keyboard, a tap must not take a pointer that only Esc gives back. */
  const canWalk = useCanWalk();
  const { world: physics, rapier } = useRapier();
  /**
   * Held at the spawn, without gravity, until Rapier has collision under it (#200). Let go before
   * its chunk's colliders arrived, the body fell through the loading frames' hitches and hit the
   * ground at ~30 m/s, wedged in the heightfield's triangles.
   */
  const holding = useRef(true);

  useEffect(() => {
    const body = rigidBody.current;
    if (!body || !relocate) return;
    const [x, y, z] = relocate.position;
    body.setTranslation({ x, y, z }, true);
    body.setLinvel({ x: 0, y: 0, z: 0 }, true);
    // The relocation stands on ground that has its collision.
    holding.current = false;
    body.setGravityScale(1, true);
    body.wakeUp();
  }, [relocate]);

  useEffect(() => {
    playerStatus.holding = true;
    playerStatus.spawn = [...spawn];
    playerStatus.position = [...spawn];
    playerStatus.spawns += 1;
    window.__worldgenPlayer = playerStatus;
    // The canvas, and so this player, is remounted for each new world.
    return () => {
      // Gone: its body no longer pushes the grass aside (`grassBodies`).
      playerStatus.holding = true;
    };
  }, []);
  const jumpQueued = useRef(false);
  const keys = useRef<KeyState>({ ...INITIAL_KEYS });
  /** The camera's yaw when the orbit route started. */
  const orbitYaw = useRef<number | null>(null);
  const camera = useThree((state) => state.camera);

  // `?look=yaw,pitch` (degrees): a repeatable view direction for captures and
  // routes (#78); the mouse takes over once the pointer is captured.
  useEffect(() => {
    // A review view (#168) looks its way: yaw from +x towards +z, as natively.
    const view = reviewViewParam(window.location.search);
    if (view) {
      const [pitch, yaw] = reviewViewRotation(view);
      camera.rotation.set(pitch, yaw, 0, "YXZ");
      return;
    }
    const look = new URLSearchParams(window.location.search).get("look");
    const [yaw, pitch] = (look ?? "").split(",").map(Number);
    if (look === null || !Number.isFinite(yaw) || !Number.isFinite(pitch)) return;
    camera.rotation.set(
      THREE.MathUtils.degToRad(pitch ?? 0),
      THREE.MathUtils.degToRad(yaw ?? 0),
      0,
      "YXZ",
    );
  }, [camera]);

  const vectors = useMemo(
    () => ({
      forward: new THREE.Vector3(),
      right: new THREE.Vector3(),
      movement: new THREE.Vector3(),
      up: new THREE.Vector3(0, 1, 0),
    }),
    [],
  );

  useEffect(() => {
    const setKey = (event: KeyboardEvent, pressed: boolean) => {
      if (pressed && (!playerControl.enabled || isEditableTarget(event.target))) return;

      switch (event.code) {
        case "KeyW":
          keys.current.forward = pressed;
          break;
        case "KeyS":
          keys.current.backward = pressed;
          break;
        case "KeyA":
          keys.current.left = pressed;
          break;
        case "KeyD":
          keys.current.right = pressed;
          break;
        case "ShiftLeft":
        case "ShiftRight":
          keys.current.sprint = pressed;
          break;
        case "KeyC":
          keys.current.stroll = pressed;
          break;
        case "Space":
          if (pressed && !event.repeat) jumpQueued.current = true;
          keys.current.rise = pressed;
          break;
        case "KeyV":
          if (pressed && !event.repeat) {
            playerView.view = playerView.view === "behind" ? "eyes" : "behind";
          }
          break;
        case "KeyB":
          if (pressed && !event.repeat) playerView.collision = !playerView.collision;
          break;
      }
    };

    const onKeyDown = (event: KeyboardEvent) => setKey(event, true);
    const onKeyUp = (event: KeyboardEvent) => setKey(event, false);
    const onBlur = () => {
      keys.current = { ...INITIAL_KEYS };
      jumpQueued.current = false;
    };

    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onKeyUp);
    window.addEventListener("blur", onBlur);

    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onKeyUp);
      window.removeEventListener("blur", onBlur);
    };
  }, []);

  /** Where the keys or the route send it from this frame on. */
  const wanted = useRef<Drive>({ x: 0, z: 0, speed: 0, jump: false });
  /** The bot of the roam, which picks its own way every physics step. */
  const roamer = useRef<Roamer | null>(null);
  /** What the roam ran into in the last step. */
  const lastStuck = useRef<StuckEvent | null>(null);
  /** The body as Rapier leaves it, the camera behind it, and what holds it up. */
  const walking = useRef<{ walker: WalkingBody; boom: CameraBoom; watch: StuckWatch } | null>(null);
  const walk = (body: RapierRigidBody) => {
    if (walking.current?.walker.body !== body) {
      const watch = new StuckWatch();
      walking.current = {
        walker: new WalkingBody(rapier, physics, body, water),
        boom: new CameraBoom(rapier, physics),
        watch,
      };
      playerStatus.stuck = watch.events;
    }
    return walking.current;
  };

  // Once a physics step, not once a frame: the same walk at every frame rate.
  useBeforePhysicsStep(({ timestep }) => {
    const body = rigidBody.current;
    if (!body || holding.current) return;
    const { walker, watch } = walk(body);
    walker.sense();
    let drive = { ...wanted.current, jump: jumpQueued.current };
    jumpQueued.current = false;
    if (benchmark === "roam") {
      roamer.current ??= new Roamer([spawn[0], spawn[2]], WALK_SPEED);
      playerStatus.roam = roamer.current.report;
      const roaming = roamer.current.step(walker.position, lastStuck.current, timestep);
      // Out of a trap it goes on from where it started.
      if (roaming.trapped) holding.current = true;
      drive = roaming;
      wanted.current = roaming;
    }
    walker.drive(drive, timestep);
    lastStuck.current = watch.step(
      drive,
      timestep,
      walker.position,
      walker.contacts,
      (way) => walker.rise(way),
      freeSpeed(walker, drive),
    );
  });

  useFrame((state, delta) => {
    const body = rigidBody.current;
    if (!body) return;
    const { walker, boom } = walk(body);
    walker.sense();
    const position = walker.position;
    onPosition(position);
    playerStatus.position = position;
    playerStatus.velocity = walker.pace;
    playerStatus.grounded = walker.grounded;
    playerStatus.feet = walker.feet;
    playerStatus.climbing = walker.climbing;
    playerStatus.swimming = walker.swimming;
    playerStatus.adrift = walker.adrift;
    playerStatus.depth = walker.depth;
    playerStatus.contacts = walker.contacts;
    playerStatus.holding = holding.current;

    /** Puts the camera where the player is seen from. */
    const look = () => {
      playerStatus.seen = playerView.view === "behind" && boom.place(camera, position, body, delta);
      if (playerView.view === "eyes") {
        camera.position.set(position[0], position[1] + EYES, position[2]);
      }
    };

    if (holding.current) {
      const [x, y, z] = spawn;
      body.setGravityScale(0, false);
      body.setTranslation({ x, y, z }, true);
      body.setLinvel({ x: 0, y: 0, z: 0 }, true);
      look();
      // Anything solid below the spawn, the player's own capsule aside.
      const ray = new rapier.Ray({ x, y, z }, { x: 0, y: -1, z: 0 });
      const reach = water(x, z) === null ? GROUND_PROBE : BED_PROBE;
      if (physics.castRay(ray, reach, true, undefined, undefined, undefined, body)) {
        holding.current = false;
        body.setGravityScale(1, true);
      }
      return;
    }

    if (position[1] < -35) {
      playerStatus.falls += 1;
      body.setTranslation({ x: spawn[0], y: spawn[1], z: spawn[2] }, true);
      body.setLinvel({ x: 0, y: 0, z: 0 }, true);
      holding.current = true;
      return;
    }

    if (playerControl.turning) {
      camera.rotation.order = "YXZ";
      camera.rotation.y -= MENU_TURN * Math.min(delta, 0.1);
    }

    // On a cliff the keys go by it, not by the camera: up, down and across.
    if (walker.climbing) vectors.forward.set(...walker.climbing).negate();
    else vectors.forward.set(0, 0, -1).applyQuaternion(camera.quaternion);
    /** In water it goes where it looks, up and down as well: this much of its way. */
    const upward = walker.swimming ? vectors.forward.y : 0;
    const level = Math.sqrt(1 - upward * upward);
    vectors.forward.y = 0;
    vectors.forward.normalize();
    vectors.right.crossVectors(vectors.forward, vectors.up).normalize();

    if (benchmark === "roam") {
      const { x, z } = wanted.current;
      if (x !== 0 || z !== 0) {
        // The camera comes round behind it.
        const yaw = Math.atan2(-x, -z);
        const turn = THREE.MathUtils.euclideanModulo(
          yaw - camera.rotation.y + Math.PI,
          2 * Math.PI,
        );
        camera.rotation.set(
          ROAM_PITCH,
          camera.rotation.y + (turn - Math.PI) * (1 - Math.exp(-3 * delta)),
          0,
          "YXZ",
        );
      }
      look();
      return;
    }

    const route = benchmark ? benchmarkInput(benchmark, state.clock.getElapsedTime()) : null;
    if (route && benchmark === "orbit") {
      orbitYaw.current ??= camera.rotation.y;
      camera.rotation.order = "YXZ";
      camera.rotation.y = orbitYaw.current + route.yaw;
    }
    const forwardInput = route
      ? route.forward
      : Number(keys.current.forward) - Number(keys.current.backward);
    const rightInput = route ? route.right : Number(keys.current.right) - Number(keys.current.left);
    vectors.movement
      .copy(vectors.forward)
      .multiplyScalar(level)
      .setY(upward)
      .multiplyScalar(forwardInput)
      .addScaledVector(vectors.right, rightInput);

    if (vectors.movement.lengthSq() > 1) vectors.movement.normalize();

    const { sprint, stroll, rise } = keys.current;
    wanted.current = {
      x: vectors.movement.x,
      y: vectors.movement.y,
      z: vectors.movement.z,
      rise,
      speed: route ? route.speed : sprint ? SPRINT_SPEED : stroll ? STROLL_SPEED : WALK_SPEED,
      jump: false,
    };
    look();
  });

  return (
    <>
      <RigidBody
        ref={rigidBody}
        type="dynamic"
        position={spawn}
        colliders={false}
        canSleep={false}
        ccd
        lockRotations
        linearDamping={0.15}
      >
        <CapsuleCollider
          args={[CAPSULE_HALF_HEIGHT, CAPSULE_RADIUS]}
          friction={0}
          frictionCombineRule={CoefficientCombineRule.Min}
          restitution={0}
        />
      </RigidBody>
      <CollisionView />
      {canWalk && <PointerLockControls makeDefault selector="[data-world-canvas] canvas" />}
    </>
  );
}
