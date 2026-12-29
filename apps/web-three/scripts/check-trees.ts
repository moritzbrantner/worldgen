// Pushes the player at every tree the forests plant, without a browser or a GPU: the page's own
// capsule and movement (`src/player/movement.ts`), collider placement and Rapier build, over the
// fetched kits' descriptors.
//
//   bun scripts/check-trees.ts [KIT/descriptor.json ...]
//
// Each tree stands turned, leaning and scaled on level ground. The player runs into it from every
// side, jumps at it, drops onto it from above, and starts inside its trunk. The script exits
// non-zero when the middle of the body gets into a tree's collision, when the body stays in it
// deeper than `TOUCH`, and when the trunk does not let it out. How near that collision is to the bark is the kits' own test (asset-tooling's
// `test/tree-collision-checks.ts`).
import { Matrix4, Vector3 } from "three";
import { CAPSULE_HALF_HEIGHT, CENTRE_ABOVE_FEET } from "../src/player/body";
import { playerCapsule, WalkingBody, type Drive } from "../src/player/movement";
import type { SceneryMesh } from "../src/render/scenery";
import { addSolids, treeColliders, type PlacedCollider } from "../src/world/sceneryColliders";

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
const MOMENT = 0.15;
/** How long a body that starts inside a trunk may take out of it (s). */
const OUT = 2;

export type TreeEntry = {
  key: string;
  collisionMesh: { convex?: boolean; vertices: number[][]; triangles: number[][] };
  collisionPieces?: { vertices: number[][]; pieces: number[][] };
};

/** What the page collides with for a descriptor's entry (`worldgen_scene::kits::tree_collisions`). */
export function shapeOf({ collisionMesh, collisionPieces }: TreeEntry): SceneryMesh {
  if (collisionPieces) {
    return {
      vertices: new Float32Array(collisionPieces.vertices.flat()),
      triangles: new Uint32Array(),
      pieces: collisionPieces.pieces.map((piece) => new Uint32Array(piece)),
    };
  }
  return {
    vertices: new Float32Array(collisionMesh.vertices.flat()),
    triangles: new Uint32Array(collisionMesh.triangles.flat()),
    convex: collisionMesh.convex === true,
  };
}

/** Turned, leaning a little and larger than its kit's, as the forests plant their largest. */
export const PLACED = new Matrix4()
  .makeRotationZ(0.03)
  .multiply(new Matrix4().makeRotationY(0.7))
  .scale(new Vector3(1.15, 1.15, 1.15));

export type Push = {
  how: "runs" | "jumps" | "drops" | "inside";
  /** The body's centre at the start, and where it wants to go. */
  from: Vector3;
  drive: Drive;
  seconds: number;
};

/** Every way the player is pushed at a tree whose trunk stands at the origin. */
export function pushes(high: number): Push[] {
  const out: Push[] = [];
  const ways = Array.from({ length: 12 }, (_, i) => (2 * Math.PI * i) / 12);
  for (const angle of ways) {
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
    const still = { x: 0, z: 0, speed: 0, jump: false };
    const middle = new Vector3(x * 0.05, 1 + CENTRE_ABOVE_FEET / 2, z * 0.05);
    out.push({ how: "inside", from: middle, drive: still, seconds: OUT });
  }
  return out;
}

