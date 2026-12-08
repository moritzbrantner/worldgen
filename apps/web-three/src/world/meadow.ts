/**
 * Grass Lab's meadow (#78, #125) on the page: `worldgen-meadow`'s patches of
 * the `greyhaven-meadow` kit, as the generation worker packs them into
 * `ChunkSnapshot.meadow`, sorted into drawing tiles, with the quality ladder
 * and the distance fields that choose what each tile draws.
 *
 * Placement is `worldgen-meadow`'s alone (Rust, in the worker). This module
 * mirrors only what the WebGL 2 lane needs to draw it the way the WebGPU lane
 * and the native viewer do (`worldgen_meadow::render`): the tiles, the ladder,
 * the fields and each patch's model matrix. `tests/meadow.test.ts` checks
 * them against the crate's values.
 */

/** Floats per packed patch: x, y, z, yaw, scale, slope x, slope z, rank, species, tint. */
export const PATCH_FLOATS = 10;
/** Side of a drawing tile (m); tiles are world-aligned. */
export const TILE = 16;
/** Height above its highest root a tile's box reaches (m). */
export const TILE_HEADROOM = 1.2;
/** Fractions of the patches kept in the mid and far fields. */
export const MID_FRACTION = 0.45;
export const FAR_FRACTION = 0.18;
/** The kit's own draw limit (m). */
export const KIT_MAX_DISTANCE = 60;
/** The kit's pieces, in `worldgen_meadow::Species` order. */
export const SPECIES = [
  "greyhaven-meadow.kit.grass-short",
  "greyhaven-meadow.kit.grass-tall",
  "greyhaven-meadow.kit.grass-clump",
  "greyhaven-meadow.kit.grass-dry",
  "greyhaven-meadow.kit.flowers-yellow",
  "greyhaven-meadow.kit.flowers-white",
  "greyhaven-meadow.kit.flowers-red",
  "greyhaven-meadow.kit.flowers-mixed",
] as const;
/**
 * Whether a species of {@link SPECIES} is flowers (`Species::is_flower`): the kit keeps drawing them
 * beside the grass field (#156).
 */
export function isFlower(species: number): boolean {
  return SPECIES[species]?.startsWith("greyhaven-meadow.kit.flowers-") ?? false;
}
/** The kit's LOD variants, full detail first. */
export const VARIANTS = ["default", "lod1"] as const;
/** Linear tints per biome (`worldgen_meadow::TINTS`). */
export const TINTS: readonly (readonly [number, number, number])[] = [
  [1.0, 1.0, 1.0],
  [0.78, 0.86, 0.74],
  [1.1, 0.98, 0.7],
  [0.86, 0.92, 0.86],
  [0.92, 0.92, 0.82],
];

export const MEADOW_QUALITIES = ["low", "medium", "high"] as const;
export type MeadowQuality = (typeof MEADOW_QUALITIES)[number];

/** How much meadow a quality draws, and how far (`worldgen_meadow::Ladder`). */
export type Ladder = {
  /** Share of the full-density patches kept in the near field. */
  density: number;
  /** Distance from the eye beyond which nothing is drawn (m). */
  coverage: number;
  /** Width of each smooth transition between fields (m). */
  transition: number;
  /** Distance out to which tiles draw the full-detail meshes (m). */
  detail: number;
  /** Sun cascades the meadow casts into; 0 casts none. */
  shadowCascades: number;
};

/** asset-tooling #960's tiers: 680M 720p/30, GTX 1660 1080p/60, RTX 3060 Ti 1080p/60. */
export const LADDERS: Record<MeadowQuality, Ladder> = {
  low: { density: 0.35, coverage: 28, transition: 8, detail: 12, shadowCascades: 0 },
  medium: { density: 0.6, coverage: 42, transition: 10, detail: 22, shadowCascades: 0 },
  high: {
    density: 1,
    coverage: KIT_MAX_DISTANCE,
    transition: 12,
    detail: 36,
    shadowCascades: 1,
  },
};

function smoothstep(edge0: number, edge1: number, value: number): number {
  const t = Math.min(1, Math.max(0, (value - edge0) / (edge1 - edge0)));
  return t * t * (3 - 2 * t);
}

/**
 * Share of the patches visible at `distance`: 1 in the near field (to 35 % of
 * `coverage`), {@link MID_FRACTION} in the mid field (to 70 %),
 * {@link FAR_FRACTION} in the far field, 0 beyond, with smooth transitions
 * centred on each edge. Non-increasing in distance, so the fields nest.
 */
export function visibleFraction(distance: number, coverage: number, transition: number): number {
  const half = transition * 0.5;
  const step = (edge: number) => smoothstep(edge - half, edge + half, distance);
  const toMid = 1 - (1 - MID_FRACTION) * step(coverage * 0.35);
  const toFar = (MID_FRACTION - FAR_FRACTION) * step(coverage * 0.7);
  const toNone = FAR_FRACTION * step(coverage);
  return Math.max(0, toMid - toFar - toNone);
}

/** Share of the full-density patches a ladder keeps at `distance`. */
export function ladderFraction(ladder: Ladder, distance: number): number {
  return ladder.density * visibleFraction(distance, ladder.coverage, ladder.transition);
}

