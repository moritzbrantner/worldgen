import { Matrix4, Vector3 } from "three";
import {
  BUSH_SWITCH,
  endAt,
  FOREST_ENTRIES,
  FOREST_KITS,
  modelKey,
  TREE_SWITCH,
  type ForestKitName,
} from "./forest";
import { fetchOk, nodeMatrix, read, transcode, type Gltf, type OutpostTexture } from "./outpostKit";

/**
 * asset-tooling's Greyhaven tree, pine and nature kits (#155), as both lanes draw the forests: every
 * model `worldgen-forest` draws (each tree entry's three individuals, the bushes), each level's
 * primitives with their node transforms baked in, the tint in `COLOR_0` and the wind weights of
 * `_WIND`, the kits' materials and their base colour atlases as RGBA8 mip chains, and each model's
 * switch distances and crown from the tree kits' descriptor. The page serves the kits from
 * `public/kits/<release>` (`scripts/fetch-forest-kits.sh`); the native viewer reads the same files
 * (`apps/wgpu-viewer/src/forest_kit.rs`).
 */
export type ForestPart = {
  positions: Float32Array;
  normals: Float32Array;
  uvs: Float32Array;
  /** RGBA per vertex; empty without `COLOR_0`. */
  colors: Float32Array;
  /** `_WIND`: branch weight, leaf flutter, phase and a spare byte per vertex; empty without. */
  wind: Uint8Array;
  indices: Uint32Array;
  material: number;
};

export type ForestModel = {
  /** Its entry in `FOREST_ENTRIES` and individual (1-based). */
  entry: number;
  individual: number;
  /** Per level, finest first, its parts. */
  levels: ForestPart[][];
  /** Where each coarser level takes over for an unscaled instance (m). */
  switch: number[];
  /** The crown its descriptor declares (asset-tooling#1023), in its frame; null without. */
  crown: Crown | null;
};

/** A crown as the tree kits' descriptors declare it: an ellipsoid's centre and half-axes (m). */
export type Crown = { center: [number, number, number]; radii: [number, number, number] };

export type ForestMaterial = {
  /** Linear RGBA (glTF `baseColorFactor`). */
  baseColor: [number, number, number, number];
  baseColorTexture: number | null;
  metallic: number;
  roughness: number;
  /** glTF `MASK`'s cutoff; null for an opaque material. */
  alphaCutoff: number | null;
  doubleSided: boolean;
};

export type ForestKit = {
  models: ForestModel[];
  materials: ForestMaterial[];
  /** sRGB colour atlases. */
  textures: OutpostTexture[];
  /** The kits found, and the bytes fetched. */
  kits: ForestKitName[];
  bytes: number;
};

type ForestGltf = Gltf & {
  materials?: (NonNullable<Gltf["materials"]>[number] & {
    alphaMode?: string;
    alphaCutoff?: number;
    doubleSided?: boolean;
  })[];
};

type DescriptorLevel = { referenceMaxDistance?: number | null; variant?: string };

type Descriptor = {
  assets?: {
    key?: string;
    lods?: { levels?: DescriptorLevel[] };
    /** The old-growth kit's chain, impostor last. */
    lodChain?: { levels?: DescriptorLevel[] };
    crown?: { center?: unknown; radii?: unknown };
    /** The scatter kits': no piece drawn farther (m). */
    maxDistance?: number | null;
  }[];
};

/** What a kit's descriptor says of one asset (`forest_kit.rs`'s `Declared`). */
type Declared = {
  switch: number[] | null;
  crown: Crown | null;
  maxDistance: number | null;
  /** How many levels (impostors aside) it lists. */
  levels: number | null;
};

function vec3(value: unknown): [number, number, number] | null {
  if (!Array.isArray(value) || value.length !== 3) return null;
  const [x, y, z] = value as unknown[];
  return typeof x === "number" && typeof y === "number" && typeof z === "number" ? [x, y, z] : null;
}

/** Shares textures and materials across models: the kits' models reuse their atlases. */
class Loader {
  textures: OutpostTexture[] = [];
  materials: ForestMaterial[] = [];
  bytes = 0;
  #textureIndex = new Map<string, Promise<number>>();
  #materialIndex = new Map<string, number>();

  async fetchBytes(url: URL): Promise<ArrayBuffer> {
    const bytes = await (await fetchOk(url)).arrayBuffer();
    this.bytes += bytes.byteLength;
    return bytes;
  }

