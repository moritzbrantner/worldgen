import {
  DEFAULT_SUN_SHADOWS,
  DEFAULT_WIND,
  FogFalloff,
  GrassField,
  Lighting,
  LitMaterial,
  loadToneMappingLuts,
  SunDisk,
  WaterMaterial,
  type LayeredSurface,
} from "@moritzbrantner/three-lighting";
import {
  applyQuality,
  lightingOptions,
  resolveQuality,
  webgl2Capabilities,
  type QualityProfile,
  type ResolvedQuality,
} from "@moritzbrantner/three-lighting/quality";
import { grassSupport } from "@moritzbrantner/three-lighting/backend";
import {
  BufferAttribute,
  BufferGeometry,
  ConeGeometry,
  CylinderGeometry,
  DataTexture,
  Group,
  InstancedMesh,
  LinearFilter,
  LinearMipmapLinearFilter,
  Matrix4,
  Mesh,
  Object3D,
  RepeatWrapping,
  RGBAFormat,
  SphereGeometry,
  SRGBColorSpace,
  UnsignedByteType,
  WebGLRenderer,
  type Material,
  PerspectiveCamera,
  type Scene,
} from "three";
import type { StreamedChunk } from "../world/activeChunks";
import { loadWasm } from "../world/loadWorld";
import type { OutpostCompositions } from "../generated/worldgen_wasm/worldgen_wasm.js";
import type { OutpostKit, OutpostTexture } from "./outpostKit";
import { lodScale } from "./forest";
import type { ForestKit } from "./forestKit";
import { declaredForest, ForestLayer, type Bark, type ForestChunk } from "./forestLayer";
import type { RockKit } from "./rockKit";
import {
  RockLayer,
  rockStandIns,
  standInGeometries,
  type RockChunk,
  type RockDetail,
} from "./rockLayer";
import { rockTable, type RockTable } from "./rocks";
import {
  isFlower,
  LADDERS,
  meadowTiles,
  shownCount,
  tileView,
  TINTS,
  type MeadowQuality,
  type MeadowTile,
} from "../world/meadow";
import type { TerrainMesh } from "../world/terrainMesh";
import type { ChunkSnapshot, FarTerrainPart, WorldInstance } from "../world/types";
import { FIELD_SPECIES, fieldTile, fieldView, GroundTint, type GrassSource } from "./grassField";
import { twoSided, type MeadowKit } from "./meadowKit";
import {
  grassFieldLog,
  ShownChunks,
  terrainDebug,
  uploadLog,
  type LaneReport,
  type LaneState,
  type MeadowChoice,
  type RenderLane,
  type ShowStats,
} from "./lane";
import { linearFromHex, type SceneLight } from "./sceneLighting";
import type { SurfaceDetail, SurfaceDetailName } from "./surfaceDetail";
import { groundTints, type TerrainKit } from "./terrainKit";

/** Water depth (m) at which the water's vertex alpha reaches 1 (`apps/web-render`'s). */
export const WATER_FALLBACK_DEPTH = 3;
/** Floats per vertex of a snapshot's `waterAttributes`: u, v, current, foam (#124). */
const WATER_ATTRIBUTES = 4;

type Layer = "terrain" | "overhang" | "water" | "trunk" | "crown" | "shrub" | "rock" | "far";

const QUALITY: QualityProfile = "high";
/**
 * The forests' levels of detail on WebGL 2 (#155): the medium profile's switch distances. The
 * fallback has no masked depth prepass, and on the river route's flight at the high profile's
 * distances its frames took 9.7 ms (p50, 33.8 p95) against 2.5 with the primitives; at these, 6.0
 * (21.3 p95).
 */
const FOREST_QUALITY: QualityProfile = "medium";

/** The layers the surface detail dresses (#127). */
type Dressed = "terrain" | "rock" | "trunk";

/** Each dressed layer's map in asset-tooling's surface-detail set. */
const DRESSING: Record<Dressed, SurfaceDetailName> = {
  terrain: "ground-soil-litter",
  rock: "stone-rough",
  trunk: "bark-conifer",
};

/**
 * A dressed layer's material (#127), as `apps/wgpu-viewer/src/scene.rs`'s `terrain_material`,
 * `rock_material` and `trunk_material`: its detail normal map world-mapped (triplanar), the wet
 * banks from the terrain's vertex alpha (already darkened in its colours, so only a sheen) and damp
 * moss on the rocks' flat tops. `detail` is the map's texture, tile size and strength with the set's
 * fade, or null. With the terrain kit's `layered` surface the ground is textured instead (#127,
 * `terrain_material`): the layers bring their own normals, so it takes no detail normal.
 */
function dressedMaterial(
  layer: Dressed,
  detail: {
    texture: DataTexture;
    tileMetres: number;
    strength: number;
    fade: [number, number];
  } | null,
  layered: LayeredSurface | null = null,
): LitMaterial {
  if (layer === "terrain" && layered) {
    return new LitMaterial({
      baseColor: [1, 1, 1],
      perceptualRoughness: 0.92,
      layered,
      wetness: { darkening: 0, perceptualRoughness: 0.3, mask: "vertexColor.a" },
    });
  }
  const mapped = detail
    ? {
        sampling: {
          mapping: "triplanar" as const,
          metresPerTile: detail.tileMetres,
          sharpness: 4,
          skipBelow: 0.05,
        },
        detailNormal: {
          texture: detail.texture,
          uvScale: 1,
          strength: detail.strength,
          fadeStart: detail.fade[0],
          fadeEnd: detail.fade[1],
        },
      }
    : {};
  switch (layer) {
    case "terrain":
      return new LitMaterial({
        baseColor: [1, 1, 1],
        perceptualRoughness: 0.92,
        ...mapped,
        wetness: { darkening: 0, perceptualRoughness: 0.3, mask: "vertexColor.a" },
      });
    case "rock":
      return new LitMaterial({
        baseColor: linearFromHex(0x77756f),
        perceptualRoughness: 0.98,
        ...mapped,
        moss: { amount: 0.5, facing: 0.82, softness: 0.1 },
      });
    case "trunk":
      return new LitMaterial({
        baseColor: linearFromHex(0x5a3b22),
        perceptualRoughness: 1,
        ...mapped,
      });
  }
}

/**
 * The dressed layers as they draw once the detail maps arrive (#157), on a stand-in map for
 * three-lighting's `prepareMaterials`: a program follows the dressing's features, not its map, so
 * these compile what the real maps draw with. The ground is one mesh, rocks and trunks instanced.
 * Kept while the lane lives: disposing them would release the programs.
 */
function declaredDressing(): { material: LitMaterial; instanced: boolean }[] {
  const standIn = new DataTexture(new Uint8Array([128, 128, 255, 255]), 1, 1);
  standIn.needsUpdate = true;
  const dressed = (Object.keys(DRESSING) as Dressed[]).map((layer) => ({
    material: dressedMaterial(layer, {
      texture: standIn,
      tileMetres: 1,
      strength: 1,
      fade: [8, 24],
    }),
    instanced: layer !== "terrain",
  }));
  // The textured ground (#127) once the terrain kit arrives.
  const layer = { color: standIn, normal: standIn, metresPerTile: 1 };
  const layered = dressedMaterial("terrain", null, groundSurface([layer, layer, layer, layer]));
  return [...dressed, { material: layered, instanced: false }];
}

