"""Grass Lab evidence run (#78): costs, stability and captures of the meadow.

Against a built app (`bun run build`, then `bunx vite preview --port 4173`):

    uv run --with playwright apps/web-three/scripts/grass-lab.py \
        --url http://localhost:4173/ --out artifacts/grass-lab

- **Cost:** the square benchmark route (`?benchmark=1`, walking at sprint
  speed across chunk edges and turning at the corners) per meadow preset and
  with the meadow off, on WebGPU and WebGL 2, frame rate uncapped. The
  isolated meadow cost is a preset's frame time minus the meadow-off one.
- **Stability:** standing at the spawn, the drawn blades must not change
  when the camera turns (the fields follow the player, not the camera) or
  when the page reloads (placement is deterministic).
- **Captures:** near, mid, far and horizon views on both backends and in the
  diagnostic view, and a route video.

Needs a GPU for meaningful numbers. Evidence, not a CI gate.
"""

import argparse
import json
import re
import shutil
import statistics
import subprocess
from pathlib import Path

from playwright.sync_api import sync_playwright

ARGS = [
    "--enable-unsafe-webgpu",
    "--enable-features=Vulkan",
    "--use-angle=vulkan",
    "--ignore-gpu-blocklist",
    "--disable-gpu-vsync",
    "--disable-frame-rate-limit",
]
VIEWS = {"near": "0,-35", "mid": "0,-12", "far": "0,-5", "horizon": "0,-1"}
GRASS = re.compile(r"grass: (?P<path>[^,]+), chunks (?P<chunks>\d+), blades (?P<drawn>\d+)/(?P<built>\d+) drawn, build (?P<last>[\d.]+) ms \(max (?P<max>[\d.]+)\)")


def hud(page):
    return page.inner_text("pre") if page.query_selector("pre") else ""


def settle(page, seconds=30):
    """Waits until every desired chunk is visible and the queue is empty."""
    for _ in range(seconds * 2):
        page.wait_for_timeout(500)
        match = re.search(r"visible/desired/cache/queue: (\d+)/(\d+)/\d+/(\d+)", hud(page))
        if match and match.group(1) == match.group(2) != "0" and match.group(3) == "0":
            return
    raise RuntimeError("world did not settle")


def route_run(browser, url, query, seconds):
    page = browser.new_page(viewport={"width": 1280, "height": 720})
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(f"{url}?benchmark=1&diagnostics=1&look=0,-6&{query}")
    settle(page)
    frames, grass, queues = [], [], []
    for second in range(seconds):
        page.wait_for_timeout(1000)
        text = hud(page)
        frame = re.search(r"frame: ([\d.]+) ms", text)
        if frame and second >= 5:
            frames.append(float(frame.group(1)))
        queue = re.search(r"visible/desired/cache/queue: \d+/\d+/(\d+)/(\d+)", text)
        if queue:
            queues.append((int(queue.group(1)), int(queue.group(2))))
        match = GRASS.search(text)
        if match:
            grass.append({key: match.group(key) for key in ("path", "chunks", "drawn", "built", "last", "max")})
    page.close()
    frames.sort()
    return {
        "frameMedian": statistics.median(frames),
        "frameP95": frames[int(len(frames) * 0.95) - 1],
        "maxCache": max(cache for cache, _ in queues),
        "maxQueue": max(queue for _, queue in queues),
        "grassChunksMax": max((int(each["chunks"]) for each in grass), default=0),
        "drawnMedian": statistics.median([int(each["drawn"]) for each in grass]) if grass else 0,
        "builtMax": max((int(each["built"]) for each in grass), default=0),
        "buildMaxMs": max((float(each["max"]) for each in grass), default=0.0),
        "path": grass[-1]["path"] if grass else "off",
        "errors": errors,
    }


def hide_overlays(page):
    """Leaves only the world canvas visible for captures."""
    page.evaluate(
        "() => document.querySelectorAll('main > :not([data-world-canvas])').forEach((e) => (e.style.visibility = 'hidden'))"
    )