  texture(url: URL): Promise<number> {
    let index = this.#textureIndex.get(url.href);
    if (!index) {
      index = this.fetchBytes(url)
        .then(transcode)
        .then((texture) => this.textures.push({ ...texture, srgb: true }) - 1);
      this.#textureIndex.set(url.href, index);
    }
    return index;
  }

  async material(gltf: ForestGltf, base: URL, index: number): Promise<number> {
    const material = gltf.materials?.[index];
    if (!material) throw new Error(`material ${index} missing`);
    const pbr = material.pbrMetallicRoughness ?? {};
    const ref = pbr.baseColorTexture;
    const texture = ref ? gltf.textures?.[ref.index] : undefined;
    const source = texture?.extensions?.KHR_texture_basisu?.source ?? texture?.source;
    const uri = source === undefined ? undefined : gltf.images?.[source]?.uri;
    const [r = 1, g = 1, b = 1, a = 1] = pbr.baseColorFactor ?? [];
    const loaded: ForestMaterial = {
      baseColor: [r, g, b, a],
      baseColorTexture: uri ? await this.texture(new URL(uri, base)) : null,
      metallic: pbr.metallicFactor ?? 1,
      roughness: pbr.roughnessFactor ?? 1,
      alphaCutoff: material.alphaMode === "MASK" ? (material.alphaCutoff ?? 0.5) : null,
      doubleSided: material.doubleSided ?? false,
    };
    const key = JSON.stringify(loaded);
    const existing = this.#materialIndex.get(key);
    if (existing !== undefined) return existing;
    const at = this.materials.push(loaded) - 1;
    this.#materialIndex.set(key, at);
    return at;
  }

  /** Every primitive of one level's scene, its node transforms baked in. */
  async scene(url: URL): Promise<ForestPart[]> {
    const text = await (await fetchOk(url)).text();
    const gltf = JSON.parse(text) as ForestGltf;
    this.bytes += text.length;
    const buffers = await Promise.all(
      gltf.buffers.map((buffer) => this.fetchBytes(new URL(buffer.uri, url))),
    );
    const parts: ForestPart[] = [];
    const stack: [number, Matrix4][] = (gltf.scenes[gltf.scene ?? 0]?.nodes ?? []).map((n) => [
      n,
      new Matrix4(),
    ]);
    while (stack.length > 0) {
      const [index, parent] = stack.pop() ?? [0, new Matrix4()];
      const node = gltf.nodes[index];
      if (!node) continue;
      const transform = parent.clone().multiply(nodeMatrix(node));
      for (const child of node.children ?? []) stack.push([child, transform]);
      if (node.mesh === undefined) continue;
      const normalMatrix = new Matrix4().copy(transform).invert().transpose();
      for (const primitive of gltf.meshes[node.mesh]?.primitives ?? []) {
        const accessor = (name: string) => primitive.attributes[name];
        const attribute = (name: string): number[] => {
          const at = accessor(name);
          if (at === undefined) throw new Error(`no ${name}`);
          return read(gltf, buffers, at);
        };
        const point = new Vector3();
        const positions = new Float32Array(attribute("POSITION"));
        const normals = new Float32Array(attribute("NORMAL"));
        const vertices = positions.length / 3;
        for (let at = 0; at < positions.length; at += 3) {
          point.fromArray(positions, at).applyMatrix4(transform).toArray(positions, at);
          point.fromArray(normals, at).transformDirection(normalMatrix).toArray(normals, at);
        }
        let colors = new Float32Array();
        if (accessor("COLOR_0") !== undefined) {
          const values = attribute("COLOR_0");
          const channels = values.length / Math.max(1, vertices);
          colors = new Float32Array(vertices * 4);
          for (let v = 0; v < vertices; v += 1) {
            for (let c = 0; c < 4; c += 1) {
              colors[v * 4 + c] = c < channels ? (values[v * channels + c] ?? 1) : 1;
            }
          }
        }
        // `_WIND` is normalized bytes; `read` hands them over as 0..1.
        const wind =
          accessor("_WIND") === undefined
            ? new Uint8Array()
            : Uint8Array.from(attribute("_WIND"), (v) =>
                Math.round(Math.min(1, Math.max(0, v)) * 255),
              );
        if (primitive.material === undefined) throw new Error("primitive without material");
        parts.push({
          positions,
          normals,
          uvs: new Float32Array(attribute("TEXCOORD_0")),
          colors,
          wind,
          indices: new Uint32Array(read(gltf, buffers, primitive.indices)),
          material: await this.material(gltf, url, primitive.material),
        });
      }
    }
    return parts;
  }
}

