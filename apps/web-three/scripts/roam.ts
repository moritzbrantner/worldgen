// Finds where the player gets stuck, without a browser or a GPU: the page's own capsule
// (`src/player/movement.ts`) and bot (`src/player/roam.ts`) in the page's Rapier build, over the
// generated chunks and the fetched kits' collision meshes the page collides with.
//
//   bun run build:wasm && bun scripts/roam.ts [--seconds 900] [--speed 8] [--start X,Z]
//       [--out report.json] [SEED...]
//
// Prints a table of what held the player and exits non-zero when it was trapped, fell out of the
// world, did not take a step or a climb, or was held by nothing; walls and trunks are as they
// should be.
import { parseArgs } from "node:util";
import {
  initSync,
  generate_chunk,
  rock_pieces,
  spawn_point,
} from "../src/generated/worldgen_wasm/worldgen_wasm";
import * as render from "../src/generated/worldgen_web_render/worldgen_web_render";
import { fetchKits } from "../src/render/compositionProtocol";
import type { RockTable } from "../src/render/rocks";
import { onSceneryMeshes, publishSceneryMeshes, type SceneryMeshes } from "../src/render/scenery";
import { centreAboveFeet } from "../src/player/body";
import { freeSpeed, playerCapsule, WalkingBody, type Solid } from "../src/player/movement";
import { Roamer } from "../src/player/roam";
import { StuckWatch, type StuckEvent } from "../src/player/stuck";
import { addSolids, NearTrees, rockColliders } from "../src/world/sceneryColliders";
import { terrainHeightfield } from "../src/world/terrainHeightfield";
import type { ChunkSnapshot } from "../src/world/types";
import { waterLevelIn } from "../src/world/waterLevel";

const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    seconds: { type: "string", default: "900" },
    speed: { type: "string", default: "8" },
    start: { type: "string" },
    out: { type: "string" },
  },
});
const seeds = positionals.length
  ? positionals
  : ["green hills", "canyon", "worldgen", "river valley"];

const { default: R } = await import(
  Bun.resolveSync(
    "@dimforge/rapier3d-compat",
    Bun.resolveSync("@react-three/rapier", import.meta.dir),
  )
);
await R.init();
const wasm = (name: string) =>
  Bun.file(new URL(`../src/generated/${name}/${name}_bg.wasm`, import.meta.url)).arrayBuffer();
initSync({ module: await wasm("worldgen_wasm") });
render.initSync({ module: await wasm("worldgen_web_render") });

/** The kits as the page's composition reads them: their collision meshes and the plants' fit. */
async function readKits(): Promise<{ meshes: SceneryMeshes; fit: Float32Array }> {
  const composition = new render.MirroredWorld({}, "medium", Number.POSITIVE_INFINITY, "rgba8");
  let fit = new Float32Array();
  const root = new URL("../public/kits/", import.meta.url).href;
  const { errors } = await fetchKits(
    composition,
    { root, forest: true, rocks: true, ground: false },
    () => false,
    (read) => (fit = new Float32Array(read)),
  );
  if (errors.length) throw new Error(errors.join("\n"));
  publishSceneryMeshes(composition.sceneryCollisions());
  let meshes: SceneryMeshes = new Map();
  onSceneryMeshes((read) => (meshes = read))();
  return { meshes, fit };
}
const { meshes, fit } = await readKits();
const table = JSON.parse(rock_pieces()) as RockTable;

const SIZE = 64;
const RESOLUTION = 32;
const STEP = 1 / 60;

type Built = { bodies: unknown[]; trees: NearTrees; chunk: ChunkSnapshot };

/** The chunks round the player as Rapier bodies, as `ChunkColliders` mounts them. */
class Ground {
  readonly #chunks = new Map<string, Built>();
  constructor(
    readonly world: InstanceType<typeof R.World>,
    readonly seed: string,
  ) {}

