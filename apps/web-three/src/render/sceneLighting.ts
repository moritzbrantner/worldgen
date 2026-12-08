/**
 * The frame's outdoor light (#128), composed once by the page for both lanes: `worldgen-light`'s
 * `SceneLight` from `worldgen-wasm`'s `scene_light`, the native viewer's values. render-engine on
 * WebGPU receives it through `WorldRenderer.setLighting`, three-lighting on WebGL 2 through its
 * `Lighting`. Units are render-engine's (Bevy's): lux, cd/m², EV100, linear colour.
 */

import { farTerrainEnabled, loadWasm } from "../world/loadWorld";
import type { LightPreset } from "./lightPresets";

export { LIGHT_PRESETS, type LightPreset } from "./lightPresets";

export type Vec3 = [number, number, number];

/** `worldgen_light::SceneLight`, as `scene_light` serialises it. */
export type SceneLight = {
  preset: LightPreset;
  hour: number;
  /** Unit direction towards the sun. */
  toSun: Vec3;
  /** Lux; under the atmosphere raw sunlight, which the renderer filters. Null: no sun. */
  sun: { illuminance: number; color: Vec3 } | null;
  /** render-engine's atmosphere and its environment light; null under overcast. */
  sky: { groundAlbedo: Vec3; environmentIntensity: number } | null;
  /** cd/m². */
  ambient: { color: Vec3; brightness: number };
  /** Linear, exposed. */
  clearColor: Vec3;
  ev100: number;
  /** The drawn world's edge fading into what lies beyond it (linear, exposed; metres). */
  edgeFade: { color: Vec3; start: number; end: number };
  /** How far the sun casts shadows (m). */
  shadowDistance: number;
  /** The horizontal illuminance the exposure is metered for (lux). */
  horizontalIlluminance: number;
  /** The same light for a device without render-engine's atmosphere (`without_atmosphere`). */
  withoutAtmosphere?: SceneLight;
};

/** A linear colour from an sRGB hex value. */
export function linearFromHex(hex: number): Vec3 {
  const channel = (shift: number) => {
    const encoded = ((hex >> shift) & 0xff) / 255;
    return encoded <= 0.04045 ? encoded / 12.92 : ((encoded + 0.055) / 1.055) ** 2.4;
  };
  return [channel(16), channel(8), channel(0)];
}

/**
 * The page's clock: `?hour=` (0–24), or `?time=` as a fraction of the day; NaN keeps the preset's
 * own hour.
 */
export function clockHour(search: string): number {
  const query = new URLSearchParams(search);
  const number = (raw: string | null) =>
    raw === null || raw.trim() === "" ? Number.NaN : Number(raw);
  const hour = number(query.get("hour"));
  if (Number.isFinite(hour)) return hour;
  const time = number(query.get("time"));
  return Number.isFinite(time) ? (time - Math.floor(time)) * 24 : Number.NaN;
}

/** The light of `preset` at `hour` (NaN: the preset's own hour). */
export async function sceneLight(preset: LightPreset, hour: number): Promise<SceneLight> {
  const wasm = await loadWasm();
  // Out to the far terrain's horizon (#150), or the ring's edge without it.
  const far = farTerrainEnabled(globalThis.location?.search ?? "");
  return wasm.scene_light(preset, hour, far) as SceneLight;
}