/**
 * The textured ground's layers (#127, `scene.rs`'s `GroundLayers::new`): grass everywhere, then the
 * forests' litter by the masks' red, the banks' gravel by their blue and exposed rock by their
 * green, mapped in the world so they run on across chunks.
 */
function groundSurface(
  layers: readonly [SurfaceLayerOf, SurfaceLayerOf, SurfaceLayerOf, SurfaceLayerOf],
): LayeredSurface {
  const [grass, forest, gravel, rock] = layers;
  return {
    base: grass,
    overlays: [
      { layer: forest, cover: { mask: "r" } },
      { layer: gravel, cover: { mask: "b" } },
      { layer: rock, cover: { mask: "g" } },
    ],
    projection: "world",
  };
}

type SurfaceLayerOf = LayeredSurface["base"];

/** One material per layer, as `apps/web-render/src/scene.rs` sets them on WebGPU. */
function layerMaterials(): Record<Layer, Material> {
  const lit = (hex: number, perceptualRoughness: number, doubleSided = false) =>
    new LitMaterial({ baseColor: linearFromHex(hex), perceptualRoughness, doubleSided });
  return {
    // Terrain colours are the chunk's vertex colours.
    terrain: dressedMaterial("terrain", null),
    // The far terrain's are its coarse biome tint (#150).
    far: new LitMaterial({ baseColor: [1, 1, 1], perceptualRoughness: 0.92 }),
    // The buildings' collision massing (#126), until this lane draws the outpost kit.
    overhang: lit(0xb8ae9c, 0.9, true),
    // The river and lakes (#124): `apps/web-render`'s `water_material`. The mesh carries the flow
    // plane as uv in metres (u downstream), the local current and foam allowed as colour r and g.
    water: new WaterMaterial({
      flow: [0.6, 0],
      flowSpace: "uv",
      vertexInputs: true,
      rippleScale: 0.9,
      rippleStrength: 0.05,
      waves: 0.04,
      waveLength: 0.6,
      foam: 0.45,
      foamDepth: 0.15,
      foamWidth: 0.5,
      caustics: 0.15,
      causticScale: 0.6,
      fallbackDepth: WATER_FALLBACK_DEPTH,
    }),
    trunk: dressedMaterial("trunk", null),
    crown: lit(0x245b2c, 0.94),
    shrub: lit(0x3e6f2e, 1),
    rock: dressedMaterial("rock", null),
  };
}

/** The scenery's shared meshes, the shapes `apps/web-render` draws. */
function sharedGeometry(): Record<"trunk" | "crown" | "shrub", BufferGeometry> {
  return {
    trunk: new CylinderGeometry(0.18, 0.28, 2.1, 7),
    crown: new ConeGeometry(1.05, 2.9, 8),
    shrub: new SphereGeometry(1, 6, 5),
  };
}

function terrainGeometry(mesh: TerrainMesh): BufferGeometry {
  const geometry = new BufferGeometry();
  geometry.setAttribute("position", new BufferAttribute(mesh.positions, 3));
  geometry.setAttribute("normal", new BufferAttribute(mesh.normals, 3));
  // RGBA: the wetness as alpha, the ground's wetness mask (#127).
  geometry.setAttribute("color", new BufferAttribute(mesh.colors, 4));
  // The textured ground's masks (#127), which three-lighting's layered surface reads.
  geometry.setAttribute("_surface_mask", new BufferAttribute(mesh.surfaceMask, 4, true));
  geometry.setIndex(new BufferAttribute(mesh.indices, 1));
  geometry.computeBoundingSphere();
  return geometry;
}

/** The overhang trimesh with one normal per face, as on WebGPU. */
function overhangGeometry(snapshot: ChunkSnapshot): BufferGeometry | null {
  if (snapshot.caveIndices.length === 0) return null;
  const indexed = new BufferGeometry();
  indexed.setAttribute("position", new BufferAttribute(snapshot.cavePositions, 3));
  indexed.setIndex(new BufferAttribute(snapshot.caveIndices, 1));
  const geometry = indexed.toNonIndexed();
  indexed.dispose();
  geometry.computeVertexNormals();
  geometry.computeBoundingSphere();
  return geometry;
}

/**
 * The water surface's referenced vertices (#124): the flow plane's metres as uv, the local current
 * and foam allowed as colour r and g, the depth as alpha for the fallback.
 */
function waterGeometry(snapshot: ChunkSnapshot): BufferGeometry | null {
  const { waterPositions, waterDepths, waterAttributes, waterIndices } = snapshot;
  if (waterIndices.length === 0) return null;
  const remap = new Map<number, number>();
  const positions: number[] = [];
  const colors: number[] = [];
  const uvs: number[] = [];
  const indices = new Uint32Array(waterIndices.length);
  waterIndices.forEach((source, at) => {
    let slot = remap.get(source);
    if (slot === undefined) {
      slot = remap.size;
      remap.set(source, slot);
      positions.push(
        waterPositions[source * 3] ?? 0,
        waterPositions[source * 3 + 1] ?? 0,
        waterPositions[source * 3 + 2] ?? 0,
      );
      const depth = waterDepths[source] ?? 0;
      const at = source * WATER_ATTRIBUTES;
      uvs.push(waterAttributes[at] ?? 0, waterAttributes[at + 1] ?? 0);
      colors.push(
        waterAttributes[at + 2] ?? 0,
        waterAttributes[at + 3] ?? 0,
        0,
        Math.min(Math.max(depth / WATER_FALLBACK_DEPTH, 0), 1),
      );
    }
    indices[at] = slot;
  });
  const geometry = new BufferGeometry();
  geometry.setAttribute("position", new BufferAttribute(new Float32Array(positions), 3));
  const up = new Float32Array(positions.length);
  for (let at = 1; at < up.length; at += 3) up[at] = 1;
  geometry.setAttribute("normal", new BufferAttribute(up, 3));
  geometry.setAttribute("color", new BufferAttribute(new Float32Array(colors), 4));
  geometry.setAttribute("uv", new BufferAttribute(new Float32Array(uvs), 2));
  geometry.setIndex(new BufferAttribute(indices, 1));
  geometry.computeBoundingSphere();
  return geometry;
}

const placement = new Object3D();

function instanced(
  geometry: BufferGeometry,
  material: Material,
  instances: readonly WorldInstance[],
  place: (instance: WorldInstance) => void,
): InstancedMesh | null {
  if (instances.length === 0) return null;
  const mesh = new InstancedMesh(geometry, material, instances.length);
  instances.forEach((instance, index) => {
    place(instance);
    placement.updateMatrix();
    mesh.setMatrixAt(index, placement.matrix);
  });
  mesh.instanceMatrix.needsUpdate = true;
  mesh.computeBoundingSphere();
  return mesh;
}

function upright(lift: number) {
  return (instance: WorldInstance) => {
    const [x, y, z] = instance.position;
    placement.position.set(x, y + lift * instance.scale, z);
    placement.rotation.set(0, instance.rotation, 0);
    placement.scale.setScalar(instance.scale);
  };
}

/**
 * The meadow kit in three (#125): each piece's two-sided geometry (single-sided materials keep the
 * kit's upward normals on both faces, as `worldgen_meadow::render` does), one alpha-masked
 * material per tint over the atlas.
 */
