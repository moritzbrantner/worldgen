"""Measure the existing ?benchmark= player routes in a fresh Chromium context."""
import argparse
import csv
import importlib
import json
from pathlib import Path

from playwright.sync_api import sync_playwright

river = importlib.import_module("river-route")

# Read work counters once per callback. Sample the slower diagnostics HUD only
# four times a second, without a layout read or a Python round trip per frame.
SAMPLE = r"""
duration => new Promise(resolve => {
  const frames = [], diagnostics = [];
  let previous, start, next = 0;
  function tick(now) {
    if (previous !== undefined) {
      const {cpuMs, draws, triangles} = window.__worldgenLane.lane.frameWork();
      const [x, y, z] = window.__worldgenPlayer.position;
      frames.push({frame: frames.length, intervalMs: now - previous, cpuMs, draws, triangles, x, z});
    }
    start ??= now;
    previous = now;
    if (now >= next) {
      const hud = document.querySelector("pre")?.textContent ?? "";
      const counts = hud.match(/visible\/desired\/cache\/queue: (\d+)\/(\d+)\/(\d+)\/(\d+)/);
      const bodies = hud.match(/terrain colliders: (\d+)/);
      if (counts && bodies) diagnostics.push([...counts.slice(1), bodies[1]].map(Number));
      next = now + 250;
    }
    if (now - start < duration) requestAnimationFrame(tick);
    else resolve({frames, diagnostics, lane: window.__worldgenLane.lane.report(),
                  viewport: [innerWidth, innerHeight], pixelRatio: devicePixelRatio});
  }
  requestAnimationFrame(tick);
})
"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--url", required=True)
    parser.add_argument("--lane", choices=river.LANES, required=True)
    parser.add_argument("--route", choices=["orbit", "reverse", "walk", "square"], required=True)
    parser.add_argument("--seconds", type=int, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    errors = []
    with sync_playwright() as pw:
        browser = pw.chromium.launch(args=river.GPU_ARGS)
        page = browser.new_page(viewport={"width": 1920, "height": 1080}, device_scale_factor=1)
        page.on("pageerror", lambda e: errors.append(str(e)))
        page.goto(f"{args.url}?benchmark={args.route}&diagnostics=1&renderer={args.lane}"
                  "&grass=medium&grassSource=field")
        page.wait_for_function("""route => window.__worldgenPlayer?.holding === false
            && document.body.textContent.includes('seed green hills')
            && document.body.textContent.includes('benchmark: ' + route + ' route')""",
                               arg=args.route, timeout=60000)
        page.wait_for_timeout(4000)
        data = page.evaluate(SAMPLE, args.seconds * 1000)
        data.update(route=args.route, pageErrors=errors, browserVersion=browser.version)
        browser.close()
    frames = data.pop("frames")
    with (args.out / "frames.csv").open("w", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=frames[0].keys())
        writer.writeheader()
        writer.writerows(frames)
    (args.out / "report.json").write_text(json.dumps(data, indent=2))


if __name__ == "__main__":
    main()
