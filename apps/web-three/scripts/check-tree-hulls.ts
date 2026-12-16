// Run against a fetched producer descriptor. Exercise the same placement,
// point cloud and Rapier build used by Scenery on both rendering lanes.
import assert from "node:assert/strict";
import { Matrix4, Vector3 } from "three";
import { treeColliders } from "../src/world/sceneryColliders";
import { onSceneryMeshes, publishSceneryMeshes } from "../src/render/scenery";

const { default: R } = await import(
  Bun.resolveSync(
    "@dimforge/rapier3d-compat",
    Bun.resolveSync("@react-three/rapier", import.meta.dir),
  )
);
await R.init();
const path = process.argv[2] ?? "public/kits/greyhaven-trees/descriptor.json";
const { assets } = await Bun.file(path).json();
const world = new R.World({ x: 0, y: 0, z: 0 });
let count = 0;
try {
  for (const asset of assets) {
    const { key, collisionMesh } = asset;
    assert.equal(collisionMesh.convex, true, key);
    const matrix = new Matrix4().makeRotationY(0.7).scale(new Vector3(1.3, 1.3, 1.3));
    matrix.setPosition(12, -3, 24);
    const plants = new Float32Array([0, 0, 1, asset.individual, 1.3, 1, 1, 1, ...matrix.elements]);
    publishSceneryMeshes(
      JSON.stringify({
        ["tree:1:" + asset.individual]: {
          convex: collisionMesh.convex,
          vertices: collisionMesh.vertices.flat(),
          triangles: collisionMesh.triangles.flat(),
        },
      }),
    );
    const stop = onSceneryMeshes((meshes) => {
      const [placed] = treeColliders(plants, meshes);
      assert.equal(placed?.shape, "hull", key);
      const desc = R.ColliderDesc.convexHull(placed!.vertices);
      assert.ok(desc, key);
      const collider = world.createCollider(desc);
      const centre = new Vector3();
      for (const v of collisionMesh.vertices) centre.add(new Vector3().fromArray(v));
      centre.divideScalar(collisionMesh.vertices.length);
      const high = Math.max(...collisionMesh.vertices.map((p: number[]) => p[1]));
      const local = (x: number, y: number, z: number) => new Vector3(x, y, z).applyMatrix4(matrix);
      assert.ok(collider.containsPoint(local(centre.x, centre.y, centre.z)), key);
      assert.ok(!collider.containsPoint(local(centre.x, high + 0.1, centre.z)), key);
      const ray = new R.Ray(
        local(centre.x - 4, centre.y, centre.z),
        new Vector3(1, 0, 0).transformDirection(matrix),
      );
      const hit = collider.castRay(ray, 12, true);
      assert.ok(hit > 0 && hit < 4 * 1.3, key);
      world.removeCollider(collider, false);
      count++;
    });
    stop();
  }
} finally {
  world.free();
}
assert.ok(count > 0 && count === assets.length);
console.log(`Verified ${count} transformed trunk hulls, approach rays and overhead clearances`);
process.exit(0);
