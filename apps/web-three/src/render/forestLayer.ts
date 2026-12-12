import {
  crownFromBounds,
  crownVolume,
  LitMaterial,
  type FoliageVolume,
  type LitMaterialParameters,
} from "@moritzbrantner/three-lighting";
import { bark as barkMaterial, barkDetail, foliage } from "@moritzbrantner/three-lighting/kits";
import {
  BufferAttribute,
  BufferGeometry,
  Color,
  Group,
  InstancedBufferAttribute,
  InstancedMesh,
  type DataTexture,
} from "three";
import {
  FOREST_ENTRIES,
  levelDraws,
  levelsAt,
  unpackPlants,
  type ForestKitName,
  type ForestRole,
  type LevelState,
  type PackedPlant,
} from "./forest";
import type { ForestKit, ForestMaterial, ForestModel } from "./forestKit";

/**
 * The forests on WebGL 2 (#155): the Greyhaven kits' models on three-lighting's `LitMaterial` with
 * render-engine's foliage treatment (three-lighting's `foliage` preset: alpha-to-coverage cards
 * with translucency, the edge-on card fade and both faces lit alike; wind from the kits' `_wind`;
 * bark detail normals and moss; the crown volume, #172), as `worldgen-forest`'s layer draws them
 * on WebGPU and natively. One `InstancedMesh` per model level
 * part for the whole lane: each frame where a plant's level or cross-fade step changed, every shown
 * plant's instances are written again, with its tint (`setColorAt`) and its dithered fade
 * (`instanceFade`).
 */

/** The broadleaves' and the conifers' bark detail maps (asset-tooling's surface-detail set). */
export type Bark = { broadleaf: DataTexture | null; conifer: DataTexture | null };

/** One part of a model level: its geometry and material, and the instanced mesh drawing it. */
type Part = {
  geometry: BufferGeometry;
  material: LitMaterial;
  kitMaterial: number;
  mesh: InstancedMesh;
  fade: InstancedBufferAttribute;
  count: number;
  /** How it casts: `worldgen_forest::render`'s rule (`shadowFor`). */
  shadow: Shadow;
};

/** three-lighting's per-object shadow settings: cascades cast into, and per cascade the geometry. */
type Shadow = { cascades?: number; geometry?: BufferGeometry[] };

/** The first sun cascade a tree casts into through its last level's shell (`FAR_SHADOW_CASCADE`). */
const FAR_SHADOW_CASCADE = 2;

/**
 * `worldgen_forest::render`'s shadow rule: a part casts itself into the near cascades and, from
 * {@link FAR_SHADOW_CASCADE} on, through the same part of the last level (the trunk and crown
 * shell), or not at all where that level has none (the cards); bushes only into the near ones.
 */
function shadowFor(levels: Part[][], level: number, part: Part, tree: boolean): Shadow {
  if (!tree) return { cascades: FAR_SHADOW_CASCADE };
  const last = levels.length - 1;
  if (level === last) return {};
  const shell = levels[last]?.find((p) => p.kitMaterial === part.kitMaterial);
  if (!shell) return { cascades: FAR_SHADOW_CASCADE };
  const own = Array.from({ length: FAR_SHADOW_CASCADE }, () => part.geometry);
  return { geometry: [...own, shell.geometry] };
}

type Model = { levels: Part[][]; switch: number[] };

/** A shown chunk's plants the layer draws, and the level state each was shown at. */
export type ForestChunk = { packed: Float32Array; plants: PackedPlant[]; states: LevelState[] };

/** One material's inputs, so the bark detail can arrive after the kits. */
type MaterialInputs = {
  kit: ForestMaterial;
  height: number;
  attribute: boolean;
  detailed: boolean;
  kitName: ForestKitName;
  role: ForestRole;
  crown: FoliageVolume | null;
};

/**
 * A model's crown volume (`worldgen_forest::render`'s rule): the one its kit declares, else the
 * ellipsoid inscribed in the box of its finest level's cards (the bushes), else none.
 */