/** The patches of one tile with one mesh and material, sorted by rank. */
export type MeadowGroup = {
  species: number;
  tint: number;
  /** Ranks, ascending. */
  ranks: Float32Array;
  /** Model matrices, 16 floats each, column-major, in rank order. */
  matrices: Float32Array;
};

export type MeadowTile = {
  min: [number, number, number];
  max: [number, number, number];
  groups: MeadowGroup[];
};

/**
 * A packed patch's model matrix, column-major (`Patch::world_from_local`):
 * scale, turn about +Y, the shear onto the ground's slope, then the root.
 */
export function patchMatrix(
  packed: Float32Array,
  patch: number,
  out: Float32Array,
  offset: number,
): void {
  const at = patch * PATCH_FLOATS;
  const [x, y, z, yaw, s, gx, gz] = [0, 1, 2, 3, 4, 5, 6].map((i) => packed[at + i] ?? 0) as [
    number,
    number,
    number,
    number,
    number,
    number,
    number,
  ];
  const sin = Math.sin(yaw);
  const cos = Math.cos(yaw);
  const ax = [cos * s, 0, -sin * s] as const;
  const az = [sin * s, 0, cos * s] as const;
  out.set(
    [
      ax[0],
      gx * ax[0] + gz * ax[2],
      ax[2],
      0,
      0,
      s,
      0,
      0,
      az[0],
      gx * az[0] + gz * az[2],
      az[2],
      0,
      x,
      y,
      z,
      1,
    ],
    offset,
  );
}

/**
 * Sorts packed patches into world-aligned tiles and, per tile, into groups
 * of one species and tint, each by rank (ties by position), as
 * `MeadowChunk::new` does.
 */
export function meadowTiles(packed: Float32Array): MeadowTile[] {
  const count = Math.floor(packed.length / PATCH_FLOATS);
  const tiles = new Map<string, { tx: number; tz: number; groups: Map<number, number[]> }>();
  for (let patch = 0; patch < count; patch += 1) {
    const at = patch * PATCH_FLOATS;
    const tx = Math.floor((packed[at] ?? 0) / TILE);
    const tz = Math.floor((packed[at + 2] ?? 0) / TILE);
    const key = `${tx}:${tz}`;
    let tile = tiles.get(key);
    if (!tile) {
      tile = { tx, tz, groups: new Map() };
      tiles.set(key, tile);
    }
    const group = (packed[at + 8] ?? 0) * 256 + (packed[at + 9] ?? 0);
    const members = tile.groups.get(group);
    if (members) members.push(patch);
    else tile.groups.set(group, [patch]);
  }
  const field = (patch: number, offset: number) => packed[patch * PATCH_FLOATS + offset] ?? 0;
  return [...tiles.values()]
    .sort((a, b) => a.tx - b.tx || a.tz - b.tz)
    .map(({ tx, tz, groups }) => {
      let low = Infinity;
      let high = -Infinity;
      const sorted = [...groups.entries()]
        .sort(([a], [b]) => a - b)
        .map(([key, members]) => {
          members.sort(
            (a, b) =>
              field(a, 7) - field(b, 7) || field(a, 0) - field(b, 0) || field(a, 2) - field(b, 2),
          );
          const ranks = new Float32Array(members.length);
          const matrices = new Float32Array(members.length * 16);
          members.forEach((patch, index) => {
            ranks[index] = field(patch, 7);
            patchMatrix(packed, patch, matrices, index * 16);
            low = Math.min(low, field(patch, 1));
            high = Math.max(high, field(patch, 1));
          });
          return { species: Math.floor(key / 256), tint: key % 256, ranks, matrices };
        });
      return {
        min: [tx * TILE, low, tz * TILE] as [number, number, number],
        max: [(tx + 1) * TILE, high + TILE_HEADROOM, (tz + 1) * TILE] as [number, number, number],
        groups: sorted,
      };
    });
}

/** Distance from `eye` to a tile's box (m). */
export function tileDistance(tile: MeadowTile, eye: readonly [number, number, number]): number {
  let squared = 0;
  for (let axis = 0; axis < 3; axis += 1) {
    const value = eye[axis] ?? 0;
    const outside = Math.max((tile.min[axis] ?? 0) - value, 0, value - (tile.max[axis] ?? 0));
    squared += outside * outside;
  }
  return Math.sqrt(squared);
}

/** How many of a group's patches a fraction keeps. */
export function shownCount(group: MeadowGroup, fraction: number): number {
  let low = 0;
  let high = group.ranks.length;
  while (low < high) {
    const middle = (low + high) >> 1;
    if ((group.ranks[middle] ?? 0) < fraction) low = middle + 1;
    else high = middle;
  }
  return low;
}

/** What a tile draws from `eye` under `ladder`. */
export function tileView(
  tile: MeadowTile,
  eye: readonly [number, number, number],
  ladder: Ladder,
): { fraction: number; detailed: boolean } {
  const distance = tileDistance(tile, eye);
  return { fraction: ladderFraction(ladder, distance), detailed: distance < ladder.detail };
}
