"""Grass trail (#254): the player walks backwards through the meadow and leaves a trail, on both lanes.

The player's Rapier capsule goes to the composition every frame (`src/player/body.ts`'s
`grassBodies`), which hands it to render-engine (`worldgen_scene::trample`): the blades it reaches
bend away, lie flat behind it and stand up again over their species' recovery. Walking backwards
keeps the trail in front of the camera.

Against a built app (`bun run build`, then `bunx vite preview --port 4173`), on a machine with a
GPU:

    heavy --gpu uv run --with playwright apps/web-three/scripts/grass-trail.py \
        --url http://localhost:4173/ --out artifacts/grass-trail

For each lane (`webgpu`, `webgl2`), in a fresh headless Chromium page: the player starts at the
review view `--view` (`?view=`, metres and degrees) on `green hills` and is let go once Rapier
has collision under it; after `--settle` seconds the still `before`; then `S` is held for
`--seconds` and the stills `t<seconds>` are kept that long after the player stopped (`--stills`).

Writes per lane `<lane>/<still>.png` and `report.json` with the player's positions; exits
non-zero when the player did not walk. Evidence, not a CI gate (hosted runners have no GPU).
"""

import argparse
import json
import math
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
LANES = ["webgpu", "webgl2"]


def player(page):
    return page.evaluate(
        """() => {
            const status = window.__worldgenPlayer;
            return status ? { position: [...status.position], holding: status.holding } : null;
        }"""
    )


def wait_player(page, timeout):
    deadline = time.time() + timeout
    state = None
    while time.time() < deadline:
        state = player(page)
        if state and not state["holding"]:
            return state
        page.wait_for_timeout(100)
    raise AssertionError(f"the player was not let go after {timeout} s: {state}")


def settled(page):
    """Waits for the lane's background work (WebGL 2's grass workers) for the current view."""
    page.evaluate("async () => { await window.__worldgenLane?.lane.settled(); }")


def run_lane(browser, args, lane):
    out = args.out / lane
    out.mkdir(parents=True, exist_ok=True)
    context = browser.new_context(viewport={"width": args.width, "height": args.height})
    page = context.new_page()
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    case = {"lane": lane, "view": args.view}
    try:
        page.goto(f"{args.url}?renderer={lane}&view={args.view}")
        case["spawn"] = wait_player(page, args.timeout)["position"]
        case["backend"] = page.evaluate(
            "() => window.__worldgenLane?.lane.report().backend ?? null"
        )
        assert case["backend"] == lane, f"drew on {case['backend']}, asked {lane}"
        page.wait_for_timeout(int(args.settle * 1000))
        settled(page)
        page.screenshot(path=str(out / "before.png"))
        before = player(page)["position"]
        page.keyboard.down("KeyS")
        page.wait_for_timeout(int(args.seconds * 1000))
        page.keyboard.up("KeyS")
        walked = player(page)["position"]
        case["walked"] = math.hypot(walked[0] - before[0], walked[2] - before[2])
        assert case["walked"] >= 2.0, f"the player walked {case['walked']:.2f} m"
        started = time.monotonic()
        for at in args.stills:
            wait = at - (time.monotonic() - started)
            if wait > 0:
                page.wait_for_timeout(int(wait * 1000))
            page.screenshot(path=str(out / f"t{at:g}.png"))
        case["ok"] = True
    except AssertionError as error:
        case["ok"] = False
        case["error"] = str(error)
    finally:
        case["pageErrors"] = errors
        context.close()
    return case


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--url", default="http://localhost:4173/")
    parser.add_argument("--out", type=Path, default=Path("artifacts/grass-trail"))
    parser.add_argument("--lanes", nargs="+", default=LANES, choices=LANES)
    parser.add_argument(
        "--view", default="-60,-176,215,-25", help="where the player starts: X,Z,YAW,PITCH"
    )
    parser.add_argument("--settle", type=float, default=6.0, help="seconds before `before`")
    parser.add_argument("--seconds", type=float, default=1.5, help="how long S is held")
    parser.add_argument(
        "--stills", nargs="+", type=float, default=[0.2, 2.5, 10.0],
        help="seconds after the player stopped",
    )
    parser.add_argument("--width", type=int, default=1280)
    parser.add_argument("--height", type=int, default=720)
    parser.add_argument("--timeout", type=float, default=120.0)
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(headless=True, args=WEBGPU_ARGS)
        try:
            cases = [run_lane(browser, args, lane) for lane in args.lanes]
        finally:
            browser.close()
    report = {"cases": cases}
    (args.out / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report, indent=2))
    sys.exit(0 if all(case["ok"] for case in cases) else 1)


if __name__ == "__main__":
    main()
