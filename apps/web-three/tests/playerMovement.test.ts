import { beforeAll, describe, expect, test } from "bun:test";
import { dirname } from "node:path";
import { CENTRE_ABOVE_FEET } from "../src/player/body";
import {
  climbSpeed,
  playerCapsule,
  solidOf,
  STEP_HEIGHT,
  WalkingBody,
  type Drive,
  type SolidData,
} from "../src/player/movement";
import { StuckWatch } from "../src/player/stuck";

// Rapier as `@react-three/rapier` loads it (a transitive dependency).
// Its types come with the wrapper only, whose context the page's code takes them from.
let R: any;

beforeAll(async () => {
  const wrapper = dirname(Bun.resolveSync("@react-three/rapier", import.meta.dir));
  R = (await import(Bun.resolveSync("@dimforge/rapier3d-compat", wrapper))).default;
  await R.init();
});

const STEP = 1 / 60;
const STILL: Drive = { x: 0, z: 0, speed: 0, jump: false };
const EAST: Drive = { x: 1, z: 0, speed: 8, jump: false };

/** A level floor whose top is y = 0, `solids` on it, and the player standing at `x`. */
function course(x: number, ...solids: { desc: unknown; data?: SolidData }[]) {
  const world = new R.World({ x: 0, y: -24, z: 0 });
  world.timestep = STEP;
  const fixed = (desc: unknown, data?: SolidData) => {
    const body = world.createRigidBody(R.RigidBodyDesc.fixed());
    if (data) body.userData = data;
    world.createCollider(desc, body);
  };
  fixed(R.ColliderDesc.cuboid(200, 1, 200).setTranslation(0, -1, 0), { solid: "ground" });
  for (const { desc, data } of solids) fixed(desc, data);
  const body = world.createRigidBody(
    R.RigidBodyDesc.dynamic()
      .setTranslation(x, CENTRE_ABOVE_FEET + 0.02, 0)
      .setCanSleep(false)
      .lockRotations(),
  );
  world.createCollider(playerCapsule(R), body);
  const walker = new WalkingBody(R, world, body);
  const watch = new StuckWatch();
  walker.sense();
  const go = (drive: Drive, seconds: number) => {
    for (let i = 0; i < Math.round(seconds / STEP); i += 1) {
      walker.drive(drive, STEP);
      world.step();
      walker.sense();
      watch.step(
        drive,
        STEP,
        walker.position,
        walker.contacts,
        (way) => walker.rise(way),
        walker.climbing ? climbSpeed(drive.speed) : 0,
      );
    }
    return walker;
  };
  return { world, body, walker, watch, go };
}

/** A block of `height` from x = 2 on. */
const block = (height: number) => ({
  desc: R.ColliderDesc.cuboid(20, height / 2, 20).setTranslation(22, height / 2, 0),
  data: { solid: "building" } as SolidData,
});

/** A slope of `degrees` rising from x = 2 on, `long` metres along it, level ground on top. */
function slope(degrees: number, long = 30, solid: SolidData["solid"] = "ground") {
  const angle = (degrees * Math.PI) / 180;
  const [x, y] = [2 + long * Math.cos(angle), long * Math.sin(angle)];
  const end = x + 30;
  const points = [2, 0, x, y, end, y, end, -1, 2, -1];
  const sides = [-20, 20].flatMap((z) =>
    [0, 2, 4, 6, 8].flatMap((i) => [points[i] ?? 0, points[i + 1] ?? 0, z]),
  );
  return {
    desc: R.ColliderDesc.convexHull(new Float32Array(sides)),
    data: { solid } as SolidData,
  };
}

const feet = (walker: WalkingBody) => walker.position[1] - CENTRE_ABOVE_FEET;

