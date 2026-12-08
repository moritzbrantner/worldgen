import { beforeAll, describe, expect, test } from "bun:test";
import { dirname } from "node:path";
import { terrainHeightfield } from "../src/world/terrainHeightfield";
import type { ChunkSnapshot } from "../src/world/types";

// Rapier as `@react-three/rapier` loads it (a transitive dependency).
type Rapier = typeof import("@dimforge/rapier3d-compat");
let RAPIER: Rapier;
beforeAll(async () => {
  const wrapper = dirname(Bun.resolveSync("@react-three/rapier", import.meta.dir));
  RAPIER = (await import(Bun.resolveSync("@dimforge/rapier3d-compat", wrapper))) as Rapier;
  await RAPIER.init();
});

/** A lattice chunk like `generate_chunk`'s, with rough heights. */
function chunk(x: number, z: number, size: number, resolution: number): ChunkSnapshot {
  const side = resolution + 1;
  const step = size / resolution;
  const positions = new Float32Array(side * side * 3);
  const indices: number[] = [];
  for (let row = 0; row < side; row += 1) {
    for (let column = 0; column < side; column += 1) {
      const wx = (x * resolution + column) * step - size / 2;
      const wz = (z * resolution + row) * step - size / 2;
      const i = (row * side + column) * 3;
      positions[i] = wx;
      positions[i + 1] =
        Math.sin(wx * 0.31) * 4 +
        Math.cos(wz * 0.53) * 3 +
        (((((z * resolution + row) * 7 + (x * resolution + column) * 13) % 5) + 5) % 5);
      positions[i + 2] = wz;
    }
  }
  for (let row = 0; row < resolution; row += 1) {
    for (let column = 0; column < resolution; column += 1) {
      const a = row * side + column;
      indices.push(a, a + side, a + 1, a + 1, a + side, a + side + 1);
    }
  }
  const empty = new Float32Array();
  return {
    coord: { x, z },
    config: { size, resolution },
    positions,
    normals: empty,
    colors: empty,
    indices: Uint32Array.from(indices),
    biomes: new Uint8Array(),
    temperatures: empty,
    moistures: empty,
    continentalness: empty,
    waterPositions: empty,
    waterIndices: new Uint32Array(),
    waterDepths: empty,
    waterAttributes: empty,
    wetness: empty,
    cavePositions: empty,
    caveIndices: new Uint32Array(),
    trees: [],
    shrubs: [],
    rocks: [],
    buildings: [],
  };
}

function groundHits(world: InstanceType<Rapier["World"]>, points: Array<[number, number]>) {
  return points.map(([x, z]) => {
    const ray = new RAPIER.Ray({ x, y: 100, z }, { x: 0, y: -1, z: 0 });
    const hit = world.castRay(ray, 400, true);
    return hit ? 100 - hit.timeOfImpact : undefined;
  });
}

describe("terrain heightfield (#29)", () => {
  test("collides exactly where the drawn triangles are", () => {
    for (const [x, z] of [
      [0, 0],
      [-1, 2],
      [3, -4],
    ] as const) {
      const snapshot = chunk(x, z, 64, 32);
      const mesh = new RAPIER.World({ x: 0, y: 0, z: 0 });
      mesh.createCollider(RAPIER.ColliderDesc.trimesh(snapshot.positions, snapshot.indices));
      const field = terrainHeightfield(snapshot);
      const ground = new RAPIER.World({ x: 0, y: 0, z: 0 });
      ground.createCollider(
        RAPIER.ColliderDesc.heightfield(
          field.rows,
          field.columns,
          field.heights,
          new RAPIER.Vector3(field.scale.x, field.scale.y, field.scale.z),
        ).setTranslation(...field.position),
      );
      mesh.step();
      ground.step();
      // Points inside cells (both triangles), on lattice lines and corners.
      const step = 2;
      const origin = [x * 64 - 32, z * 64 - 32];
      const points: Array<[number, number]> = [];
      for (let i = 0; i < 400; i += 1) {
        const u = (i * 0.6180339) % 1;
        const v = (i * 0.7548776) % 1;
        points.push([origin[0]! + 0.01 + u * 63.98, origin[1]! + 0.01 + v * 63.98]);
      }
      points.push([origin[0]! + 5 * step, origin[1]! + 7 * step]);
      points.push([origin[0]! + 5 * step + 0.5, origin[1]! + 7 * step]);
      const expected = groundHits(mesh, points);
      const actual = groundHits(ground, points);
      for (let index = 0; index < points.length; index += 1) {
        expect(expected[index]).toBeDefined();
        expect(actual[index]).toBeDefined();
        expect(Math.abs(actual[index]! - expected[index]!)).toBeLessThan(1e-3);
      }
      mesh.free();
      ground.free();
    }
  });

  test("neighbouring heightfields meet at the shared border", () => {
    const left = terrainHeightfield(chunk(-1, 0, 64, 32));
    const right = terrainHeightfield(chunk(0, 0, 64, 32));
    expect(left.position[0] + left.scale.x / 2).toBeCloseTo(
      right.position[0] - right.scale.x / 2,
      4,
    );
    // The shared column has the same heights in both.
    const side = 33;
    for (let row = 0; row < side; row += 1) {
      expect(left.heights[row + 32 * side]).toBe(right.heights[row]!);
    }
  });

  test("refuses a chunk that is not a full lattice", () => {
    const snapshot = chunk(0, 0, 64, 4);
    expect(() =>
      terrainHeightfield({ ...snapshot, positions: snapshot.positions.subarray(3) }),
    ).toThrow();
  });
});
