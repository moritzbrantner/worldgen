import { buildMeadowChunk } from "./meadowBlades";
import type { MeadowBuildRequest, MeadowBuildResponse } from "./meadowBuilder";

/**
 * Grass Lab's meadow builds (#78), off the main thread. Requests arrive
 * nearest first and the main thread keeps at most a couple in flight, so the
 * queue stays short and needs no priorities of its own. Each result's blades
 * are transferred, not copied.
 */
function send(message: MeadowBuildResponse, transfer: Transferable[] = []) {
  (
    globalThis as unknown as { postMessage: (value: unknown, items: Transferable[]) => void }
  ).postMessage(message, transfer);
}

self.onmessage = ({ data }: MessageEvent<MeadowBuildRequest>) => {
  try {
    const chunk = buildMeadowChunk(data.source, data.density, data.key);
    send({ id: data.id, chunk }, [chunk.blades.buffer as ArrayBuffer]);
  } catch (reason) {
    send({ id: data.id, key: data.key, error: String(reason) });
  }
};
