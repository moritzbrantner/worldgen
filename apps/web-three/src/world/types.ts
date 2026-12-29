export type WorldInstance = {
  position: [number, number, number];
  rotation: number;
  scale: number;
  /** What grows there, for a tree (#155, `worldgen_core::TreeSpecies`). Presentation only. */
  species?: "oak" | "beech" | "alder" | "birch" | "scots-pine" | "spruce";
  /**
   * What lies there, for a rock (`worldgen_core::RockForm`, `docs/rocks.md`): its kind, its
   * piece of the kind and the up direction it is turned to.
   */
  rock?: { kind: string; variant: number; up: [number, number, number] };
};

export type BuildingPlacement = {
  position: [number, number, number];
  /** Turn about +y in radians: the door (plan +z) faces `[sin, cos]` of it (#259). */
  yaw: number;
  plan: "house" | "farmhouse" | "smithy";
  roof: "shingle" | "slate";
  groundRise: number;
  foundation: number;
  /** How far the ground in front of the door lies under the base (#146): the steps go down this far. */
  doorDrop: number;
};

export type WorldSnapshot = {
  seed: string;
  spawn: [number, number, number];
};

export type ChunkCoord = { x: number; z: number };

export type ChunkConfig = { size: number; resolution: number };

export type ChunkSnapshot = {
  coord: ChunkCoord;
  config: ChunkConfig;
  positions: Float32Array;
  normals: Float32Array;
  colors: Float32Array;
  indices: Uint32Array;
  biomes: Uint8Array;
  temperatures: Float32Array;
  moistures: Float32Array;
  continentalness: Float32Array;
  waterPositions: Float32Array;
  waterIndices: Uint32Array;
  waterDepths: Float32Array;
  /**
   * Per vertex, u (downstream) and v (across) in metres, the local current and the foam the shore
   * allows, for drawing the water (#124, `worldgen_core::WATER_ATTRIBUTES`); empty without water.
   */
  waterAttributes: Float32Array;
  /** Per lattice vertex, how wet the ground is (#127): the wetness mask of the terrain. */
  wetness: Float32Array;
  /**
   * Per lattice vertex, two bytes (#127, `ChunkSnapshot::ground`): its exposed rock and bank gravel,
   * which the textured ground blends by. Absent from snapshots made before it.
   */
  ground?: Uint8Array;
  /**
   * Per lattice vertex, how far people tend the ground, 0–255 (#255, `ChunkSnapshot::tended`): the
   * gardens round the houses, where the grass field grows a mown lawn. Empty where nothing tends
   * the chunk, absent from snapshots made before it.
   */
  tended?: Uint8Array;
  /**
   * Per lattice vertex, how far people grow flowers, 0–255 (#268, `ChunkSnapshot::flowers`): the
   * front gardens, where the meadow blooms on the lawn. Empty where none grow, absent from
   * snapshots made before it.
   */
  flowers?: Uint8Array;
  /**
   * Per lattice vertex, how much of the ground people keep bare, 0–255 (#259,
   * `ChunkSnapshot::bare`): the roads, streets and houses' clearings, where no grass grows. Empty
   * where none is, absent from snapshots made before it.
   */
  bare?: Uint8Array;
  /**
   * The ways' own surfaces over the ground (#266, `ChunkSnapshot::ways` packed by
   * `worldgen_core::settlements::pack_ways`, 14 floats a vertex) and their triangles. Empty where
   * no way crosses the chunk; absent from snapshots made before it.
   */
  ways?: Float32Array;
  wayIndices?: Uint32Array;
  /**
   * A coarse level's object-space normal map (#158, `ChunkSnapshot::normal_map`), RGBA8, and its
   * frame (`NormalMap::frame`: origin x, z, texel, width, height). Empty for the finest level.
   */
  normalMap?: Uint8Array;
  normalMapFrame?: Float32Array;
  cavePositions: Float32Array;
  caveIndices: Uint32Array;
  trees: WorldInstance[];
  shrubs: WorldInstance[];
  rocks: WorldInstance[];
  /**
   * The chunk's rocks as kit pieces (`docs/rocks.md`), packed `ROCK_FLOATS` floats each by
   * `worldgen-rocks` in the generation worker: index in `rocks`, piece, scale, origin and the
   * column-major transform. Both lanes draw them and the Rapier colliders take them.
   */
  rockPlacements?: Float32Array;
  /**
   * The chunk's building, if it has one (#126): where it stands (footprint centre on its base),
   * its quarter turns, plan, roof and foundation. `caveIndices` is its collision as a hollow mesh,
   * which the physics probe reads.
   */
  buildings: BuildingPlacement[];
  /**
   * What Rapier collides with of `buildings` and their furniture, in their order: the corners of
   * convex solids in each plan's frame (`worldgen_core::building_solids`), and for each house how
   * many solids it has, then how many corners each.
   */
  houseCorners?: Float32Array;
  houseSolids?: Uint32Array;
  /**
   * Grass Lab's meadow patches (#125), packed `PATCH_FLOATS` floats each by
   * `worldgen-meadow` in the generation worker; empty for chunks too coarse
   * to carry a meadow. Presentation only.
   */
  meadow?: Float32Array;
  /**
   * The grass field's cover (#156, `worldgen-wasm`'s `meadow_grass`): each of its species'
   * (`FIELD_SPECIES`, the lawn's included since #255) coverage at every lattice vertex, a byte a
   * species, at any level of detail. It tints the ground under the field. Presentation only.
   */
  grassCover?: Uint8Array;
  /** Whether the chunk grows a grass field (#156): its lattice with `grassCover` as coverage. */
  grassField?: boolean;
  /**
   * The chunk's trees and shrubs as the Greyhaven kits' plants (#155), packed `PLANT_FLOATS`
   * floats each by `worldgen-forest` in the generation worker. Presentation only.
   */
  plants?: Float32Array;
  /**
   * The leaf litter under the crowns at every lattice vertex (#155, `worldgen_forest::canopy`),
   * 0–255: it tints the ground under the kits' trees. Presentation only.
   */
  canopy?: Uint8Array;
};

