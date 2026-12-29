import { afterEach, describe, expect, test } from "bun:test";
import { playerStatus, WALKER_FLOATS, walkers } from "../src/player/body";
import { heightfieldEdges, hullEdges, meshEdges } from "../src/player/collisionEdges";
import type { Contact, Drive } from "../src/player/movement";
import { Roamer, spiral } from "../src/player/roam";
import { StuckWatch, type StuckEvent } from "../src/player/stuck";
import { initialView } from "../src/player/view";

const STEP = 1 / 60;

function contact(normal: [number, number, number], solid: Contact["solid"] = "rock"): Contact {
  return { solid, model: null, normal, point: [0, 0, 0], height: 1, depth: 0 };
}

describe("the stuck watch", () => {
  const drive: Drive = { x: 1, z: 0, speed: 8, jump: false };

  test("says nothing while the player gets on, or stands", () => {
    const watch = new StuckWatch();
    for (let i = 0; i < 200; i += 1) watch.step(drive, STEP, [i * 8 * STEP, 0, 0], []);
    for (let i = 0; i < 200; i += 1) watch.step({ ...drive, x: 0 }, STEP, [30, 0, 0], []);
    expect(watch.events).toEqual([]);
  });

  test("names what holds it, each place once", () => {
    const held = (contacts: Contact[], rise = 0, climbs = 0) => {
      const watch = new StuckWatch();
      for (let i = 0; i < 300; i += 1) {
        // A corner's contacts come and go.
        watch.step(drive, STEP, [0, 0, 0], i % 2 ? contacts : [], () => rise, climbs);
      }
      expect(watch.events.length).toBe(1);
      return watch.events[0]?.kind;
    };
    expect(held([contact([-1, 0, 0])])).toBe("wall");
    // Ground at 72 degrees is there to climb, a roof is not.
    expect(held([contact([-0.95, 0.3, 0], "ground")])).toBe("climb");
    expect(held([contact([-0.95, 0.3, 0], "building")])).toBe("wall");
    expect(held([contact([-1, 0, 0])], 0.2)).toBe("step");
    // The ground under it does not stand against it.
    expect(held([contact([0, 1, 0], "ground")])).toBe("snag");
    // A rock juts out over the cliff it climbs: a roof, though it does not stand against its way.
    const cliff = contact([-0.95, 0.3, 0], "ground");
    expect(held([cliff, contact([0, -1, 0])], 0, 1.6)).toBe("wall");
    expect(held([cliff], 0, 1.6)).toBe("climb");
  });
});

describe("the roam", () => {
  test("goes round its start in a widening square", () => {
    const steps = Array.from({ length: 8 }, (_, i) => spiral(i).join(","));
    expect(steps).toEqual(["1,0", "1,1", "0,1", "-1,1", "-1,0", "-1,-1", "0,-1", "1,-1"]);
    const seen = new Set(Array.from({ length: 400 }, (_, i) => spiral(i).join(",")));
    expect(seen.size).toBe(400);
  });

  const stuck: StuckEvent = { kind: "wall", at: [0, 0, 0], wanted: [1, 0], against: [] };

  test("reaches its waypoints over open ground", () => {
    const roamer = new Roamer([0, 0], 8);
    const at: [number, number, number] = [0, 0, 0];
    for (let i = 0; i < 60 * 60; i += 1) {
      const { x, z, speed } = roamer.step(at, null, STEP);
      at[0] += x * speed * STEP;
      at[2] += z * speed * STEP;
    }
    expect(roamer.report.reached).toBeGreaterThan(20);
    expect(roamer.report.missed).toEqual([]);
  });

  test("tries round an obstacle, and calls it a trap only where nothing frees it", () => {
    const trapped = new Roamer([0, 0], 8);
    let traps = 0;
    for (let i = 0; i < 60 * 40; i += 1) {
      if (trapped.step([0, 0, 0], stuck, STEP).trapped) traps += 1;
    }
    expect(traps).toBe(trapped.report.traps.length);
    expect(traps).toBeGreaterThan(0);

    // Held on the way there, free to turn back: the waypoint is missed, and that is no trap.
    const held = new Roamer([0, 0], 8);
    const at: [number, number, number] = [0, 0, 0];
    for (let i = 0; i < 60 * 20 && held.report.missed.length === 0; i += 1) {
      const { x, speed } = held.step(at, stuck, STEP);
      at[0] = Math.min(0, at[0] + x * speed * STEP);
    }
    expect(held.report.missed[0]?.why).toBe("blocked");
    expect(held.report.traps).toEqual([]);
  });
});

