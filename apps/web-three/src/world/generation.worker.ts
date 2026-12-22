import init, {
  FarTerrainBuilder,
  generate_chunk,
  meadow_grass,
  meadow_patches,
  SeededChunkGenerator,
} from "../generated/worldgen_wasm/worldgen_wasm.js";
import { chunkBuffers } from "./chunkBuffers";
import { byUrgency, type GenerateRequest } from "./chunkGenerator";
import type { ChunkConfig, ChunkCoord, ChunkSnapshot, FarTerrainMesh, WorldSource } from "./types";

type ResetRequest = { type: "reset"; revision: number };
type CancelRequest = { type: "cancel"; revision: number; keys: string[] };
type ReprioritizeRequest = {
  type: "reprioritize";
  revision: number;
  updates: Array<{ key: string; priority: number }>;
};
/** The far terrain (#150) around chunk `(x, z)` with a hole for `shown` (x, z, resolution each). */
type FarRequest = {
  type: "far";
  id: number;
  source: WorldSource;
  x: number;
  z: number;
  shown: Int32Array;
  /** Builds even when nothing changed since the last build: the page drew none since. */
  fresh: boolean;
};
/** The plants' fit the forests' kits declare (#205, `plantFit.ts`). */
type PlantsRequest = { type: "plants"; fit: Float32Array };
type Request =
  | GenerateRequest
  | ResetRequest
  | CancelRequest
  | ReprioritizeRequest
  | FarRequest
  | PlantsRequest;

// The plants' fit: no chunk is generated before it is here, so every chunk's plants are set by
// the kits' own sizes (empty: no forests).
let plantFit: Float32Array | undefined;

// Only the latest far terrain request is built, once the chunks held are done: a world's first
// build is worth some twenty chunks, and every chunk shown asks for another.
let farRequest: FarRequest | undefined;
// The far terrain of one world, kept so consecutive builds reuse their samples.
let farBuilder: { world: string; builder: FarTerrainBuilder } | undefined;

function buildFar(request: FarRequest) {
  const { source } = request;
  const world = source.kind === "text" ? `text:${source.seed}` : `spec:${source.spec}`;
  if (farBuilder?.world !== world) {
    farBuilder?.builder.free();
    farBuilder = {
      world,
      builder:
        source.kind === "text"
          ? new FarTerrainBuilder(source.seed)
          : FarTerrainBuilder.fromSpec(source.spec),
    };
  }
  if (request.fresh) farBuilder.builder.forget();
  const startedAt = performance.now();
  const mesh = farBuilder.builder.build(
    request.x,
    request.z,
    request.shown,
  ) as FarTerrainMesh | null;
  const buildMs = performance.now() - startedAt;
  // `null`: nothing the mesh depends on changed since the last build (#152).
  const transfer = (mesh?.parts ?? []).flatMap((part) => [
    part.positions.buffer,
    part.normals.buffer,
    part.colors.buffer,
    part.indices.buffer,
    part.normalMap.buffer,
    part.normalMapFrame.buffer,
  ]);
  send({ type: "far", id: request.id, buildMs, mesh }, transfer);
}

const requests: GenerateRequest[] = [];
let minimumRevision = 0;
let processing = false;
const wasmReady = init();

// One resolved seed tree, kept while consecutive requests share its spec.
let seeded: { spec: string; generator: SeededChunkGenerator } | undefined;

function generate(
  source: WorldSource,
  coordinate: ChunkCoord,
  config: ChunkConfig,
  fit: Float32Array,
): unknown {
  if (source.kind === "text") return generate_chunk(source.seed, coordinate, config, fit);
  if (seeded?.spec !== source.spec) {
    seeded?.generator.free();
    seeded = { spec: source.spec, generator: new SeededChunkGenerator(source.spec) };
  }
  return seeded.generator.generate_chunk(coordinate, config, fit);
}

function send(message: unknown, transfer: Transferable[] = []) {
  (
    globalThis as unknown as { postMessage: (value: unknown, items: Transferable[]) => void }
  ).postMessage(message, transfer);
}

/** Drops the request at `index`, telling the page this worker has room again. */
function drop(index: number) {
  for (const { id } of requests.splice(index, 1)) send({ type: "dropped", id });
}

// Lets the messages that arrived during a chunk in before the next one: a cancelled chunk, a more
// urgent one. (Promises alone never leave the current task.)
const turn = new MessageChannel();
let turned: (() => void) | undefined;
turn.port1.onmessage = () => turned?.();
function nextTask(): Promise<void> {
  return new Promise((resolve) => {
    turned = resolve;
    turn.port2.postMessage(null);
  });
}

// The requests generated once ahead of the plants' fit.
const warmed = new WeakSet<GenerateRequest>();

/**
 * While the plants' fit is on its way: generates each chunk held once without plants, and drops
 * it. What that planned around it (`worldgen_core::settlements`' memo of sites, roads and farms),
 * most of a world's first chunk, stays for the chunk itself.
 */