export function crownOf(model: ForestModel, materials: ForestMaterial[]): FoliageVolume | null {
  if (model.crown) return crownVolume(model.crown.center, model.crown.radii);
  const min = [Infinity, Infinity, Infinity];
  const max = [-Infinity, -Infinity, -Infinity];
  for (const part of model.levels[0] ?? []) {
    if ((materials[part.material]?.alphaCutoff ?? null) === null) continue;
    for (let at = 0; at + 2 < part.positions.length; at += 3) {
      for (let axis = 0; axis < 3; axis += 1) {
        const v = part.positions[at + axis] ?? 0;
        min[axis] = Math.min(min[axis] ?? v, v);
        max[axis] = Math.max(max[axis] ?? v, v);
      }
    }
  }
  if (!((min[0] ?? Infinity) <= (max[0] ?? -Infinity))) return null;
  return crownFromBounds(min, max);
}

/** A kit's bark detail (`worldgen_forest::render::Bark::of`). */
function barkOf(bark: Bark, kit: ForestKitName): DataTexture | null {
  if (kit === "greyhaven-trees" || kit === "greyhaven-old-growth" || kit === "greyhaven-deadwood")
    return bark.broadleaf;
  if (kit === "greyhaven-pines") return bark.conifer;
  return null;
}

/**
 * The kit material by role (`worldgen_forest::render::material_for`): trees and bushes with the
 * foliage treatment, ground cover's cards alike but its opaque parts still, dead wood as bark
 * without wind.
 */
function foliageParameters(
  { kit, height, attribute, detailed, kitName, role, crown }: MaterialInputs,
  texture: DataTexture | null,
  bark: Bark,
): LitMaterialParameters {
  const base: LitMaterialParameters = {
    baseColor: [kit.baseColor[0], kit.baseColor[1], kit.baseColor[2]],
    baseColorTexture: texture,
    metallic: kit.metallic,
    perceptualRoughness: kit.roughness,
    doubleSided: kit.doubleSided,
    instanceFade: true,
    ...(kit.alphaCutoff === null
      ? {}
      : { alphaMode: "mask" as const, alphaCutoff: kit.alphaCutoff }),
  };
  const weights = attribute ? ("attribute" as const) : ("height" as const);
  const detail = detailed ? barkOf(bark, kitName) : null;
  if (role === "tree" || role === "bush") return foliage(base, { height, weights, crown }, detail);
  if (role === "cover" && kit.alphaCutoff !== null)
    return foliage(base, { height, weights, crown: null }, null);
  return barkMaterial(base, null, detail ? barkDetail(detail) : null);
}

/**
 * The materials the forests draw with, for three-lighting's `prepareMaterials` before the kits
 * arrive (#157): leaf cards and bark in a crown, with `_wind` weights, on a stand-in bark map.
 */
export function declaredForest(
  standIn: DataTexture,
): { material: LitMaterial; instanced: boolean }[] {
  const kit = (alphaCutoff: number | null): ForestMaterial => ({
    baseColor: [1, 1, 1, 1],
    baseColorTexture: null,
    metallic: 0,
    roughness: 1,
    alphaCutoff,
    doubleSided: alphaCutoff !== null,
  });
  const bark = { broadleaf: standIn, conifer: standIn };
  const crown = crownVolume([0, 7, 0], [3, 3, 3]);
  const trees: MaterialInputs[] = [kit(0.5), kit(null)].map((m) => ({
    kit: m,
    height: 10,
    attribute: true,
    detailed: true,
    kitName: "greyhaven-trees",
    role: "tree",
    crown,
  }));
  // The understory's: cover cards in the wind without a crown, and still bark.
  const understory: MaterialInputs[] = [
    {
      kit: kit(0.5),
      height: 1,
      attribute: false,
      detailed: true,
      kitName: "greyhaven-forest-floor",
      role: "cover",
      crown: null,
    },
    {
      kit: kit(null),
      height: 1,
      attribute: false,
      detailed: true,
      kitName: "greyhaven-deadwood",
      role: "wood",
      crown: null,
    },
  ];
  return [...trees, ...understory].map((inputs) => ({
    material: new LitMaterial(foliageParameters(inputs, standIn, bark)),
    instanced: true,
  }));
}

