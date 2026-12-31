// Walks the page's own player (`src/player/movement.ts`) in and out of every generated house round
// the start, through the farmhouses' inner passage and against a wall and a table, over the generated
// ground, without a browser or a GPU. Run after build:wasm.
//
//   bun scripts/walk-interiors.ts [SEED ...]
//   bun scripts/walk-interiors.ts --house-view      a house's place, for walk-smoke.py
//
// It exits non-zero when the player does not get there, loses more than half a second on the way at
// any gait, gets stuck, or gets deeper than `TOUCH` into a house.
import assert from "node:assert/strict";
import { initSync, generate_chunk } from "../src/generated/worldgen_wasm/worldgen_wasm";
import { terrainHeightfield } from "../src/world/terrainHeightfield";
import { CENTRE_ABOVE_FEET } from "../src/player/body";
import { playerBody, playerCapsule, STANDS_ON, WalkingBody } from "../src/player/movement";
import { StuckWatch } from "../src/player/stuck";
import { addSolid, buildingPlacements } from "../src/world/sceneryColliders";

const { default: R } = await import(
  Bun.resolveSync(
    "@dimforge/rapier3d-compat",
    Bun.resolveSync("@react-three/rapier", import.meta.dir),
  )
);
await R.init();
initSync({
  module: await Bun.file(
    new URL("../src/generated/worldgen_wasm/worldgen_wasm_bg.wasm", import.meta.url),
  ).arrayBuffer(),
});
const GRID = { size: 64, resolution: 32 };
// The keyboard smoke needs an actual placement after terrain or settlement changes.
if (process.argv.includes("--house-view")) {
  for (let radius = 0; radius <= 5; radius++) {
    for (let z = -radius; z <= radius; z++)
      for (let x = -radius; x <= radius; x++) {
        if (Math.max(Math.abs(x), Math.abs(z)) !== radius) continue;
        const chunk = generate_chunk("green hills", { x, z }, GRID, []);
        for (const b of chunk.buildings) {
          if (b.plan !== "house") continue;
          const [cx, cy, cz] = b.position;
          const dx = Math.sin(b.yaw),
            dz = Math.cos(b.yaw);
          const facing = (((270 - (b.yaw * 180) / Math.PI) % 360) + 360) % 360;
          console.log(
            JSON.stringify({
              cx,
              cz,
              dx,
              dz,
              standing: cy + CENTRE_ABOVE_FEET,
              view: [cx + 5 * dx, cz + 5 * dz, facing, 0].join(","),
            }),
          );
          process.exit(0);
        }
      }
  }
  throw new Error("No generated house near spawn");
}

const STEP = 1 / 60;
/** How deep a body may get into a wall or a piece of furniture (m). */
const TOUCH = 0.05;
/** How much longer than its way takes at its speed the player may need (s): starting, and corners. */
const LOST = 0.5;
/** A point of a plan's floor: along its width, and towards its door. */
type Spot = readonly [number, number];

type Chunk = ReturnType<typeof generate_chunk>;
type Building = Chunk["buildings"][number];

/** A house on its ground with the player before its door. */
function visit(b: Building, chunk: Chunk, chunkAt: (dx: number, dz: number) => Chunk) {
  const [cx, cy, cz] = b.position as [number, number, number];
  const [sin, cos] = [Math.sin(b.yaw), Math.cos(b.yaw)];
  const world = new R.World({ x: 0, y: -24, z: 0 });
  world.timestep = STEP;
  // With the ground round its chunk: a doorstep can lie past the edge.
  for (let dz = -1; dz <= 1; dz++)
    for (let dx = -1; dx <= 1; dx++) {
      const hf = terrainHeightfield(chunkAt(dx, dz));
      const desc = R.ColliderDesc.heightfield(hf.rows, hf.columns, hf.heights, hf.scale);
      const ground = world.createRigidBody(R.RigidBodyDesc.fixed());
      ground.userData = { solid: "ground" };
      world.createCollider(desc.setTranslation(...hf.position), ground);
    }
  for (const placement of buildingPlacements(chunk)) addSolid(R, world, placement);
  const body = world.createRigidBody(playerBody(R));
  world.createCollider(playerCapsule(R), body);
  const walker = new WalkingBody(R, world, body);
  const watch = new StuckWatch();
  /** Where the player is on the plan's floor, and its feet above it. */
  const at = () => {
    const [x, y, z] = walker.position;
    return {
      u: (x - cx) * cos - (z - cz) * sin,
      v: (x - cx) * sin + (z - cz) * cos,
      feet: y - cy - CENTRE_ABOVE_FEET,
    };
  };
  let deepest = 0;
  const step = (u: number, v: number, speed: number) => {
    const drive = { x: u * cos + v * sin, z: -u * sin + v * cos, speed, jump: false };
    walker.drive(drive, STEP);
    world.step();
    walker.sense();
    // What it stands on it lands on, as deep as a step takes it.
    for (const { solid, depth, normal } of walker.contacts) {
      if (solid === "building" && normal[1] < STANDS_ON) deepest = Math.max(deepest, depth);
    }
    watch.step(drive, STEP, walker.position, walker.contacts, (way) => walker.rise(way));
  };
  /** Puts it down on a spot and lets it come to rest. */
  const put = ([u, v]: Spot, height: number) => {
    const [x, z] = [cx + cos * u + sin * v, cz - sin * u + cos * v];
    body.setTranslation({ x, y: cy + height + CENTRE_ABOVE_FEET, z }, true);
    body.setLinvel({ x: 0, y: 0, z: 0 }, true);
    walker.sense();
    for (let i = 0; i < 60; i++) step(0, 0, 0);
  };
  /** Runs it from spot to spot; how long it took beyond the way at its speed (s). */
  const run = (way: readonly Spot[], speed: number): number => {
    let [lost, from] = [0, at()];
    for (const [u, v] of way) {
      const free = Math.hypot(u - from.u, v - from.v) / speed;
      let seconds = 0;
      // As near as the next step at that speed gets it.
      const near = Math.max(0.1, speed * STEP);
      for (; ; seconds += STEP) {
        const now = at();
        const left = Math.hypot(u - now.u, v - now.v);
        if (left < near) break;
        assert(seconds < free + 3, JSON.stringify({ b, speed, to: [u, v], now }));
        step((u - now.u) / left, (v - now.v) / left, speed);
      }
      lost += seconds - free;
      from = at();
    }
    return lost;
  };
  /** Pushes it one way for a while; where it ends. */
  const push = (u: number, v: number, speed: number, seconds: number) => {
    for (let i = 0; i < seconds / STEP; i++) step(u, v, speed);
    return at();
  };
  const free = () => world.free();
  return { at, put, run, push, watch, free, deepest: () => deepest };
}