describe("the player's figure", () => {
  afterEach(() => {
    playerStatus.holding = true;
    playerStatus.seen = false;
  });

  test("is drawn while it is seen from outside", () => {
    playerStatus.feet = [1, 2, 3];
    playerStatus.velocity = [4, 0, 5];
    playerStatus.grounded = true;
    playerStatus.seen = true;
    expect(walkers().length).toBe(0);
    playerStatus.holding = false;
    expect(walkers().length).toBe(WALKER_FLOATS);
    expect(Array.from(walkers())).toEqual([1, 2, 3, 4, 0, 5, 1, 0, 0, 0, 0]);
    playerStatus.grounded = false;
    playerStatus.climbing = [0, 0.25, -1];
    expect(Array.from(walkers())).toEqual([1, 2, 3, 4, 0, 5, 0, 0, 0.25, -1, 0]);
    playerStatus.climbing = null;
    for (const [swims, packed] of [
      ["surface", 1],
      ["under", 2],
      [null, 0],
    ] as const) {
      playerStatus.swimming = swims;
      expect(walkers()[WALKER_FLOATS - 1]).toBe(packed);
    }
    playerStatus.seen = false;
    expect(walkers().length).toBe(0);
  });

  test("the camera is behind it unless the address fixes the picture", () => {
    expect(initialView("")).toBe("behind");
    expect(initialView("?benchmark=roam")).toBe("behind");
    for (const fixed of ["?view=1,2,3,4", "?look=0,10", "?benchmark=walk", "?camera=eyes"]) {
      expect(initialView(fixed)).toBe("eyes");
    }
    expect(initialView("?look=0,10&camera=behind")).toBe("behind");
  });
});

describe("the collision view's lines", () => {
  test("a box has its twelve edges, not its faces' diagonals", () => {
    const vertices = new Float32Array(
      [0, 1].flatMap((x) => [0, 1].flatMap((y) => [0, 1].flatMap((z) => [x, y, z]))),
    );
    const quads = [
      [0, 1, 3, 2],
      [4, 6, 7, 5],
      [0, 4, 5, 1],
      [2, 3, 7, 6],
      [0, 2, 6, 4],
      [1, 5, 7, 3],
    ];
    const indices = new Uint32Array(quads.flatMap(([a, b, c, d]) => [a!, b!, c!, a!, c!, d!]));
    expect(meshEdges(vertices, indices).length / 6).toBe(12);
    // A hull comes without triangles, and with points inside it.
    const cloud = new Float32Array([...vertices, 0.5, 0.5, 0.5]);
    expect(hullEdges(cloud).length / 6).toBe(12);
  });

  test("a heightfield's cells are split as Rapier splits them", () => {
    // One cell, its corner at (x1, z0) up: that is column 1, row 0.
    const edges = heightfieldEdges(1, 1, new Float32Array([0, 0, 5, 0]), { x: 2, y: 1, z: 2 });
    expect(edges.length / 6).toBe(5);
    const lines = Array.from({ length: 5 }, (_, i) => Array.from(edges.slice(i * 6, i * 6 + 6)));
    expect(lines).toContainEqual([-1, 0, 1, 1, 5, -1]);
  });
});