/** Each asset's switch distances and crown from a kit's descriptor, by entry key. */
async function descriptorEntries(base: URL): Promise<Map<string, Declared>> {
  const declared = new Map<string, Declared>();
  // The nature kit has none; a static server may answer a missing file with its page.
  const response = await fetch(new URL("descriptor.json", base));
  if (!response.ok) return declared;
  let descriptor: Descriptor;
  try {
    descriptor = (await response.json()) as Descriptor;
  } catch {
    return declared;
  }
  for (const asset of descriptor.assets ?? []) {
    if (!asset.key) continue;
    // The forests draw no impostors. The chain first, as render-engine's kit reader reads it
    // (`LodChain`), so both lanes switch alike.
    const listed = (asset.lodChain?.levels ?? asset.lods?.levels ?? []).filter(
      (level) => level.variant !== "impostor",
    );
    const distances: number[] = [];
    for (const level of listed) {
      if (typeof level.referenceMaxDistance !== "number") break;
      distances.push(level.referenceMaxDistance);
    }
    const center = vec3(asset.crown?.center);
    const radii = vec3(asset.crown?.radii);
    const max = asset.maxDistance;
    declared.set(asset.key, {
      switch: distances.length > 0 ? distances : null,
      crown: center && radii && Math.min(...radii) > 0 ? { center, radii } : null,
      maxDistance: typeof max === "number" && max > 0 ? max : null,
      levels: listed.length > 0 ? listed.length : null,
    });
  }
  return declared;
}

/** The kits under `root` (the page's `kits/` URL); a kit not fetched leaves its plants primitive. */
export async function loadForestKit(root: URL): Promise<ForestKit> {
  const loader = new Loader();
  const models: ForestModel[] = [];
  const kits: ForestKitName[] = [];
  for (const kit of FOREST_KITS) {
    const base = new URL(`${kit}/`, root);
    const probe = await fetch(
      new URL(`scenes/${FOREST_ENTRIES.find((e) => e.kit === kit)?.key}/default.gltf`, base),
      {
        method: "HEAD",
      },
    );
    if (!probe.ok) {
      console.warn(
        `${kit}: primitives (not fetched); run apps/web-three/scripts/fetch-forest-kits.sh`,
      );
      continue;
    }
    kits.push(kit);
    const declared = await descriptorEntries(base);
    const fallback = kit === "greyhaven-nature" ? BUSH_SWITCH : TREE_SWITCH;
    const loaded = await Promise.all(
      FOREST_ENTRIES.flatMap((entry, index) =>
        entry.kit !== kit
          ? []
          : Array.from({ length: entry.individuals }, async (_, i) => {
              const individual = i + 1;
              const key = modelKey(index, individual);
              const declares = declared.get(key);
              const switchAt = [...(declares?.switch ?? fallback)];
              const levels: ForestPart[][] = [];
              // The levels the descriptor lists (the scatter kits end each one at a distance, so
              // they list as many as they have distances), else one more than the distances.
              const count = declares?.levels ?? switchAt.length + 1;
              for (let level = 0; level < count; level += 1) {
                const file = level === 0 ? "default.gltf" : `lod${level}.gltf`;
                const url = new URL(`scenes/${key}/${file}`, base);
                try {
                  levels.push(await loader.scene(url));
                } catch (error) {
                  if (level === 0) return null;
                  console.warn(`${key}: ${String(error)}`);
                  break;
                }
              }
              // One switch fewer than levels, as natively (`forest_kit.rs`).
              switchAt.length = Math.max(0, levels.length - 1);
              if (declares?.maxDistance) endAt(levels, switchAt, declares.maxDistance);
              return {
                entry: index,
                individual,
                levels,
                switch: switchAt,
                crown: declares?.crown ?? null,
              } satisfies ForestModel;
            }),
      ),
    );
    for (const model of loaded) if (model) models.push(model);
  }
  return {
    models,
    materials: loader.materials,
    textures: loader.textures,
    kits,
    bytes: loader.bytes,
  };
}

/** The kits' URL under the page's base path. */
export function forestKitsUrl(): URL {
  return new URL(`${import.meta.env.BASE_URL}kits/`, window.location.href);
}
