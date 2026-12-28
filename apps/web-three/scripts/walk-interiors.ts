// Run after build:wasm. Exercise the same Rapier, chunk data and player dimensions as the page.
import assert from "node:assert/strict";
import { initSync, generate_chunk } from "../src/generated/worldgen_wasm/worldgen_wasm";
import { terrainHeightfield } from "../src/world/terrainHeightfield";
import { CENTRE_ABOVE_FEET } from "../src/player/body";
import { playerCapsule } from "../src/player/movement";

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
// The keyboard smoke needs an actual placement after terrain or settlement changes.
if (process.argv.includes("--house-view")) {
  for (let radius = 0; radius <= 5; radius++) {
    for (let z = -radius; z <= radius; z++)
      for (let x = -radius; x <= radius; x++) {
        if (Math.max(Math.abs(x), Math.abs(z)) !== radius) continue;
        const chunk = generate_chunk("green hills", { x, z }, { size: 64, resolution: 32 }, []);
        for (const b of chunk.buildings) {
          if (b.plan !== "house") continue;
          const [cx, cy, cz] = b.position;
          const dx = Math.sin(b.yaw),
            dz = Math.cos(b.yaw);
          console.log(
            JSON.stringify({
              cx,
              cz,
              dx,
              dz,
              standing: cy + CENTRE_ABOVE_FEET,
              view: [cx + 5 * dx, cz + 5 * dz, (((270 - (b.yaw * 180) / Math.PI) % 360) + 360) % 360, 0].join(","),
            }),
          );
          process.exit(0);
        }
      }
  }
  throw new Error("No generated house near spawn");
}
type Chunk = ReturnType<typeof generate_chunk>;
const chunks = new Map<string, Chunk>();
const chunkAt = (x: number, z: number): Chunk => {
  const key = `${x},${z}`;
  const chunk =
    chunks.get(key) ?? generate_chunk("green hills", { x, z }, { size: 64, resolution: 32 }, []);
  chunks.set(key, chunk);
  return chunk;
};
const plans = new Set<string>();
let walked = 0;
for (let z = -5; z <= 5; z++)
  for (let x = -5; x <= 5; x++) {
    const c = chunkAt(x, z);
    for (const b of c.buildings) {
      const [cx, cy, cz] = b.position;
      const angle = b.yaw,
        sin = Math.sin(angle),
        cos = Math.cos(angle);
      const front = b.plan === "house" ? 3 : 3.5;
      const local = (u: number, v: number, h: number) => ({
        x: cx + cos * u + sin * v,
        y: cy + h,
        z: cz - sin * u + cos * v,
      });
      const world = new R.World({ x: 0, y: -9.81, z: 0 });
      // With the ground round its chunk: a doorstep can lie past the edge.
      for (let dz = -1; dz <= 1; dz++)
        for (let dx = -1; dx <= 1; dx++) {
          const hf = terrainHeightfield(chunkAt(x + dx, z + dz));
          world.createCollider(
            R.ColliderDesc.heightfield(hf.rows, hf.columns, hf.heights, hf.scale).setTranslation(
              ...hf.position,
            ),
          );
        }
      world.createCollider(R.ColliderDesc.trimesh(c.cavePositions, c.caveIndices));
      const body = world.createRigidBody(
        R.RigidBodyDesc.dynamic()
          .setTranslation(...Object.values(local(0, front + 2, 1.3)))
          .lockRotations(),
      );
      world.createCollider(playerCapsule(R), body);
      const move = (speed: number, frames: number, side = 0) => {
        for (let i = 0; i < frames; i++) {
          body.setLinvel(
            { x: sin * speed + cos * side, y: body.linvel().y, z: cos * speed - sin * side },
            true,
          );
          world.step();
        }
        const p = body.translation();
        return {
          x: (p.x - cx) * cos - (p.z - cz) * sin,
          z: (p.x - cx) * sin + (p.z - cz) * cos,
          height: p.y - cy - CENTRE_ABOVE_FEET,
        };
      };
      move(0, 60);
      const inside = move(-2, 150);
      assert(inside.z < front - 1 && Math.abs(inside.height) < 0.09, JSON.stringify({ b, inside }));
      const outside = move(2, 155);
      assert(outside.z > front + 0.5, JSON.stringify({ b, outside }));
      // The identical motion offset from the doorway must hit a solid wall.
      body.setTranslation(local(-1.5, front + 2, 1.3), true);
      body.setLinvel({ x: 0, y: 0, z: 0 }, true);
      move(0, 60);
      const wall = move(-2, 150);
      assert(wall.z >= front + 0.29, JSON.stringify({ b, wall }));
      // Cross the aisle towards the dining table or forge workbench.
      body.setTranslation(local(0, b.plan === "smithy" ? -2.5 : -0.42, 1.0), true);
      body.setLinvel({ x: 0, y: 0, z: 0 }, true);
      move(0, 30);
      const table = move(0, 90, -2);
      const expected = b.plan === "smithy" ? -0.29 : -0.975;
      assert(Math.abs(table.x - expected) < 0.05, JSON.stringify({ b, table }));
      plans.add(b.plan);
      walked++;
      console.log(b.plan, b.position, b.yaw, inside);
      world.free();
    }
  }
assert.equal(plans.size, 3);
console.log("entered and exited", walked);
