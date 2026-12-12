import {
  Kit,
  kitMaterialConventions,
  type KitDescriptor,
  type KitGltf,
  type KitManifest,
} from "@moritzbrantner/three-lighting/kits";
import { Matrix4, Vector3 } from "three";
import {
  fetchOk,
  generateTangents,
  nodeMatrix,
  read,
  transcode,
  type Gltf,
  type OutpostTexture,
} from "./outpostKit";
import { rockTable, rocksEnabled, type RockTable } from "./rocks";

/**
 * asset-tooling's rock kits (`docs/rocks.md`), as both lanes draw the rocks and Rapier collides with
 * them: every piece `worldgen-rocks` draws (`limestone-rocks`, `river-stones`, `crag-kit`'s
 * outcrops on their baked levels, `greyhaven-old-growth`'s mossy stones), each level's primitives
 * with their node transforms baked in, the tint in `COLOR_0` and tangents (MikkTSpace where the
 * file has none), the kits' materials with their colour, normal and roughness maps as RGBA8 mip
 * chains (capped at {@link MAX_TEXTURE} px), each piece's switch distances and scatter distance from
 * its descriptor's LOD chain, and the collision mesh it declares. The page serves the kits from
 * `public/kits/<release>` (`scripts/fetch-rock-kits.sh`); the native viewer reads the same files
 * through render-engine-kits (`apps/wgpu-viewer/src/rock_kit.rs`).
 */
export type RockPart = {
  positions: Float32Array;
  normals: Float32Array;
  uvs: Float32Array;
  /** xyz and the bitangent sign; empty without a tangent-space normal map. */
  tangents: Float32Array;
  /** RGBA per vertex; empty without `COLOR_0`. */
  colors: Float32Array;
  indices: Uint32Array;
  material: number;
};

export type RockKitPiece = {
  /** Its index in `worldgen_rocks::PIECES`. */
  piece: number;
  /** Per level, finest first, its parts. */
  levels: RockPart[][];
  /** Where each coarser level takes over for an unscaled piece (m). */
  switch: number[];
  /** Not drawn beyond this distance (m), whatever its scale; null for none. */
  maxDistance: number | null;
  /** The closed collision mesh its descriptor declares (`collisionMesh`), in its frame; null without. */
  collision: { vertices: Float32Array; triangles: Uint32Array } | null;
};

export type RockMaterial = {
  release: string;
  /** Linear RGBA (glTF `baseColorFactor`). */
  baseColor: [number, number, number, number];
  baseColorTexture: number | null;
  metallicRoughnessTexture: number | null;
  normalTexture: number | null;
  /** Whether the normal map is in object space (`extras.normalMapSpace`). */
  objectSpace: boolean;
  metallic: number;
  roughness: number;
  doubleSided: boolean;
};

export type RockKit = {
  pieces: RockKitPiece[];
  materials: RockMaterial[];
  textures: OutpostTexture[];
  /** The kits found, the bytes fetched, and why any piece was left to its stand-in. */
  kits: string[];
  bytes: number;
  missing: string[];
};

/** The largest texture edge the rocks upload: larger KTX2 levels are dropped (the crag atlas). */
export const MAX_TEXTURE = 2048;

/** `texture`'s mip chain without its levels above `max` px. */
export function capTexture<T extends { width: number; height: number; levels: Uint8Array[] }>(
  texture: T,
  max: number,
): T {
  let { width, height, levels } = texture;
  while ((width > max || height > max) && levels.length > 1) {
    width = Math.max(1, width >> 1);
    height = Math.max(1, height >> 1);
    levels = levels.slice(1);
  }
  return { ...texture, width, height, levels };
}

type RockGltf = Gltf & {
  materials?: (NonNullable<Gltf["materials"]>[number] & {
    doubleSided?: boolean;
    extras?: { normalMapSpace?: unknown };
  })[];
};

type Descriptor = KitDescriptor;

class Loader {
  textures: OutpostTexture[] = [];
  materials: RockMaterial[] = [];
  bytes = 0;
  #textureIndex = new Map<string, Promise<number>>();
  #materialIndex = new Map<string, number>();

  texture(url: URL, srgb: boolean): Promise<number> {
    const key = `${url.href}|${srgb}`;
    let index = this.#textureIndex.get(key);
    if (!index) {
      index = fetchOk(url)
        .then((response) => response.arrayBuffer())
        .then((bytes) => {
          this.bytes += bytes.byteLength;
          return transcode(bytes);
        })
        .then((texture) => this.textures.push(capTexture({ ...texture, srgb }, MAX_TEXTURE)) - 1);
      this.#textureIndex.set(key, index);
    }
    return index;
  }

