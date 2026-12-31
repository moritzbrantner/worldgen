/**
 * The WebGL 2 lane's composition (#193): `apps/web-render`'s `MirroredWorld`, the one scene
 * composition (`crates/worldgen-scene`) on a mirrored render-engine `World`, off the main thread.
 * The kits are fetched, read and their KTX2 maps transcoded here, and the chunks' meshes and
 * instances built here; each frame's changes (`render_engine_web::mirror::frame`) go to the page,
 * whose `WorldMirror` applies them (`mirrorLane.ts`). Calls run in the order they arrive.
 */
import * as render from "../generated/worldgen_web_render/worldgen_web_render.js";
import {
  KitDownloads,
  payloadOf,
  type CompositionCall,
  type CompositionReply,
} from "./compositionProtocol";

type MirroredWorld = render.MirroredWorld;

let ready = false;
let world: MirroredWorld | null = null;
let kits: KitDownloads | null = null;
const queue: CompositionCall[] = [];

const post = (reply: CompositionReply, transfer: Transferable[] = []) =>
  (self as unknown as Worker).postMessage(reply, transfer);

function run(call: CompositionCall, world: MirroredWorld): void {
  switch (call.op) {
    case "start":
      break;
    case "chunk":
      world.addChunk(call.id, payloadOf(render, call.arrays));
      kits?.more();
      break;
    case "drop":
      world.removeChunk(call.id);
      break;
    case "far":
      for (const part of call.parts) {
        world.setFarPart(
          part.index,
          part.positions,
          part.normals,
          part.colors,
          part.indices,
          part.quantum,
          part.normalMap,
          part.normalMapFrame,
        );
      }
      break;
    case "clearFar":
      world.clearFarTerrain();
      break;
    case "kits":
      kits = new KitDownloads(
        world,
        () => false,
        (fit) => {
          post({ op: "plantFit", fit });
        },
      );
      void kits.read(call.choice).then(({ forest, errors }) => {
        post({ op: "kits", forest, errors, collisions: world.sceneryCollisions() });
      });
      break;
    case "meadow":
      world.setMeadow(call.quality, call.field);
      break;
    case "light":
      world.setLighting(call.json);
      break;
    case "frame": {
      const started = performance.now();
      const [ex, ey, ez] = call.eye;
      const [fx, fy, fz] = call.forward;
      const frame = world.frame(
        ex,
        ey,
        ez,
        fx,
        fy,
        fz,
        call.fovY,
        call.near,
        call.time,
        call.bodies,
        call.walkers,
      ) as {
        commands: string;
        data: Uint8Array;
        work: Record<string, number>;
      };
      post(
        {
          op: "frame",
          seq: call.seq,
          commands: frame.commands,
          data: frame.data,
          work: frame.work,
          ms: performance.now() - started,
          report: call.report ? world.report() : null,
          kitsPending: kits?.pending ?? 0,
        },
        [frame.data.buffer],
      );
      break;
    }
  }
}

function drain(): void {
  if (!ready) return;
  for (let call = queue.shift(); call; call = queue.shift()) {
    if (!world) {
      if (call.op !== "start") continue;
      world = new render.MirroredWorld(
        call.capabilities,
        call.lodProfile,
        call.cell,
        call.encoding,
      );
      post({ op: "ready" });
    }
    try {
      run(call, world);
    } catch (error) {
      post({ op: "error", message: String(error) });
    }
  }
}

self.onmessage = (event: MessageEvent<CompositionCall>) => {
  queue.push(event.data);
  drain();
};

void render.default().then(
  () => {
    ready = true;
    drain();
  },
  (error: unknown) => post({ op: "error", message: `composition wasm: ${String(error)}` }),
);
