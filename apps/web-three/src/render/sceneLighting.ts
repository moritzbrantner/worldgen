/**
 * The frame's light, composed once by the page for both lanes (#123): render-engine on WebGPU
 * receives these values through `WorldRenderer.setLighting`, three-lighting on WebGL 2 through its
 * `Lighting`. Units are render-engine's (Bevy's): lux, cd/m², EV100, linear colour.
 */

export type Vec3 = [number, number, number];

export type SceneLighting = {
  /** Unit direction towards the sun. */
  toSun: Vec3;
  /** Lux. */
  sunIlluminance: number;
  ambientColor: Vec3;
  /** cd/m². */
  ambientBrightness: number;
  /** Linear clear colour the fog fades into. */
  sky: Vec3;
  fogStart: number;
  fogEnd: number;
  ev100: number;
  /** How far the sun casts shadows (m). */
  shadowDistance: number;
};

/** A linear colour from an sRGB hex value. */
export function linearFromHex(hex: number): Vec3 {
  const channel = (shift: number) => {
    const encoded = ((hex >> shift) & 0xff) / 255;
    return encoded <= 0.04045 ? encoded / 12.92 : ((encoded + 0.055) / 1.055) ** 2.4;
  };
  return [channel(16), channel(8), channel(0)];
}

/** The `?time=` fraction of the day (default 0.35, mid-morning). */
export function timeOfDay(search: string): number {
  const raw = new URLSearchParams(search).get("time");
  const requested = raw === null ? Number.NaN : Number(raw);
  return Number.isFinite(requested) ? requested - Math.floor(requested) : 0.35;
}

/**
 * The light at a fraction of the day. The sun circles as it did on the three.js renderer: never
 * lower than 0.12 above the horizon, so the world is always lit, with a dusk palette when it is
 * low. Its illuminance and the ambient, exposure and shadow reach are the native viewer's.
 */
export function sceneLighting(fraction: number): SceneLighting {
  const angle = fraction * Math.PI * 2;
  const height = Math.max(0.12, Math.sin(angle));
  const x = Math.cos(angle) * 120;
  const y = height * 130;
  const z = Math.sin(angle) * 120;
  const length = Math.hypot(x, y, z);
  const toSun: Vec3 = [x / length, y / length, z / length];
  const day = height > 0.35;
  return {
    toSun,
    sunIlluminance: (80_000 * Math.sqrt(Math.min(toSun[1], 0.5))) / Math.sqrt(0.5),
    ambientColor: [0.6, 0.7, 1.0],
    ambientBrightness: day ? 3_000 : 1_200,
    sky: linearFromHex(day ? 0x8ec3df : 0x455271),
    fogStart: 90,
    fogEnd: 330,
    ev100: 14.5,
    shadowDistance: 200,
  };
}
