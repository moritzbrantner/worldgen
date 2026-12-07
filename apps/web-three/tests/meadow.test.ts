import { describe, expect, test } from "bun:test";
import { twoSided } from "../src/render/meadowKit";
import {
  LADDERS,
  ladderFraction,
  MEADOW_QUALITIES,
  meadowTiles,
  PATCH_FLOATS,
  patchMatrix,
  shownCount,
  tileDistance,
  tileView,
  TILE,
  visibleFraction,
} from "../src/world/meadow";

/** Packed patches as `worldgen-meadow` packs them. */
function pack(
  patches: {
    x: number;
    y?: number;
    z: number;
    rank: number;
    species?: number;
    tint?: number;
    yaw?: number;
    scale?: number;
    slope?: [number, number];
  }[],
): Float32Array {
  const packed = new Float32Array(patches.length * PATCH_FLOATS);
  patches.forEach((p, i) => {
    packed.set(
      [
        p.x,
        p.y ?? 0,
        p.z,
        p.yaw ?? 0,
        p.scale ?? 1,
        p.slope?.[0] ?? 0,
        p.slope?.[1] ?? 0,
        p.rank,
        p.species ?? 0,
        p.tint ?? 0,
      ],
      i * PATCH_FLOATS,
    );
  });
  return packed;
}

describe("Grass Lab meadow (#125)", () => {
  test("fields match worldgen-meadow's and nest", () => {
    // The values `worldgen_meadow`'s tests expect.
    for (const [distance, expected] of [
      [0, 1],
      [21, 0.725],
      [30, 0.45],
      [42, 0.315],
      [50, 0.18],
    ] as const) {
      expect(visibleFraction(distance, 60, 12)).toBeCloseTo(expected, 6);
    }
    for (const quality of MEADOW_QUALITIES) {
      const ladder = LADDERS[quality];
      let last = Infinity;
      for (let distance = 0; distance < 80; distance += 0.25) {
        const fraction = ladderFraction(ladder, distance);
        expect(fraction).toBeLessThanOrEqual(last + 1e-9);
        last = fraction;
      }
      expect(ladderFraction(ladder, ladder.coverage + ladder.transition)).toBe(0);
    }
    // Each rung draws less, and nearer, than the next.
    expect(LADDERS.low.coverage).toBeLessThan(LADDERS.medium.coverage);
    expect(LADDERS.medium.coverage).toBeLessThan(LADDERS.high.coverage);
    expect(LADDERS.low.density).toBeLessThan(LADDERS.medium.density);
    expect(LADDERS.high.shadowCascades).toBe(1);
    expect(LADDERS.low.shadowCascades + LADDERS.medium.shadowCascades).toBe(0);
  });

  test("tiles group by species and tint, ranked, with world-aligned boxes", () => {
    const packed = pack([
      { x: 3, y: 2, z: 3, rank: 0.7 },
      { x: 5, y: 4, z: 9, rank: 0.2 },
      { x: 6, z: 2, rank: 0.5, species: 4 },
      { x: TILE + 1, z: 1, rank: 0.1, tint: 2 },
    ]);
    const tiles = meadowTiles(packed);
    expect(tiles).toHaveLength(2);
    const [first, second] = tiles;
    expect(first?.min).toEqual([0, 0, 0]);
    expect(first?.max[0]).toBe(TILE);
    expect(first?.max[1]).toBeCloseTo(4 + 1.2, 6);
    expect(first?.groups.map((g) => [g.species, g.tint, g.ranks.length])).toEqual([
      [0, 0, 2],
      [4, 0, 1],
    ]);
    expect([...(first?.groups[0]?.ranks ?? [])]).toEqual([
      expect.closeTo(0.2, 6),
      expect.closeTo(0.7, 6),
    ]);
    expect(second?.groups[0]?.tint).toBe(2);
    const group = first?.groups[0];
    if (!group) throw new Error("no group");
    expect(shownCount(group, 0)).toBe(0);
    expect(shownCount(group, 0.5)).toBe(1);
    expect(shownCount(group, 1)).toBe(2);
    // The same patches in another order: the same tiles.
    const reversed = pack([
      { x: TILE + 1, z: 1, rank: 0.1, tint: 2 },
      { x: 6, z: 2, rank: 0.5, species: 4 },
      { x: 5, y: 4, z: 9, rank: 0.2 },
      { x: 3, y: 2, z: 3, rank: 0.7 },
    ]);
    expect(meadowTiles(reversed)).toEqual(tiles);
  });

  test("tiles show less with distance and switch to lod1 past the detail distance", () => {
    const [tile] = meadowTiles(pack([{ x: 1, z: 1, rank: 0.9 }]));
    if (!tile) throw new Error("no tile");
    expect(tileDistance(tile, [8, 0.5, 8])).toBe(0);
    expect(tileDistance(tile, [-3, 0.5, 8])).toBe(3);
    const near = tileView(tile, [8, 1, 8], LADDERS.high);
    expect(near).toEqual({ fraction: 1, detailed: true });
    const far = tileView(tile, [8, 1, 8 + 50], LADDERS.high);
    expect(far.detailed).toBe(false);
    expect(far.fraction).toBeLessThan(0.5);
    expect(tileView(tile, [8, 1, 8 + 50], LADDERS.low).fraction).toBe(0);
  });

  test("a patch's matrix roots it and shears it onto the slope, as in Rust", () => {
    const packed = pack([
      { x: 10, y: 4, z: -3, rank: 0.1, yaw: 0.7, scale: 1.2, slope: [0.3, -0.2] },
    ]);
    const m = new Float32Array(16);
    patchMatrix(packed, 0, m, 0);
    const apply = ([x, y, z]: [number, number, number]) => [
      (m[0] ?? 0) * x + (m[4] ?? 0) * y + (m[8] ?? 0) * z + (m[12] ?? 0),
      (m[1] ?? 0) * x + (m[5] ?? 0) * y + (m[9] ?? 0) * z + (m[13] ?? 0),
      (m[2] ?? 0) * x + (m[6] ?? 0) * y + (m[10] ?? 0) * z + (m[14] ?? 0),
    ];
    expect(apply([0, 0, 0])).toEqual([10, 4, -3]);
    const [fx, fy, fz] = apply([0.5, 0, 0.25]) as [number, number, number];
    expect(fy).toBeCloseTo(4 + 0.3 * (fx - 10) - 0.2 * (fz + 3), 5);
    // Upright cards stay upright.
    expect([m[4], m[5], m[6]]).toEqual([0, expect.closeTo(1.2, 6), 0]);
  });

  test("two-sided indices add every triangle reversed", () => {
    expect([...twoSided(new Uint32Array([0, 1, 2, 2, 1, 3]))]).toEqual([
      0, 1, 2, 2, 1, 3, 0, 2, 1, 2, 3, 1,
    ]);
  });
});