function walkAll(seed: string): void {
  const chunks = new Map<string, Chunk>();
  const plans = new Map<string, { houses: number; lost: number; deepest: number }>();
  for (let z = -5; z <= 5; z++)
    for (let x = -5; x <= 5; x++) {
      const chunkAt = (dx: number, dz: number): Chunk => {
        const key = `${x + dx},${z + dz}`;
        const known = chunks.get(key);
        const chunk = known ?? generate_chunk(seed, { x: x + dx, z: z + dz }, GRID, []);
        chunks.set(key, chunk);
        return chunk;
      };
      const chunk = chunkAt(0, 0);
      for (const b of chunk.buildings) {
        const front = b.plan === "house" ? 3 : 3.5;
        const player = visit(b, chunk, chunkAt);
        const what = JSON.stringify(b);
        let most = 0;
        // In and out in the middle of the door and along either jamb, at every gait.
        for (const speed of [1.6, 8, 13]) {
          for (const u of [-0.18, 0, 0.2]) {
            player.put([u, front + 2], 0.4);
            most = Math.max(most, player.run([[u, front - 2.2]], speed));
            const { feet } = player.at();
            assert(Math.abs(feet) < 0.09, `${feet} m over the floor: ${what}`);
            most = Math.max(most, player.run([[u, front + 1.5]], speed));
          }
        }
        // To the right of the door it meets the wall.
        for (const speed of [8, 13]) {
          player.put([1.5, front + 2], 0.4);
          const wall = player.push(0, -1, speed, 1.5);
          assert(wall.v >= front + 0.32, `in the wall at ${wall.v}: ${what}`);
        }
        // Pressed against the front it runs on past the window's sill and shutters.
        for (const speed of [1.6, 8, 13]) {
          player.put([1, front + 0.6], 0.4);
          const from = player.push(0, -1, speed, 0.5);
          const seconds = 0.4 + 2 / speed;
          const past = player.push(0.9, -0.43, speed, seconds).u - from.u;
          const free = 0.9 * speed * seconds;
          assert(past > 0.75 * free, `held at the window, ${past} of ${free} m: ${what}`);
        }
        // Across the aisle to the dining table or the forge's workbench.
        player.put([0, b.plan === "smithy" ? -2.5 : -0.42], 0.1);
        const table = player.push(-1, 0, 8, 1);
        const edge = b.plan === "smithy" ? -0.29 : -0.975;
        assert(Math.abs(table.u - edge) < 0.05, `at the table ${JSON.stringify(table)}: ${what}`);
        const stuck = player.watch.events.filter(({ kind }) => kind !== "wall");
        assert.equal(stuck.length, 0, `${JSON.stringify(stuck)}: ${what}`);
        player.watch.events.length = 0;
        if (b.plan === "farmhouse") {
          // Through the partition's door, past the table to the sofa, and back.
          const way: Spot[] = [
            [0.4, -1.85],
            [1.7, -1.85],
            [1.8, 0.8],
            [1.7, -1.85],
            [0.4, -1.85],
            [0, 1.5],
          ];
          for (const speed of [1.6, 8]) {
            player.put([0, 1.5], 0.1);
            most = Math.max(most, player.run(way, speed) / way.length);
          }
        }
        assert.equal(player.watch.events.length, 0, `stuck: ${what}`);
        assert(player.deepest() < TOUCH, `${player.deepest()} m deep: ${what}`);
        assert(most < LOST, `lost ${most} s on the way: ${what}`);
        const known = plans.get(b.plan) ?? { houses: 0, lost: 0, deepest: 0 };
        plans.set(b.plan, {
          houses: known.houses + 1,
          lost: Math.max(known.lost, most),
          deepest: Math.max(known.deepest, player.deepest()),
        });
        player.free();
      }
    }
  for (const [plan, { houses, lost, deepest }] of plans) {
    console.log(
      `${seed}: in and out of ${houses} × ${plan}, at most ${lost.toFixed(2)} s lost on a way ` +
        `and ${(deepest * 100).toFixed(1)} cm deep`,
    );
  }
  assert(plans.size >= (seed === "green hills" ? 3 : 1), `${seed}: too few plans near the start`);
}

const seeds = process.argv.slice(2);
for (const seed of seeds.length ? seeds : ["green hills"]) walkAll(seed);
// What the placements import keeps the process open.
process.exit(0);
