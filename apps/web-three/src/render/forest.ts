/**
 * The forests (#155): worldgen-core's trees and shrubs drawn from asset-tooling's Greyhaven tree,
 * pine and nature kits, as `crates/worldgen-forest` draws them natively and on WebGPU. The page's
 * generation worker plants each chunk (`worldgen-wasm` packs `ChunkSnapshot.plants`); this is the
 * WebGL 2 lane's mirror of the crate's rule for the levels of detail and their cross-fades, its
 * kit entries and its foliage values, checked against `crates/worldgen-forest/fixtures/forest.json`
 * (`tests/forest.test.ts`).
 */

/** A kit the forests draw from, by release (its directory under `public/kits`). */
export type ForestKitName =
  | "greyhaven-trees"
  | "greyhaven-pines"
  | "greyhaven-nature"
  | "woodland-bushes"
  | "greyhaven-old-growth"
  | "greyhaven-forest-floor"
  | "greyhaven-deadwood";

export const FOREST_KITS: readonly ForestKitName[] = [
  "greyhaven-trees",
  "greyhaven-pines",
  "greyhaven-nature",
  "woodland-bushes",
  "greyhaven-old-growth",
  "greyhaven-forest-floor",
  "greyhaven-deadwood",
];

/**
 * What a model is in the forest (`worldgen_forest::Role`): a tree (crown, far shell shadows), a
 * bush (crown, near shadows), ground cover (no crown; cards flutter, the rest stays still) or dead
 * wood (bark without wind).
 */
export type ForestRole = "tree" | "bush" | "cover" | "wood";

/** One kit entry the forests draw (`worldgen_forest::ENTRIES`), by index. */
export type ForestEntry = {
  kit: ForestKitName;
  key: string;
  individuals: number;
  role: ForestRole;
};

const entry = (kit: ForestKitName, key: string, individuals: number, role: ForestRole) => ({
  kit,
  key,
  individuals,
  role,
});
const tree = (key: string): ForestEntry => entry("greyhaven-trees", key, 3, "tree");
const pine = (key: string): ForestEntry => entry("greyhaven-pines", key, 3, "tree");
const bush = (key: string): ForestEntry => entry("greyhaven-nature", key, 1, "bush");
const woodland = (kind: string): ForestEntry[] =>
  [1, 2].map((v) => entry("woodland-bushes", `woodland-bushes.kit.${kind}-${v}`, 1, "bush"));
const ancient = (piece: string): ForestEntry =>
  entry("greyhaven-old-growth", `greyhaven-old-growth.kit.${piece}`, 1, "tree");
const oldGrowth = (piece: string): ForestEntry =>
  entry("greyhaven-old-growth", `greyhaven-old-growth.kit.${piece}`, 1, "cover");
const floor = (piece: string): ForestEntry =>
  entry("greyhaven-forest-floor", `greyhaven-forest-floor.kit.${piece}`, 1, "cover");
const wood = (piece: string): ForestEntry =>
  entry("greyhaven-deadwood", `greyhaven-deadwood.kit.${piece}`, 1, "wood");

export const FOREST_ENTRIES: readonly ForestEntry[] = [
  tree("greyhaven-trees.kit.oak"),
  tree("greyhaven-trees.kit.oak-young"),
  tree("greyhaven-trees.kit.beech"),
  tree("greyhaven-trees.kit.beech-young"),
  tree("greyhaven-trees.kit.alder"),
  tree("greyhaven-trees.kit.birch"),
  pine("greyhaven-pines.kit.scots-pine"),
  pine("greyhaven-pines.kit.scots-pine-windswept"),
  pine("greyhaven-pines.kit.spruce"),
  pine("greyhaven-pines.kit.spruce-young"),
  bush("greyhaven.nature.bush.1"),
  bush("greyhaven.nature.bush.2"),
  bush("greyhaven.nature.bush.3"),
  ...["hazel", "holly", "bramble", "hawthorn", "juniper", "elder"].flatMap(woodland),
  ...["ancient-oak", "ancient-beech", "ancient-yew"].map(ancient),
  ...[
    "roots-trunk-ring",
    "roots-sprawl",
    "branches-mossy",
    "fern-hartstongue",
    "fern-hartstongue-small",
    "fern-polypody",
  ].map(oldGrowth),
  ...["fern", "fern-large", "bracken", "bluebells", "wood-anemone", "mushrooms", "leaf-litter"].map(
    floor,
  ),
  ...[
    "log-oak",
    "log-pine",
    "log-hollow",
    "stump-oak",
    "stump-pine",
    "root-plate",
    "branch-pile",
    "branches-scatter",
  ].map(wood),
];

/**
 * Ends a scatter piece at `max` metres (its kit's `maxDistance`;
 * `worldgen_forest::render::KitModel::end_at`): levels that would only start there are dropped
 * and an empty last level takes over at `max`. `switchAt` has one distance fewer than `levels`.
 */
