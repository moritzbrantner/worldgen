"""River route in Chromium (#123): the native viewer's `--route --river` flight on both browser
lanes, render-engine on WebGPU and three-lighting on WebGL 2, with frame times, renderer work,
chunk upload costs, timed stills and captures.

Against a built app (`bun run build`, then `bunx vite preview --port 4173`), on a machine with a
GPU:

    uv run --with playwright apps/web-three/scripts/river-route.py \
        --url http://localhost:4173/ --out artifacts/river-route

Per lane, one Chromium at 1920 × 1080 (device pixel ratio 1) with the frame rate uncapped
(`--disable-gpu-vsync --disable-frame-rate-limit`), so frame intervals show the cost, not the
display. The page (`?route=river&routeHold=1`) waits for the start's chunks, flies the 1800 route
frames one per animation frame, then settles at each still (`low`, `downstream`, `rise`,
`overview`) and at the scene acceptance views (`water`, `grass`, `rock`, `house`, `landscape`, #129), times 120 frames of it (`RenderLane.measure`: GPU timestamps on WebGPU, read-back
synced wall time on WebGL 2) and holds it for this script's capture.

`--no-forest` draws no trees or shrubs instead of the Greyhaven kits (#194; #155, `?forest=off`):
the before-and-after-without-a-layer comparisons use it.

`--aa msaa` keeps render-engine's 4× MSAA on WebGPU instead of its temporal anti-aliasing (#172,
`?aa=`, the native viewer's `--aa`).

`--view X,Z,YAW,PITCH[,HEIGHT]` flies a review view of one spot after the acceptance views, the
still `view` (#168, `?view=`, the native viewer's `--view`): metres, and degrees with the yaw
from +x towards +z, at eye height or HEIGHT m up. The owner's forest floor is
`--view=-100,-80,180,-14`.

`--grass-source kit` draws the meadow kit's grass patches instead of the grass field (#156). On
WebGL 2 each still waits until the field's blades are placed, and `frames.csv` records its squares
in view and those still being placed per flight frame (`grassSquares`, `grassPending`).

Writes per lane `<lane>/report.json`, `<lane>/frames.csv` and `<lane>/<still>.png`, and a
`summary.json` of both. Whole-GPU memory comes from `nvidia-smi` where present: the peak while the
lane runs minus the reading before Chromium started. Evidence, not a CI gate.
"""

import argparse
import csv
import json
import shutil
import subprocess
import threading
import time
from pathlib import Path

from playwright.sync_api import sync_playwright

GPU_ARGS = [
    "--enable-unsafe-webgpu",
    "--enable-features=Vulkan,WebGPU",
    "--use-vulkan=native",
    "--use-angle=vulkan",
    "--ignore-gpu-blocklist",
    "--enable-gpu",
    "--disable-gpu-vsync",
    "--disable-frame-rate-limit",
]
LANES = ["webgpu", "webgl2"]

# Every animation frame from navigation until the flight begins (#157): the startup's longest
# frame, where pipelines compiled on a frame stall it.
STARTUP_FRAMES = """
(() => {
  const startup = { longestMs: 0, frames: 0 };
  window.__worldgenStartup = startup;
  let last = null;
  const tick = (now) => {
    const route = window.__worldgenRoute;
    if (route && !["loading", "settling"].includes(route.phase)) return;
    if (last !== null) startup.longestMs = Math.max(startup.longestMs, now - last);
    startup.frames += 1;
    last = now;
    requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
})();
"""


def gpu_memory_mib():
    if not shutil.which("nvidia-smi"):
        return None
    try:
        out = subprocess.run(
            ["nvidia-smi", "--query-gpu=memory.used", "--format=csv,noheader,nounits"],
            capture_output=True,
            text=True,
            check=True,
        ).stdout
        return int(out.splitlines()[0].strip())
    except (subprocess.CalledProcessError, ValueError, IndexError):
        return None