type MeadowLayer = {
  kit: MeadowKit;
  geometries: [BufferGeometry, BufferGeometry][];
  materials: LitMaterial[];
  atlas: DataTexture;
};

function meadowLayer(kit: MeadowKit): MeadowLayer {
  const geometries = kit.meshes.map((pair) =>
    pair.map((mesh) => {
      const geometry = new BufferGeometry();
      geometry.setAttribute("position", new BufferAttribute(mesh.positions, 3));
      geometry.setAttribute("normal", new BufferAttribute(mesh.normals, 3));
      geometry.setAttribute("uv", new BufferAttribute(mesh.uvs, 2));
      geometry.setAttribute("color", new BufferAttribute(mesh.colors, 4));
      geometry.setIndex(new BufferAttribute(twoSided(mesh.indices), 1));
      geometry.computeBoundingSphere();
      return geometry;
    }),
  ) as [BufferGeometry, BufferGeometry][];
  const { width, height, levels } = kit.atlas;
  const atlas = new DataTexture(levels[0], width, height, RGBAFormat, UnsignedByteType);
  atlas.mipmaps = levels.map((data, level) => ({
    data,
    width: Math.max(1, width >> level),
    height: Math.max(1, height >> level),
  })) as never;
  atlas.colorSpace = SRGBColorSpace;
  atlas.wrapS = RepeatWrapping;
  atlas.wrapT = RepeatWrapping;
  atlas.magFilter = LinearFilter;
  atlas.minFilter = levels.length > 1 ? LinearMipmapLinearFilter : LinearFilter;
  atlas.generateMipmaps = false;
  atlas.needsUpdate = true;
  const materials = TINTS.map(
    (tint) =>
      new LitMaterial({
        baseColor: [...tint],
        baseColorTexture: atlas,
        alphaMode: "mask",
        alphaCutoff: 0.5,
        metallic: 0,
        perceptualRoughness: 0.92,
      }),
  );
  return { kit, geometries, materials, atlas };
}

/**
 * One chunk's meadow: its tiles, per tile and group one instanced mesh (on the full-detail or the
 * `lod1` geometry), and what each tile last showed. A mesh is in the scene only while it shows
 * patches, so hidden tiles cost three-lighting's traversal nothing.
 */
type ChunkMeadow = {
  tiles: MeadowTile[];
  meshes: InstancedMesh[][];
  views: ({ fraction: number; detailed: boolean } | null)[];
  group: Group;
};

function chunkMeadow(packed: Float32Array, layer: MeadowLayer): ChunkMeadow {
  const tiles = meadowTiles(packed);
  const group = new Group();
  group.name = "meadow";
  const meshes = tiles.map((tile) =>
    tile.groups.map((patches) => {
      const geometry = layer.geometries[patches.species]?.[0] ?? new BufferGeometry();
      const material = layer.materials[patches.tint] ?? layer.materials[0];
      const mesh = new InstancedMesh(geometry, material, patches.ranks.length);
      mesh.name = "meadow";
      mesh.instanceMatrix.array.set(patches.matrices);
      mesh.instanceMatrix.needsUpdate = true;
      // The sphere of every patch on the larger geometry, so any prefix stays inside it.
      mesh.computeBoundingSphere();
      mesh.count = 0;
      return mesh;
    }),
  );
  return { tiles, meshes, views: tiles.map(() => null), group };
}

function disposeMeadow(meadow: ChunkMeadow): void {
  meadow.group.removeFromParent();
  for (const mesh of meadow.meshes.flat()) mesh.dispose();
}

/** One shown chunk: its own geometry, disposed with it, the objects that draw it and the bytes it hands three to upload. */
type ShownChunk = {
  group: Group;
  own: BufferGeometry[];
  triangles: number;
  bytes: number;
  snapshot: ChunkSnapshot;
  /** Its terrain, whose colours change when the ground under the grass does (#156). */
  terrain: BufferGeometry;
  meadow: ChunkMeadow | null;
  /** Its grass field tile (#156), while the field is on. */
  grassTile: number | null;
  /** The outpost kit the buildings are drawn from (#126), once it loaded. */
  buildingLayer: BuildingLayer | null;
  /** The buildings' groups per level of detail built so far (#146), and the one shown. */
  buildingLevels: Map<number, Group>;
  buildingLevel: number | null;
  /** Its plants the forest layer draws (#155), in place of their primitives. */
  forest: ForestChunk | null;
  /** Its rocks the rock layer draws (`docs/rocks.md`), in place of their stand-ins. */
  rocks: RockChunk | null;
};

/** The rock stand-ins' table and geometry, and the kit layer once it arrived. */
type Rocks = {
  table: RockTable;
  standIns: BufferGeometry[];
  layer: RockLayer | null;
};

/**
 * A chunk's rocks as their stand-ins, but for those `rocks.layer` draws from the kits, whose rocks
 * it returns.
 */
function chunkRocks(
  snapshot: ChunkSnapshot,
  material: Material,
  rocks: Rocks,
): { meshes: InstancedMesh[]; rocks: RockChunk | null } {
  const meshes = rockStandIns(
    snapshot.rockPlacements,
    rocks.table,
    rocks.standIns,
    material,
    rocks.layer,
  );
  const drawn =
    rocks.layer && snapshot.rockPlacements ? rocks.layer.chunk(snapshot.rockPlacements) : null;
  return { meshes, rocks: drawn && drawn.rocks.length > 0 ? drawn : null };
}

/**
 * A chunk's trees and shrubs as primitives, but for those `forest` draws from the kits (#155),
 * whose plants it returns.
 */
function chunkScenery(
  snapshot: ChunkSnapshot,
  materials: Record<Layer, Material>,
  shared: ReturnType<typeof sharedGeometry>,
  forest: ForestLayer | null,
): { meshes: InstancedMesh[]; forest: ForestChunk | null } {
  const plants = forest && snapshot.plants ? forest.chunk(snapshot.plants) : null;
  const drawn = (source: number) =>
    new Set(plants?.plants.filter((p) => p.source === source).map((p) => p.index) ?? []);
  const [trees, shrubs] = [drawn(0), drawn(1)];
  const keep = (instances: WorldInstance[], skip: Set<number>) =>
    skip.size === 0 ? instances : instances.filter((_, index) => !skip.has(index));
  const scenery: [Layer, InstancedMesh | null][] = [
    ["trunk", instanced(shared.trunk, materials.trunk, keep(snapshot.trees, trees), upright(1.05))],
    ["crown", instanced(shared.crown, materials.crown, keep(snapshot.trees, trees), upright(2.5))],
    ["shrub", instanced(shared.shrub, materials.shrub, keep(snapshot.shrubs, shrubs), upright(0))],
  ];
  const meshes: InstancedMesh[] = [];
  for (const [layer, mesh] of scenery) {
    if (!mesh) continue;
    mesh.name = layer;
    // Small scenery stays out of the far cascades, whose texels are larger than it.
    if (layer === "shrub") mesh.userData.shadowCascades = 2;
    meshes.push(mesh);
  }
  return { meshes, forest: plants && plants.plants.length > 0 ? plants : null };
}

