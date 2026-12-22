/**
 * Loads the kits' files for the WebGPU lane, whose `World` is on the main thread (`kitFiles.ts`),
 * and transcodes their KTX2 maps (render-engine#559) with the wasm the composition runs, so a map
 * is what the kit reader would have made of its file.
 */
import * as render from "../generated/worldgen_web_render/worldgen_web_render.js";
import {
  pageFiles,
  type KitFile,
  type KitFiles,
  type KitFilesCall,
  type KitFilesReply,
  type KitMap,
} from "./kitFiles";

/** Files that arrive this close together (ms) go to the page in one message. */
const BATCH = 8;

const ready = render.default();
let load: KitFiles | undefined;

async function mapOf(bytes: Uint8Array, encoding: string): Promise<KitMap | null> {
  try {
    await ready;
    const map = render.transcodeKitMap(bytes, encoding);
    const { width, height } = map;
    const levels = map.levels();
    map.free();
    return { encoding, width, height, levels };
  } catch (error) {
    // The kit reader names the file when it reads it and fails too.
    console.warn(`kit files worker: ${String(error)}`);
    return null;
  }
}

self.onmessage = async ({ data }: MessageEvent<KitFilesCall>) => {
  const { id, base, paths, encoding, downloads } = data;
  // One limit for every call this worker has.
  load ??= pageFiles(() => false, downloads);
  let batch: KitFile[] = [];
  let timer: ReturnType<typeof setTimeout> | undefined;
  const send = () => {
    timer = undefined;
    const buffers = batch.flatMap((file) =>
      "bytes" in file ? [file.bytes.buffer, ...(file.map ? [file.map.levels.buffer] : [])] : [],
    );
    (self as unknown as Worker).postMessage(
      { id, files: batch } satisfies KitFilesReply,
      buffers as Transferable[],
    );
    batch = [];
  };
  const mapping: Promise<void>[] = [];
  await load("", base, paths, (files) => {
    for (const file of files) {
      const add = async () => {
        const map = "bytes" in file && encoding && file.path.endsWith(".ktx2");
        batch.push(map ? { ...file, map: await mapOf(file.bytes, encoding) } : file);
        timer ??= setTimeout(send, BATCH);
      };
      mapping.push(add());
    }
  });
  await Promise.all(mapping);
};
