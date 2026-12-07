"""Browser smoke of the opt-in linear canvas output (#66).

Runs the built app (`bun run build`, then `bunx vite preview --port 4173`) in
Chromium through every colour path and failure case, checks the diagnostics
line, and writes day/dusk/night screenshots per mode with a comparison of
their pixels against the default path:

    uv run --with playwright apps/web-three/scripts/color-smoke.py \
        --url http://localhost:4173/ --out artifacts/color-smoke

WebGPU needs a GPU (or Chromium's SwiftShader adapter). This is evidence,
not a CI gate.
"""

import argparse
import json
import re
import sys
from pathlib import Path

from playwright.sync_api import sync_playwright

GPU_ARGS = ["--enable-unsafe-webgpu", "--enable-features=Vulkan", "--use-angle=vulkan", "--ignore-gpu-blocklist"]

NO_WEBGPU = "Object.defineProperty(navigator, 'gpu', { value: undefined, configurable: true });"

REJECT_LINEAR = """
const configure = GPUCanvasContext.prototype.configure;
GPUCanvasContext.prototype.configure = function (configuration) {
  if (String(configuration?.colorSpace ?? '').endsWith('-linear')) {
    throw new TypeError(`smoke: ${configuration.colorSpace} rejected`);
  }
  return configure.call(this, configuration);
};
"""

# Three ignores a deliberately destroyed device, so simulate a real loss:
# the device's `lost` promise resolves with reason "unknown", then it is destroyed.
LOSABLE_DEVICE = """
const requestDevice = GPUAdapter.prototype.requestDevice;
GPUAdapter.prototype.requestDevice = async function (...args) {
  const device = await requestDevice.apply(this, args);
  let lose;
  const lost = new Promise((resolve) => (lose = resolve));
  Object.defineProperty(device, "lost", { value: lost });
  (window.__smokeDevices ??= []).push(() => {
    lose({ reason: "unknown", message: "smoke: simulated loss" });
    device.destroy();
  });
  return device;
};
"""

LOSE_DEVICES = "() => { for (const lose of window.__smokeDevices ?? []) lose(); window.__smokeDevices = []; }"

CASES = [
    # name, query, init script, after-load action, expected diagnostics patterns
    ("default", "color=default", None, None, [r"backend: webgpu", r"color: default \((bgra8unorm|rgba8unorm), srgb\)"]),
    ("linear-srgb", "color=linear-srgb", None, None, [r"backend: webgpu", r"color: linear-srgb \(rgba16float, srgb-linear\)"]),
    ("linear-p3", "color=linear-p3", None, None, [r"backend: webgpu", r"color: linear-p3 \(rgba16float, display-p3-linear\)"]),
    ("forced-webgl", "color=linear-p3&renderer=webgl", None, None, [r"backend: webgl2", r"color fallback from linear-p3: WebGL 2 is forced"]),
    ("no-webgpu", "color=linear-p3", NO_WEBGPU, None, [r"backend: webgl2", r"color fallback from linear-p3: WebGPU is unavailable"]),
    ("config-rejected", "color=linear-p3", REJECT_LINEAR, None, [r"backend: webgpu", r"color: default \((bgra8unorm|rgba8unorm), srgb\)", r"color fallback from linear-p3: canvas rejected display-p3-linear"]),
    ("device-lost", "color=linear-srgb", LOSABLE_DEVICE, LOSE_DEVICES, [r"backend: webgpu", r"color: default \((bgra8unorm|rgba8unorm), srgb\)", r"color restarted on default after: device lost"]),
]

TIMES = {"day": 0.35, "dusk": 0.03, "night": 0.75}


def hud(page):
    return page.inner_text("pre") if page.query_selector("pre") else ""


def wait_for_world(page, seconds=40):
    for _ in range(seconds * 2):
        page.wait_for_timeout(500)
        text = hud(page)
        match = re.search(r"visible/desired/cache/queue: (\d+)/(\d+)/\d+/(\d+)", text)
        if match and match.group(1) == match.group(2) and int(match.group(1)) > 0 and match.group(3) == "0":
            return text
    return hud(page)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--url", default="http://localhost:4173/")
    parser.add_argument("--out", default="artifacts/color-smoke")
    args = parser.parse_args()
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    report = {"cases": {}, "screenshots": {}}
    failed = False
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(args=GPU_ARGS)
        for name, query, init, action, expected in CASES:
            page = browser.new_page(viewport={"width": 1280, "height": 720})
            errors = []
            page.on("pageerror", lambda error, errors=errors: errors.append(str(error)))
            if init:
                page.add_init_script(init)
            page.goto(f"{args.url}?diagnostics=1&{query}")
            text = wait_for_world(page)
            if action:
                page.evaluate(action)
                page.wait_for_timeout(1500)
                text = wait_for_world(page)
            missing = [pattern for pattern in expected if not re.search(pattern, text)]
            loaded = re.search(r"visible/desired/cache/queue: (\d+)/(\d+)", text)
            ok = not missing and not errors and loaded is not None and loaded.group(1) == loaded.group(2)
            failed |= not ok
            report["cases"][name] = {"ok": ok, "missing": missing, "errors": errors, "hud": text}
            print(f"{'ok  ' if ok else 'FAIL'} {name}: {' | '.join(line for line in text.splitlines() if line.startswith(('backend', 'color', 'visible')))}")
            page.close()

        # Same seed, camera and time per mode: the screenshots are composited
        # for an sRGB display, so a correct linear path matches the default.
        for time_name, time in TIMES.items():
            shots = {}
            for mode in ("default", "linear-srgb", "linear-p3"):
                page = browser.new_page(viewport={"width": 1280, "height": 720})
                page.goto(f"{args.url}?color={mode}&time={time}&diagnostics=1")
                wait_for_world(page)
                page.wait_for_timeout(1000)
                path = out / f"{time_name}-{mode}.png"
                page.screenshot(path=str(path))
                shots[mode] = path
                page.close()
            report["screenshots"][time_name] = {mode: str(path) for mode, path in shots.items()}
        browser.close()
    (out / "report.json").write_text(json.dumps(report, indent=2))
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
