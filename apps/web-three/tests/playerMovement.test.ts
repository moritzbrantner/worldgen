import { beforeAll, describe, expect, test } from "bun:test";
import { dirname } from "node:path";
import { CENTRE_ABOVE_FEET } from "../src/player/body";
import {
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
      watch.step(drive, STEP, walker.position, walker.contacts, (way) => walker.rise(way));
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

/** A slope of `degrees` rising from x = 2 on, 30 m along it. */
function slope(degrees: number) {
  const angle = (degrees * Math.PI) / 180;
  const [x, y] = [2 + 30 * Math.cos(angle), 30 * Math.sin(angle)];
  const points = [2, 0, -20, 2, 0, 20, x, y, -20, x, y, 20, x, -1, -20, x, -1, 20];
  return {
    desc: R.ColliderDesc.convexHull(new Float32Array(points)),
    data: { solid: "ground" } as SolidData,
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

  test("goes up what it can stand on, at its speed along the ground, and no cliff", () => {
    const climb = course(0, slope(45));
    climb.go(EAST, 1);
    const before = feet(climb.walker);
    expect(feet(climb.go(EAST, 1)) - before).toBeCloseTo(8 * Math.SQRT1_2, 0);

    const cliff = course(0, slope(75));
    expect(feet(cliff.go(EAST, 3))).toBeLessThan(0.3);
    expect(cliff.watch.events.map(({ kind }) => kind)).toContain("cliff");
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
    body.userData = { solid: "tree", models: ["tree:1:1", "tree:2:3"] } satisfies SolidData;
    world.createCollider(R.ColliderDesc.cylinder(3, 0.4).setTranslation(-5, 3, 0), body);
    const second = world.createCollider(
      R.ColliderDesc.cylinder(3, 0.4).setTranslation(3, 3, 0),
      body,
    );
    expect(solidOf(second)).toEqual({ solid: "tree", model: "tree:2:3" });
    const { contacts } = go(EAST, 1);
    const trunk = contacts.find(({ solid }) => solid === "tree");
    expect(trunk?.model).toBe("tree:2:3");
    // Out of the trunk, towards the player.
    expect(trunk?.normal[0]).toBeLessThan(-0.9);
  });
});