  async material(gltf: RockGltf, base: URL, index: number, release: string): Promise<number> {
    const material = gltf.materials?.[index];
    if (!material) throw new Error(`material ${index} missing`);
    const image = (ref: { index: number } | undefined): URL | null => {
      if (!ref) return null;
      const texture = gltf.textures?.[ref.index];
      const source = texture?.extensions?.KHR_texture_basisu?.source ?? texture?.source;
      const uri = source === undefined ? undefined : gltf.images?.[source]?.uri;
      return uri ? new URL(uri, base) : null;
    };
    const pbr = material.pbrMetallicRoughness ?? {};
    const color = image(pbr.baseColorTexture);
    const normal = image(material.normalTexture);
    const mr = image(pbr.metallicRoughnessTexture);
    const [r = 1, g = 1, b = 1, a = 1] = pbr.baseColorFactor ?? [];
    const loaded: RockMaterial = {
      release,
      baseColor: [r, g, b, a],
      baseColorTexture: color ? await this.texture(color, true) : null,
      metallicRoughnessTexture: mr ? await this.texture(mr, false) : null,
      normalTexture: normal ? await this.texture(normal, false) : null,
      objectSpace:
        kitMaterialConventions(gltf as unknown as KitGltf, index).normalMapSpace === "object",
      metallic: pbr.metallicFactor ?? 1,
      roughness: pbr.roughnessFactor ?? 1,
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
  async scene(url: URL, release: string): Promise<RockPart[]> {
    const response = await fetchOk(url);
    const text = await response.text();
    this.bytes += text.length;
    const gltf = JSON.parse(text) as RockGltf;
    const buffers = await Promise.all(
      gltf.buffers.map(async (buffer) => {
        const bytes = await (await fetchOk(new URL(buffer.uri, url))).arrayBuffer();
        this.bytes += bytes.byteLength;
        return bytes;
      }),
    );
    const parts: RockPart[] = [];
    const stack: [number, Matrix4][] = (gltf.scenes[gltf.scene ?? 0]?.nodes ?? []).map((n) => [
      n,
      new Matrix4(),
    ]);
    const point = new Vector3();
    while (stack.length > 0) {
      const [index, parent] = stack.pop() ?? [0, new Matrix4()];
      const node = gltf.nodes[index];
      if (!node) continue;
      const transform = parent.clone().multiply(nodeMatrix(node));
      for (const child of node.children ?? []) stack.push([child, transform]);
      if (node.mesh === undefined) continue;
      const normalMatrix = new Matrix4().copy(transform).invert().transpose();
      for (const primitive of gltf.meshes[node.mesh]?.primitives ?? []) {
        const attribute = (name: string): number[] => {
          const at = primitive.attributes[name];
          if (at === undefined) throw new Error(`no ${name}`);
          return read(gltf, buffers, at);
        };
        const positions = new Float32Array(attribute("POSITION"));
        const normals = new Float32Array(attribute("NORMAL"));
        const uvs = new Float32Array(attribute("TEXCOORD_0"));
        const indices = new Uint32Array(read(gltf, buffers, primitive.indices));
        for (let at = 0; at < positions.length; at += 3) {
          point.fromArray(positions, at).applyMatrix4(transform).toArray(positions, at);
          point.fromArray(normals, at).transformDirection(normalMatrix).toArray(normals, at);
        }
        if (primitive.material === undefined) throw new Error("primitive without material");
        const material = await this.material(gltf, url, primitive.material, release);
        const kit = this.materials[material];
        // Tangents where a tangent-space normal map needs them: the file's, else generated.
        let tangents: Float32Array = new Float32Array();
        if (kit?.normalTexture !== null && !kit?.objectSpace) {
          if (primitive.attributes["TANGENT"] === undefined) {
            tangents = generateTangents(positions, normals, uvs, indices);
          } else {
            tangents = new Float32Array(attribute("TANGENT"));
            for (let at = 0; at < tangents.length; at += 4) {
              point.fromArray(tangents, at).transformDirection(transform).toArray(tangents, at);
            }
          }
        }
        let colors = new Float32Array();
        if (primitive.attributes["COLOR_0"] !== undefined) {
          const raw = attribute("COLOR_0");
          const vertices = positions.length / 3;
          const channels = Math.max(1, Math.round(raw.length / Math.max(vertices, 1)));
          colors = new Float32Array(vertices * 4);
          for (let v = 0; v < vertices; v += 1) {
            for (let c = 0; c < 4; c += 1) {
              colors[v * 4 + c] = c < channels ? (raw[v * channels + c] ?? 1) : 1;
            }
          }
        }
        parts.push({ positions, normals, uvs, tangents, colors, indices, material });
      }
    }
    return parts;
  }
}

/** A descriptor's `collisionMesh` (`vertices` and `triangles`), or null. */
function collisionOf(piece: Record<string, unknown> | null): RockKitPiece["collision"] {
  const mesh = piece?.["collisionMesh"] as
    | { vertices?: number[][]; triangles?: number[][] }
    | undefined;
  if (!mesh?.vertices?.length || !mesh.triangles?.length) return null;
  return {
    vertices: new Float32Array(mesh.vertices.flat()),
    triangles: new Uint32Array(mesh.triangles.flat()),
  };
}

/** Loads every piece of `table` whose kit is under `root` (the page's `kits/` URL). */
export async function loadRockKit(root: URL, table: RockTable): Promise<RockKit> {
  const loader = new Loader();
  const pieces: RockKitPiece[] = [];
  const kits: string[] = [];
  const missing: string[] = [];
  const releases = [...new Set(table.pieces.map((p) => p.release))];
  for (const release of releases) {
    const base = new URL(`${release}/`, root);
    let kit: Kit;
    try {
      const manifest = (await (
        await fetchOk(new URL("manifest.json", base))
      ).json()) as KitManifest;
      const descriptor = (await (
        await fetchOk(new URL("descriptor.json", base))
      ).json()) as Descriptor;
      kit = new Kit(manifest, descriptor);
    } catch (error) {
      missing.push(`${release}: not fetched (${String(error)})`);
      continue;
    }
    kits.push(release);
    for (const [index, piece] of table.pieces.entries()) {
      if (piece.release !== release) continue;
      try {
        const chain = kit.lodChain(piece.key);
        const variants = chain
          ? chain.levels
              .filter((level) => level.level !== "impostor")
              .map((level) => (piece.baked && level.baked) || level.variant)
          : kit.lodVariants(piece.key).filter((v) => v !== "impostor");
        if (variants.length === 0) throw new Error("not in the kit's manifest");
        const levels: RockPart[][] = [];
        for (const variant of variants) {
          const path = kit.scenePath(piece.key, variant);
          if (!path) throw new Error(`no ${variant}`);
          levels.push(await loader.scene(new URL(path, base), release));
        }
        const ends = chain?.levels.slice(0, levels.length - 1).map((l) => l.referenceMaxDistance);
        const switches =
          ends && ends.length === levels.length - 1 && ends.every((d) => d !== null)
            ? (ends as number[])
            : table.switch.slice(0, levels.length - 1);
        pieces.push({
          piece: index,
          levels,
          switch: switches,
          maxDistance: chain?.maxDistance ?? kit.piece(piece.key)?.maxDistance ?? null,
          collision: collisionOf(kit.piece(piece.key) as Record<string, unknown> | null),
        });
      } catch (error) {
        missing.push(`${piece.key}: ${String(error)}`);
      }
    }
  }
  return {
    pieces,
    materials: loader.materials,
    textures: loader.textures,
    kits,
    bytes: loader.bytes,
    missing,
  };
}

/** The kits' URL under the page's base path. */
export function rockKitsUrl(): URL {
  return new URL(`${import.meta.env.BASE_URL}kits/`, window.location.href);
}

let loading: Promise<RockKit | null> | undefined;

/**
 * The rock kits, fetched once per page for both the lane and the Rapier colliders; `?rocks=off`
 * keeps the stand-ins. A kit not fetched (or a broken piece) leaves its rocks to their stand-ins
 * and the console says which and why.
 */
export function sharedRockKit(): Promise<RockKit | null> {
  loading ??= rocksEnabled(window.location.search)
    ? rockTable()
        .then((table) => loadRockKit(rockKitsUrl(), table))
        .then((kit) => {
          for (const reason of kit.missing) {
            console.warn(
              `rocks: stand-ins for ${reason}; run apps/web-three/scripts/fetch-rock-kits.sh`,
            );
          }
          return kit.pieces.length > 0 ? kit : null;
        })
        .catch((error: unknown) => {
          console.warn(`rocks: stand-ins (${String(error)})`);
          return null;
        })
    : Promise.resolve(null);
  return loading;
}