function chunkObjects(
  snapshot: ChunkSnapshot,
  terrainMesh: TerrainMesh,
  materials: Record<Layer, Material>,
  shared: ReturnType<typeof sharedGeometry>,
  forestLayer: ForestLayer | null,
  rockSet: Rocks,
): ShownChunk {
  const group = new Group();
  const own: BufferGeometry[] = [];
  let triangles = 0;
  const add = (geometry: BufferGeometry | null, material: Material, layer: Layer) => {
    if (!geometry) return;
    own.push(geometry);
    triangles += (geometry.index?.count ?? geometry.getAttribute("position").count) / 3;
    const mesh = new Mesh(geometry, material);
    mesh.name = layer;
    if (layer === "water") mesh.userData.notShadowCaster = true;
    group.add(mesh);
  };
  const terrain = terrainGeometry(terrainMesh);
  add(terrain, materials.terrain, "terrain");
  add(overhangGeometry(snapshot), materials.overhang, "overhang");
  add(waterGeometry(snapshot), materials.water, "water");
  const rocks = chunkRocks(snapshot, materials.rock, rockSet);
  for (const mesh of rocks.meshes) group.add(mesh);
  const scenery = chunkScenery(snapshot, materials, shared, forestLayer);
  for (const mesh of scenery.meshes) group.add(mesh);
  group.userData.coord = snapshot.coord;
  let bytes = 0;
  for (const geometry of own) {
    for (const attribute of Object.values(geometry.attributes)) bytes += attribute.array.byteLength;
    bytes += geometry.index?.array.byteLength ?? 0;
  }
  for (const child of group.children) {
    if (child instanceof InstancedMesh) bytes += child.instanceMatrix.array.byteLength;
  }
  return {
    group,
    own,
    triangles,
    bytes,
    snapshot,
    terrain,
    meadow: null,
    grassTile: null,
    buildingLayer: null,
    buildingLevels: new Map(),
    buildingLevel: null,
    forest: scenery.forest,
    rocks: rocks.rocks,
  };
}

/** The outpost kit (#126) on three: every module primitive's geometry and every kit material once. */
type BuildingLayer = {
  kit: OutpostKit;
  compositions: OutpostCompositions;
  /** Per module, in the order `compositions` was given them, its primitives. */
  modules: { geometry: BufferGeometry; material: LitMaterial }[][];
  materials: LitMaterial[];
  textures: DataTexture[];
  stone: LitMaterial;
  /** The shingle the kit's coarser roofs are in, and the slate drawn in its place on slate buildings. */
  shingle: LitMaterial | null;
  slate: LitMaterial | null;
};

function kitTexture({ width, height, levels, srgb }: OutpostTexture): DataTexture {
  const texture = new DataTexture(levels[0], width, height, RGBAFormat, UnsignedByteType);
  texture.mipmaps = levels.map((data, level) => ({
    data,
    width: Math.max(1, width >> level),
    height: Math.max(1, height >> level),
  })) as never;
  if (srgb) texture.colorSpace = SRGBColorSpace;
  texture.wrapS = RepeatWrapping;
  texture.wrapT = RepeatWrapping;
  texture.magFilter = LinearFilter;
  texture.minFilter = levels.length > 1 ? LinearMipmapLinearFilter : LinearFilter;
  texture.generateMipmaps = false;
  texture.needsUpdate = true;
  return texture;
}

async function buildingLayer(kit: OutpostKit): Promise<BuildingLayer> {
  const wasm = await loadWasm();
  const names = [...kit.modules.keys()];
  const compositions = new wasm.OutpostCompositions(kit.descriptor, names);
  const textures = kit.textures.map(kitTexture);
  const texture = (index: number | null) => (index === null ? null : (textures[index] ?? null));
  const materials = kit.materials.map(
    (material) =>
      new LitMaterial({
        baseColor: [material.baseColor[0], material.baseColor[1], material.baseColor[2]],
        baseColorTexture: texture(material.baseColorTexture),
        normalMapTexture: texture(material.normalTexture),
        metallicRoughnessTexture: texture(material.metallicRoughnessTexture),
        metallic: material.metallic,
        perceptualRoughness: material.roughness,
      }),
  );
  const modules = names.map((name) =>
    (kit.modules.get(name) ?? []).map((primitive) => {
      const geometry = new BufferGeometry();
      geometry.setAttribute("position", new BufferAttribute(primitive.positions, 3));
      geometry.setAttribute("normal", new BufferAttribute(primitive.normals, 3));
      geometry.setAttribute("uv", new BufferAttribute(primitive.uvs, 2));
      geometry.setAttribute("tangent", new BufferAttribute(primitive.tangents, 4));
      geometry.setIndex(new BufferAttribute(primitive.indices, 1));
      geometry.computeBoundingSphere();
      const material = materials[primitive.material] ?? materials[0];
      if (!material) throw new Error("outpost kit without materials");
      return { geometry, material };
    }),
  );
  const stone = materials[kit.materials.findIndex((m) => m.name === "outpost-stone")];
  if (!stone) throw new Error("outpost kit without outpost-stone");
  const named = (name: string) =>
    materials[kit.materials.findIndex((m) => m.name === name)] ?? null;
  return {
    kit,
    compositions,
    modules,
    materials,
    textures,
    stone,
    shingle: named("outpost-shingle"),
    slate: named("outpost-slate"),
  };
}

/** Floats per composed part: the module's index, 1 for slate in place of shingle, its world matrix. */
const PART_FLOATS = 18;

/**
 * A chunk's buildings at one level of detail (#126, #146): per module primitive one InstancedMesh
 * of every part that places it, the coarser shingle roofs of slate buildings in slate.
 * `worldgen-outpost` composes them.
 */
function buildingLevel(snapshot: ChunkSnapshot, layer: BuildingLayer, level: number): Group {
  const group = new Group();
  group.name = "building";
  const parts = layer.compositions.parts(snapshot.buildings, level);
  const byModule = new Map<string, { module: number; slate: boolean; starts: number[] }>();
  for (let at = 0; at + PART_FLOATS <= parts.length; at += PART_FLOATS) {
    const module = parts[at] ?? 0;
    const slate = (parts[at + 1] ?? 0) > 0.5;
    const key = `${module}:${slate}`;
    let entry = byModule.get(key);
    if (!entry) byModule.set(key, (entry = { module, slate, starts: [] }));
    entry.starts.push(at + 2);
  }
  const matrix = new Matrix4();
  for (const { module, slate, starts } of byModule.values()) {
    for (const { geometry, material } of layer.modules[module] ?? []) {
      const drawn = slate && material === layer.shingle && layer.slate ? layer.slate : material;
      const mesh = new InstancedMesh(geometry, drawn, starts.length);
      starts.forEach((start, index) => {
        mesh.setMatrixAt(index, matrix.fromArray(parts, start));
      });
      mesh.instanceMatrix.needsUpdate = true;
      mesh.computeBoundingSphere();
      mesh.name = "building";
      group.add(mesh);
    }
  }
  return group;
}