class MemoryPeak:
    """Samples whole-GPU memory every 250 ms while a lane runs."""

    def __init__(self):
        self.peak = None
        self._stop = threading.Event()
        self._thread = threading.Thread(target=self._run, daemon=True)

    def _run(self):
        while not self._stop.is_set():
            used = gpu_memory_mib()
            if used is not None:
                self.peak = used if self.peak is None else max(self.peak, used)
            self._stop.wait(0.25)

    def __enter__(self):
        self._thread.start()
        return self

    def __exit__(self, *_):
        self._stop.set()
        self._thread.join()


def run_lane(
    playwright,
    url,
    lane,
    out,
    grass=None,
    light=None,
    far=True,
    grass_source=None,
    forest=True,
    view=None,
    aa=None,
    textured_ground=True,
    profile=None,
):
    out.mkdir(parents=True, exist_ok=True)
    baseline = gpu_memory_mib()
    page_size = {"viewport": {"width": 1920, "height": 1080}, "device_scale_factor": 1}
    if profile:
        # A returning visitor: the profile keeps Chromium's caches (its compiled GPU
        # pipelines among them) from the runs before.
        context = playwright.chromium.launch_persistent_context(
            str(profile / lane), args=GPU_ARGS, **page_size
        )
        browser = None
        page = context.new_page()
    else:
        browser = playwright.chromium.launch(args=GPU_ARGS)
        context = None
        page = browser.new_page(**page_size)
    page.add_init_script(STARTUP_FRAMES)
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    # The default world, seed `green hills`, as natively.
    query = f"route=river&routeHold=1&renderer={lane}"
    if grass:
        query += f"&grass={grass}"
    if grass_source:
        query += f"&grassSource={grass_source}"
    if light:
        query += f"&light={light}"
    if not far:
        query += "&far=off"
    if not forest:
        query += "&forest=off"
    if aa:
        query += f"&aa={aa}"
    if view:
        query += f"&view={view}"
    if not textured_ground:
        query += "&ground=plain"
    with MemoryPeak() as memory:
        navigated = time.monotonic()
        startup_ms = None
        startup_frames = None
        # A `--url` with a query of its own keeps it (`?mirrorCell=inf`).
        page.goto(f"{url}{'&' if '?' in url else '?'}{query}")
        captured = set()
        deadline = time.time() + 600
        status = None
        while time.time() < deadline:
            status = page.evaluate(
                "() => { const s = window.__worldgenRoute; return s && "
                "{ phase: s.phase, frame: s.frame, still: s.still, error: s.error }; }"
            )
            if startup_ms is None and status and status["phase"] not in ("loading", "settling"):
                # Navigation to the first route frame: page, wasm, lane and the start's chunks.
                startup_ms = (time.monotonic() - navigated) * 1000
                startup_frames = page.evaluate("() => window.__worldgenStartup")
            if status and status["phase"] == "error":
                raise RuntimeError(f"{lane}: {status['error']}")
            if status and status["phase"] == "done":
                break
            if status and status["still"] and status["still"] not in captured:
                page.screenshot(path=str(out / f"{status['still']}.png"))
                captured.add(status["still"])
                page.evaluate("() => window.__worldgenRoute.resume()")
            page.wait_for_timeout(100)
        else:
            raise RuntimeError(f"{lane}: route not done: {status}")
        report = page.evaluate("() => window.__worldgenRoute.report")
    if browser:
        browser_version = browser.version
        browser.close()
    else:
        browser_version = page.evaluate("() => navigator.userAgent")
        context.close()
    samples = report.pop("samples")
    with (out / "frames.csv").open("w", newline="") as file:
        writer = csv.DictWriter(file, fieldnames=list(samples[0].keys()))
        writer.writeheader()
        writer.writerows(samples)
    report["gpuMemoryMiB"] = (
        {"before": baseline, "peak": memory.peak, "delta": memory.peak - baseline}
        if baseline is not None and memory.peak is not None
        else None
    )
    report["pageErrors"] = errors
    report["startupMs"] = startup_ms
    report["startupFrames"] = startup_frames
    report["browserVersion"] = browser_version
    (out / "report.json").write_text(json.dumps(report, indent=2))
    return report


