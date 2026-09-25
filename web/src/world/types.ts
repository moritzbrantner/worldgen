export type WorldInstance = {
  position: [number, number, number];
  rotation: number;
  scale: number;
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
  cavePositions: Float32Array;
  caveIndices: Uint32Array;
  trees: WorldInstance[];
  shrubs: WorldInstance[];
  rocks: WorldInstance[];
};

export type RendererBackend = "initializing" | "webgpu" | "webgl2";

export type PhysicsProbeDiagnostics = {
  stepIndex: number;
  activeChunks: number;
  fixedBodies: number;
  dynamicBodies: number;
  sleepingBodies: number;
  pairTests: number;
  narrowTests: number;
  contactPoints: number;
  integratedBodies: number;
  sweptContacts: number;
  stepMs: number;
  error: string | null;
};

export type WorldDiagnostics = {
  playerChunk: ChunkCoord;
  activeChunks: number;
  cachedChunks: number;
  queueDepth: number;
  workerGenerationMs: number;
  integrationMs: number;
  triangles: number;
  terrainColliders: number;
  frameMs: number;
  physicsProbe: PhysicsProbeDiagnostics | null;
};
