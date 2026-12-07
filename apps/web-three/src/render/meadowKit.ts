import { KTX2Loader } from "three/examples/jsm/loaders/KTX2Loader.js";
import { SPECIES, VARIANTS } from "../world/meadow";

/**
 * Asset-tooling's `greyhaven-meadow` kit for the meadow (#125), as both lanes
 * draw it: each piece's mesh and the atlas they share. The page serves the
 * kit from `public/kits/greyhaven-meadow` (`scripts/fetch-meadow-kit.sh`);
 * the native viewer reads the same files (`apps/wgpu-viewer/src/meadow_kit.rs`).
 */
export type KitMesh = {
  positions: Float32Array;
  normals: Float32Array;
  uvs: Float32Array;
  /** Linear RGBA (`COLOR_0`). */
  colors: Float32Array;
  indices: Uint32Array;
};

export type MeadowKit = {
  /** Per species (`SPECIES` order), full detail then `lod1`. */
  meshes: [KitMesh, KitMesh][];
  /** The atlas's mip chain, sRGB RGBA8, level 0 first. */
  atlas: { width: number; height: number; levels: Uint8Array[] };
};

type Gltf = {
  buffers: { uri: string }[];
  bufferViews: { buffer: number; byteOffset?: number; byteStride?: number }[];
  accessors: {
    bufferView: number;
    byteOffset?: number;
    componentType: number;
    count: number;
    type: string;
    normalized?: boolean;
  }[];
  meshes: { primitives: { attributes: Record<string, number>; indices: number }[] }[];
  images: { uri: string }[];
};

const COMPONENTS: Record<string, number> = { SCALAR: 1, VEC2: 2, VEC3: 3, VEC4: 4 };
const SIZES: Record<number, number> = { 5121: 1, 5123: 2, 5125: 4, 5126: 4 };

function read(gltf: Gltf, buffers: ArrayBuffer[], index: number): number[] {
  const accessor = gltf.accessors[index];
  if (!accessor) throw new Error(`accessor ${index} missing`);
  const view = gltf.bufferViews[accessor.bufferView];
  const buffer = view ? buffers[view.buffer] : undefined;
  const components = COMPONENTS[accessor.type];
  const size = SIZES[accessor.componentType];
  if (!view || !buffer || !components || !size) throw new Error(`accessor ${index} unsupported`);
  const data = new DataView(buffer);
  const start = (view.byteOffset ?? 0) + (accessor.byteOffset ?? 0);
  const stride = view.byteStride ?? size * components;
  const out: number[] = [];
  for (let element = 0; element < accessor.count; element += 1) {
    for (let c = 0; c < components; c += 1) {
      const at = start + element * stride + c * size;
      switch (accessor.componentType) {
        case 5126:
          out.push(data.getFloat32(at, true));
          break;
        case 5125:
          out.push(data.getUint32(at, true));
          break;
        case 5123: {
          const value = data.getUint16(at, true);
          out.push(accessor.normalized ? value / 65535 : value);
          break;
        }
        default: {
          const value = data.getUint8(at);
          out.push(accessor.normalized ? value / 255 : value);
        }
      }
    }
  }
  return out;
}

async function fetchOk(url: URL): Promise<Response> {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`${url.pathname}: ${response.status}`);
  return response;
}

async function piece(url: URL): Promise<{ mesh: KitMesh; image: URL }> {
  const gltf = (await (await fetchOk(url)).json()) as Gltf;
  const buffers = await Promise.all(
    gltf.buffers.map(async ({ uri }) => (await fetchOk(new URL(uri, url))).arrayBuffer()),
  );
  const primitive = gltf.meshes[0]?.primitives[0];
  const image = gltf.images[0];
  if (!primitive || !image) throw new Error(`${url.pathname}: no mesh or image`);
  const attribute = (name: string) => {
    const index = primitive.attributes[name];
    if (index === undefined) throw new Error(`${url.pathname}: no ${name}`);
    return read(gltf, buffers, index);
  };
  const positions = new Float32Array(attribute("POSITION"));
  const vertices = positions.length / 3;
  const colors = attribute("COLOR_0");
  const channels = colors.length / vertices;
  const rgba = new Float32Array(vertices * 4);
  for (let vertex = 0; vertex < vertices; vertex += 1) {
    for (let c = 0; c < 4; c += 1) {
      rgba[vertex * 4 + c] = c < channels ? (colors[vertex * channels + c] ?? 1) : 1;
    }
  }
  return {
    mesh: {
      positions,
      normals: new Float32Array(attribute("NORMAL")),
      uvs: new Float32Array(attribute("TEXCOORD_0")),
      colors: rgba,
      indices: new Uint32Array(read(gltf, buffers, primitive.indices)),
    },
    image: new URL(image.uri, url),
  };
}

/** The atlas's mip chain, transcoded to RGBA8 by three's KTX2Loader (Basis Universal). */
async function transcode(bytes: ArrayBuffer): Promise<MeadowKit["atlas"]> {
  const loader = new KTX2Loader();
  // Uncompressed RGBA8 for both lanes: the WebGPU lane uploads the levels
  // through render-engine, which takes texels, not a GPU's compressed format.
  loader.workerConfig = {
    astcSupported: false,
    astcHDRSupported: false,
    etc1Supported: false,
    etc2Supported: false,
    dxtSupported: false,
    bptcSupported: false,
    pvrtcSupported: false,
  };
  try {
    const texture = await new Promise<{
      mipmaps: { data: Uint8Array; width: number; height: number }[];
      image: { width: number; height: number };
    }>((resolve, reject) => loader.parse(bytes, resolve as never, reject));
    const levels = texture.mipmaps.map((level) => new Uint8Array(level.data));
    return { width: texture.image.width, height: texture.image.height, levels };
  } finally {
    loader.dispose();
  }
}

/** Loads every piece and the atlas from `base` (the kit directory's URL). */
export async function loadMeadowKit(base: URL): Promise<MeadowKit> {
  let image: URL | undefined;
  const meshes: [KitMesh, KitMesh][] = [];
  for (const key of SPECIES) {
    const pair = await Promise.all(
      VARIANTS.map((variant) => piece(new URL(`scenes/${key}/${variant}.gltf`, base))),
    );
    for (const { image: each } of pair) {
      if (image && image.href !== each.href) throw new Error(`${key} uses another atlas`);
      image = each;
    }
    const [full, lod1] = pair;
    if (!full || !lod1) throw new Error(`${key}: missing a variant`);
    meshes.push([full.mesh, lod1.mesh]);
  }
  if (!image) throw new Error("no pieces");
  const atlas = await transcode(await (await fetchOk(image)).arrayBuffer());
  return { meshes, atlas };
}

/** The kit's URL under the page's base path. */
export function meadowKitUrl(): URL {
  return new URL(`${import.meta.env.BASE_URL}kits/greyhaven-meadow/`, window.location.href);
}

/** Each triangle again with the opposite winding (`worldgen_meadow::render::two_sided`). */
export function twoSided(indices: Uint32Array): Uint32Array {
  const out = new Uint32Array(indices.length * 2);
  out.set(indices);
  for (let at = 0; at + 2 < indices.length; at += 3) {
    out[indices.length + at] = indices[at] ?? 0;
    out[indices.length + at + 1] = indices[at + 2] ?? 0;
    out[indices.length + at + 2] = indices[at + 1] ?? 0;
  }
  return out;
}