const INITIAL_CAPACITY = 16;

function instancedPart(
  geometry: BufferGeometry,
  material: LitMaterial,
  capacity: number,
  shadow: Shadow,
) {
  const fade = new InstancedBufferAttribute(new Float32Array(capacity).fill(1), 1);
  geometry.setAttribute("instanceFade", fade);
  const mesh = new InstancedMesh(geometry, material, capacity);
  mesh.name = "forest";
  mesh.count = 0;
  // The layer spans the whole ring: its meshes are not culled as one.
  mesh.frustumCulled = false;
  if (shadow.cascades !== undefined) mesh.userData.shadowCascades = shadow.cascades;
  if (shadow.geometry) mesh.userData.shadowGeometry = shadow.geometry;
  mesh.setColorAt(0, new Color(1, 1, 1));
  return { mesh, fade };
}

export class ForestLayer {
  readonly group = new Group();
  readonly bytes: number;
  #models = new Map<string, Model>();
  #materials: { material: LitMaterial; inputs: MaterialInputs; texture: DataTexture | null }[] = [];
  #textures: DataTexture[];
  #bark: Bark;
  #lodScale: number;
  #dirty = true;
  #color = new Color();
  /** The last update's plants per level, cross-fading plants and instances. */
  readonly work = { levels: [0, 0, 0], crossFading: 0, instances: 0, rebuilt: 0 };

