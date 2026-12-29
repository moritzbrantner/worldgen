// Pushes the player at every tree, rock and piece of dead wood the world places, without a browser
// or a GPU: the page's own capsule and movement (`src/player/movement.ts`), collider placement and
// Rapier build, over the fetched kits' descriptors.
//
//   bun scripts/check-solids.ts [KIT/descriptor.json ...] [KEY ...]
//
// Each one stands turned, leaning and scaled on level ground. The player runs at it and jumps at it
// from every side, drops onto it from above, and starts inside a trunk, a log or a stump. The
// script exits non-zero when the middle of the body gets into a collision, when the body stays in
// it deeper than `TOUCH`, when the wood does not let it out, when it ends where it can go neither
// back nor to a side, when nothing holds it at a tree or a log and it still makes no way
// (`StuckWatch`), and when it cannot jump over a log. How near that collision is to the drawn model
// is the kits' own test (asset-tooling's `test/convex-pieces-checks.ts` and
// `test/tree-collision-checks.ts`).
import { Matrix4, Vector3 } from "three";
import { CAPSULE_HALF_HEIGHT, CENTRE_ABOVE_FEET } from "../src/player/body";
import {
  climbSpeed,
  playerBody,
  playerCapsule,
  WalkingBody,
  type Drive,
} from "../src/player/movement";
import { StuckWatch, type StuckEvent, type StuckKind } from "../src/player/stuck";
import type { RockTable } from "../src/render/rocks";
import type { SceneryMesh } from "../src/render/scenery";
import { addSolid, buildingPlacements, type Placement } from "../src/world/sceneryColliders";

const { default: R } = await import(
  Bun.resolveSync(
    "@dimforge/rapier3d-compat",
    Bun.resolveSync("@react-three/rapier", import.meta.dir),
  )
);
await R.init();

const STEP = 1 / 60;
/** How deep a body that leans on something is in it (m), and for how long it may be deeper (s). */
const TOUCH = 0.03;
const MOMENT = 0.2;
/** How long a body that starts inside wood may take out of it (s). */
const OUT = 2;
/** What share of those starts may end between two parts that push against each other, as a wall and
 *  the chimney on it do: nobody walks in there. */
const BETWEEN = 0.1;
/** The highest log the player gets over in one jump (m). */
const LOG = 1.3;

/** `worldgen-rocks`' table, which its own test keeps in step with the Rust. */
const { table } = (await Bun.file(
  new URL("../../../crates/worldgen-rocks/fixtures/rocks.json", import.meta.url),
).json()) as { table: RockTable };

type Kind = "tree" | "rock" | "wood" | "house";
export type Entry = {
  key: string;
  collisionMesh?: { convex?: boolean; vertices: number[][]; triangles: number[][] };
  collisionPieces?: { vertices: number[][]; pieces: number[][] };
};

/** What the page collides with for a descriptor's entry (`worldgen_scene::kits::Collision`). */
export function shapeOf({ collisionMesh, collisionPieces }: Entry): SceneryMesh | null {
  if (collisionPieces) {
    return {
      vertices: new Float32Array(collisionPieces.vertices.flat()),
      triangles: new Uint32Array(),
      pieces: collisionPieces.pieces.map((piece) => new Uint32Array(piece)),
    };
  }
  return (
    (collisionMesh && {
      vertices: new Float32Array(collisionMesh.vertices.flat()),
      triangles: new Uint32Array(collisionMesh.triangles.flat()),
      convex: collisionMesh.convex === true,
    }) ??
    null
  );
}

/** Turned, leaning a little and larger than its kit's, as the largest are placed. */
export const PLACED = new Matrix4()
  .makeRotationZ(0.03)
  .multiply(new Matrix4().makeRotationY(0.7))
  .scale(new Vector3(1.15, 1.15, 1.15));

/** An entry where the page would put it; null for what it walks through. */
export function placed(entry: Entry, matrix = PLACED): { kind: Kind; placement: Placement } | null {
  const { key } = entry;
  const mesh = shapeOf(entry);
  const rock = table.pieces.find((piece) => piece.key === key);
  const wood = key.startsWith("greyhaven-deadwood.");
  if (!mesh || rock?.collider === "none" || (wood && !mesh.pieces)) return null;
  const kind = rock ? "rock" : wood ? "wood" : "tree";
  const shape = rock ? (rock.collider as "hull" | "mesh") : mesh.convex ? "hull" : "mesh";
  const solid = rock ? "rock" : "tree";
  const at = new Float32Array(matrix.elements);
  return { kind, placement: { solid, model: key, instance: 0, mesh, matrix: at, shape } };
}