/** A kit without socles: each building's plain foundation sides in the kit's stone. */
function chunkFoundations(
  snapshot: ChunkSnapshot,
  layer: BuildingLayer,
): { meshes: Mesh[]; own: BufferGeometry[] } {
  const meshes: Mesh[] = [];
  const own: BufferGeometry[] = [];
  for (const building of snapshot.buildings) {
    const sides = layer.compositions.foundation(building) as {
      positions: number[][];
      normals: number[][];
      uvs: number[][];
      indices: number[];
    } | null;
    if (!sides) continue;
    const geometry = new BufferGeometry();
    geometry.setAttribute(
      "position",
      new BufferAttribute(new Float32Array(sides.positions.flat()), 3),
    );
    geometry.setAttribute("normal", new BufferAttribute(new Float32Array(sides.normals.flat()), 3));
    geometry.setAttribute("uv", new BufferAttribute(new Float32Array(sides.uvs.flat()), 2));
    geometry.setIndex(new BufferAttribute(new Uint32Array(sides.indices), 1));
    geometry.computeTangents();
    geometry.computeBoundingSphere();
    own.push(geometry);
    const mesh = new Mesh(geometry, layer.stone);
    mesh.name = "building";
    meshes.push(mesh);
  }
  return { meshes, own };
}

/**
 * Draws `chunk`'s buildings from `layer` in place of their collision massing: the foundations
 * now, the modules at their level of detail each frame ({@link showBuildingLevel}).
 */
function attachBuildings(chunk: ShownChunk, layer: BuildingLayer): void {
  for (const child of [...chunk.group.children]) {
    if (child.name === "overhang" && child instanceof Mesh) {
      chunk.group.remove(child);
      const geometry = child.geometry as BufferGeometry;
      chunk.own = chunk.own.filter((own) => own !== geometry);
      geometry.dispose();
    }
  }
  for (const group of chunk.buildingLevels.values()) chunk.group.remove(group);
  chunk.buildingLevels.clear();
  chunk.buildingLevel = null;
  chunk.buildingLayer = layer;
  const { meshes, own } = chunkFoundations(chunk.snapshot, layer);
  for (const mesh of meshes) chunk.group.add(mesh);
  chunk.own.push(...own);
  for (const geometry of own) {
    chunk.triangles += (geometry.index?.count ?? 0) / 3;
  }
}

/**
 * Shows `chunk`'s buildings at the level of detail (#146) the kit's rule picks from `eye` through
 * a vertical field of view of `fovYDegrees`; each level's group is built once and kept.
 */
function showBuildingLevel(
  chunk: ShownChunk,
  eye: readonly [number, number, number],
  fovYDegrees: number,
  quality: string,
): void {
  const layer = chunk.buildingLayer;
  const building = chunk.snapshot.buildings[0];
  if (!layer || !building) return;
  const tanHalfFov = Math.tan((fovYDegrees * Math.PI) / 360);
  const level = layer.compositions.level(building, eye[0], eye[1], eye[2], tanHalfFov, quality);
  if (level === chunk.buildingLevel) return;
  const old =
    chunk.buildingLevel === null ? undefined : chunk.buildingLevels.get(chunk.buildingLevel);
  if (old) old.visible = false;
  let group = chunk.buildingLevels.get(level);
  if (!group) {
    group = buildingLevel(chunk.snapshot, layer, level);
    chunk.buildingLevels.set(level, group);
    chunk.group.add(group);
  }
  group.visible = true;
  chunk.buildingLevel = level;
}

/** The WEBGL_debug_renderer_info strings, where the browser gives them. */
function contextInfo(gl: WebGL2RenderingContext): Record<string, string | null> {
  const debug = gl.getExtension("WEBGL_debug_renderer_info");
  return {
    vendor: debug ? String(gl.getParameter(debug.UNMASKED_VENDOR_WEBGL)) : null,
    renderer: debug ? String(gl.getParameter(debug.UNMASKED_RENDERER_WEBGL)) : null,
    version: String(gl.getParameter(gl.VERSION)),
  };
}

/**
 * render-engine's WebGL 2 port (#123): three-lighting's `Lighting`, `LitMaterial` and
 * `WaterMaterial` on three's `WebGLRenderer`, with the WebGPU lane's layers and light. The chunks
 * live under one group that R3F's scene holds ({@link WebGl2Lane.root}).
 */
export type WebGl2Lane = RenderLane & { readonly root: Group };

/**
 * The grass field's quality for `meadow`: three-lighting's `GrassField` draws it on WebGL 2 (#156),
 * placing the blades on the main thread; without `grassSupport` the kit draws the grass.
 */
function fieldQuality({ quality, source }: MeadowChoice): MeadowQuality | null {
  return quality !== null && source === "field" && grassSupport("webgl2").supported
    ? quality
    : null;
}