/** A level floor with one tree on it. */
export function stand(placed: readonly PlacedCollider[]) {
  const world = new R.World({ x: 0, y: -24, z: 0 });
  world.timestep = STEP;
  world.createCollider(R.ColliderDesc.cuboid(200, 1, 200).setTranslation(0, -1, 0));
  const tree = addSolids(R, world, "tree", placed);
  const solids = Array.from({ length: tree.numColliders() }, (_, i) => tree.collider(i));
  /** How deep the capsule at `at` is in the tree (m), 0 or less outside it. */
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
  /** Whether the middle of the body at `at`, feet to head, is in the tree. */
  const swallowed = ({ x, y, z }: { x: number; y: number; z: number }): boolean =>
    [-1, -0.5, 0, 0.5, 1].some((share) => {
      const point = { x, y: y + share * CAPSULE_HALF_HEIGHT, z };
      return solids.some((solid) => solid.containsPoint(point));
    });
  /** Pushes the body, calling `each` with its centre after every step. */
  const push = ({ from, drive, seconds }: Push, each: (at: Vector3, i: number) => void) => {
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
    walker.sense();
    for (let i = 0; i < Math.round(seconds / STEP); i += 1) {
      walker.drive(drive, STEP);
      world.step();
      walker.sense();
      each(new Vector3(...walker.position), i);
    }
    world.removeRigidBody(body);
  };
  // Queries see a world only once it has stepped.
  world.step();
  return { world, depth, swallowed, push };
}

export const placedTree = (entry: TreeEntry, matrix = PLACED): PlacedCollider[] =>
  treeColliders(
    new Float32Array([0, 0, 1, 1, 1, 1, 1, 1, ...matrix.elements]),
    new Map([["tree:1:1", shapeOf(entry)]]),
  );

/**
 * The most a body gets into the tree each way (a sprint is 22 cm a step), the longest it stays
 * deeper than `TOUCH`, and how long it takes out from inside at worst.
 */
export function checkTree(entry: TreeEntry) {
  const placed = placedTree(entry);
  const high = Math.max(
    ...placed.flatMap(({ vertices }) => Array.from(vertices).filter((_, i) => i % 3 === 1)),
  );
  const { world, depth, swallowed, push } = stand(placed);
  const deepest = { runs: 0, jumps: 0, drops: 0 };
  let [gotIn, held, out] = [0, 0, 0];
  for (const one of pushes(high)) {
    if (one.how === "inside") {
      let last = 0;
      push(one, (at, i) => {
        if (swallowed(at)) last = i + 1;
      });
      out = Math.max(out, last * STEP);
      continue;
    }
    // No start in the wood itself.
    if (depth(one.from) > 0) continue;
    const { how } = one;
    let steps = 0;
    push(one, (at) => {
      const deep = depth(at);
      deepest[how] = Math.max(deepest[how], deep);
      steps = deep > TOUCH ? steps + 1 : 0;
      held = Math.max(held, steps * STEP);
      if (swallowed(at)) gotIn += 1;
    });
  }
  world.free();
  return { pieces: placed.length, high, deepest, gotIn, held, out };
}

if (import.meta.main) {
  const kits = process.argv.slice(2);
  const paths = kits.length
    ? kits
    : ["greyhaven-trees", "greyhaven-pines", "greyhaven-old-growth"].map(
        (kit) => new URL(`../public/kits/${kit}/descriptor.json`, import.meta.url).pathname,
      );
  let [trees, bad] = [0, 0];
  for (const path of paths) {
    const { assets } = (await Bun.file(path).json()) as { assets: TreeEntry[] };
    // The old growth's boulder and every walk-through piece are no trees.
    for (const entry of assets.filter((a) => a.collisionPieces || a.collisionMesh?.convex)) {
      const { pieces, high, deepest, gotIn, held, out } = checkTree(entry);
      const fails = gotIn > 0 || held > MOMENT || out >= OUT;
      const cm = Object.entries(deepest).map(([how, d]) => `${how} ${(d * 100).toFixed(1)}`);
      console.log(
        `${fails ? "FAIL" : "ok  "} ${entry.key}: ${pieces} pieces to ${high.toFixed(1)} m, ` +
          `at most ${cm.join(", ")} cm in, held ${held.toFixed(2)} s, ${gotIn} steps swallowed, out in ${out.toFixed(2)} s`,
      );
      trees += 1;
      if (fails) bad += 1;
    }
  }
  console.log(`${trees} trees, ${bad} failed`);
  process.exit(trees > 0 && bad === 0 ? 0 : 1);
}
