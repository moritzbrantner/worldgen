"""Map smoke (#195): the minimap and the `M` map show the explored terrain on both lanes.

Against a built app (`bun run build`, then `bunx vite preview --port 4173`), on a machine with a
GPU:

    uv run --with playwright apps/web-three/scripts/map-smoke.py \
        --url http://localhost:4173/ --out docs/acceptance/minimap

Per lane (`webgpu`, `webgl2`), in a fresh Chromium context on seed `green hills`:

- exploration: the camera flies the river route (`?route=river&routeHold=1`, #123) and its stills
  up to the scene acceptance view `--still` (default `house`); the maps follow the camera, so the
  explored chunks grow along the river and at the views, and their Rust tiles arrive
  (`window.__worldgenMap`). The route, not the walking player: on `green hills` the player cannot
  leave its spawn in headless Chromium (on `main` too);
- screenshots at that still: the minimap in the corner (`<lane>-minimap.jpg`), then `M` opens the
  large map (`<lane>-map.jpg`); `Esc` closes it;
- `M` does nothing while the seed input has the focus;
- a reload on the same seed keeps the explored chunks; a new seed starts dark.

Writes `report.json` with the counts and the worker's milliseconds per tile; exits non-zero when
a case fails. Evidence, not a CI gate (hosted runners have no GPU).
"""

import argparse
import json
import statistics
import sys
import time
from pathlib import Path

from playwright.sync_api import sync_playwright

WEBGPU_ARGS = [
    "--enable-unsafe-webgpu",
    "--enable-features=Vulkan,WebGPU",
    "--use-vulkan=native",
    "--use-angle=vulkan",
    "--ignore-gpu-blocklist",
    "--enable-gpu",
]


def lane(page):
    return page.evaluate(
        """() => {
            const started = window.__worldgenLane;
            return started ? started.lane.report() : null;
        }"""
    )


def map_state(page):
    return page.evaluate(
        """() => {
            const map = window.__worldgenMap;
            const pose = window.__worldgenMapPose;
            if (!map) return null;
            return {
                world: map.world,
                explored: map.explored.size,
                tiles: map.tileCount,
                tileMs: [...map.tileMs],
                pose: pose ? [pose.x, pose.z] : null,
            };
        }"""
    )


def wait_drawing(page, chunks=9, timeout=90.0):
    deadline = time.time() + timeout
    report = None
    while time.time() < deadline:
        report = lane(page)
        if report and report.get("shownChunks", 0) >= chunks and report.get("frames", 0) > 60:
            return report
        page.wait_for_timeout(250)
    raise AssertionError(f"not drawing after {timeout} s: {json.dumps(report)[:400]}")


def wait_tiles(page, timeout=120.0):
    """Waits until every explored chunk has its tile."""
    deadline = time.time() + timeout
    state = None
    while time.time() < deadline:
        state = map_state(page)
        if state and state["explored"] > 0 and state["tiles"] >= state["explored"]:
            return state
        page.wait_for_timeout(250)
    raise AssertionError(f"tiles missing after {timeout} s: {state}")


def fly_to(page, still, timeout=600.0):
    """Flies the river route, letting every still before `still` go, and holds at `still`."""
    deadline = time.time() + timeout
    status = None
    while time.time() < deadline:
        status = page.evaluate(
            "() => { const s = window.__worldgenRoute; return s && "
            "{ phase: s.phase, still: s.still, error: s.error }; }"
        )
        if status and status["phase"] == "error":
            raise AssertionError(f"route failed: {status['error']}")
        if status and status["phase"] == "done":
            raise AssertionError(f"the route has no still {still}")
        if status and status["still"]:
            if status["still"] == still:
                return
            page.evaluate("() => window.__worldgenRoute.resume()")
        page.wait_for_timeout(100)
    raise AssertionError(f"not at still {still} after {timeout} s: {status}")


def run_lane(browser, url, out, backend, still):
    context = browser.new_context(viewport={"width": 1280, "height": 720})
    page = context.new_page()
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    try:
        page.goto(f"{url}?renderer={backend}&route=river&routeHold=1")
        report = wait_drawing(page)
        assert report["backend"] == backend, f"drew on {report['backend']}, wanted {backend}"
        start = wait_tiles(page)
        assert start["world"] == "seed:green hills", start["world"]
        fly_to(page, still)
        explored = wait_tiles(page)
        assert explored["explored"] > start["explored"], f"exploring revealed nothing: {explored}"
        # Two map updates (5 Hz) after the last tile.
        page.wait_for_timeout(600)
        page.screenshot(path=str(out / f"{backend}-minimap.jpg"), quality=88)

        page.keyboard.press("KeyM")
        page.wait_for_selector("[data-world-map]", timeout=5000)
        page.wait_for_timeout(900)
        page.screenshot(path=str(out / f"{backend}-map.jpg"), quality=88)
        page.keyboard.press("Escape")
        page.wait_for_selector("[data-world-map]", state="detached", timeout=5000)

        page.focus("#seed")
        page.keyboard.press("KeyM")
        page.wait_for_timeout(400)
        assert page.query_selector("[data-world-map]") is None, "M opened the map from the seed input"
        page.evaluate("() => document.activeElement.blur()")

        # Explored chunks are saved every 2 s and when the map is disposed.
        page.wait_for_timeout(2500)
        page.goto(f"{url}?renderer={backend}")
        wait_drawing(page)
        reloaded = wait_tiles(page)
        assert reloaded["explored"] >= explored["explored"], (
            f"reload lost chunks: {explored['explored']} -> {reloaded['explored']}"
        )

        page.fill("#seed", "map smoke other")
        page.keyboard.press("Enter")
        page.wait_for_function(
            "() => window.__worldgenMap && window.__worldgenMap.world === 'seed:map smoke other'",
            timeout=60_000,
        )
        wait_drawing(page)
        other = wait_tiles(page)
        assert other["explored"] < explored["explored"], f"a new seed is not dark: {other}"

        tile_ms = explored["tileMs"] + reloaded["tileMs"]
        return {
            "backend": backend,
            "ok": True,
            "still": still,
            "exploredAtStart": start["explored"],
            "exploredAtStill": explored["explored"],
            "exploredAfterReload": reloaded["explored"],
            "exploredOnNewSeed": other["explored"],
            "tileMs": {
                "count": len(tile_ms),
                "median": statistics.median(tile_ms) if tile_ms else None,
                "p90": sorted(tile_ms)[int(len(tile_ms) * 0.9)] if tile_ms else None,
                "max": max(tile_ms) if tile_ms else None,
            },
            "pageErrors": errors,
        }
    except AssertionError as error:
        page.screenshot(path=str(out / f"{backend}-failed.jpg"), quality=80)
        return {"backend": backend, "ok": False, "error": str(error), "pageErrors": errors}
    finally:
        context.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--url", default="http://localhost:4173/")
    parser.add_argument("--out", type=Path, default=Path("artifacts/map-smoke"))
    parser.add_argument("--lanes", default="webgpu,webgl2")
    parser.add_argument("--still", default="house")
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    results = []
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(args=WEBGPU_ARGS)
        for backend in args.lanes.split(","):
            result = run_lane(browser, args.url, args.out, backend, args.still)
            print(f"{'ok  ' if result['ok'] else 'FAIL'} {backend}: {result.get('error', '')}")
            results.append(result)
        browser.close()
    (args.out / "report.json").write_text(json.dumps(results, indent=2))
    sys.exit(0 if all(result["ok"] for result in results) else 1)


if __name__ == "__main__":
    main()