export async function startWebGl2Lane(
  canvas: HTMLCanvasElement,
  meadowChoice: MeadowChoice,
): Promise<WebGl2Lane> {
  // Lighting resolves the frame into an MSAA HDR target and tone maps it itself.
  const renderer = new WebGLRenderer({
    canvas,
    antialias: false,
    powerPreference: "high-performance",
  });
  const gl = renderer.getContext();
  if (!(gl instanceof WebGL2RenderingContext)) {
    renderer.dispose();
    throw new Error("three.js did not create a WebGL 2 context");
  }
  renderer.info.autoReset = false;
  // The LUTs ship with three-lighting; the build emits them as assets.
  const luts = await loadToneMappingLuts();
  const quality: ResolvedQuality = resolveQuality(QUALITY, webgl2Capabilities(gl));
  const lighting = new Lighting(luts, lightingOptions(quality));
  lighting.tonemapping = "tonyMcMapface";
  lighting.shadowFilter = "gaussian";
  const materials = layerMaterials();
  const shared = sharedGeometry();
  // The rocks (`docs/rocks.md`): the pieces' table and stand-ins, the kits once they arrive and
  // the stone detail the kit layer draws with.
  const table = await rockTable();
  const rocks: Rocks = { table, standIns: standInGeometries(table), layer: null };
  let rockKit: RockKit | null = null;
  let rockDetail: RockDetail | null = null;
  const root = new Group();
  root.name = "worldgen chunks";
  const chunks = new Map<number, ShownChunk>();
  // The far terrain beyond the shown chunks (#150).
  const far = new Map<number, Mesh>();
  // The surface-detail maps the dressed layers sample (#127).
  const detailTextures: DataTexture[] = [];
  // The textured ground (#127): the terrain kit's layers and their mean colours, once they arrive.
  let groundLayers: {
    surface: LayeredSurface;
    means: TerrainKit["layers"][number]["mean"][];
  } | null = null;
  /** Chunk `id`'s terrain as drawn: with the layers, its colours as their tints. */
  const groundMesh = (id: number, snapshot: ChunkSnapshot): TerrainMesh => {
    const mesh = ground.terrain(id, snapshot, debug);
    if (!groundLayers) return mesh;
    return { ...mesh, colors: groundTints(mesh.colors, mesh.surfaceMask, groundLayers.means) };
  };
  /** The shown chunks' ground colours and masks again (litter, grass or the layers changed). */
  const redrawGround = () => {
    for (const [id, chunk] of chunks) {
      const mesh = groundMesh(id, chunk.snapshot);
      const colors = chunk.terrain.getAttribute("color");
      (colors.array as Float32Array).set(mesh.colors);
      colors.needsUpdate = true;
      const mask = chunk.terrain.getAttribute("_surface_mask");
      (mask.array as Uint8Array).set(mesh.surfaceMask);
      mask.needsUpdate = true;
    }
  };
  // The dressing declared ahead (#157), prepared under each light, and the preparations in flight.
  const declared = declaredDressing();
  let preparing = 0;
  let buildingKit: OutpostKit | null = null;
  let buildings: BuildingLayer | null = null;
  // The forests (#155): the kits handed over, their layer and the bark detail maps.
  let forestKit: ForestKit | null = null;
  let forest: ForestLayer | null = null;
  const bark: Bark = { broadleaf: null, conifer: null };
  // The forests' materials declared ahead (#157), on a stand-in bark map.
  const barkStandIn = new DataTexture(new Uint8Array([128, 128, 255, 255]), 1, 1);
  barkStandIn.needsUpdate = true;
  declared.push(...declaredForest(barkStandIn));
  const shown = new ShownChunks();
  const debug = terrainDebug(window.location.search);
  const device = { ...contextInfo(gl), capabilities: quality.capabilities };
  const stats = {
    frames: 0,
    frameMs: 0,
    uploads: 0,
    lastUploadMs: 0,
    maxUploadMs: 0,
    uploadBytes: 0,
  };
  /** The last frame's scene and camera, which `measure` draws again. */
  let last: { scene: Scene; camera: PerspectiveCamera; seconds: number } | null = null;
  let disposed = false;
  /** The outdoor light drawn (#128), for the report. */
  let shownLight: Record<string, unknown> | null = null;
  // Grass Lab's meadow (#125): the kit's resources, the quality drawn and the last frame's patches.
  let meadow: MeadowLayer | null = null;
  let meadowQuality: MeadowQuality | null = null;
  let meadowPatches = 0;
  // The grass field (#156): three-lighting places its blades from each chunk's tile, in the scene
  // while it draws the grass, in a light breeze, the kit drawing only its flowers.
  let field = fieldQuality(meadowChoice);
  const grass = new GrassField({ species: FIELD_SPECIES, view: fieldView(field ?? "high") });
  grass.name = "grass";
  const ground = new GroundTint(field !== null);

  /** Adds a chunk's grass tile, when the field is on and it grows one. */
  const addGrass = (chunk: ShownChunk) => {
    const { grassField, grassCover } = chunk.snapshot;
    if (field && grassField && grassCover && chunk.grassTile === null) {
      chunk.grassTile = grass.addTile(fieldTile(chunk.snapshot, grassCover));
    }
  };
  const removeGrass = (chunk: ShownChunk) => {
    if (chunk.grassTile !== null) grass.removeTile(chunk.grassTile);
    chunk.grassTile = null;
  };
  const showField = () => {
    if (field) {
      grass.view = fieldView(field);
      if (!grass.parent) root.add(grass);
      for (const chunk of chunks.values()) addGrass(chunk);
    } else {
      grass.removeFromParent();
      for (const chunk of chunks.values()) removeGrass(chunk);
    }
    // The grass and the forests' foliage in a light breeze (#155).
    lighting.wind = field || forest ? { ...DEFAULT_WIND } : null;
  };

  const dropMeadows = () => {
    for (const chunk of chunks.values()) {
      if (chunk.meadow) disposeMeadow(chunk.meadow);
      chunk.meadow = null;
    }
  };

  /** Shows, per tile and group, the patches the eye's distance keeps. */
  const updateMeadow = (eye: readonly [number, number, number]) => {
    meadowPatches = 0;
    if (!meadow || !meadowQuality) return;
    const ladder = LADDERS[meadowQuality];
    for (const chunk of chunks.values()) {
      if (!chunk.meadow) {
        const packed = chunk.snapshot.meadow;
        if (!packed || packed.length === 0) continue;
        chunk.meadow = chunkMeadow(packed, meadow);
        chunk.group.add(chunk.meadow.group);
      }
      const { tiles, meshes, views, group: parent } = chunk.meadow;
      tiles.forEach((tile, t) => {
        const view = tileView(tile, eye, ladder);
        const last = views[t];
        const unchanged = last?.fraction === view.fraction && last.detailed === view.detailed;
        views[t] = view;
        tile.groups.forEach((group, g) => {
          const mesh = meshes[t]?.[g];
          if (!mesh) return;
          if (unchanged) {
            meadowPatches += mesh.count;
            return;
          }
          // With the grass field, the kit draws only its flowers.
          const count = field && !isFlower(group.species) ? 0 : shownCount(group, view.fraction);
          meadowPatches += count;
          const geometry = meadow?.geometries[group.species]?.[view.detailed ? 0 : 1];
          if (geometry && mesh.geometry !== geometry) mesh.geometry = geometry;
          mesh.count = count;
          mesh.userData.notShadowCaster = ladder.shadowCascades === 0;
          mesh.userData.shadowCascades = ladder.shadowCascades;
          if (count > 0 && !mesh.parent) parent.add(mesh);
          else if (count === 0 && mesh.parent) mesh.removeFromParent();
        });
      });
    }
  };

  const remove = (id: number) => {
    const chunk = chunks.get(id);
    if (!chunk) return;
    if (chunk.meadow) disposeMeadow(chunk.meadow);
    removeGrass(chunk);
    if (chunk.forest) forest?.forget();
    if (chunk.rocks) rocks.layer?.forget();
    ground.forget(id);
    root.remove(chunk.group);
    for (const geometry of chunk.own) geometry.dispose();
    chunk.group.traverse((child) => {
      if (child instanceof InstancedMesh) child.dispose();
    });
    chunks.delete(id);
  };

  /** Replaces the far terrain's parts of `parts`' indices; `null` drops every part. */
  const drawFar = (parts: readonly FarTerrainPart[] | null) => {
    const drop = (index: number) => {
      const mesh = far.get(index);
      if (!mesh) return;
      root.remove(mesh);
      mesh.geometry.dispose();
      far.delete(index);
    };
    if (!parts) for (const index of [...far.keys()]) drop(index);
    for (const part of parts ?? []) {
      drop(part.index);
      if (part.indices.length === 0) continue;
      const geometry = new BufferGeometry();
      geometry.setAttribute("position", new BufferAttribute(part.positions, 3));
      geometry.setAttribute("normal", new BufferAttribute(part.normals, 3));
      geometry.setAttribute("color", new BufferAttribute(part.colors, 3));
      geometry.setIndex(new BufferAttribute(part.indices, 1));
      geometry.computeBoundingSphere();
      const mesh = new Mesh(geometry, materials.far);
      mesh.name = "far";
      // It lies beyond the sun's shadow distance.
      mesh.userData.notShadowCaster = true;
      far.set(part.index, mesh);
      root.add(mesh);
    }
  };

  showField();

  return {
    backend: "webgl2",
    gl: renderer,
    root,
    show(next: readonly StreamedChunk[]): ShowStats {
      const started = performance.now();
      const { added, removed } = shown.diff(next);
      for (const id of removed) remove(id);
      let uploadBytes = 0;
      for (const [id, snapshot] of added) {
        const uploadStarted = performance.now();
        const chunk = chunkObjects(
          snapshot,
          groundMesh(id, snapshot),
          materials,
          shared,
          forest,
          rocks,
        );
        if (buildings) attachBuildings(chunk, buildings);
        addGrass(chunk);
        chunks.set(id, chunk);
        root.add(chunk.group);
        const ms = performance.now() - uploadStarted;
        stats.uploads += 1;
        stats.lastUploadMs = ms;
        stats.maxUploadMs = Math.max(stats.maxUploadMs, ms);
        uploadBytes += chunk.bytes;
        if (uploadLog.enabled) uploadLog.entries.push({ ms, bytes: chunk.bytes });
      }
      stats.uploadBytes += uploadBytes;
      return {
        added: added.length,
        removed: removed.length,
        uploadMs: performance.now() - started,
        uploadBytes,
      };
    },
    setFarTerrain(parts: readonly FarTerrainPart[] | null): number {
      const started = performance.now();
      if (!parts) ground.clearFar();
      // Where it meets a chunk, the colour that chunk drew (#150), tinted under the grass.
      drawFar(parts && ground.far(parts));
      return performance.now() - started;
    },
    setSurfaceDetail(detail: SurfaceDetail | null) {
      if (!detail || detailTextures.length > 0) return;
      // The dressed layers take the maps (#127); shown chunks swap to the new materials.
      for (const layer of Object.keys(DRESSING) as Dressed[]) {
        const map = detail.maps[DRESSING[layer]];
        const texture = kitTexture({ ...map, srgb: false });
        detailTextures.push(texture);
        const old = materials[layer];
        const next = dressedMaterial(
          layer,
          {
            texture,
            tileMetres: map.tileMetres,
            strength: map.strength,
            fade: detail.fade,
          },
          // The textured ground keeps its layers (#127).
          layer === "terrain" ? (groundLayers?.surface ?? null) : null,
        );
        root.traverse((child) => {
          if ((child instanceof Mesh || child instanceof InstancedMesh) && child.material === old) {
            child.material = next;
          }
        });
        materials[layer] = next;
        old.dispose();
        if (layer === "trunk") bark.conifer = texture;
        if (layer === "rock") {
          rockDetail = {
            texture,
            tileMetres: map.tileMetres,
            strength: map.strength,
            fade: detail.fade,
          };
          rocks.layer?.setDetail(rockDetail);
        }
      }
      // The broadleaves' bark (#155); the conifers' is the trunks'.
      const broadleaf = kitTexture({ ...detail.maps["bark-broadleaf"], srgb: false });
      detailTextures.push(broadleaf);
      bark.broadleaf = broadleaf;
      forest?.setBark(bark);
    },
    setTerrainKit(kit: TerrainKit | null) {
      if (!kit || groundLayers || kit.layers.length !== 4) return;
      // The textured ground (#127): the layers' textures, the terrain's material and the shown
      // chunks' colours as the layers' tints.
      const [grass, forest, gravel, rock] = kit.layers.map((layer) => {
        const color = kitTexture({ ...layer.color, srgb: true });
        const normal = kitTexture({ ...layer.normal, srgb: false });
        detailTextures.push(color, normal);
        return {
          color,
          normal,
          metresPerTile: layer.tileMetres,
          perceptualRoughness: layer.roughness,
        };
      });
      if (!grass || !forest || !gravel || !rock) return;
      groundLayers = {
        surface: groundSurface([grass, forest, gravel, rock]),
        means: kit.layers.map((layer) => layer.mean),
      };
      const old = materials.terrain;
      const next = dressedMaterial("terrain", null, groundLayers.surface);
      root.traverse((child) => {
        if (child instanceof Mesh && child.material === old) child.material = next;
      });
      materials.terrain = next;
      old.dispose();
      redrawGround();
    },
    setForest(kit: ForestKit | null) {
      if (!kit || kit === forestKit || kit.models.length === 0) return;
      forestKit = kit;
      forest?.dispose();
      forest = new ForestLayer(
        kit,
        kit.textures.map((texture) => kitTexture(texture)),
        bark,
        lodScale(FOREST_QUALITY),
      );
      root.add(forest.group);
      // The shown chunks' trees and shrubs whose kit arrived become its plants.
      for (const chunk of chunks.values()) {
        for (const child of [...chunk.group.children]) {
          if (child instanceof InstancedMesh && ["trunk", "crown", "shrub"].includes(child.name)) {
            chunk.group.remove(child);
            child.dispose();
          }
        }
        const scenery = chunkScenery(chunk.snapshot, materials, shared, forest);
        for (const mesh of scenery.meshes) chunk.group.add(mesh);
        chunk.forest = scenery.forest;
      }
      // Leaf litter under the kits' trees (#155): the shown chunks' ground colours again.
      if (ground.setLitter(true)) redrawGround();
      showField();
    },
    setRocks(kit: RockKit | null) {
      if (!kit || kit === rockKit || kit.pieces.length === 0) return;
      rockKit = kit;
      rocks.layer?.dispose();
      rocks.layer = new RockLayer(
        kit,
        kit.textures.map((texture) => kitTexture(texture)),
        table,
        rockDetail,
        lodScale(FOREST_QUALITY),
      );
      root.add(rocks.layer.group);
      // The shown chunks' rocks whose kit arrived leave their stand-ins.
      for (const chunk of chunks.values()) {
        for (const child of [...chunk.group.children]) {
          if (child instanceof InstancedMesh && child.name === "rock") {
            chunk.group.remove(child);
            child.dispose();
          }
        }
        const next = chunkRocks(chunk.snapshot, materials.rock, rocks);
        for (const mesh of next.meshes) chunk.group.add(mesh);
        chunk.rocks = next.rocks;
      }
    },
    setBuildings(kit: OutpostKit | null) {
      if (!kit || buildingKit === kit) return;
      buildingKit = kit;
      void buildingLayer(kit).then(
        (layer) => {
          buildings = layer;
          for (const chunk of chunks.values()) attachBuildings(chunk, layer);
        },
        (error: unknown) => console.warn(`buildings: massing only (${String(error)})`),
      );
    },
    setMeadow(kit: MeadowKit | null, quality: MeadowQuality | null, source: GrassSource) {
      // The grass field (#156) at the rung's view, or the kit's patches.
      const next = fieldQuality({ quality, source });
      if (next !== field) {
        field = next;
        showField();
      }
      // The ground under the grass: the shown chunks' colours and the far terrain again.
      if (ground.set(field !== null)) {
        redrawGround();
        drawFar(ground.allFar());
      }
      if (meadow && meadow.kit !== kit) {
        dropMeadows();
        for (const pair of meadow.geometries) for (const geometry of pair) geometry.dispose();
        for (const material of meadow.materials) material.dispose();
        meadow.atlas.dispose();
        meadow = null;
      }
      if (kit && !meadow) meadow = meadowLayer(kit);
      meadowQuality = kit ? quality : null;
      // Another rung: every tile shows its patches again.
      for (const chunk of chunks.values()) chunk.meadow?.views.fill(null);
      if (!meadowQuality) dropMeadows();
    },
    setLighting(next: SceneLight) {
      // The WebGPU lane's values (`worldgen_light`); a context without float targets draws the
      // clear presets without the atmosphere, as render-engine does without its sky.
      const light = next.sky && !quality.capabilities.sky ? (next.withoutAtmosphere ?? next) : next;
      const [x, y, z] = light.toSun;
      lighting.sun = light.sun
        ? {
            direction: [-x, -y, -z],
            color: light.sun.color,
            illuminance: light.sun.illuminance,
            shadows: { ...DEFAULT_SUN_SHADOWS, maxDistance: light.shadowDistance },
          }
        : null;
      lighting.sky = light.sky
        ? {
            groundAlbedo: light.sky.groundAlbedo,
            sunDisk: SunDisk.EARTH,
            moonDisk: SunDisk.OFF,
            environmentIntensity: light.sky.environmentIntensity,
          }
        : null;
      lighting.ambient = { color: light.ambient.color, brightness: light.ambient.brightness };
      lighting.clearColor = light.clearColor;
      lighting.fog = {
        color: [...light.edgeFade.color, 1],
        falloff: FogFalloff.linear(light.edgeFade.start, light.edgeFade.end),
      };
      lighting.ev100 = light.ev100;
      // The sky's smooth gradients band in 8 bits without it.
      lighting.debandDither = true;
      applyQuality(lighting, quality);
      shownLight = {
        preset: light.preset,
        hour: light.hour,
        ev100: light.ev100,
        atmosphere: light.sky !== null,
        // render-engine's ambient occlusion and bloom (worldgen_light::render::Post).
        missingPost: ["no ambient occlusion (WebGL 2)", "no bloom (WebGL 2)"],
      };
      // The dressed layers' programs compile and link in the background under this light before
      // their maps arrive (#157); the frame that first draws the real maps compiles nothing.
      if (detailTextures.length === 0) {
        preparing += 1;
        void lighting
          .prepareMaterials(renderer, declared, last?.camera ?? new PerspectiveCamera())
          .catch((error: unknown) => console.warn(`dressing not prepared: ${String(error)}`))
          .finally(() => {
            preparing -= 1;
          });
      }
    },
    frame(scene: Scene, camera: PerspectiveCamera, seconds: number): LaneState {
      if (gl.isContextLost()) return "recovering";
      const started = performance.now();
      const eye = [camera.position.x, camera.position.y, camera.position.z] as const;
      updateMeadow(eye);
      for (const chunk of chunks.values()) showBuildingLevel(chunk, eye, camera.fov, QUALITY);
      // The forests' plants at their levels of detail, cross-faded (#155).
      forest?.update(
        (function* () {
          for (const chunk of chunks.values()) if (chunk.forest) yield chunk.forest;
        })(),
        eye,
      );
      // The kit rocks at their levels of detail (`docs/rocks.md`).
      rocks.layer?.update(
        (function* () {
          for (const chunk of chunks.values()) if (chunk.rocks) yield chunk.rocks;
        })(),
        eye,
      );
      // The field's squares in view, the blades they still need (within its budget) and its draws.
      if (field) grass.update(camera, gl.drawingBufferHeight);
      grassFieldLog.pending = field ? grass.work.pending : 0;
      grassFieldLog.squares = field ? grass.work.squares : 0;
      renderer.info.reset();
      lighting.time = seconds;
      lighting.render(renderer, scene, camera);
      stats.frames += 1;
      stats.frameMs = performance.now() - started;
      last = { scene, camera, seconds };
      return "drawing";
    },
    frameWork() {
      return {
        cpuMs: stats.frameMs,
        draws: renderer.info.render.calls,
        triangles: renderer.info.render.triangles,
        shadowTriangles: null,
      };
    },
    pipelinesPending() {
      return preparing;
    },
    settled() {
      return field ? grass.settled() : Promise.resolve();
    },
    report(): LaneReport {
      let triangles = 0;
      const instances: Record<string, number> = {};
      for (const chunk of chunks.values()) {
        triangles += chunk.triangles;
        chunk.group.traverseVisible((child) => {
          if (child instanceof InstancedMesh) {
            instances[child.name] = (instances[child.name] ?? 0) + child.count;
          }
        });
      }
      return {
        backend: "webgl2",
        frames: stats.frames,
        renderMs: stats.frameMs,
        draws: renderer.info.render.calls,
        drawnTriangles: renderer.info.render.triangles,
        passes: lighting.frameWork.passes,
        uploads: stats.uploads,
        uploadBytes: stats.uploadBytes,
        lastUploadMs: stats.lastUploadMs,
        maxUploadMs: stats.maxUploadMs,
        shownChunks: chunks.size,
        farTriangles:
          far.size > 0
            ? [...far.values()].reduce(
                (sum, part) => sum + (part.geometry.index?.count ?? 0) / 3,
                0,
              )
            : null,
        meadow: {
          quality: meadow ? meadowQuality : null,
          patches: meadowPatches,
          // The grass field (#156): its quality and the last update's squares, blades and time.
          field: field ? { quality: field, ...grass.work } : null,
        },
        // The trees and shrubs (#155): from the kits or the primitives.
        forest: forest
          ? { source: "kits", models: forest.models, bytes: forest.bytes, ...forest.work }
          : { source: "primitives" },
        // The rocks (`docs/rocks.md`): from the kits or the stand-ins.
        rocks: rocks.layer
          ? {
              source: "kits",
              pieces: rocks.layer.pieces,
              bytes: rocks.layer.bytes,
              ...rocks.layer.work,
            }
          : { source: "primitives" },
        scene: {
          chunks: chunks.size,
          triangles,
          instances,
          layers: Object.keys(materials),
          quality: quality.profile,
          degradations: quality.degradations,
          light: shownLight,
        },
        device,
        lost: gl.isContextLost() ? "context lost" : null,
        failed: null,
      };
    },
    /**
     * WebGL 2 has no GPU timestamps here, so the frame is timed whole: `frames` draws of the last
     * frame, each waited for by a one-pixel read-back, as the median wall time per frame (CPU and
     * GPU in series, so an upper bound on either).
     */
    async measure(frames: number) {
      if (!last || gl.isContextLost()) return null;
      const pixel = new Uint8Array(4);
      const times: number[] = [];
      const cpu: number[] = [];
      for (let frame = 0; frame < frames + 10; frame += 1) {
        const started = performance.now();
        lighting.render(renderer, last.scene, last.camera);
        const drawn = performance.now();
        gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, pixel);
        // The first frames compile and warm up.
        if (frame >= 10) {
          times.push(performance.now() - started);
          cpu.push(drawn - started);
        }
      }
      const median = (values: number[]) =>
        [...values].sort((a, b) => a - b)[Math.floor(values.length / 2)] ?? 0;
      return { frames, gpuMs: null, cpuMs: median(cpu), wallMs: median(times) };
    },
    loseDevice() {
      const extension = gl.getExtension("WEBGL_lose_context");
      extension?.loseContext();
      // three restores its resources when the context comes back.
      window.setTimeout(() => extension?.restoreContext(), 500);
    },
    dispose() {
      if (disposed) return;
      disposed = true;
      for (const id of [...chunks.keys()]) remove(id);
      for (const part of far.values()) part.geometry.dispose();
      shown.clear();
      for (const geometry of Object.values(shared)) geometry.dispose();
      for (const material of Object.values(materials)) material.dispose();
      for (const texture of detailTextures) texture.dispose();
      for (const { material } of declared) material.dispose();
      forest?.dispose();
      barkStandIn.dispose();
      grass.dispose();
      ground.clear();
      if (meadow) {
        for (const pair of meadow.geometries) for (const geometry of pair) geometry.dispose();
        for (const material of meadow.materials) material.dispose();
        meadow.atlas.dispose();
      }
      lighting.dispose();
      renderer.dispose();
    },
  };
}
