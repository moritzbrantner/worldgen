import { BufferAttribute, BufferGeometry, Matrix4, Quaternion, Vector3 } from "three";
import { KTX2Loader } from "three/examples/jsm/loaders/KTX2Loader.js";
import { loadWasm } from "../world/loadWorld";

/**
 * Asset-tooling's modular `outpost-kit` (#126), as both lanes draw the buildings: the descriptor
 * (whose compositions `worldgen-outpost` fits to each building), every module it places with its
 * node transforms baked in, the kit's materials and their textures as RGBA8 mip chains. The page
 * serves the kit from `public/kits/outpost` (`scripts/fetch-outpost-kit.sh`); the native viewer
 * reads the same files (`apps/wgpu-viewer/src/outpost_kit.rs`).
 */
export type OutpostTexture = { width: number; height: number; srgb: boolean; levels: Uint8Array[] };

export type OutpostMaterial = {
  name: string;
  /** Linear RGBA (glTF `baseColorFactor`). */
  baseColor: [number, number, number, number];
  baseColorTexture: number | null;
  normalTexture: number | null;
  metallicRoughnessTexture: number | null;
  metallic: number;
  roughness: number;
};

export type OutpostPrimitive = {
  positions: Float32Array;
  normals: Float32Array;
  uvs: Float32Array;
  /** MikkTSpace, xyz and the bitangent sign. */
  tangents: Float32Array;
  indices: Uint32Array;
  material: number;
};

export type OutpostKit = {
  /** `descriptor.json`'s text. */
  descriptor: string;
  /** Per module, `key|variant`, its primitives in the module's frame. */
  modules: Map<string, OutpostPrimitive[]>;
  materials: OutpostMaterial[];
  textures: OutpostTexture[];
};

export type Gltf = {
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
  meshes: {
    primitives: { attributes: Record<string, number>; indices: number; material?: number }[];
  }[];
  nodes: {
    mesh?: number;
    children?: number[];
    translation?: number[];
    rotation?: number[];
    scale?: number[];
    matrix?: number[];
  }[];
  scenes: { nodes: number[] }[];
  scene?: number;
  materials?: {
    name?: string;
    normalTexture?: { index: number };
    pbrMetallicRoughness?: {
      baseColorFactor?: number[];
      baseColorTexture?: { index: number };
      metallicRoughnessTexture?: { index: number };
      metallicFactor?: number;
      roughnessFactor?: number;
    };
  }[];
  textures?: { source?: number; extensions?: { KHR_texture_basisu?: { source: number } } }[];
  images?: { uri: string }[];
};

const COMPONENTS: Record<string, number> = { SCALAR: 1, VEC2: 2, VEC3: 3, VEC4: 4 };
const SIZES: Record<number, number> = { 5121: 1, 5123: 2, 5125: 4, 5126: 4 };

export function read(gltf: Gltf, buffers: ArrayBuffer[], index: number): number[] {
  const accessor = gltf.accessors[index];
  if (!accessor) throw new Error(`accessor ${index} missing`);
  const view = gltf.bufferViews[accessor.bufferView];
  const buffer = view ? buffers[view.buffer] : undefined;
  const components = COMPONENTS[accessor.type];
  const size = SIZES[accessor.componentType];
  if (!view || !buffer || !components || !size) throw new Error(`accessor ${index} unreadable`);
  const data = new DataView(buffer);
  const stride = view.byteStride ?? components * size;
  const start = (view.byteOffset ?? 0) + (accessor.byteOffset ?? 0);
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
        case 5123:
          out.push(data.getUint16(at, true) / (accessor.normalized ? 65535 : 1));
          break;
        default:
          out.push(data.getUint8(at) / (accessor.normalized ? 255 : 1));
      }
    }
  }
  return out;
}

export async function fetchOk(url: URL): Promise<Response> {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`${url.pathname}: ${response.status}`);
  return response;
}

export function nodeMatrix(node: Gltf["nodes"][number]): Matrix4 {
  if (node.matrix?.length === 16) return new Matrix4().fromArray(node.matrix);
  const [tx = 0, ty = 0, tz = 0] = node.translation ?? [];
  const [rx = 0, ry = 0, rz = 0, rw = 1] = node.rotation ?? [];
  const [sx = 1, sy = 1, sz = 1] = node.scale ?? [];
  return new Matrix4().compose(
    new Vector3(tx, ty, tz),
    new Quaternion(rx, ry, rz, rw),
    new Vector3(sx, sy, sz),
  );
}

