import { describe, expect, test } from "bun:test";
import { Color, ColorManagement } from "three/webgpu";
import {
  canvasBytes,
  configureLinearCanvas,
  describeColorOutput,
  OUTPUT_COLOR_SPACE,
  parseColorMode,
  type CanvasContextLike,
} from "../src/render/colorOutput";

/** A canvas context that accepts the colour spaces in `supported`. */
class FakeContext implements CanvasContextLike {
  configuration: Record<string, unknown> & { colorSpace?: string; format?: string };
  configures = 0;
  constructor(
    format: string,
    readonly supported = ["srgb", "display-p3", "srgb-linear", "display-p3-linear"],
    readonly keepsColorSpace = false,
  ) {
    this.configuration = {
      device: "device",
      format,
      colorSpace: "srgb",
      toneMapping: { mode: "extended" },
    };
  }
  getConfiguration() {
    return { ...this.configuration };
  }
  configure(configuration: Record<string, unknown>) {
    this.configures += 1;
    const colorSpace = String(configuration.colorSpace ?? "srgb");
    if (!this.supported.includes(colorSpace)) {
      throw new TypeError(`The provided value '${colorSpace}' is not a valid enum value`);
    }
    this.configuration = {
      ...configuration,
      colorSpace: this.keepsColorSpace ? "srgb" : colorSpace,
    };
  }
}

describe("color output (#66)", () => {
  test("parses only the known modes", () => {
    expect(parseColorMode("?color=linear-p3")).toBe("linear-p3");
    expect(parseColorMode("?color=linear-srgb&diagnostics=1")).toBe("linear-srgb");
    expect(parseColorMode("?color=hdr")).toBe("default");
    expect(parseColorMode("")).toBe("default");
  });

  test("default leaves the canvas as the renderer configured it", () => {
    const context = new FakeContext("bgra8unorm");
    expect(configureLinearCanvas(context, "default")).toEqual({
      requested: "default",
      active: "default",
      format: "bgra8unorm",
      colorSpace: "srgb",
      fallback: undefined,
    });
    expect(context.configures).toBe(0);
  });

  for (const [mode, colorSpace] of [
    ["linear-srgb", "srgb-linear"],
    ["linear-p3", "display-p3-linear"],
  ] as const) {
    test(`${mode} keeps the renderer's configuration and adds ${colorSpace}`, () => {
      const context = new FakeContext("rgba16float");
      const output = configureLinearCanvas(context, mode);
      expect(output).toEqual({ requested: mode, active: mode, format: "rgba16float", colorSpace });
      expect(context.configuration).toEqual({
        device: "device",
        format: "rgba16float",
        colorSpace,
        toneMapping: { mode: "extended" },
      });
    });
  }

  test("a rejected colour space restores the original configuration", () => {
    const context = new FakeContext("rgba16float", ["srgb", "display-p3"]);
    const output = configureLinearCanvas(context, "linear-p3");
    expect(output.active).toBe("default");
    expect(output.fallback).toContain("display-p3-linear");
    expect(context.configuration.colorSpace).toBe("srgb");
  });

  test("a browser that silently keeps srgb falls back", () => {
    const context = new FakeContext("rgba16float", undefined, true);
    const output = configureLinearCanvas(context, "linear-srgb");
    expect(output.active).toBe("default");
    expect(output.fallback).toContain("kept srgb");
  });

  test("an 8-bit canvas or an unreadable configuration falls back without touching it", () => {
    const eightBit = new FakeContext("bgra8unorm");
    expect(configureLinearCanvas(eightBit, "linear-srgb").fallback).toContain("bgra8unorm");
    expect(eightBit.configures).toBe(0);
    const unreadable: CanvasContextLike = { configure: () => {} };
    expect(configureLinearCanvas(unreadable, "linear-p3").fallback).toContain("not readable");
    expect(configureLinearCanvas(null, "linear-p3").active).toBe("default");
  });

  test("output colour spaces are linear and P3 is registered with its primaries", () => {
    for (const space of Object.values(OUTPUT_COLOR_SPACE)) {
      expect(ColorManagement.getTransfer(space)).toBe("linear");
    }
    expect(ColorManagement.getPrimaries(OUTPUT_COLOR_SPACE["linear-p3"])).toEqual([
      0.68, 0.32, 0.265, 0.69, 0.15, 0.06,
    ]);
    // Working-space (linear sRGB) red is inside P3: smaller red, some green and blue;
    // white stays white, so only primaries change, never the transfer.
    const red = new Color(1, 0, 0);
    ColorManagement.convert(
      red,
      ColorManagement.workingColorSpace,
      OUTPUT_COLOR_SPACE["linear-p3"],
    );
    expect([red.r, red.g, red.b].map((value) => Number(value.toFixed(4)))).toEqual([
      0.8225, 0.0332, 0.0171,
    ]);
    const white = new Color(1, 1, 1);
    ColorManagement.convert(
      white,
      ColorManagement.workingColorSpace,
      OUTPUT_COLOR_SPACE["linear-p3"],
    );
    for (const value of [white.r, white.g, white.b]) expect(value).toBeCloseTo(1, 5);
  });

  test("diagnostics name the path, the canvas cost and any fallback", () => {
    expect(canvasBytes(1280, 720, "rgba16float")).toBe(2 * canvasBytes(1280, 720, "bgra8unorm"));
    expect(
      describeColorOutput(
        {
          requested: "linear-p3",
          active: "linear-p3",
          format: "rgba16float",
          colorSpace: "display-p3-linear",
        },
        1280,
        720,
      ),
    ).toBe("color: linear-p3 (rgba16float, display-p3-linear), canvas 1280×720 7.0 MiB");
    expect(
      describeColorOutput(
        { requested: "default", active: "default", format: "bgra8unorm", colorSpace: "srgb" },
        1280,
        720,
        "device lost (destroyed)",
      ),
    ).toBe(
      "color: default (bgra8unorm, srgb), canvas 1280×720 3.5 MiB\ncolor restarted on default after: device lost (destroyed)",
    );
  });
});