/**
 * A generated house of each plan with its furniture, up its door steps from level ground. Its
 * solids come with a chunk, so the generated wasm has to be there (`bun run build:wasm`).
 */
export async function houses(): Promise<{ key: string; kind: Kind; placement: Placement }[]> {
  const wasm = new URL("../src/generated/worldgen_wasm/", import.meta.url);
  const { initSync, generate_chunk } = await import(new URL("worldgen_wasm.js", wasm).href);
  initSync({ module: await Bun.file(new URL("worldgen_wasm_bg.wasm", wasm)).arrayBuffer() });
  const found = new Map<string, Placement>();
  for (let i = 0; i < 121 && found.size < 3; i += 1) {
    const at = { x: (i % 11) - 5, z: Math.floor(i / 11) - 5 };
    const chunk = generate_chunk("green hills", at, { size: 64, resolution: 32 }, []);
    for (const placement of buildingPlacements(chunk)) {
      const { doorDrop } = chunk.buildings[placement.instance];
      if (doorDrop < 0.2 || found.has(placement.model)) continue;
      placement.matrix.set([0, doorDrop, 0], 12);
      found.set(placement.model, placement);
    }
  }
  return [...found].map(([key, placement]) => ({ key, kind: "house", placement }));
}

export type Push = {
  how: "runs" | "jumps" | "drops" | "inside";
  /** The body's centre at the start, and where it wants to go. */
  from: Vector3;
  drive: Drive;
  seconds: number;
};

type Stand = ReturnType<typeof stand>;

/** A level floor with one thing on it. */
export function stand(placement: Placement) {
  const world = new R.World({ x: 0, y: -24, z: 0 });
  world.timestep = STEP;
  world.createCollider(R.ColliderDesc.cuboid(200, 1, 200).setTranslation(0, -1, 0));
  const body = addSolid(R, world, placement);
  const solids = Array.from({ length: body.numColliders() }, (_, i) => body.collider(i));
  const upright = { x: 0, y: 0, z: 0, w: 1 };
  const capsule = playerCapsule(R).shape;
  const contacts = (at: { x: number; y: number; z: number }) =>
    solids.flatMap((solid) => solid.contactShape(capsule, at, upright, 0) ?? []);
  /** How deep the capsule at `at` is in it (m), 0 or less outside it. */
  const depth = (at: { x: number; y: number; z: number }): number =>
    contacts(at).reduce((deepest, { distance }) => Math.max(deepest, -distance), 0);
  /** Whether two parts of it push the capsule at `at` against each other, as a sofa and a wall do. */
  const between = (at: { x: number; y: number; z: number }): boolean => {
    const out = contacts(at).filter(({ distance }) => distance < -TOUCH);
    return out.some(({ normal1: a }) =>
      out.some(({ normal1: b }) => a.x * b.x + a.y * b.y + a.z * b.z < -0.5),
    );
  };
  /** Whether the middle of the body at `at`, feet to head, is in it. */
  const swallowed = ({ x, y, z }: { x: number; y: number; z: number }): boolean =>
    [-1, -0.5, 0, 0.5, 1].some((share) => {
      const point = { x, y: y + share * CAPSULE_HALF_HEIGHT, z };
      return solids.some((solid) => solid.containsPoint(point));
    });
  /** How high it stands at `x` and `z` (m); the floor's 0 beside it. */
  const top = (x: number, z: number): number => {
    const ray = new R.Ray({ x, y: 60, z }, { x: 0, y: -1, z: 0 });
    return 60 - (world.castRay(ray, 80, true)?.timeOfImpact ?? 60);
  };
  /**
   * Pushes the body, calling `each` with it after every step. Says what held it, and whether it is
   * trapped where it ended: it can go neither back nor to a side.
   */
  const push = (
    { from, drive, seconds }: Push,
    each: (at: Vector3, i: number) => void,
  ): { events: StuckEvent[]; trapped: boolean } => {
    const body = world.createRigidBody(playerBody(R).setTranslation(from.x, from.y, from.z));
    world.createCollider(playerCapsule(R), body);
    const walker = new WalkingBody(R, world, body);
    const watch = new StuckWatch();
    walker.sense();
    for (let i = 0; i < Math.round(seconds / STEP); i += 1) {
      walker.drive(drive, STEP);
      world.step();
      walker.sense();
      each(new Vector3(...walker.position), i);
      const climbs = walker.climbing ? climbSpeed(drive.speed) : 0;
      const rise = (way: Drive) => walker.rise(way);
      watch.step(drive, STEP, walker.position, walker.contacts, rise, climbs);
    }
    const [x, y, z] = walker.position;
    // Back, then to either side.
    const trapped = [
      [-drive.x, -drive.z],
      [drive.z, -drive.x],
      [-drive.z, drive.x],
    ].every(([wayX = 0, wayZ = 0]) => {
      for (let i = 0; drive.speed > 0 && i < Math.round(1 / STEP); i += 1) {
        walker.drive({ ...drive, x: wayX, z: wayZ }, STEP);
        world.step();
        walker.sense();
      }
      const [bx, by, bz] = walker.position;
      return drive.speed > 0 && Math.hypot(bx - x, by - y, bz - z) < 0.5;
    });
    world.removeRigidBody(body);
    return { events: watch.events, trapped };
  };
  // Queries see a world only once it has stepped.
  world.step();
  const vertices = solids.flatMap((solid) => {
    const { vertices } = solid.shape as unknown as { vertices: Float32Array };
    return Array.from({ length: vertices.length / 3 }, (_, i) =>
      new Vector3().fromArray(vertices, i * 3),
    );
  });
  return { world, depth, between, swallowed, top, push, vertices, pieces: solids.length };
}