def summary(report):
    def q(name):
        value = report.get(name) or {}
        return {k: round(value.get(k, 0), 3) for k in ("p50", "p95", "max")}

    return {
        "backend": report["backend"],
        "viewport": report["viewport"],
        "frames": report["frames"],
        "intervalMs": q("intervalMs"),
        "cpuMs": q("cpuMs"),
        "draws": q("draws"),
        "triangles": q("triangles"),
        "shadowTriangles": q("shadowTriangles") if report.get("shadowTriangles") else None,
        "startupMs": report["startupMs"],
        "startupFrames": report["startupFrames"],
        "framesMissingChunks": report["framesMissingChunks"],
        "longFrames": report["longFrames"],
        "uploads": report["uploads"],
        "stills": [
            {
                "name": still["name"],
                **(still.get("measure") or {}),
                "meadow": still.get("meadow"),
                "forest": still.get("forest"),
            }
            for still in report["stills"]
        ],
        "gpuMemoryMiB": report["gpuMemoryMiB"],
        "farTerrain": report.get("farTerrain"),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--url", default="http://localhost:4173/")
    parser.add_argument("--out", type=Path, default=Path("artifacts/river-route"))
    parser.add_argument("--lanes", nargs="+", choices=LANES, default=LANES)
    parser.add_argument(
        "--grass",
        choices=["off", "low", "medium", "high"],
        help="pins the meadow (#125) with ?grass=; the page's default otherwise",
    )
    parser.add_argument(
        "--grass-source",
        choices=["field", "kit"],
        help="what draws the grass (#156) with ?grassSource=: render-engine's grass field "
        "(the page's default) or the meadow kit's patches",
    )
    parser.add_argument(
        "--light",
        choices=["daylight", "golden-hour", "overcast"],
        help="pins the outdoor light preset (#128) with ?light=; the page's default otherwise",
    )
    parser.add_argument(
        "--no-far",
        action="store_true",
        help="draws the streamed ring alone, without the far terrain (#150), with ?far=off",
    )
    parser.add_argument(
        "--no-forest",
        action="store_true",
        help="draws no trees or shrubs, not the Greyhaven kits (#155, #194), with ?forest=off",
    )
    parser.add_argument(
        "--view",
        metavar="X,Z,YAW,PITCH[,HEIGHT]",
        help="flies a review view of one spot last, the still `view` (#168), with ?view=",
    )
    parser.add_argument(
        "--aa",
        choices=["taa", "msaa"],
        help="how WebGPU smooths edges (#172) with ?aa=: render-engine's temporal anti-aliasing "
        "(the page's default) or 4x MSAA; WebGL 2 keeps three-lighting's 4x MSAA",
    )
    parser.add_argument(
        "--plain-ground",
        action="store_true",
        help="keeps the ground in its vertex colours, without the terrain kit's layers (#127), "
        "with ?ground=plain",
    )
    parser.add_argument(
        "--profile",
        type=Path,
        metavar="DIR",
        help="runs each lane in a browser profile kept in DIR/<lane> between runs, as a "
        "returning visitor's: a second run starts from the first one's cached pipelines. "
        "Without it every run starts from an empty profile (a first visit)",
    )
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    results = {}
    with sync_playwright() as playwright:
        for lane in args.lanes:
            report = run_lane(
                playwright,
                args.url,
                lane,
                args.out / lane,
                args.grass,
                args.light,
                not args.no_far,
                args.grass_source,
                not args.no_forest,
                args.view,
                args.aa,
                not args.plain_ground,
                args.profile,
            )
            results[lane] = summary(report)
            print(json.dumps(results[lane], indent=2))
    (args.out / "summary.json").write_text(json.dumps(results, indent=2))


if __name__ == "__main__":
    main()