export type RuntimeChunkKey = {
  x: number;
  z: number;
  resolution: number;
};

export type RuntimePlannedChunk = {
  key: RuntimeChunkKey;
  coord: ChunkCoord;
  config: ChunkConfig;
  lod: number;
  collision: boolean;
  distance: number;
  priority: number;
  /** Cached LOD of the same chunk to display until `key` completes. */
  fallback?: RuntimeChunkKey | null;
};

export type RuntimePriorityUpdate = {
  key: RuntimeChunkKey;
  priority: number;
};

export type RuntimeDiagnostics = {
  desiredChunks: number;
  cachedChunks: number;
  inFlightChunks: number;
  fallbackChunks: number;
  missingChunks: number;
};

export type RuntimePlan = {
  changed: boolean;
  revision: number;
  center: ChunkCoord;
  desired: RuntimePlannedChunk[];
  requests: RuntimePlannedChunk[];
  reprioritize: RuntimePriorityUpdate[];
  cancel: RuntimeChunkKey[];
  diagnostics: RuntimeDiagnostics;
};

export type RuntimeReset = {
  revision: number;
  evict: RuntimeChunkKey[];
};

export type RuntimeCompletion = {
  accepted: boolean;
  cacheOnly: boolean;
  evict: RuntimeChunkKey[];
  diagnostics: RuntimeDiagnostics;
};

export type RendererBackend = "initializing" | "webgpu" | "webgl2";

export type PhysicsProbeDiagnostics = {
  stepIndex: number;
  activeChunks: number;
  /** Ground heightfields plus overhang meshes of the near-field chunks. */
  fixedBodies: number;
  groundHeightfields: number;
  overhangMeshes: number;
  terrainTriangles: number;
  dynamicBodies: number;
  sleepingBodies: number;
  characters: number;
  groundedCharacters: number;
  pairTests: number;
  narrowTests: number;
  contactPoints: number;
  integratedBodies: number;
  sweptContacts: number;
  preparations: number;
  preparedReuses: number;
  compactions: number;
  retiredHeightfields: number;
  stepMs: number;
  error: string | null;
};

export type WorldDiagnostics = {
  playerChunk: ChunkCoord;
  activeChunks: number;
  desiredChunks: number;
  cachedChunks: number;
  queueDepth: number;
  fallbackChunks: number;
  missingChunks: number;
  workerGenerationMs: number;
  integrationMs: number;
  /** Main-thread milliseconds and bytes of the last chunks handed to the render lane. */
  uploadMs: number;
  uploadBytes: number;
  triangles: number;
  terrainColliders: number;
  frameMs: number;
  physicsProbe: PhysicsProbeDiagnostics | null;
};

/** A world-space area in whole units: `min <= (x, z) < max`. */
export type WorldBounds = { min: [number, number]; max: [number, number] };

/**
 * What the world generates from: one text seed (the original single-seed
 * world) or a saved hierarchical seed spec, as its `docs/seeds.md` JSON.
 */
export type WorldSource =
  | { kind: "text"; seed: string }
  | { kind: "spec"; id: string; spec: string };

/** One scoped regeneration: chunks touching `areas` are generated again. */
export type WorldRegeneration = { serial: number; areas: WorldBounds[] };

/**
 * One part of the simplified far terrain beyond the shown chunks (#150, #152): a quadrant of its
 * finest level or a whole coarser level, in world space, triangles counter-clockwise seen from
 * above. `quantum` is the grid its compact vertices take (`FarPart::compact_quantum`).
 */
export type FarTerrainPart = {
  index: number;
  positions: Float32Array;
  normals: Float32Array;
  colors: Float32Array;
  indices: Uint32Array;
  quantum: number;
  /** Its object-space normal map (#158), RGBA8, and the map's frame; empty for none. */
  normalMap: Uint8Array;
  normalMapFrame: Float32Array;
};

/** A far terrain build (`worldgen-wasm`'s `FarTerrainBuilder`): only the parts that changed. */
export type FarTerrainMesh = {
  parts: FarTerrainPart[];
  partCount: number;
  triangles: number;
  /** Surface samples the build took; the rest came from earlier builds. */
  sampled: number;
};