const WAYS = Array.from({ length: 12 }, (_, i) => (2 * Math.PI * i) / 12);

/** Every way the player is pushed at a tree whose trunk stands at the origin. */
function treePushes(high: number): Push[] {
  const out: Push[] = [];
  for (const angle of WAYS) {
    const [x, z] = [Math.cos(angle), Math.sin(angle)];
    const drive = { x: -x, z: -z, speed: 13, jump: false };
    const from = new Vector3(x * 6, CENTRE_ABOVE_FEET + 0.02, z * 6);
    out.push({ how: "runs", from, drive, seconds: 1.5 });
    out.push({ how: "jumps", from, drive: { ...drive, jump: true }, seconds: 2.5 });
    for (const [away, height] of [
      [0.3, high + 1.2],
      [0.7, 4],
      [1.2, 6],
      [2, 9],
    ] as const) {
      const above = new Vector3(x * away, height, z * away);
      out.push({ how: "drops", from: above, drive, seconds: 2 });
    }
  }
  return out;
}

/**
 * Every way it is pushed at what lies on the ground: at its middle and halfway out to its sides, at
 * a run and a sprint, and dropped all over it from a jump's height and from a cliff's.
 */
function lyingPushes({ vertices, top }: Stand): Push[] {
  const out: Push[] = [];
  const reach = Math.max(...vertices.map(({ x, z }) => Math.hypot(x, z)));
  const aims = [
    new Vector3(),
    ...[0, 1, 2, 3].map((i) => {
      const [x, z] = [Math.cos((i * Math.PI) / 2), Math.sin((i * Math.PI) / 2)];
      const out = Math.max(...vertices.map((v) => v.x * x + v.z * z));
      return new Vector3((x * out) / 2, 0, (z * out) / 2);
    }),
  ];
  for (const aim of aims) {
    for (const angle of WAYS) {
      const [x, z] = [Math.cos(angle), Math.sin(angle)];
      const far = reach + 2;
      const from = new Vector3(aim.x + x * far, CENTRE_ABOVE_FEET + 0.02, aim.z + z * far);
      for (const speed of [8, 13]) {
        // Long enough to climb what it can climb.
        const seconds = (2 * far) / speed + 3;
        const drive = { x: -x, z: -z, speed, jump: false };
        out.push({ how: "runs", from, drive, seconds });
        out.push({ how: "jumps", from, drive: { ...drive, jump: true }, seconds });
      }
    }
  }
  for (const share of [0, 0.35, 0.7]) {
    for (const angle of share ? WAYS : [0]) {
      const [x, z] = [Math.cos(angle), Math.sin(angle)];
      const [ax, az] = [x * share * reach, z * share * reach];
      for (const height of [1.6, 6]) {
        const from = new Vector3(ax, top(ax, az) + CENTRE_ABOVE_FEET + height, az);
        const drive = { x: -x, z: -z, speed: 8, jump: false };
        out.push({ how: "drops", from, drive, seconds: 2 });
      }
    }
  }
  return out;
}

