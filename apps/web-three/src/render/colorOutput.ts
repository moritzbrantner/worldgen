/**
 * Opt-in linear canvas output (#66): `?color=linear-srgb` or `?color=linear-p3`
 * renders to a floating-point WebGPU canvas whose colour space is
 * `srgb-linear` or `display-p3-linear`. `default` (and every unsupported or
 * failed case) keeps the standard path: the device's preferred 8-bit format,
 * an `srgb` canvas and sRGB-encoded output.
 *
 * Three.js (0.187) exposes the floating-point canvas format publicly
 * (`outputType: HalfFloatType`, which also selects extended tone mapping) but
 * not the canvas colour space. So the app takes the renderer's configured
 * canvas context (`renderer.getContext()`, public) and reconfigures it with
 * its own configuration (`GPUCanvasContext.getConfiguration()`) plus
 * `colorSpace`, through the standard WebGPU API: no renderer internals, no
 * second canvas.
 *
 * Transfer functions are applied once: with a linear canvas the renderer
 * writes linear values (`outputColorSpace` linear sRGB or linear Display P3,
 * after the same ACES tone mapping), and the browser encodes them for the
 * display. The default path writes sRGB-encoded values to an `srgb` canvas.
 */
import { ColorManagement } from "three/webgpu";
import {
  LinearDisplayP3ColorSpace,
  LinearDisplayP3ColorSpaceImpl,
} from "three/addons/math/ColorSpaces.js";

export type ColorMode = "default" | "linear-srgb" | "linear-p3";

export const COLOR_MODES: readonly ColorMode[] = ["default", "linear-srgb", "linear-p3"];

/** The canvas colour space of each linear mode. */
export const CANVAS_COLOR_SPACE = {
  "linear-srgb": "srgb-linear",
  "linear-p3": "display-p3-linear",
} as const satisfies Record<Exclude<ColorMode, "default">, string>;

/** Three.js output colour space of each linear mode (registered below). */
export const OUTPUT_COLOR_SPACE = {
  "linear-srgb": "srgb-linear",
  "linear-p3": LinearDisplayP3ColorSpace,
} as const satisfies Record<Exclude<ColorMode, "default">, string>;

ColorManagement.define({ [LinearDisplayP3ColorSpace]: LinearDisplayP3ColorSpaceImpl });

/** `?color=`; anything unknown is the default. */
export function parseColorMode(search: string): ColorMode {
  const value = new URLSearchParams(search).get("color");
  return COLOR_MODES.find((mode) => mode === value) ?? "default";
}

/** The active colour path, for diagnostics. */
export type ColorOutput = {
  requested: ColorMode;
  active: ColorMode;
  /** Canvas texture format and colour space actually configured. */
  format: string;
  colorSpace: string;
  /** Why a requested linear mode is not active. */
  fallback?: string;
};

/** The subset of `GPUCanvasContext` this module uses. */
export type CanvasContextLike = {
  getConfiguration?: () =>
    | (Record<string, unknown> & { colorSpace?: string; format?: string })
    | null;
  configure: (configuration: Record<string, unknown>) => void;
};

function standard(requested: ColorMode, format: string, fallback?: string): ColorOutput {
  return { requested, active: "default", format, colorSpace: "srgb", fallback };
}

/**
 * Switches a configured WebGPU canvas to `mode`'s linear colour space, or
 * leaves it exactly as configured and reports why. Never throws.
 */
export function configureLinearCanvas(
  context: CanvasContextLike | null,
  mode: ColorMode,
): ColorOutput {
  const current = context?.getConfiguration?.() ?? null;
  const format = typeof current?.format === "string" ? current.format : "unknown";
  if (mode === "default") return standard(mode, format);
  if (!context || !current) {
    return standard(mode, format, "canvas configuration is not readable");
  }
  if (format !== "rgba16float") {
    return standard(mode, format, `canvas format is ${format}, not rgba16float`);
  }
  const colorSpace = CANVAS_COLOR_SPACE[mode];
  try {
    context.configure({ ...current, colorSpace });
    const applied = context.getConfiguration?.()?.colorSpace;
    if (applied !== colorSpace) throw new Error(`browser kept ${applied ?? "no"} colour space`);
  } catch (error) {
    try {
      context.configure(current);
    } catch {
      // The original configuration was valid a moment ago; nothing better to do.
    }
    return {
      ...standard(mode, format, `canvas rejected ${colorSpace}: ${String(error)}`),
      colorSpace: typeof current.colorSpace === "string" ? current.colorSpace : "srgb",
    };
  }
  return { requested: mode, active: mode, format, colorSpace };
}

/** Bytes of one canvas texture of this size and format. */
export function canvasBytes(width: number, height: number, format: string): number {
  const bytesPerPixel = format === "rgba16float" ? 8 : 4;
  return width * height * bytesPerPixel;
}

export function describeColorOutput(
  output: ColorOutput,
  width: number,
  height: number,
  restartedAfter?: string,
): string {
  const mebibytes = (canvasBytes(width, height, output.format) / 1048576).toFixed(1);
  const path =
    output.active === "default"
      ? `color: default (${output.format}, ${output.colorSpace})`
      : `color: ${output.active} (${output.format}, ${output.colorSpace})`;
  const fallback =
    output.fallback && output.requested !== "default"
      ? `\ncolor fallback from ${output.requested}: ${output.fallback}`
      : "";
  const restart = restartedAfter ? `\ncolor restarted on default after: ${restartedAfter}` : "";
  return `${path}, canvas ${width}×${height} ${mebibytes} MiB${fallback}${restart}`;
}
