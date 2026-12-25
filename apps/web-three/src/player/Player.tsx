import { useEffect, useMemo, useRef } from "react";
import { PointerLockControls } from "@react-three/drei";
import { useFrame, useThree } from "@react-three/fiber";
import { CapsuleCollider, RigidBody, useRapier, type RapierRigidBody } from "@react-three/rapier";
import * as THREE from "three";
import { benchmarkInput, WALK_SPEED, SPRINT_SPEED, type BenchmarkRoute } from "./benchmarkRoutes";
import { CAPSULE_HALF_HEIGHT, CAPSULE_RADIUS, GROUND_PROBE, playerStatus } from "./body";
import { MENU_TURN, playerControl } from "./control";
import { useCanWalk } from "./input";
import { reviewViewParam, reviewViewRotation } from "../world/reviewView";

type PlayerProps = {
  spawn: [number, number, number];
  onPosition: (position: [number, number, number]) => void;
  /** A scripted route that replaces the keys (`?benchmark=`), or none. */
  benchmark: BenchmarkRoute | null;
  /** Moves the player once per serial: a scoped regeneration rebuilt the ground under it. */
  relocate?: PlayerRelocation;
};

export type PlayerRelocation = { serial: number; position: [number, number, number] };

type KeyState = {
  forward: boolean;
  backward: boolean;
  left: boolean;
  right: boolean;
  sprint: boolean;
};

const INITIAL_KEYS: KeyState = {
  forward: false,
  backward: false,
  left: false,
  right: false,
  sprint: false,
};

function isEditableTarget(target: EventTarget | null): boolean {
  return (
    target instanceof HTMLInputElement ||
    target instanceof HTMLTextAreaElement ||
    // Keys pressed inside the settings menu operate its controls, not the player.
    (target instanceof Element &&
      target.closest("[data-settings-menu], [data-seed-workbench]") !== null)
  );
}

export function Player({ spawn, onPosition, benchmark, relocate }: PlayerProps) {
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
  const grounded = useRef(false);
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
        case "Space":
          if (pressed && !event.repeat) jumpQueued.current = true;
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

  useFrame((state, delta) => {
    const body = rigidBody.current;
    if (!body) return;

    const position = body.translation();
    onPosition([position.x, position.y, position.z]);
    playerStatus.position = [position.x, position.y, position.z];
    playerStatus.holding = holding.current;
    const velocity = body.linvel();

    if (holding.current) {
      const [x, y, z] = spawn;
      body.setGravityScale(0, false);
      body.setTranslation({ x, y, z }, true);
      body.setLinvel({ x: 0, y: 0, z: 0 }, true);
      camera.position.set(x, y + 0.55, z);
      // Anything solid below the spawn, the player's own capsule aside.
      const ray = new rapier.Ray({ x, y, z }, { x: 0, y: -1, z: 0 });
      if (physics.castRay(ray, GROUND_PROBE, true, undefined, undefined, undefined, body)) {
        holding.current = false;
        body.setGravityScale(1, true);
      }
      return;
    }

    if (position.y < -35) {
      body.setTranslation({ x: spawn[0], y: spawn[1], z: spawn[2] }, true);
      body.setLinvel({ x: 0, y: 0, z: 0 }, true);
      grounded.current = false;
      holding.current = true;
      return;
    }

    if (playerControl.turning) {
      camera.rotation.order = "YXZ";
      camera.rotation.y -= MENU_TURN * Math.min(delta, 0.1);
    }

    vectors.forward.set(0, 0, -1).applyQuaternion(camera.quaternion);
    vectors.forward.y = 0;
    vectors.forward.normalize();
    vectors.right.crossVectors(vectors.forward, vectors.up).normalize();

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
      .multiplyScalar(forwardInput)
      .addScaledVector(vectors.right, rightInput);

    if (vectors.movement.lengthSq() > 1) vectors.movement.normalize();

    const speed = route ? route.speed : keys.current.sprint ? SPRINT_SPEED : WALK_SPEED;
    const targetX = vectors.movement.x * speed;
    const targetZ = vectors.movement.z * speed;
    const nextX = THREE.MathUtils.damp(velocity.x, targetX, 14, delta);
    const nextZ = THREE.MathUtils.damp(velocity.z, targetZ, 14, delta);
    let nextY = velocity.y;

    if (jumpQueued.current) {
      if (grounded.current) {
        nextY = 8.8;
        grounded.current = false;
      }
      jumpQueued.current = false;
    }

    body.setLinvel({ x: nextX, y: nextY, z: nextZ }, true);
    camera.position.set(position.x, position.y + 0.55, position.z);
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
        onCollisionEnter={() => {
          grounded.current = true;
        }}
        onCollisionExit={() => {
          grounded.current = false;
        }}
      >
        <CapsuleCollider
          args={[CAPSULE_HALF_HEIGHT, CAPSULE_RADIUS]}
          friction={0}
          restitution={0}
        />
      </RigidBody>
      {canWalk && <PointerLockControls makeDefault selector="[data-world-canvas] canvas" />}
    </>
  );
}
