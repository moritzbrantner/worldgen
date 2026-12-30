import { beforeAll, describe, expect, test } from "bun:test";
import { dirname } from "node:path";
import { CAPSULE_RADIUS, CENTRE_ABOVE_FEET } from "../src/player/body";
import {
  climbSpeed,
  freeSpeed,
  playerBody,
  playerCapsule,
  solidOf,
  STEP_HEIGHT,
  swimSpeed,
  WalkingBody,
  type Drive,
  type SolidData,
} from "../src/player/movement";
import { StuckWatch } from "../src/player/stuck";
import type { Water } from "../src/world/water";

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

type Solids = { desc: unknown; data?: SolidData }[];

/** A level floor whose top is y = 0, `solids` on it, and the player standing at `x`. */
const course = (x: number, ...solids: Solids) => build(x, null, solids);
/** The same under water whose surface is at `level`. */
const pool = (level: number, x: number, ...solids: Solids) =>
  build(x, { level, current: [0, 0] }, solids);

function build(x: number, water: Water | null, solids: Solids) {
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
    // Without its damping, which takes a hundredth of its speed.
    playerBody(R)
      .setTranslation(x, CENTRE_ABOVE_FEET + 0.02, 0)
      .setLinearDamping(0),
  );
  world.createCollider(playerCapsule(R), body);
  const walker = new WalkingBody(R, world, body, () => water);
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
        freeSpeed(walker, drive),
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

  test("gets into no wall, corner or ceiling, however fast it comes", () => {
    const wall = (x: number, z: number, hx: number, hz: number) => ({
      desc: R.ColliderDesc.cuboid(hx, 2, hz).setTranslation(x, 2, z),
      data: { solid: "building" } as SolidData,
    });
    const sprint = { ...EAST, speed: 13 };
    // A corner of two walls, and starts so that its steps end at any place before them.
    for (const from of [0, 0.05, 0.1, 0.15, 0.2]) {
      const { go, walker } = course(from, wall(4, 0, 1, 9), wall(0, 4, 9, 1));
      let [x, z] = [0, 0];
      for (let i = 0; i < 90; i += 1) {
        go({ ...sprint, x: 0.8, z: 0.6 }, STEP);
        [x, z] = [Math.max(x, walker.position[0]), Math.max(z, walker.position[2])];
      }
      expect(x).toBeLessThan(3 - CAPSULE_RADIUS + 0.02);
      expect(z).toBeLessThan(3 - CAPSULE_RADIUS + 0.02);
      expect(x).toBeGreaterThan(3 - CAPSULE_RADIUS - 0.05);
    }
    const ceiling = R.ColliderDesc.cuboid(5, 1, 5).setTranslation(0, 3.1, 0);
    const { go, walker } = course(0, { desc: ceiling, data: { solid: "building" } });
    go(STILL, 0.5);
    let high = 0;
    for (let i = 0; i < 40; i += 1) {
      go({ ...STILL, jump: true }, STEP);
      high = Math.max(high, walker.position[1] + CENTRE_ABOVE_FEET);
    }
    expect(high).toBeLessThan(2.1 + 0.02);
    expect(high).toBeGreaterThan(2.05);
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

describe("the player in water", () => {
  /** How deep a swimmer's feet are while it floats (m). */
  const AFLOAT = 1.3;

  test("falls in, comes up and floats with its head out", () => {
    const { body, walker, go } = pool(20, 0);
    body.setTranslation({ x: 0, y: 30, z: 0 }, true);
    body.setLinvel({ x: 0, y: -15, z: 0 }, true);
    let deepest = 0;
    for (let i = 0; i < 180; i += 1) deepest = Math.max(deepest, go(STILL, STEP).depth);
    expect(deepest).toBeGreaterThan(2);
    expect(deepest).toBeLessThan(8);
    // Up by itself, and as well while it swims on.
    go(EAST, 4);
    expect(walker.swimming).toBe("surface");
    expect(walker.depth).toBeCloseTo(AFLOAT, 1);
    expect(walker.grounded).toBe(false);
  });

  test("swims over the water as fast as it is asked to, however it looks", () => {
    for (const y of [0, 0.5, -0.4]) {
      const { walker, go } = pool(6, 0);
      go({ ...STILL, rise: true }, 4);
      const drive = { ...EAST, x: Math.sqrt(1 - y * y), y };
      const from = go(drive, 2).position[0];
      expect((go(drive, 2).position[0] - from) / 2).toBeCloseTo(swimSpeed(8), 1);
      expect(walker.depth).toBeCloseTo(AFLOAT, 1);
    }
  });

  test("dives where it looks down and comes up again", () => {
    const { walker, go } = pool(12, 0);
    go({ ...STILL, rise: true }, 6);
    go({ ...EAST, x: 0.6, y: -0.8 }, 3);
    expect(walker.swimming).toBe("under");
    expect(walker.depth).toBeGreaterThan(5);
    // Level under water it stays as deep as it is.
    const deep = go(EAST, 2).depth;
    expect(go(EAST, 2).depth).toBeCloseTo(deep, 1);
    // Doing nothing it drifts up slowly; asked to, it comes up.
    const drifted = deep - go(STILL, 2).depth;
    expect(drifted).toBeGreaterThan(0.2);
    expect(drifted).toBeLessThan(1);
    go({ ...EAST, rise: true }, 5);
    expect(walker.swimming).toBe("surface");
  });

  test("drifts with the river, swims against it, and stands in it", () => {
    const current = [0, 1.45] as const;
    const river = (level: number) => build(0, { level, current }, []);
    const { walker, go } = river(6);
    go({ ...STILL, rise: true }, 4);
    const from = go(STILL, 1).position[2];
    expect(go(STILL, 2).position[2] - from).toBeCloseTo(2 * 1.45, 1);
    expect(walker.adrift).toEqual(current);
    // Against it a run gets on, a stroll does not.
    const against = (speed: number) => {
      const start = go({ ...STILL, z: -1, speed }, 2).position[2];
      return (go({ ...STILL, z: -1, speed }, 1).position[2] - start) * -1;
    };
    expect(against(8)).toBeCloseTo(swimSpeed(8) - 1.45, 1);
    expect(against(1.6)).toBeLessThan(0);
    expect(river(1).go(STILL, 2).position[2]).toBeCloseTo(0, 2);
  });

  test("wades more slowly the deeper it is, and swims where it cannot stand", () => {
    const paces = [0, 0.8, 1.2].map((level) => {
      const { walker, go } = pool(level, 0);
      const from = go(EAST, 0.5).position[0];
      expect(go(EAST, 1).swimming).toBeNull();
      return walker.position[0] - from;
    });
    expect(paces[0]).toBeCloseTo(8, 0);
    expect(paces[1]).toBeLessThan(6.8);
    expect(paces[2]).toBeLessThan(5);
    expect(pool(1.6, 0).go(EAST, 1).swimming).toBe("surface");
  });

  test("swims to a shore and walks out of the water, once", () => {
    const { walker, go } = pool(4, -4, slope(20));
    go({ ...STILL, rise: true }, 3);
    let [changes, swam] = [0, true];
    for (let i = 0; i < 10 / STEP; i += 1) {
      go(EAST, STEP);
      if ((walker.swimming !== null) !== swam) changes += 1;
      swam = walker.swimming !== null;
    }
    expect(changes).toBe(1);
    expect(walker.depth).toBe(0);
    expect(walker.grounded).toBe(true);
  });

  test("climbs out of the water by a cliff, and back into it", () => {
    const { walker, go } = pool(4, 0, slope(75));
    go({ ...STILL, rise: true }, 3);
    go(EAST, 6);
    expect(walker.climbing).not.toBeNull();
    expect(walker.depth).toBe(0);
    go({ ...EAST, x: -1 }, 8);
    expect(walker.climbing).toBeNull();
    expect(walker.swimming).not.toBeNull();
  });

  test("jumps out of the water onto a rock beside it, and not from open water", () => {
    const { walker, go } = pool(4, 0, block(4.3));
    go({ ...STILL, rise: true }, 3);
    go({ ...EAST, jump: true }, STEP);
    expect(go(STILL, 0.3).depth).toBeGreaterThan(1);
    go(EAST, 2);
    go({ ...EAST, jump: true }, STEP);
    go(EAST, 1.5);
    expect(walker.grounded).toBe(true);
    expect(feet(walker)).toBeCloseTo(4.3, 1);
  });
});
