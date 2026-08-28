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

export type RendererBackend = "initializing" | "webgpu" | "webgl2";