/** Bodies that start in the middle of a trunk or a log and want to go nowhere. */
function insidePushes(kind: Kind): Push[] {
  if (kind === "rock" || kind === "house") return [];
  const drive = { x: 0, z: 0, speed: 0, jump: false };
  // In a tree the feet are in the trunk's foot, in a log on the ground.
  const y = kind === "tree" ? 1 + CENTRE_ABOVE_FEET / 2 : CENTRE_ABOVE_FEET + 0.02;
  return WAYS.map((angle) => ({
    how: "inside",
    from: new Vector3(Math.cos(angle) * 0.05, y, Math.sin(angle) * 0.05),
    drive,
    seconds: OUT,
  }));
}

/** How far apart the player starts in and round a house (m). */
const GRID = 0.6;
/** What stands on a floor is lower than this (m): the player drops onto it from here. */
const FURNITURE = 1.2;

/**
 * Every way the player is pushed at a house from its rooms and close outside: from each free place
 * of a grid over it eight ways, at a sprint and jumping, and dropped onto what stands there. Where
 * the grid lies in a wall or a piece of furniture, the body starts in it.
 */
function housePushes({ vertices, depth }: Stand, floor: number): Push[] {
  const out: Push[] = [];
  const reach = Math.max(...vertices.map(({ x, z }) => Math.max(Math.abs(x), Math.abs(z))));
  const y = floor + CENTRE_ABOVE_FEET + 0.02;
  for (let x = -reach; x <= reach; x += GRID) {
    for (let z = -reach; z <= reach; z += GRID) {
      const from = new Vector3(x, y, z);
      const drive = { x: 0, z: 0, speed: 0, jump: false };
      if (depth(from) > 0) {
        out.push({ how: "inside", from, drive, seconds: OUT });
      } else {
        for (const angle of WAYS.filter((_, i) => i % 3 !== 1)) {
          const way = { ...drive, x: Math.cos(angle), z: Math.sin(angle) };
          out.push({ how: "runs", from, drive: { ...way, speed: 13 }, seconds: 1 });
          out.push({ how: "jumps", from, drive: { ...way, speed: 8, jump: true }, seconds: 1 });
        }
      }
      const above = new Vector3(x, y + FURNITURE, z);
      out.push({ how: "drops", from: above, drive: { ...drive, x: 1, speed: 8 }, seconds: 1 });
    }
  }
  return out;
}

/**
 * The most a body gets into it each way (a sprint is 22 cm a step), the longest it stays deeper
 * than `TOUCH`, how long it takes out from inside at worst, where it was trapped, what held it, and
 * how many of the runs and of the jumps ended beyond it.
 */
