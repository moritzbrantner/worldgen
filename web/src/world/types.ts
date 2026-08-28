export type WorldInstance = {
  position: [number, number, number];
  rotation: number;
  scale: number;
};

export type WorldSnapshot = {
  seed: number;
  size: number;
  resolution: number;
  positions: number[];
  colors: number[];
  indices: number[];
  trees: WorldInstance[];
  rocks: WorldInstance[];
  spawn: [number, number, number];
};

export type ChunkCoord = { x: number; z: number };

export type ChunkConfig = { size: number; resolution: number };

export type ChunkSnapshot = {
  coord: ChunkCoord;
  config: ChunkConfig;
  positions: number[];
  colors: number[];
  indices: number[];
  trees: WorldInstance[];
  rocks: WorldInstance[];
};

export type RendererBackend = "initializing" | "webgpu" | "webgl2";
