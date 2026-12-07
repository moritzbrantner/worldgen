import { useEffect, useMemo, useRef } from "react";
import { useFrame, useThree } from "@react-three/fiber";
import * as THREE from "three/webgpu";
import {
  cameraViewMatrix,
  float,
  hash,
  attribute,
  max,
  min,
  mix,
  positionGeometry,
  screenCoordinate,
  sin,
  smoothstep,
  step,
  time,
  uniform,
  varying,
  vec2,
  vec3,
  vec4,
} from "three/tsl";
import type { StreamedChunk } from "./activeChunks";
import {
  BLADE_STRIDE,
  BLADES_PER_TUFT,
  distanceToBounds,
  drawnBlades,
  FAR_FRACTION,
  meadowBands,
  meadowSource,
  MID_FRACTION,
  type MeadowChunk,
} from "./meadowBlades";
import { MeadowBuilder } from "./meadowBuilder";
import type { ChunkSnapshot } from "./types";

/** Grass Lab's live settings (#78), in the units the settings menu shows. */
export type GrassSettings = {
  enabled: boolean;
  /** Blades per m² at full density. */
  density: number;
  heightCm: number;
  /** Distance from the player where the far field ends (m). */
  coverage: number;
  /** Width of each near/mid/far transition (m). */
  transition: number;
  /** Wind speed (m/s). */
  wind: number;
  /** Frozen wind and blades coloured by field, for repeatable captures. */
  diagnostic: boolean;
};

export type GrassStats = {
  chunks: number;
  blades: number;
  drawn: number;
  /** Worker build time of the last and the slowest chunk (ms). */
  lastBuildMs: number;
  maxBuildMs: number;
  /** Main-thread time to turn the last and the slowest built chunk into a mesh (ms). */
  lastIntegrateMs: number;
  maxIntegrateMs: number;
  path: string;
};

/** Builds requested from the worker at once, nearest first: a short queue stays current. */
const BUILDS_IN_FLIGHT = 2;
/** Finished builds made into meshes per frame, nearest first. */
const INTEGRATIONS_PER_FRAME = 2;
/** A chunk's blades are kept until it is this much beyond coverage. */
const EVICT_MARGIN = 24;
/** Local-rank width over which a thinning blade dissolves (screen-door). */
const DISSOLVE = 0.06;
const BLADE_WIDTH = 0.07;
const WIND_DIRECTION = new THREE.Vector2(0.8, 0.6);

/**
 * One tuft: {@link BLADES_PER_TUFT} tapered blades (a quad and a tip
 * triangle each) fanned around the root. `position` is in blade units
 * (x across, y from root 0 to tip 1); `tuft` holds each blade's root offset
 * in metres, its turn and its height share.
 */
function tuftGeometry(): THREE.BufferGeometry {
  const positions: number[] = [];
  const tuft: number[] = [];
  const indices: number[] = [];
  for (let blade = 0; blade < BLADES_PER_TUFT; blade += 1) {
    const turn = blade * (Math.PI / BLADES_PER_TUFT) + (blade % 2) * 0.35;
    const offset = [Math.cos(blade * 2.4) * 0.05, Math.sin(blade * 2.4) * 0.05];
    const share = [1, 0.78, 0.9, 0.68][blade % 4] ?? 1;
    const first = positions.length / 3;
    for (const [x, y] of [
      [-0.5, 0],
      [0.5, 0],
      [-0.32, 0.5],
      [0.32, 0.5],
      [0, 1],
    ] as const) {
      positions.push(x, y, 0);
      tuft.push(offset[0] ?? 0, offset[1] ?? 0, turn, share);
    }
    indices.push(
      first,
      first + 1,
      first + 2,
      first + 2,
      first + 1,
      first + 3,
      first + 2,
      first + 3,
      first + 4,
    );
  }
  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute("position", new THREE.Float32BufferAttribute(positions, 3));
  geometry.setAttribute("tuft", new THREE.Float32BufferAttribute(tuft, 4));
  geometry.setIndex(indices);
  return geometry;
}

type MeadowUniforms = ReturnType<typeof createUniforms>;

function createUniforms() {
  return {
    anchor: uniform(new THREE.Vector2()),
    near: uniform(14),
    mid: uniform(28),
    coverage: uniform(40),
    halfTransition: uniform(4),
    height: uniform(0.45),
    wind: uniform(3),
    frozenTime: uniform(0),
    diagnostic: uniform(0),
  };
}

type FloatNode = THREE.Node<"float">;