export function check(kind: Kind, placement: Placement) {
  const stood = stand(placement);
  const { world, depth, between, swallowed, push, vertices } = stood;
  const high = Math.max(...vertices.map(({ y }) => y));
  const all = kind === "tree" ? treePushes(high) : lyingPushes(stood);
  if (kind === "house") all.push(...housePushes(stood, placement.matrix[13]!));
  const deepest = { runs: 0, jumps: 0, drops: 0 };
  const over = { runs: 0, jumps: 0 };
  const held: Partial<Record<StuckKind, number>> = {};
  let [gotIn, deep, out, traps, wedged] = [0, 0, 0, 0, 0];
  let deepAt = "";
  const inside = [...insidePushes(kind), ...all.filter(({ how }) => how === "inside")];
  for (const one of inside) {
    let last = 0;
    let held = false;
    push(one, (at, i) => {
      if (swallowed(at)) last = i + 1;
      // To and fro between the two, it is not in both at every step.
      if (i * STEP > OUT / 2) held ||= between(at);
    });
    if (held) wedged += 1;
    else out = Math.max(out, last * STEP);
  }
  for (const one of all) {
    // No start in the solid itself.
    if (one.how === "inside" || depth(one.from) > 0) continue;
    const how = one.how as keyof typeof deepest;
    let steps = 0;
    let last = one.from;
    const { events, trapped } = push(one, (at) => {
      last = at;
      const d = depth(at);
      deepest[how] = Math.max(deepest[how], d);
      steps = d > TOUCH ? steps + 1 : 0;
      if (steps * STEP > deep) {
        deep = steps * STEP;
        const own = at.clone().applyMatrix4(new Matrix4().fromArray(placement.matrix).invert());
        deepAt = own
          .toArray()
          .map((v) => v.toFixed(1))
          .join(" ");
      }
      if (swallowed(at)) gotIn += 1;
    });
    if (trapped) traps += 1;
    for (const { kind } of events) held[kind] = (held[kind] ?? 0) + 1;
    const beyond = last.x * one.drive.x + last.z * one.drive.z > 0.5 && depth(last) === 0;
    if (how !== "drops" && beyond) over[how] += 1;
  }
  world.free();
  const ways = all.filter(({ how }) => how === "jumps").length;
  const starts = `${wedged} of ${inside.length} starts inside end between two parts`;
  if (wedged > inside.length * BETWEEN) out = OUT;
  const { pieces } = stood;
  return { pieces, high, deepest, gotIn, deep, deepAt, out, starts, traps, held, over, ways };
}

if (import.meta.main) {
  const given = process.argv.slice(2);
  const files = given.filter((name) => name.endsWith(".json"));
  const keys = given.filter((name) => !name.endsWith(".json"));
  const paths = files.length
    ? files
    : [
        "greyhaven-trees",
        "greyhaven-pines",
        "greyhaven-old-growth",
        "limestone-rocks",
        "crag-kit",
        "river-stones",
        "greyhaven-deadwood",
      ].map((kit) => new URL(`../public/kits/${kit}/descriptor.json`, import.meta.url).pathname);
  const all = files.length ? [] : await houses();
  for (const path of paths) {
    const kit = (await Bun.file(path).json()) as {
      assets: Entry[];
      outcrops?: { entries: Entry[] };
    };
    for (const entry of [...kit.assets, ...(kit.outcrops?.entries ?? [])]) {
      const one = placed(entry);
      if (one) all.push({ key: entry.key, ...one });
    }
  }
  let [solids, bad] = [0, 0];
  for (const { key, kind, placement } of all) {
    if (keys.length && !keys.includes(key)) continue;
    const { pieces, high, deepest, gotIn, deep, deepAt, out, starts, traps, held, over, ways } =
      check(kind, placement);
    const fails = [
      gotIn > 0 && "swallowed",
      deep > MOMENT && "stays in",
      out >= OUT && "not let out",
      traps > 0 && "trapped",
      // A rock has clefts and overhangs where a body ends up; it only has to get out again.
      kind !== "rock" && held.snag && "held by nothing",
      kind === "wood" && high < LOG && over.jumps < ways && "not jumped over",
    ].filter(Boolean);
    const cm = Object.entries(deepest).map(([how, d]) => `${how} ${(d * 100).toFixed(1)}`);
    const crossed = {
      tree: "",
      house: `, ${starts}`,
      rock: `, over it ${over.runs} runs and ${over.jumps} jumps of ${ways}`,
      wood: `, over it ${over.runs} runs and ${over.jumps} jumps of ${ways}`,
    }[kind];
    console.log(
      `${fails.length ? `FAIL (${fails.join(", ")})` : "ok  "} ${key}: ` +
        `${pieces} pieces to ${high.toFixed(1)} m, at most ${cm.join(", ")} cm in, ` +
        `deep for ${deep.toFixed(2)} s at ${deepAt || "no place"}, ${gotIn} steps swallowed, out in ${out.toFixed(2)} s, ` +
        `${traps} traps, held by ${JSON.stringify(held)}${crossed}`,
    );
    solids += 1;
    if (fails.length) bad += 1;
  }
  console.log(`${solids} solids, ${bad} failed`);
  process.exit(solids > 0 && bad === 0 ? 0 : 1);
}