  constructor(kit: ForestKit, textures: DataTexture[], bark: Bark, lodScale: number) {
    this.group.name = "forest";
    this.#textures = textures;
    this.#bark = bark;
    this.#lodScale = lodScale;
    const materialIndex = new Map<string, number>();
    let bytes = 0;
    for (const model of kit.models) {
      const entry = FOREST_ENTRIES[model.entry];
      const finest = model.levels[0];
      if (!entry || !finest) continue;
      let height = 0.5;
      for (const part of finest) {
        for (let at = 1; at < part.positions.length; at += 3)
          height = Math.max(height, part.positions[at] ?? 0);
      }
      const attribute = finest.some((part) => part.wind.length > 0);
      const role = entry.role;
      // Ground cover and dead wood have no crown.
      const crown = role === "tree" || role === "bush" ? crownOf(model, kit.materials) : null;
      const count = model.levels.length;
      const levels = model.levels.map((parts, level) =>
        parts.flatMap((part) => {
          const kitMaterial = kit.materials[part.material];
          if (!kitMaterial) return [];
          // The last level is a hull and the trunk, beyond the detail's fade.
          const detailed = level + 1 < Math.max(count, 2);
          // Per model, as its crown is its own.
          const key = `${part.material}|${model.entry}|${model.individual}|${detailed}`;
          let index = materialIndex.get(key);
          if (index === undefined) {
            const inputs: MaterialInputs = {
              kit: kitMaterial,
              height,
              attribute,
              detailed,
              kitName: entry.kit,
              role,
              crown,
            };
            const texture =
              kitMaterial.baseColorTexture === null
                ? null
                : (textures[kitMaterial.baseColorTexture] ?? null);
            index =
              this.#materials.push({
                material: new LitMaterial(foliageParameters(inputs, texture, bark)),
                inputs,
                texture,
              }) - 1;
            materialIndex.set(key, index);
          }
          const material = this.#materials[index]?.material;
          if (!material) return [];
          const geometry = new BufferGeometry();
          geometry.setAttribute("position", new BufferAttribute(part.positions, 3));
          geometry.setAttribute("normal", new BufferAttribute(part.normals, 3));
          geometry.setAttribute("uv", new BufferAttribute(part.uvs, 2));
          if (part.colors.length > 0)
            geometry.setAttribute("color", new BufferAttribute(part.colors, 4));
          if (part.wind.length > 0)
            geometry.setAttribute("_wind", new BufferAttribute(part.wind, 4, true));
          geometry.setIndex(new BufferAttribute(part.indices, 1));
          geometry.computeBoundingSphere();
          for (const attributeData of Object.values(geometry.attributes))
            bytes += attributeData.array.byteLength;
          bytes += part.indices.byteLength;
          const { mesh, fade } = instancedPart(geometry, material, INITIAL_CAPACITY, {});
          this.group.add(mesh);
          return [
            {
              geometry,
              material,
              kitMaterial: part.material,
              mesh,
              fade,
              count: 0,
              shadow: {} as Shadow,
            },
          ];
        }),
      );
      levels.forEach((parts, level) => {
        for (const part of parts) {
          part.shadow = shadowFor(levels, level, part, role === "tree");
          if (part.shadow.cascades !== undefined)
            part.mesh.userData.shadowCascades = part.shadow.cascades;
          if (part.shadow.geometry) part.mesh.userData.shadowGeometry = part.shadow.geometry;
        }
      });
      this.#models.set(`${model.entry}:${model.individual}`, { levels, switch: model.switch });
    }
    this.bytes = bytes;
  }

  /** The model a plant draws: its own individual, else its entry's first, else none. */
  #model(plant: PackedPlant): Model | undefined {
    return (
      this.#models.get(`${plant.entry}:${plant.individual}`) ?? this.#models.get(`${plant.entry}:1`)
    );
  }

  /** Whether the layer draws `plant` (its kit was read). */
  draws(plant: PackedPlant): boolean {
    return this.#model(plant) !== undefined;
  }

  /** The plants of a chunk's packed `plants` the layer draws, ready for {@link update}. */
  chunk(packed: Float32Array): ForestChunk {
    const plants = unpackPlants(packed).filter((plant) => this.draws(plant));
    this.#dirty = true;
    return { packed, plants, states: plants.map(() => ({ level: -1, step: 0 })) };
  }

  /** A chunk stopped showing: its plants go at the next update. */
  forget(): void {
    this.#dirty = true;
  }

  get models(): number {
    return this.#models.size;
  }

  setLodScale(lodScale: number): void {
    this.#lodScale = lodScale;
  }

  /** Draws the bark with `bark`'s detail normals (they may arrive after the kits). */
  setBark(bark: Bark): void {
    this.#bark = bark;
    for (const entry of this.#materials) {
      if (entry.inputs.kit.alphaCutoff !== null) continue;
      const next = new LitMaterial(foliageParameters(entry.inputs, entry.texture, bark));
      for (const model of this.#models.values()) {
        for (const part of model.levels.flat()) {
          if (part.material === entry.material) {
            part.material = next;
            part.mesh.material = next;
          }
        }
      }
      entry.material.dispose();
      entry.material = next;
    }
  }

  /**
   * Shows `chunks`' plants at their levels seen from `eye`, cross-faded across each switch; writes
   * the instances again only when a plant's level or fade step changed (or a chunk came or went).
   */
  update(chunks: Iterable<ForestChunk>, eye: readonly [number, number, number]): void {
    let changed = this.#dirty;
    const shown: ForestChunk[] = [];
    for (const chunk of chunks) {
      shown.push(chunk);
      chunk.plants.forEach((plant, i) => {
        const model = this.#model(plant);
        if (!model) return;
        const at = plant.at + 8;
        const dx = (chunk.packed[at + 12] ?? 0) - eye[0];
        const dy = (chunk.packed[at + 13] ?? 0) - eye[1];
        const dz = (chunk.packed[at + 14] ?? 0) - eye[2];
        const distance = Math.hypot(dx, dy, dz) / Math.max(plant.scale * this.#lodScale, 1e-3);
        const state = levelsAt(model.switch, model.levels.length, distance);
        const last = chunk.states[i];
        if (!last || last.level !== state.level || last.step !== state.step) {
          chunk.states[i] = state;
          changed = true;
        }
      });
    }
    if (!changed) return;
    this.#dirty = false;
    this.work.rebuilt += 1;
    const levels = [0, 0, 0];
    let crossFading = 0;
    for (const model of this.#models.values())
      for (const part of model.levels.flat()) part.count = 0;
    // First count, to grow the meshes that need it.
    for (const chunk of shown) {
      chunk.plants.forEach((plant, i) => {
        const model = this.#model(plant);
        const state = chunk.states[i];
        if (!model || !state) return;
        for (const [level] of levelDraws(state)) {
          for (const part of model.levels[level] ?? []) part.count += 1;
        }
      });
    }
    for (const model of this.#models.values()) {
      for (const part of model.levels.flat()) {
        if (part.count > part.mesh.instanceMatrix.count) this.#grow(part);
        part.mesh.count = 0;
      }
    }
    let instances = 0;
    for (const chunk of shown) {
      const packed = chunk.packed;
      chunk.plants.forEach((plant, i) => {
        const model = this.#model(plant);
        const state = chunk.states[i];
        if (!model || !state) return;
        levels[Math.min(state.level, 2)] = (levels[Math.min(state.level, 2)] ?? 0) + 1;
        if (state.step > 0) crossFading += 1;
        this.#color.setRGB(
          packed[plant.at + 5] ?? 1,
          packed[plant.at + 6] ?? 1,
          packed[plant.at + 7] ?? 1,
        );
        for (const [level, fade] of levelDraws(state)) {
          for (const part of model.levels[level] ?? []) {
            const index = part.mesh.count++;
            const matrices = part.mesh.instanceMatrix.array as Float32Array;
            for (let k = 0; k < 16; k += 1)
              matrices[index * 16 + k] = packed[plant.at + 8 + k] ?? 0;
            part.mesh.setColorAt(index, this.#color);
            part.fade.setX(index, fade);
            instances += 1;
          }
        }
      });
    }
    for (const model of this.#models.values()) {
      for (const part of model.levels.flat()) {
        part.mesh.visible = part.mesh.count > 0;
        if (part.mesh.count === 0) continue;
        part.mesh.instanceMatrix.clearUpdateRanges();
        part.mesh.instanceMatrix.addUpdateRange(0, part.mesh.count * 16);
        part.mesh.instanceMatrix.needsUpdate = true;
        if (part.mesh.instanceColor) {
          part.mesh.instanceColor.clearUpdateRanges();
          part.mesh.instanceColor.addUpdateRange(0, part.mesh.count * 3);
          part.mesh.instanceColor.needsUpdate = true;
        }
        part.fade.clearUpdateRanges();
        part.fade.addUpdateRange(0, part.mesh.count);
        part.fade.needsUpdate = true;
      }
    }
    this.work.levels = levels;
    this.work.crossFading = crossFading;
    this.work.instances = instances;
  }

  /** Replaces `part`'s mesh by one with room for twice its instances. */
  #grow(part: Part): void {
    let capacity = part.mesh.instanceMatrix.count;
    while (capacity < part.count) capacity *= 2;
    this.group.remove(part.mesh);
    part.mesh.dispose();
    const { mesh, fade } = instancedPart(part.geometry, part.material, capacity, part.shadow);
    part.mesh = mesh;
    part.fade = fade;
    this.group.add(mesh);
  }

  dispose(): void {
    this.group.removeFromParent();
    for (const model of this.#models.values()) {
      for (const part of model.levels.flat()) {
        part.mesh.dispose();
        part.geometry.dispose();
      }
    }
    for (const { material } of this.#materials) material.dispose();
    for (const texture of this.#textures) texture.dispose();
  }
}
