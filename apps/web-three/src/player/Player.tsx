import { useEffect, useMemo, useRef } from "react";
import { PointerLockControls } from "@react-three/drei";
import { useFrame, useThree } from "@react-three/fiber";
import { CapsuleCollider, RigidBody, type RapierRigidBody } from "@react-three/rapier";
import * as THREE from "three";
import { benchmarkInput, WALK_SPEED, SPRINT_SPEED, type BenchmarkRoute } from "./benchmarkRoutes";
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

  useEffect(() => {
    const body = rigidBody.current;
    if (!body || !relocate) return;
    const [x, y, z] = relocate.position;
    body.setTranslation({ x, y, z }, true);
    body.setLinvel({ x: 0, y: 0, z: 0 }, true);
    body.wakeUp();
  }, [relocate]);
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
      if (pressed && isEditableTarget(event.target)) return;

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
    const velocity = body.linvel();

    if (position.y < -35) {
      body.setTranslation({ x: spawn[0], y: spawn[1], z: spawn[2] }, true);
      body.setLinvel({ x: 0, y: 0, z: 0 }, true);
      grounded.current = false;
      return;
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
        <CapsuleCollider args={[0.55, 0.35]} friction={0} restitution={0} />
      </RigidBody>
      <PointerLockControls makeDefault selector="[data-world-canvas] canvas" />
    </>
  );
}
