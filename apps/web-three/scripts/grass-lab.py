"""Grass Lab evidence run (#78): costs, stability and captures of the meadow.

Against a built app (`bun run build`, then `bunx vite preview --port 4173`):

    uv run --with playwright apps/web-three/scripts/grass-lab.py \
        --url http://localhost:4173/ --out artifacts/grass-lab

- **Cost:** the square benchmark route (`?benchmark=1`, walking at sprint
  speed across chunk edges and turning at the corners) per meadow preset and
  with the meadow off, on WebGPU and WebGL 2, frame rate uncapped. The
  isolated meadow cost is a preset's frame time minus the meadow-off one.
  Main-thread long tasks (> 50 ms) and `requestAnimationFrame` intervals
  after the world settles show what chunk arrival costs the main thread.
  `--compare URL` runs another build interleaved with `--url` (before and
  after a change); `--route-only` stops after the route.
- **Routes:** walking (`benchmark=walk`), a sudden reversal (`reverse`) and
  turning on the spot (`orbit`, where the drawn blades must stay put),
  each with the meadow off and at baseline. GPU time comes from timestamp
  queries (`?gputime=1`) where the backend has them; `--viewport 2560x1440`
  loads the GPU harder to isolate the meadow's share.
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
    # Unquantised GPU timestamps for `?gputime=1`.
    "--enable-webgpu-developer-features",
]
VIEWS = {"near": "0,-35", "mid": "0,-12", "far": "0,-5", "horizon": "0,-1"}
GRASS = re.compile(r"grass: (?P<path>[^,]+), chunks (?P<chunks>\d+), blades (?P<drawn>\d+)/(?P<built>\d+) drawn, build (?P<last>[\d.]+) ms \(max (?P<max>[\d.]+)\)(?: off-thread, mesh [\d.]+ ms \(max (?P<mesh>[\d.]+)\))?")
# Main-thread long tasks and requestAnimationFrame intervals, from page start.
MAIN_THREAD = """
window.__longTasks = [];
new PerformanceObserver((list) => {
  for (const entry of list.getEntries()) window.__longTasks.push([entry.startTime, entry.duration]);
}).observe({ type: "longtask", buffered: true });
window.__frames = [];
let last = 0;
const tick = (now) => {
  if (last) window.__frames.push([now, now - last]);
  last = now;
  requestAnimationFrame(tick);
};
requestAnimationFrame(tick);
"""
COLLECT = """(since) => ({
  longTasks: window.__longTasks.filter(([start]) => start >= since).map(([, duration]) => duration),
  frames: window.__frames.filter(([start]) => start >= since).map(([, interval]) => interval),
})"""


def main_thread(page, since, seconds):
    """Long tasks (> 50 ms) and frame intervals since `since`, per minute where counted."""
    data = page.evaluate(COLLECT, since)
    tasks, frames = data["longTasks"], sorted(data["frames"])
    per_minute = 60 / seconds
    return {
        "longTasksPerMin": len(tasks) * per_minute,
        "longTaskMsPerMin": sum(tasks) * per_minute,
        "longTaskMax": max(tasks, default=0.0),
        "frameP99": frames[int(len(frames) * 0.99) - 1] if frames else 0.0,
        "frameMax": frames[-1] if frames else 0.0,
        "framesOver33PerMin": sum(1 for each in frames if each > 33.3) * per_minute,
    }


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


def route_run(browser, url, query, seconds, viewport=(1280, 720)):
    """One route: `query` may pick it (`benchmark=walk`), the square sprint route otherwise."""
    page = browser.new_page(viewport={"width": viewport[0], "height": viewport[1]})
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.add_init_script(MAIN_THREAD)
    route = "" if "benchmark=" in query else "benchmark=square&"
    page.goto(f"{url}?{route}diagnostics=1&gputime=1&look=0,-6&{query}")
    settle(page)
    since = page.evaluate("() => performance.now()")
    frames, gpus, grass, queues = [], [], [], []
    for second in range(seconds):
        page.wait_for_timeout(1000)
        text = hud(page)
        frame = re.search(r"frame: ([\d.]+) ms", text)
        if frame and second >= 5:
            frames.append(float(frame.group(1)))
        gpu = re.search(r"gpu: ([\d.]+) ms", text)
        if gpu and second >= 5:
            gpus.append(float(gpu.group(1)))
        queue = re.search(r"visible/desired/cache/queue: \d+/\d+/(\d+)/(\d+)", text)
        if queue:
            queues.append((int(queue.group(1)), int(queue.group(2))))
        match = GRASS.search(text)
        if match:
            grass.append({key: match.group(key) for key in ("path", "chunks", "drawn", "built", "last", "max", "mesh")})
    main = main_thread(page, since, seconds)
    page.close()
    frames.sort()
    return {
        "frameMedian": statistics.median(frames),
        "frameP95": frames[int(len(frames) * 0.95) - 1],
        "maxCache": max(cache for cache, _ in queues),
        "maxQueue": max(queue for _, queue in queues),
        "grassChunksMax": max((int(each["chunks"]) for each in grass), default=0),
        "gpuMedian": statistics.median(gpus) if gpus else None,
        "drawnMedian": statistics.median([int(each["drawn"]) for each in grass]) if grass else 0,
        # On the orbit route these stay within a few tufts: the fields follow the player, not the camera.
        "drawnMin": min((int(each["drawn"]) for each in grass), default=0),
        "drawnMax": max((int(each["drawn"]) for each in grass), default=0),
        "builtMax": max((int(each["built"]) for each in grass), default=0),
        "buildMaxMs": max((float(each["max"]) for each in grass), default=0.0),
        "meshMaxMs": max((float(each["mesh"]) for each in grass if each["mesh"]), default=0.0),
        "path": grass[-1]["path"] if grass else "off",
        "errors": errors,
        **main,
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
    parser.add_argument("--compare", action="append", default=[], help="another build's URL, run interleaved with --url")
    parser.add_argument("--cases", nargs="*", help="route cases to run, e.g. 'webgpu baseline' (default: all)")
    parser.add_argument("--route-only", action="store_true", help="skip the stability checks and captures")
    parser.add_argument("--viewport", default="1280x720", help="route page size, e.g. 2560x1440 to load the GPU")
    args = parser.parse_args()
    viewport = tuple(int(each) for each in args.viewport.split("x"))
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
            # Walking, a sudden reversal and turning on the spot, each on its own.
            ("webgpu off walk", "grass=off&benchmark=walk"),
            ("webgpu baseline walk", "grass=baseline&benchmark=walk"),
            ("webgpu off reverse", "grass=off&benchmark=reverse"),
            ("webgpu baseline reverse", "grass=baseline&benchmark=reverse"),
            ("webgpu off orbit", "grass=off&benchmark=orbit"),
            ("webgpu baseline orbit", "grass=baseline&benchmark=orbit"),
        ]
        if args.cases:
            cases = [case for case in cases if case[0] in args.cases]
        # Every build under test runs each case once per round, interleaved.
        urls = [args.url, *args.compare]
        for round_index in range(args.rounds):
            for name, query in cases:
                for url in urls:
                    label = name if len(urls) == 1 else f"{name} @ {url}"
                    result = route_run(browser, url, query, args.seconds, viewport)
                    report["route"].setdefault(label, []).append(result)
                    gpu = "n/a" if result["gpuMedian"] is None else f"{result['gpuMedian']:.2f} ms"
                    print(
                        f"round {round_index} {label}: frame p50 {result['frameMedian']:.2f} p95 {result['frameP95']:.2f} ms, gpu p50 {gpu}, "
                        f"blades drawn p50 {result['drawnMedian']} ({result['drawnMin']}–{result['drawnMax']}) of up to {result['builtMax']}, chunks {result['grassChunksMax']}, "
                        f"build max {result['buildMaxMs']:.1f} ms, mesh max {result['meshMaxMs']:.1f} ms, cache {result['maxCache']}, queue {result['maxQueue']}, errors {len(result['errors'])}; "
                        f"main thread: {result['longTasksPerMin']:.1f} long tasks/min, {result['longTaskMsPerMin']:.0f} ms/min, "
                        f"longest {result['longTaskMax']:.0f} ms, rAF p99 {result['frameP99']:.1f} max {result['frameMax']:.1f} ms, "
                        f"{result['framesOver33PerMin']:.1f} frames > 33 ms/min",
                        flush=True,
                    )
        if args.route_only:
            (out / "report.json").write_text(json.dumps(report, indent=2))
            browser.close()
            return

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