/** Uncompressed RGBA8 levels, as both lanes upload them (render-engine takes texels). */
export async function transcode(bytes: ArrayBuffer): Promise<Omit<OutpostTexture, "srgb">> {
  const loader = new KTX2Loader();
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

/** Shares textures and materials across modules: the kit's modules reuse the same resource files. */
class Loader {
  textures: OutpostTexture[] = [];
  materials: OutpostMaterial[] = [];
  #textureIndex = new Map<string, Promise<number>>();
  #materialIndex = new Map<string, number>();

  texture(url: URL, srgb: boolean): Promise<number> {
    const key = `${url.href}|${srgb}`;
    let index = this.#textureIndex.get(key);
    if (!index) {
      index = fetchOk(url)
        .then((response) => response.arrayBuffer())
        .then(transcode)
        .then((texture) => this.textures.push({ ...texture, srgb }) - 1);
      this.#textureIndex.set(key, index);
    }
    return index;
  }

  async material(gltf: Gltf, base: URL, index: number): Promise<number> {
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
    const loaded: OutpostMaterial = {
      name: material.name ?? "",
      baseColor: [r, g, b, a],
      baseColorTexture: color ? await this.texture(color, true) : null,
      normalTexture: normal ? await this.texture(normal, false) : null,
      metallicRoughnessTexture: mr ? await this.texture(mr, false) : null,
      metallic: pbr.metallicFactor ?? 1,
      roughness: pbr.roughnessFactor ?? 1,
    };
    const key = JSON.stringify(loaded);
    const existing = this.#materialIndex.get(key);
    if (existing !== undefined) return existing;
    const at = this.materials.push(loaded) - 1;
    this.#materialIndex.set(key, at);
    return at;
  }

  /** Every primitive of a module's scene, its node transforms baked in. */
  async module(url: URL): Promise<OutpostPrimitive[]> {
    const gltf = (await (await fetchOk(url)).json()) as Gltf;
    const buffers = await Promise.all(
      gltf.buffers.map(async (buffer) => (await fetchOk(new URL(buffer.uri, url))).arrayBuffer()),
    );
    const primitives: OutpostPrimitive[] = [];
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
        const attribute = (name: string): number[] => {
          const at = primitive.attributes[name];
          if (at === undefined) throw new Error(`no ${name}`);
          return read(gltf, buffers, at);
        };
        const point = new Vector3();
        const positions = new Float32Array(attribute("POSITION"));
        const normals = new Float32Array(attribute("NORMAL"));
        const uvs = new Float32Array(attribute("TEXCOORD_0"));
        const indices = new Uint32Array(read(gltf, buffers, primitive.indices));
        for (let at = 0; at < positions.length; at += 3) {
          point.fromArray(positions, at).applyMatrix4(transform).toArray(positions, at);
          point.fromArray(normals, at).transformDirection(normalMatrix).toArray(normals, at);
        }
        // The kit's coarser levels (#146) come without tangents: computed here, as the native
        // viewer generates them, from the transformed mesh.
        let tangents: Float32Array;
        if (primitive.attributes["TANGENT"] === undefined) {
          tangents = generateTangents(positions, normals, uvs, indices);
        } else {
          tangents = new Float32Array(attribute("TANGENT"));
          for (let at = 0; at < tangents.length; at += 4) {
            point.fromArray(tangents, at).transformDirection(transform).toArray(tangents, at);
          }
        }
        if (primitive.material === undefined) throw new Error("primitive without material");
        primitives.push({
          positions,
          normals,
          uvs,
          tangents,
          indices,
          material: await this.material(gltf, url, primitive.material),
        });
      }
    }
    return primitives;
  }
}

/** Loads the descriptor and every module its compositions place from `base` (the kit's URL). */
export async function loadOutpostKit(base: URL): Promise<OutpostKit> {
  const descriptor = await (await fetchOk(new URL("descriptor.json", base))).text();
  const wasm = await loadWasm();
  const loader = new Loader();
  const modules = new Map<string, OutpostPrimitive[]>();
  for (const module of wasm.outpost_modules(descriptor)) {
    const [key, variant] = module.split("|");
    const url = new URL(`scenes/${key}/${variant}.gltf`, base);
    const head = await fetch(url, { method: "HEAD" });
    if (!head.ok) continue;
    modules.set(module, await loader.module(url));
  }
  return { descriptor, modules, materials: loader.materials, textures: loader.textures };
}

/** The kit's URL under the page's base path. */
export function outpostKitUrl(): URL {
  return new URL(`${import.meta.env.BASE_URL}kits/outpost/`, window.location.href);
}

/** The plans and roofs in `worldgen_core::BuildingPlan` and `RoofVariant` order. */
const PLANS = ["house", "farmhouse", "smithy"] as const;

/** Floats per packed building (`worldgen_outpost::BUILDING_FLOATS`). */
export const BUILDING_FLOATS = 9;

/** A chunk's buildings packed as `worldgen_outpost::pack` packs them, for the WebGPU lane. */
export function packBuildings(
  buildings: readonly {
    position: [number, number, number];
    quarter: number;
    plan: string;
    roof: string;
    foundation: number;
    groundRise: number;
    doorDrop?: number;
  }[],
): Float32Array {
  const packed = new Float32Array(buildings.length * BUILDING_FLOATS);
  buildings.forEach((building, index) => {
    const plan = Math.max(0, PLANS.indexOf(building.plan as (typeof PLANS)[number]));
    packed.set(
      [
        ...building.position,
        building.quarter,
        plan,
        building.roof === "slate" ? 1 : 0,
        building.foundation,
        building.groundRise,
        building.doorDrop ?? 0,
      ],
      index * BUILDING_FLOATS,
    );
  });
  return packed;
}

/** Tangents (xyz and handedness) of an indexed mesh, by three's `computeTangents`. */
export function generateTangents(
  positions: Float32Array,
  normals: Float32Array,
  uvs: Float32Array,
  indices: Uint32Array,
): Float32Array {
  const geometry = new BufferGeometry();
  geometry.setAttribute("position", new BufferAttribute(positions, 3));
  geometry.setAttribute("normal", new BufferAttribute(normals, 3));
  geometry.setAttribute("uv", new BufferAttribute(uvs, 2));
  geometry.setIndex(new BufferAttribute(indices, 1));
  geometry.computeTangents();
  const tangents = new Float32Array(geometry.getAttribute("tangent").array);
  geometry.dispose();
  return tangents;
}
