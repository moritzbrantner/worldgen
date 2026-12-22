/**
 * Transcodes the kits' KTX2 maps for the WebGPU lane, whose `World` is on the main thread
 * (`kitMaps.ts`; render-engine#559). The same wasm as the composition's, so a map is what the
 * kit reader would have made of its file.
 */
import * as render from "../generated/worldgen_web_render/worldgen_web_render.js";
import type { KitMapCall, KitMapReply } from "./kitMaps";

const ready = render.default();
const post = (reply: KitMapReply, transfer: Transferable[] = []) =>
  (self as unknown as Worker).postMessage(reply, transfer);

self.onmessage = async ({ data }: MessageEvent<KitMapCall>) => {
  const { id, bytes, encoding } = data;
  try {
    await ready;
    const map = render.transcodeKitMap(bytes, encoding);
    const { width, height } = map;
    const levels = map.levels();
    map.free();
    post({ id, map: { encoding, width, height, levels } }, [levels.buffer]);
  } catch (error) {
    // The kit reader names the file when it reads it and fails too.
    console.warn(`kit map worker: ${String(error)}`);
    post({ id, map: null });
  }
};