/** The visible share at a distance: `visibleFraction` in `meadowBlades.ts`, as nodes. */
function visibleShare(distance: FloatNode, u: MeadowUniforms): FloatNode {
  const step = (edge: FloatNode) =>
    smoothstep(edge.sub(u.halfTransition), edge.add(u.halfTransition), distance);
  const toMid = float(1).sub(float(1 - MID_FRACTION).mul(step(u.near)));
  const toFar = float(MID_FRACTION - FAR_FRACTION).mul(step(u.mid));
  const toNone = float(FAR_FRACTION).mul(step(u.coverage));
  return max(toMid.sub(toFar).sub(toNone), 0);
}

/**
 * A chunk's tufts as per-instance attributes over its blade buffer
 * ({@link BLADE_STRIDE} floats each): root and rank, yaw and size, tint.
 * Every chunk has the same layout, so all share one material and pipeline.
 */
function bladeAttributes(geometry: THREE.InstancedBufferGeometry, blades: Float32Array) {
  const buffer = new THREE.InstancedInterleavedBuffer(blades, BLADE_STRIDE);
  geometry.setAttribute("bladeRoot", new THREE.InterleavedBufferAttribute(buffer, 4, 0));
  geometry.setAttribute("bladeTurn", new THREE.InterleavedBufferAttribute(buffer, 2, 4));
  geometry.setAttribute("bladeTint", new THREE.InterleavedBufferAttribute(buffer, 3, 6));
}

/** The one meadow material: every chunk's tufts read their own geometry's attributes. */
function meadowMaterial(u: MeadowUniforms) {
  const root4 = attribute<"vec4">("bladeRoot", "vec4");
  const offset = root4.xyz;
  const rank = root4.w;
  const turn2 = attribute<"vec2">("bladeTurn", "vec2");
  const yaw = turn2.x;
  const size = turn2.y;
  const tint = attribute<"vec3">("bladeTint", "vec3");

  // Distance from the player's feet, not the camera: orbiting the view must
  // not move the field (MMORPG #1039).
  const distance = offset.xz.sub(u.anchor).length();
  const share = visibleShare(distance, u);
  // Blades left in a thinner field widen, so coverage reads the same.
  const widen = min(float(1).div(max(share, 0.05).sqrt()), 2.4);
  const height = u.height.mul(size);
  // The blade's own vertex: `positionLocal` would be this node's output.
  const local = positionGeometry;
  const blade = attribute<"vec4">("tuft", "vec4");
  const across = local.x.mul(BLADE_WIDTH).mul(widen);
  const up = local.y.mul(height).mul(blade.w);
  const turn = yaw.add(blade.z);
  const root = vec2(
    yaw.cos().mul(blade.x).sub(yaw.sin().mul(blade.y)),
    yaw.sin().mul(blade.x).add(yaw.cos().mul(blade.y)),
  );
  const turned = vec2(turn.cos().mul(across), turn.sin().mul(across)).add(root);
  const direction = vec2(WIND_DIRECTION.x, WIND_DIRECTION.y);
  const seconds = mix(time, u.frozenTime, u.diagnostic);
  const gust = sin(seconds.mul(1.3).add(offset.xz.dot(direction).mul(0.35)))
    .mul(0.35)
    .add(0.65);
  const bend = local.y
    .mul(local.y)
    .mul(height)
    .mul(min(u.wind.div(12), 1))
    .mul(0.55)
    .mul(gust);
  const world = offset.add(
    vec3(turned.x.add(direction.x.mul(bend)), up, turned.y.add(direction.y.mul(bend))),
  );

  // Per blade: how far inside its band it is; the fragment dissolves it.
  const fade = varying(share.sub(rank).div(DISSOLVE).clamp(0, 1));
  const tip = varying(local.y);
  const far = varying(smoothstep(u.near, u.coverage, distance));
  // Diagnostic colours by field, blended through the same transitions:
  // near green, mid yellow, far red.
  const toMid = smoothstep(u.near.sub(u.halfTransition), u.near.add(u.halfTransition), distance);
  const toFar = smoothstep(u.mid.sub(u.halfTransition), u.mid.add(u.halfTransition), distance);
  const field = varying(
    mix(mix(vec3(0.1, 0.8, 0.1), vec3(0.95, 0.85, 0.1), toMid), vec3(0.9, 0.1, 0.1), toFar),
  );
  const ground = varying(tint);

  const material = new THREE.MeshLambertNodeMaterial({ side: THREE.DoubleSide });
  material.positionNode = world;
  // Lit as the ground they stand on: an upward normal, not the blade's face.
  material.normalNode = cameraViewMatrix.mul(vec4(0, 1, 0, 0)).xyz.normalize();
  const green = vec3(0.22, 0.42, 0.12);
  const base = mix(ground.mul(0.9), green, 0.7);
  // Roots take the ground's colour, so blades grow out of the turf.
  const shaded = mix(ground.mul(0.85), base.mul(1.15), tip.pow(0.8));
  // Far blades flatten to the turf's colour and melt into the ground.
  const colour = mix(shaded, ground, far.mul(0.7));
  material.colorNode = mix(colour, field, u.diagnostic);
  // Screen-door dissolve: a pixel survives while the blade's fade beats its
  // hashed threshold; alpha testing discards the rest.
  material.opacityNode = step(hash(screenCoordinate.x.add(screenCoordinate.y.mul(4099))), fade);
  material.alphaTest = 0.5;
  return material;
}