function warmUp() {
  const next = requests.find((request) => !warmed.has(request));
  if (!next) return;
  warmed.add(next);
  processing = true;
  void wasmReady
    .then(() => generate(next.source, next.coordinate, next.config, new Float32Array()))
    // Generating the chunk itself reports what is wrong with it.
    .catch(() => {})
    .then(nextTask)
    .finally(() => {
      processing = false;
      processNext();
    });
}

function processNext() {
  if (processing) return;
  if (farRequest && !(plantFit && requests.length > 0)) {
    const far = farRequest;
    farRequest = undefined;
    processing = true;
    void wasmReady
      .then(() => buildFar(far))
      .catch((reason: unknown) => {
        send({ type: "farError", id: far.id, message: String(reason) });
      })
      .finally(() => {
        processing = false;
        processNext();
      });
    return;
  }
  const fit = plantFit;
  if (!fit) {
    warmUp();
    return;
  }
  const next = requests.filter((request) => request.revision >= minimumRevision).sort(byUrgency)[0];
  if (!next) return;

  requests.splice(requests.indexOf(next), 1);
  processing = true;
  void wasmReady
    .then(() => {
      if (next.revision < minimumRevision) {
        send({ type: "dropped", id: next.id });
        return;
      }
      const startedAt = performance.now();
      // The adapter already returns JS-owned typed arrays (#29): transfer
      // their buffers as they are, no second copy.
      const chunk = generate(next.source, next.coordinate, next.config, fit) as ChunkSnapshot;
      // Grass Lab's meadow (#125): placed here, off the main thread, from the
      // snapshot's own arrays.
      chunk.meadow = meadow_patches(
        chunk.positions,
        chunk.normals,
        chunk.biomes,
        chunk.moistures,
        chunk.waterDepths,
        chunk.coord.x,
        chunk.coord.z,
        chunk.config.size,
        chunk.config.resolution,
        chunk.buildings,
        chunk.tended ?? new Uint8Array(),
        // The front gardens' flowers bloom on their lawn (#268).
        chunk.flowers ?? new Uint8Array(),
        // No grass or patch on the roads, streets and houses' clearings (#259).
        chunk.bare ?? new Uint8Array(),
      );
      // The grass field (#156): its cover, which tints the ground under it at
      // every level of detail, and whether the chunk grows one. It thins on
      // the wet margin by the water and under dense crowns (#168).
      const grass = meadow_grass(
        chunk.positions,
        chunk.normals,
        chunk.biomes,
        chunk.moistures,
        chunk.waterDepths,
        chunk.wetness,
        chunk.plants ?? new Float32Array(),
        fit,
        chunk.coord.x,
        chunk.coord.z,
        chunk.config.size,
        chunk.config.resolution,
        chunk.buildings,
        // The gardens grow a mown lawn (#255).
        chunk.tended ?? new Uint8Array(),
        // The front gardens' flowers bloom on their lawn (#268).
        chunk.flowers ?? new Uint8Array(),
        chunk.bare ?? new Uint8Array(),
      );
      chunk.grassCover = grass.cover;
      chunk.grassField = grass.field;
      grass.free();
      send(
        {
          type: "chunk",
          id: next.id,
          revision: next.revision,
          generationMs: performance.now() - startedAt,
          chunk,
        },
        chunkBuffers(chunk),
      );
    })
    .catch((reason: unknown) => {
      send({
        type: "error",
        id: next.id,
        revision: next.revision,
        message: String(reason),
      });
    })
    .then(nextTask)
    .finally(() => {
      processing = false;
      processNext();
    });
}

self.onmessage = ({ data }: MessageEvent<Request>) => {
  if (data.type === "plants") {
    plantFit = data.fit;
    processNext();
    return;
  }

  if (data.type === "far") {
    farRequest = data;
    processNext();
    return;
  }

  if (data.type === "reset") {
    minimumRevision = Math.max(minimumRevision, data.revision);
    for (let index = requests.length - 1; index >= 0; index -= 1) {
      const request = requests[index];
      if (request && request.revision < minimumRevision) {
        drop(index);
      }
    }
    return;
  }

  if (data.type === "cancel") {
    const keys = new Set(data.keys);
    for (let index = requests.length - 1; index >= 0; index -= 1) {
      const request = requests[index];
      if (request && request.revision === data.revision && keys.has(request.key)) {
        drop(index);
      }
    }
    return;
  }

  if (data.type === "reprioritize") {
    const priorities = new Map(data.updates.map((update) => [update.key, update.priority]));
    for (const request of requests) {
      if (request.revision !== data.revision) continue;
      const priority = priorities.get(request.key);
      if (priority !== undefined) request.priority = priority;
    }
    return;
  }

  if (data.revision < minimumRevision) {
    send({
      type: "error",
      id: data.id,
      revision: data.revision,
      message: "Chunk request belongs to an older world revision",
    });
    return;
  }

  requests.push(data);
  processNext();
};