describe("the player's body", () => {
  test("goes as fast as it is asked to, on the ground and along a wall", () => {
    const { go } = course(0);
    go(EAST, 1);
    expect(go({ ...EAST, speed: 1.6 }, 1).pace[0]).toBeCloseTo(1.6, 1);
    expect(go(EAST, 1).pace[0]).toBeCloseTo(8, 1);
    // Leaning into a wall at 45 degrees, it slides along at that share.
    const wall = course(1.6, block(3));
    const along = wall.go({ x: Math.SQRT1_2, z: Math.SQRT1_2, speed: 8, jump: false }, 1);
    expect(along.pace[2]).toBeCloseTo(8 * Math.SQRT1_2, 1);
  });

  test("stands still on a slope", () => {
    const { go, body } = course(0, slope(40));
    body.setTranslation({ x: 8, y: 8, z: 0 }, true);
    const from = [...go(STILL, 1).position];
    const { position, grounded } = go(STILL, 2);
    expect(grounded).toBe(true);
    expect(Math.hypot(position[0] - from[0]!, position[1] - from[1]!)).toBeLessThan(0.02);
  });

  test("goes up what it can stand on, at its speed along the ground", () => {
    const climb = course(0, slope(45));
    climb.go(EAST, 1);
    const before = feet(climb.walker);
    expect(feet(climb.go(EAST, 1)) - before).toBeCloseTo(8 * Math.SQRT1_2, 0);
  });

  test("climbs a cliff at its own pace and walks on over its edge", () => {
    for (const degrees of [65, 75, 80]) {
      const { go, watch } = course(0, slope(degrees, 6));
      go(EAST, 1);
      const face = go(EAST, 1).climbing!;
      expect((Math.acos(face[1]) * 180) / Math.PI).toBeCloseTo(degrees, 0);
      const before = [...go(EAST, STEP).position];
      const { position } = go(EAST, 1);
      const went = Math.hypot(position[0] - before[0]!, position[1] - before[1]!);
      expect(went).toBeCloseTo(climbSpeed(8), 1);
      const top = go(EAST, 3);
      expect(top.climbing).toBeNull();
      expect(top.grounded).toBe(true);
      expect(feet(top)).toBeCloseTo(6 * Math.sin((degrees * Math.PI) / 180), 1);
      expect(watch.events).toEqual([]);
    }
  });

  test("hangs on a cliff, goes across it, and down it to the ground", () => {
    const { go, walker } = course(0, slope(75, 12));
    go(EAST, 4);
    const hung = [...go(STILL, 0.5).position];
    const still = go(STILL, 2);
    expect(still.climbing).not.toBeNull();
    expect(Math.hypot(...still.position.map((v, i) => v - hung[i]!))).toBeLessThan(0.02);
    // The figure's feet are on the face, a leg's length down it.
    const [x, y] = still.feet;
    const angle = (75 * Math.PI) / 180;
    expect((x - 2) * Math.sin(angle) - y * Math.cos(angle)).toBeCloseTo(0, 1);
    expect(y).toBeLessThan(hung[1]! - 0.7);

    go({ x: 0, z: 1, speed: 8, jump: false }, 1);
    expect(walker.climbing).not.toBeNull();
    expect(walker.position[2] - hung[2]!).toBeCloseTo(climbSpeed(8), 0);
    expect(walker.position[1]).toBeCloseTo(hung[1]!, 1);

    const back = go({ x: -1, z: 0, speed: 8, jump: false }, 6);
    expect(back.climbing).toBeNull();
    expect(back.position[0]).toBeLessThan(1);
    expect(feet(back)).toBeCloseTo(0, 1);
  });

  test("lets go of a cliff with a jump", () => {
    const { go } = course(0, slope(75, 12));
    const high = go(EAST, 4).position[1];
    const off = go({ ...STILL, jump: true }, STEP);
    expect(off.climbing).toBeNull();
    expect(off.velocity[0]).toBeLessThan(-2);
    const down = go(STILL, 2);
    expect(down.position[1]).toBeLessThan(high - 2);
    expect(down.climbing).toBeNull();
  });

  test("climbs no wall, no roof and no trunk", () => {
    for (const solid of [slope(86, 6), slope(75, 6, "building"), slope(75, 6, "tree")]) {
      const { go, watch } = course(0, solid);
      expect(feet(go(EAST, 3))).toBeLessThan(0.3);
      expect(watch.events.map(({ kind }) => kind)).toEqual(["wall"]);
    }
  });

  test("does not take off over a crest", () => {
    // Up a slope and down the other side.
    const roof = new Float32Array([2, 0, -9, 2, 0, 9, 8, 3, -9, 8, 3, 9, 14, 0, -9, 14, 0, 9]);
    const { go, walker } = course(0, { desc: R.ColliderDesc.convexHull(roof) });
    let aloft = 0;
    while (walker.position[0] < 15) {
      go(EAST, STEP);
      if (!walker.grounded) aloft += 1;
    }
    expect(aloft).toBeLessThan(3);
  });

  test("steps up a stair and not a table", () => {
    const stair = course(0, block(STEP_HEIGHT - 0.05));
    const up = stair.go(EAST, 1.5);
    expect(up.position[0]).toBeGreaterThan(8);
    expect(feet(up)).toBeCloseTo(STEP_HEIGHT - 0.05, 1);
    expect(stair.watch.events).toEqual([]);

    const table = course(0, block(0.8));
    expect(table.go(EAST, 1.5).position[0]).toBeLessThan(2);
    expect(table.watch.events.map(({ kind }) => kind)).toEqual(["wall"]);
    expect(table.watch.events[0]?.against[0]?.solid).toBe("building");
  });

  test("jumps from the ground only", () => {
    const { go } = course(0);
    go(STILL, 0.5);
    const up = go({ ...STILL, jump: true }, STEP);
    expect(up.grounded).toBe(false);
    const high = feet(go({ ...STILL, jump: true }, 0.35));
    expect(high).toBeGreaterThan(1.3);
    expect(high).toBeLessThan(1.8);
    expect(feet(go(STILL, 1))).toBeCloseTo(0, 1);
  });

  test("says which model it touches", () => {
    const { world, go } = course(0);
    const body = world.createRigidBody(R.RigidBodyDesc.fixed());
    const first = world.createCollider(
      R.ColliderDesc.cylinder(3, 0.4).setTranslation(-5, 3, 0),
      body,
    );
    const second = world.createCollider(
      R.ColliderDesc.cylinder(3, 0.4).setTranslation(3, 3, 0),
      body,
    );
    const models = new Map([
      [first.handle, "tree:1:1"],
      [second.handle, "tree:2:3"],
    ]);
    body.userData = { solid: "tree", models } satisfies SolidData;
    expect(solidOf(second)).toEqual({ solid: "tree", model: "tree:2:3" });
    const { contacts } = go(EAST, 1);
    const trunk = contacts.find(({ solid }) => solid === "tree");
    expect(trunk?.model).toBe("tree:2:3");
    // Out of the trunk, towards the player.
    expect(trunk?.normal[0]).toBeLessThan(-0.9);
  });
});