def drawn_at_spawn(browser, url, look, query=""):
    page = browser.new_page(viewport={"width": 1280, "height": 720})
    page.goto(f"{url}?diagnostics=1&look={look}&{query}")
    settle(page)
    page.wait_for_timeout(3000)
    match = GRASS.search(hud(page))
    page.close()
    return match.group("drawn") + "/" + match.group("built") if match else "none"


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--url", default="http://localhost:4173/")
    parser.add_argument("--out", default="artifacts/grass-lab")
    parser.add_argument("--seconds", type=int, default=40)
    parser.add_argument("--rounds", type=int, default=2)
    args = parser.parse_args()
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    report = {"route": {}, "orbit": {}, "reload": [], "captures": []}

    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(args=ARGS)
        info = browser.new_page()
        info.goto(args.url)
        report["adapter"] = info.evaluate(
            "async () => { const a = await navigator.gpu?.requestAdapter(); return a ? `${a.info.vendor} ${a.info.architecture}` : 'none'; }"
        )
        info.close()

        cases = [
            ("webgpu off", "grass=off"),
            ("webgpu performance", "grass=performance"),
            ("webgpu baseline", "grass=baseline"),
            ("webgpu quality", "grass=quality"),
            ("webgl2 off", "grass=off&renderer=webgl"),
            ("webgl2 baseline", "grass=baseline&renderer=webgl"),
        ]
        for round_index in range(args.rounds):
            for name, query in cases:
                result = route_run(browser, args.url, query, args.seconds)
                report["route"].setdefault(name, []).append(result)
                print(
                    f"round {round_index} {name}: frame p50 {result['frameMedian']:.2f} p95 {result['frameP95']:.2f} ms, "
                    f"blades drawn p50 {result['drawnMedian']} of up to {result['builtMax']}, chunks {result['grassChunksMax']}, "
                    f"build max {result['buildMaxMs']:.1f} ms, cache {result['maxCache']}, queue {result['maxQueue']}, errors {len(result['errors'])}",
                    flush=True,
                )

        for yaw in (0, 90, 180, 270):
            report["orbit"][yaw] = drawn_at_spawn(browser, args.url, f"{yaw},-10")
        report["reload"] = [drawn_at_spawn(browser, args.url, "0,-10") for _ in range(2)]
        print("orbit (drawn/built by camera yaw):", report["orbit"], "reload:", report["reload"], flush=True)

        for backend, query in (("webgpu", "grass=baseline"), ("webgl2", "grass=baseline&renderer=webgl"), ("diagnostic", "grass=diagnostic")):
            for view, look in VIEWS.items():
                page = browser.new_page(viewport={"width": 1280, "height": 720})
                page.goto(f"{args.url}?diagnostics=1&look={look}&{query}")
                settle(page)
                page.wait_for_timeout(2500)
                hide_overlays(page)
                path = out / f"{backend}-{view}.png"
                page.locator("[data-world-canvas]").screenshot(path=str(path))
                report["captures"].append(str(path))
                page.close()

        frames = out / "route-frames"
        shutil.rmtree(frames, ignore_errors=True)
        frames.mkdir()
        page = browser.new_page(viewport={"width": 960, "height": 540})
        page.goto(f"{args.url}?benchmark=1&diagnostics=1&look=0,-8&grass=baseline")
        settle(page)
        hide_overlays(page)
        for index in range(240):
            page.wait_for_timeout(100)
            page.locator("[data-world-canvas]").screenshot(path=str(frames / f"{index:04d}.png"))
        page.close()
        browser.close()

    if shutil.which("ffmpeg"):
        subprocess.run(
            ["ffmpeg", "-y", "-loglevel", "error", "-framerate", "10", "-i", str(frames / "%04d.png"),
             "-pix_fmt", "yuv420p", str(out / "route.mp4")],
            check=True,
        )
    (out / "report.json").write_text(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
