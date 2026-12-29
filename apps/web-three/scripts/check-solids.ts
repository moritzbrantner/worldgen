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
import { climbSpeed, playerCapsule, WalkingBody, type Drive } from "../src/player/movement";
import { StuckWatch, type StuckEvent, type StuckKind } from "../src/player/stuck";
import type { RockTable } from "../src/render/rocks";
import type { SceneryMesh } from "../src/render/scenery";
import { addSolid, type Placement } from "../src/world/sceneryColliders";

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
/** The highest log the player gets over in one jump (m). */
const LOG = 1.3;

/** `worldgen-rocks`' table, which its own test keeps in step with the Rust. */
const { table } = (await Bun.file(
  new URL("../../../crates/worldgen-rocks/fixtures/rocks.json", import.meta.url),
).json()) as { table: RockTable };

type Kind = "tree" | "rock" | "wood";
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
  /** How deep the capsule at `at` is in it (m), 0 or less outside it. */
  const depth = (at: { x: number; y: number; z: number }): number => {
    const upright = { x: 0, y: 0, z: 0, w: 1 };
    const capsule = playerCapsule(R).shape;
    let deepest = 0;
    for (const solid of solids) {
      const contact = solid.contactShape(capsule, at, upright, 0);
      if (contact) deepest = Math.max(deepest, -contact.distance);
    }
    return deepest;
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
    const body = world.createRigidBody(
      R.RigidBodyDesc.dynamic()
        .setTranslation(from.x, from.y, from.z)
        .setCanSleep(false)
        .setCcdEnabled(true)
        .lockRotations()
        .setLinearDamping(0.15),
    );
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
  return { world, depth, swallowed, top, push, vertices, pieces: solids.length };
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
  if (kind === "rock") return [];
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

/**
 * The most a body gets into it each way (a sprint is 22 cm a step), the longest it stays deeper
 * than `TOUCH`, how long it takes out from inside at worst, where it was trapped, what held it, and
 * how many of the runs and of the jumps ended beyond it.
 */
export function check(kind: Kind, placement: Placement) {
  const stood = stand(placement);
  const { world, depth, swallowed, push, vertices } = stood;
  const high = Math.max(...vertices.map(({ y }) => y));
  const all = kind === "tree" ? treePushes(high) : lyingPushes(stood);
  const deepest = { runs: 0, jumps: 0, drops: 0 };
  const over = { runs: 0, jumps: 0 };
  const held: Partial<Record<StuckKind, number>> = {};
  let [gotIn, deep, out, traps] = [0, 0, 0, 0];
  for (const one of insidePushes(kind)) {
    let last = 0;
    push(one, (at, i) => {
      if (swallowed(at)) last = i + 1;
    });
    out = Math.max(out, last * STEP);
  }
  for (const one of all) {
    // No start in the solid itself.
    if (depth(one.from) > 0) continue;
    const how = one.how as keyof typeof deepest;
    let steps = 0;
    let last = one.from;
    const { events, trapped } = push(one, (at) => {
      last = at;
      const d = depth(at);
      deepest[how] = Math.max(deepest[how], d);
      steps = d > TOUCH ? steps + 1 : 0;
      deep = Math.max(deep, steps * STEP);
      if (swallowed(at)) gotIn += 1;
    });
    if (trapped) traps += 1;
    for (const { kind } of events) held[kind] = (held[kind] ?? 0) + 1;
    const beyond = last.x * one.drive.x + last.z * one.drive.z > 0.5 && depth(last) === 0;
    if (how !== "drops" && beyond) over[how] += 1;
  }
  world.free();
  const ways = all.filter(({ how }) => how === "jumps").length;
  return { pieces: stood.pieces, high, deepest, gotIn, deep, out, traps, held, over, ways };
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
  let [solids, bad] = [0, 0];
  for (const path of paths) {
    const kit = (await Bun.file(path).json()) as {
      assets: Entry[];
      outcrops?: { entries: Entry[] };
    };
    for (const entry of [...kit.assets, ...(kit.outcrops?.entries ?? [])]) {
      if (keys.length && !keys.includes(entry.key)) continue;
      const one = placed(entry);
      if (!one) continue;
      const { kind, placement } = one;
      const { pieces, high, deepest, gotIn, deep, out, traps, held, over, ways } = check(
        kind,
        placement,
      );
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
      const crossed =
        kind === "tree" ? "" : `, over it ${over.runs} runs and ${over.jumps} jumps of ${ways}`;
      console.log(
        `${fails.length ? `FAIL (${fails.join(", ")})` : "ok  "} ${entry.key}: ` +
          `${pieces} pieces to ${high.toFixed(1)} m, at most ${cm.join(", ")} cm in, ` +
          `deep for ${deep.toFixed(2)} s, ${gotIn} steps swallowed, out in ${out.toFixed(2)} s, ` +
          `${traps} traps, held by ${JSON.stringify(held)}${crossed}`,
      );
      solids += 1;
      if (fails.length) bad += 1;
    }
  }
  console.log(`${solids} solids, ${bad} failed`);
  process.exit(solids > 0 && bad === 0 ? 0 : 1);
}