type ResidentChunk = {
  meadow: MeadowChunk;
  mesh: THREE.Mesh;
  geometry: THREE.InstancedBufferGeometry;
  /** The snapshot it was built from: a new snapshot under the same key replaces it. */
  snapshot: ChunkSnapshot;
};

/** A build waiting in the worker, or done and waiting to be integrated. */
type PendingBuild = { id: number; snapshot: ChunkSnapshot; meadow?: MeadowChunk };

function residentKey(chunk: StreamedChunk, density: number): string {
  const { coord, config } = chunk.snapshot;
  return `${coord.x}:${coord.z}:${config.resolution}:${density}`;
}

function snapshotBounds({ coord, config }: ChunkSnapshot): MeadowChunk["bounds"] {
  const minX = coord.x * config.size - config.size * 0.5;
  const minZ = coord.z * config.size - config.size * 0.5;
  return [minX, minZ, minX + config.size, minZ + config.size];
}

export function Meadow({
  chunks,
  anchor,
  settings,
  onStats,
}: {
  chunks: readonly StreamedChunk[];
  anchor: { current: [number, number, number] };
  settings: GrassSettings;
  onStats?: (stats: GrassStats) => void;
}) {
  const renderer = useThree((state) => state.gl) as unknown as THREE.WebGPURenderer & {
    backend?: { isWebGPUBackend?: boolean };
  };
  const scene = useThree((state) => state.scene);
  const blade = useMemo(tuftGeometry, []);
  const uniforms = useMemo(createUniforms, []);
  const material = useMemo(() => meadowMaterial(uniforms), [uniforms]);
  const resident = useRef(new Map<string, ResidentChunk>());
  const pending = useRef(new Map<string, PendingBuild>());
  const builder = useRef<MeadowBuilder | null>(null);
  const group = useMemo(() => new THREE.Group(), []);
  const stats = useRef<GrassStats>({
    chunks: 0,
    blades: 0,
    drawn: 0,
    lastBuildMs: 0,
    maxBuildMs: 0,
    lastIntegrateMs: 0,
    maxIntegrateMs: 0,
    path: "",
  });
  const reported = useRef(0);
  const snapshots = useRef<Map<string, StreamedChunk>>(new Map());

  useEffect(() => {
    scene.add(group);
    return () => {
      scene.remove(group);
    };
  }, [group, scene]);

  // Live settings: uniforms only, no rebuild.
  useEffect(() => {
    const band = meadowBands(settings.coverage, settings.transition);
    uniforms.near.value = band.near;
    uniforms.mid.value = band.mid;
    uniforms.coverage.value = band.coverage;
    uniforms.halfTransition.value = band.transition * 0.5;
    uniforms.height.value = settings.heightCm / 100;
    uniforms.wind.value = settings.wind;
    uniforms.diagnostic.value = settings.diagnostic ? 1 : 0;
  }, [settings, uniforms]);

  useEffect(() => {
    snapshots.current = new Map(
      chunks.map((chunk) => [residentKey(chunk, settings.density), chunk]),
    );
  }, [chunks, settings.density]);

  const release = (key: string) => {
    const entry = resident.current.get(key);
    if (!entry) return;
    group.remove(entry.mesh);
    entry.geometry.dispose();
    resident.current.delete(key);
  };

  // The worker lives with the meadow; everything goes when it unmounts.
  useEffect(() => {
    const worker = new MeadowBuilder();
    builder.current = worker;
    return () => {
      worker.dispose();
      builder.current = null;
      pending.current.clear();
      for (const key of [...resident.current.keys()]) release(key);
    };
  }, []);
  useEffect(
    () => () => {
      blade.dispose();
      material.dispose();
    },
    [blade, material],
  );

  useFrame(() => {
    const [x, , z] = anchor.current;
    uniforms.anchor.value.set(x, z);
    const band = meadowBands(settings.coverage, settings.transition);
    const reach = settings.coverage + settings.transition * 0.5;
    // A build still matters while its key shows the same snapshot, in reach.
    const wanted = (key: string, snapshot: ChunkSnapshot, limit: number) =>
      settings.enabled &&
      snapshots.current.get(key)?.snapshot === snapshot &&
      distanceToBounds(snapshotBounds(snapshot), x, z) <= limit;

    // Drop chunks no longer shown, rebuilt, at another density, or far out of reach.
    for (const [key, entry] of resident.current) {
      if (!wanted(key, entry.snapshot, reach + EVICT_MARGIN)) release(key);
    }

    // Collect finished builds; a superseded or unwanted one is dropped.
    const worker = builder.current;
    for (const response of worker?.take() ?? []) {
      const key = "chunk" in response ? response.chunk.key : response.key;
      const build = pending.current.get(key);
      if (!build || build.id !== response.id) continue;
      if ("error" in response) {
        console.error(`Meadow build failed for ${key}: ${response.error}`);
        pending.current.delete(key);
        continue;
      }
      build.meadow = response.chunk;
      stats.current.lastBuildMs = response.chunk.buildMs;
      stats.current.maxBuildMs = Math.max(stats.current.maxBuildMs, response.chunk.buildMs);
    }
    for (const [key, build] of pending.current) {
      if (!wanted(key, build.snapshot, reach + EVICT_MARGIN)) pending.current.delete(key);
    }
    if (!settings.enabled || !worker) return;

    // Integrate a bounded number of finished builds, nearest first.
    const finished = [...pending.current.entries()]
      .filter(([, build]) => build.meadow)
      .map(([key, build]) => ({
        key,
        build,
        distance: distanceToBounds(snapshotBounds(build.snapshot), x, z),
      }))
      .sort((left, right) => left.distance - right.distance)
      .slice(0, INTEGRATIONS_PER_FRAME);
    for (const { key, build } of finished) {
      const meadow = build.meadow;
      if (!meadow) continue;
      const startedAt = performance.now();
      pending.current.delete(key);
      const geometry = new THREE.InstancedBufferGeometry();
      geometry.setAttribute("position", blade.getAttribute("position"));
      geometry.setAttribute("tuft", blade.getAttribute("tuft"));
      geometry.setIndex(blade.getIndex());
      bladeAttributes(geometry, meadow.blades);
      geometry.instanceCount = 0;
      const [minX, minZ, maxX, maxZ] = meadow.bounds;
      const [minY, maxY] = meadow.heights;
      const box = new THREE.Box3(
        new THREE.Vector3(minX, minY, minZ),
        new THREE.Vector3(maxX, maxY + 2, maxZ),
      );
      geometry.boundingBox = box;
      geometry.boundingSphere = box.getBoundingSphere(new THREE.Sphere());
      const mesh = new THREE.Mesh(geometry, material);
      mesh.frustumCulled = meadow.count > 0;
      mesh.matrixAutoUpdate = false;
      group.add(mesh);
      resident.current.set(key, { meadow, mesh, geometry, snapshot: build.snapshot });
      const integrateMs = performance.now() - startedAt;
      stats.current.lastIntegrateMs = integrateMs;
      stats.current.maxIntegrateMs = Math.max(stats.current.maxIntegrateMs, integrateMs);
    }

    // Ask the worker for the nearest missing chunks in reach, a few at a time.
    const inFlight = [...pending.current.values()].filter((build) => !build.meadow).length;
    if (inFlight < BUILDS_IN_FLIGHT) {
      const missing = [...snapshots.current.entries()]
        .filter(([key]) => !resident.current.has(key) && !pending.current.has(key))
        .map(([key, chunk]) => ({
          key,
          chunk,
          distance: distanceToBounds(snapshotBounds(chunk.snapshot), x, z),
        }))
        .filter(({ distance }) => distance <= reach)
        .sort((left, right) => left.distance - right.distance)
        .slice(0, BUILDS_IN_FLIGHT - inFlight);
      for (const { key, chunk } of missing) {
        const id = worker.request(key, settings.density, meadowSource(chunk.snapshot));
        pending.current.set(key, { id, snapshot: chunk.snapshot });
      }
    }

    // Draw each chunk's prefix of blades its nearest point can show.
    let blades = 0;
    let drawn = 0;
    for (const entry of resident.current.values()) {
      const count = drawnBlades(entry.meadow, band, x, z);
      entry.geometry.instanceCount = count;
      entry.mesh.visible = count > 0;
      blades += entry.meadow.count;
      drawn += count;
    }
    stats.current.chunks = resident.current.size;
    stats.current.blades = blades * BLADES_PER_TUFT;
    stats.current.drawn = drawn * BLADES_PER_TUFT;
    stats.current.path = `instanced (${renderer.backend?.isWebGPUBackend === true ? "WebGPU" : "WebGL 2"})`;
    const now = performance.now();
    if (onStats && now - reported.current > 250) {
      reported.current = now;
      onStats({ ...stats.current });
    }
  });

  return null;
}