  around(x: number, z: number): void {
    // A chunk is centred on its coordinate.
    const [cx, cz] = [Math.round(x / SIZE), Math.round(z / SIZE)];
    const near = (key: string) => {
      const [kx = 0, kz = 0] = key.split(":").map(Number);
      return Math.max(Math.abs(kx - cx), Math.abs(kz - cz)) <= 1;
    };
    for (const [key, { bodies, trees }] of this.#chunks) {
      if (near(key)) continue;
      trees.free();
      for (const body of bodies) this.world.removeRigidBody(body as never);
      this.#chunks.delete(key);
    }
    for (let dz = -1; dz <= 1; dz += 1) {
      for (let dx = -1; dx <= 1; dx += 1) {
        const key = `${cx + dx}:${cz + dz}`;
        if (!this.#chunks.has(key)) this.#chunks.set(key, this.#build(cx + dx, cz + dz));
      }
    }
    for (const { trees } of this.#chunks.values()) trees.around(x, z);
  }

  water(x: number, z: number): number | null {
    return waterLevelIn([...this.#chunks.values()].map(({ chunk }) => chunk), x, z);
  }

  #build(x: number, z: number): Built {
    const config = { size: SIZE, resolution: RESOLUTION };
    const chunk = generate_chunk(this.seed, { x, z }, config, fit) as ChunkSnapshot;
    const bodies: unknown[] = [];
    const fixed = (solid: Solid, collider: unknown) => {
      const body = this.world.createRigidBody(R.RigidBodyDesc.fixed());
      body.userData = { solid };
      this.world.createCollider(collider as never, body);
      bodies.push(body);
    };
    const field = terrainHeightfield(chunk);
    fixed(
      "ground",
      R.ColliderDesc.heightfield(
        field.rows,
        field.columns,
        field.heights,
        field.scale,
      ).setTranslation(...field.position),
    );
    if (chunk.caveIndices.length) {
      fixed("building", R.ColliderDesc.trimesh(chunk.cavePositions, chunk.caveIndices));
    }
    if (chunk.rockPlacements) {
      const rocks = rockColliders(chunk.rockPlacements, table, meshes);
      if (rocks.length) bodies.push(addSolids(R, this.world, "rock", rocks));
    }
    const plants = chunk.plants ?? new Float32Array();
    return { bodies, trees: new NearTrees(R, this.world, meshes, plants), chunk };
  }
}

function roam(seed: string) {
  const world = new R.World({ x: 0, y: -24, z: 0 });
  world.timestep = STEP;
  const ground = new Ground(world, seed);
  const [sx = 0, sy = 0, sz = 0] = centreAboveFeet(spawn_point(seed));
  const [startX = sx, startZ = sz] = values.start?.split(",").map(Number) ?? [];
  const body = world.createRigidBody(
    R.RigidBodyDesc.dynamic()
      .setTranslation(startX, sy, startZ)
      .setCanSleep(false)
      .setCcdEnabled(true)
      .lockRotations()
      .setLinearDamping(0.15),
  );
  world.createCollider(playerCapsule(R), body);
  const walker = new WalkingBody(R, world, body, (x, z) => ground.water(x, z));
  const watch = new StuckWatch();
  const roamer = new Roamer([startX, startZ], Number(values.speed));
  /** Stands it on whatever is highest at a place. */
  const stand = (x: number, z: number) => {
    ground.around(x, z);
    world.step();
    const ray = new R.Ray({ x, y: 500, z }, { x: 0, y: -1, z: 0 });
    const hit = world.castRay(ray, 1000, true, undefined, undefined, undefined, body);
    const [, y] = centreAboveFeet([x, 500 - (hit?.timeOfImpact ?? 500) + 0.2, z]);
    body.setTranslation({ x, y, z }, true);
    body.setLinvel({ x: 0, y: 0, z: 0 }, true);
  };
  stand(startX, startZ);

  let [falls, metres, asked, floated, farthest] = [0, 0, 0, 0, 0];
  let [climbed, climbs, drops, swum] = [0, 0, 0, 0];
  let stuck: StuckEvent | null = null;
  let last = walker.position;
  const steps = Math.round(Number(values.seconds) / STEP);
  for (let i = 0; i < steps; i += 1) {
    world.step();
    walker.sense();
    const [x, y, z] = walker.position;
    ground.around(x, z);
    metres += Math.hypot(x - last[0], z - last[2]);
    last = walker.position;
    farthest = Math.max(farthest, Math.hypot(x - startX, z - startZ));
    if (y < -35) {
      falls += 1;
      stand(...roamer.waypoint);
      continue;
    }
    const drive = roamer.step(walker.position, stuck, STEP);
    if (drive.trapped) {
      stand(...roamer.waypoint);
      stuck = null;
      continue;
    }
    if (drive.x !== 0 || drive.z !== 0) asked += drive.speed * STEP;
    if (walker.climbing) climbed += STEP;
    else if (walker.swimming) swum += STEP;
    else if (!walker.grounded) floated += STEP;
    const before = walker.climbing;
    walker.drive(drive, STEP);
    if (!before && walker.climbing) climbs += 1;
    if (before && !walker.climbing && !walker.grounded) drops += 1;
    stuck = watch.step(
      drive,
      STEP,
      walker.position,
      walker.contacts,
      (way) => walker.rise(way),
      freeSpeed(walker, drive),
    );
  }
  world.free();
  const climbing = { climbed, climbs, drops, swum };
  return {
    seed,
    metres,
    asked,
    floated,
    farthest,
    falls,
    ...climbing,
    ...roamer.report,
    stuck: watch.events,
  };
}

/** What held it and what that was: `wall tree:3:1`. */
function what({ kind, against }: StuckEvent): string {
  const [first] = against;
  return `${kind} ${first ? (first.model ?? first.solid) : "nothing"}`;
}

const reports = seeds.map((seed) => {
  const started = performance.now();
  const report = roam(seed);
  const counts = new Map<string, number>();
  for (const event of report.stuck) counts.set(what(event), (counts.get(what(event)) ?? 0) + 1);
  console.log(
    `\n${seed}: ${report.metres.toFixed(0)} m of ${report.asked.toFixed(0)} m asked, ` +
      `${report.reached} waypoints reached, ${report.missed.length} missed, ` +
      `${report.traps.length} traps, ${report.falls} falls, ` +
      `${report.climbs} climbs in ${report.climbed.toFixed(0)} s (${report.drops} let go in the air), ` +
      `${report.swum.toFixed(0)} s swimming, ${report.floated.toFixed(0)} s in the air, ${report.farthest.toFixed(0)} m from the start (${((performance.now() - started) / 1000).toFixed(0)} s)`,
  );
  for (const [name, count] of [...counts].sort((a, b) => b[1] - a[1])) {
    console.log(`  ${String(count).padStart(4)}  ${name}`);
  }
  for (const at of report.traps) {
    console.log(`  trap at ${at.map((v) => v.toFixed(2)).join(", ")}`);
  }
  return report;
});
if (values.out) await Bun.write(values.out, JSON.stringify(reports, null, 1));
const bad = reports.some(
  ({ traps, falls, stuck }) =>
    traps.length > 0 || falls > 0 || stuck.some(({ kind }) => kind !== "wall"),
);
process.exit(bad ? 1 : 0);