export function endAt<P>(levels: P[][], switchAt: number[], max: number): void {
  while (switchAt.length > 0 && (switchAt[switchAt.length - 1] ?? 0) >= max) {
    switchAt.pop();
    levels.pop();
  }
  switchAt.push(max);
  levels.push([]);
}

/** A model's kit entry key: the entry's for the first individual, `<key>-<n>` for the others. */
export function modelKey(entry: number, individual: number): string {
  const key = FOREST_ENTRIES[entry]?.key ?? "";
  return individual > 1 ? `${key}-${individual}` : key;
}

/** Floats per packed plant (`worldgen_forest::PLANT_FLOATS`). */
export const PLANT_FLOATS = 24;

/** One packed plant (`worldgen_forest::pack`). */
export type PackedPlant = {
  /** 0 a tree, 1 a shrub, 2 understory, and its index among the chunk's trees, shrubs or understory. */
  source: number;
  index: number;
  entry: number;
  individual: number;
  scale: number;
  /** Where its row starts in the packed array: its tint at `+5`, its matrix at `+8`. */
  at: number;
};

/** The plants of a chunk's `plants` array. */
export function unpackPlants(packed: Float32Array): PackedPlant[] {
  const plants: PackedPlant[] = [];
  for (let at = 0; at + PLANT_FLOATS <= packed.length; at += PLANT_FLOATS) {
    plants.push({
      source: packed[at] ?? 0,
      index: packed[at + 1] ?? 0,
      entry: packed[at + 2] ?? 0,
      individual: packed[at + 3] ?? 1,
      scale: packed[at + 4] ?? 1,
      at,
    });
  }
  return plants;
}

/** The share of each switch distance, before it, over which one level dissolves into the next. */
export const FADE_BAND = 0.08;
/** Cross-fade steps (`worldgen_forest::FADE_STEPS`). */
export const FADE_STEPS = 16;
/** The tree kits' switch distances without a descriptor, and the bushes'. */
export const TREE_SWITCH = [90, 300] as const;
export const BUSH_SWITCH = [40, 120] as const;

/** The scale of the switch distances per quality profile (`worldgen_forest::lod_scale`). */
export function lodScale(profile: string): number {
  if (profile === "low") return 0.5;
  if (profile === "medium") return 0.7;
  return 1;
}

/** Which levels a plant draws: `level` whole at step 0, else cross-faded into `level + 1`. */
export type LevelState = { level: number; step: number };

/** `worldgen_forest::levels_at`: the level state at `distance` for `switch` distances. */
export function levelsAt(
  switchAt: readonly number[],
  levels: number,
  distance: number,
): LevelState {
  const last = Math.max(0, levels - 1);
  const level = Math.min(switchAt.filter((s) => distance >= s).length, last);
  const s = switchAt[level];
  let step = 0;
  if (s !== undefined && level < last && distance > (1 - FADE_BAND) * s) {
    const t = (distance - (1 - FADE_BAND) * s) / (FADE_BAND * s);
    step = Math.round(t * FADE_STEPS);
  }
  if (step >= FADE_STEPS) return { level: Math.min(level + 1, last), step: 0 };
  return { level, step };
}

/**
 * The levels a state draws with their render-engine fades (`Appearance::fade`, three-lighting's
 * `instanceFade`): the outgoing level keeps `1 − t` of its pixels, the incoming one the others (`−t`).
 */
export function levelDraws({ level, step }: LevelState): [number, number][] {
  const t = step / FADE_STEPS;
  return step > 0
    ? [
        [level, 1 - t],
        [level + 1, -t],
      ]
    : [[level, 1]];
}

/** Leaf litter under the crowns (`worldgen_forest::litter`): linear RGB and its strength. */
export const LITTER = { color: [0.075, 0.05, 0.028], strength: 0.88 } as const;

/**
 * Tints `colors` (`stride` floats a vertex, RGB first) towards the litter by each vertex's `canopy`
 * (0–255), as `worldgen_forest::litter` does.
 */
export function tintLitter(colors: Float32Array, canopy: Uint8Array, stride = 4): void {
  const vertices = Math.min(canopy.length, Math.floor(colors.length / stride));
  for (let vertex = 0; vertex < vertices; vertex += 1) {
    const c = canopy[vertex] ?? 0;
    if (c === 0) continue;
    const t = (c / 255) * LITTER.strength;
    const at = vertex * stride;
    for (let i = 0; i < 3; i += 1) {
      const value = colors[at + i] ?? 0;
      colors[at + i] = value + ((LITTER.color[i] ?? 0) - value) * t;
    }
  }
}

/** `?forest=off` draws the trees and shrubs as the primitives, as the native viewer's `--no-forest`. */
export function forestEnabled(search: string): boolean {
  return new URLSearchParams(search).get("forest") !== "off";
}
