# Linear canvas output (#66)

> **Retired in #123.** render-engine-web configures the canvas itself (the sRGB view of the browser's preferred format) and tone maps in render-engine, so the linear canvas modes, `colorOutput.ts` and `scripts/color-smoke.py` are gone; `?color=` is ignored. What follows records the experiment as it ran on three.js's `WebGPURenderer`.

An opt-in experiment with the linear canvas colour spaces Chrome's WebGPU gained in 155–156 (`srgb-linear`, `display-p3-linear`). It changes presentation only: generation, hydrology, collision and every Rust snapshot are untouched.

## Modes

| `?color=` | Canvas | Renderer output | Encoding to the display |
| --- | --- | --- | --- |
| `default` (also anything unknown) | preferred format (`bgra8unorm` or `rgba8unorm`), `srgb` | ACES tone mapping, then the sRGB transfer in the shader | already encoded |
| `linear-srgb` | `rgba16float`, `srgb-linear`, extended tone mapping | ACES tone mapping, linear sRGB | by the browser |
| `linear-p3` | `rgba16float`, `display-p3-linear`, extended tone mapping | ACES tone mapping, converted to linear Display P3 primaries | by the browser |

Each path applies the transfer function exactly once. `?diagnostics=1` shows `color: <active mode> (<format>, <colour space>)`, the canvas size and its texture size, and why a requested mode is not active.

## How it is wired

- Three.js 0.187's `WebGPURenderer` has a public switch for the floating-point canvas (`outputType: HalfFloatType`, which also selects extended tone mapping), but none for the canvas colour space: its backend configures the canvas without `colorSpace`.
- So `WorldCanvas` takes the renderer's configured context (`renderer.getContext()`, public) and reconfigures it with its own configuration (`GPUCanvasContext.getConfiguration()`) plus the colour space. This uses the standard WebGPU API on the same canvas. There is no second canvas or renderer, and no renderer internals are touched. The output colour space is the renderer's public `outputColorSpace`; Display P3 is registered from Three's `ColorSpaces` addon.
- Fallbacks, all to the standard path with the world loading normally:
  - WebGL 2, forced or automatic: the request is reported and ignored.
  - The browser rejects the colour space, keeps another one, or the canvas is not `rgba16float`: the original configuration is restored, and the renderer is recreated without the float canvas.
  - A device lost while linear: the canvas restarts on `default` for the session, and the diagnostics say why.

## Checks

- `tests/colorOutput.test.ts`:
  - the canvas logic against a fake context: it keeps the renderer's configuration, restores it on rejection, falls back when the browser keeps `srgb` or the format is 8-bit, and never reconfigures for `default`;
  - both output colour spaces are linear, and the P3 conversion keeps white and maps linear-sRGB red to (0.8225, 0.0332, 0.0171).
- `apps/web-three/scripts/color-smoke.py`, opt-in, against a built app. It covers `default`, `linear-srgb`, `linear-p3`, forced WebGL 2, no WebGPU, a rejected configuration and a simulated device loss. Each must load the whole world with the expected diagnostics and no page errors. Then it captures day, dusk and night (`?time=0.35`, `0.03`, `0.75`) per mode.

Run on 2026-12-07 in headless Chromium 159 on the development machine's RTX 3060 Ti (Vulkan): all seven cases pass. Screenshots are composited for an sRGB display. Against `default`, the linear modes keep the mean luma within 1.6 of 255 at every time of day. 0.7–4.5 % of pixels differ by more than 8/255, all at moving trees and the settling player between captures. Double-encoding would shift the whole frame by tens of levels.

## Cost

`?benchmark=1&diagnostics=1`, uncapped frame rate (`--disable-gpu-vsync --disable-frame-rate-limit`), 1280 × 720, two interleaved rounds of 35 s per mode on the same GPU:

| Mode | Frame time, median per round |
| --- | ---: |
| `default` | 1.5, 1.1 ms |
| `linear-srgb` | 1.1, 1.3 ms |
| `linear-p3` | 1.4, 1.4 ms |

No measurable difference at this load; the 90th percentiles (2.3–8.7 ms) are noise from the shared machine. The canvas texture doubles: 3.5 → 7.0 MiB at 1280 × 720. The renderer's internal output buffers are half-float in every mode.

## Decision: stays opt-in

The default stays the standard path, because none of the conditions for enabling it by default hold yet:

- **Three.js public API:** none for the canvas colour space; the app reconfigures the canvas through the WebGPU API.
- **Cross-browser:** only Chromium 155+ has the linear colour spaces; Firefox and Safari were not tested.
- **Visual improvement:** none on an sRGB display (above). The frames are the same because every material and light colour is authored in sRGB and tone-mapped into it. P3 output could show wider colours only for content authored outside sRGB. Judging the perceptual benefit needs a wide-gamut or HDR monitor, which was not available.
- **Performance:** frame time unchanged at this load, with double the canvas memory.

Revisit when Three.js exposes the canvas colour space, and with a wide-gamut display and wide-gamut sky, water or sun colours to compare.
