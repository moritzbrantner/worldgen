"""Figure smoke (docs/player.md): the player as a figure from behind, on both lanes.

Against a built app (`bun run build`, then `bunx vite preview --port 4173`), on a machine with a GPU:

    uv run --with playwright --with pillow apps/web-three/scripts/figure-smoke.py \
        --url http://localhost:4173/ --out artifacts/figure-smoke [--view X,Z,YAW,PITCH] [--browser firefox] [--lanes auto,webgpu,webgl2] \
        [--cliff X,Z,YAW,PITCH]

For each lane it waits for the world and the figure's kits, then stands, strolls (`C`), runs,
sprints (`Shift`) and jumps, checks that each plays its own clip at about its own speed, turns the
collision shapes on (`B`) and looks through the eyes (`V`). Then it starts before a cliff
(`--cliff`), climbs it, goes across it, hangs there, climbs down and up again and over its edge. It
saves a picture of each and `report.json`, and exits non-zero when a case fails. `--view` starts somewhere else, such as before
a house, to hold the collision shapes against what is drawn. Where the player gets stuck is
`scripts/roam.ts`, which needs no browser. Evidence, not a CI gate (hosted runners have no GPU).
"""

import argparse
import json
import sys
from pathlib import Path

from PIL import Image, ImageStat
from playwright.sync_api import sync_playwright

WEBGPU_ARGS = [
    "--enable-unsafe-webgpu",
    "--enable-features=Vulkan,WebGPU",
    "--use-vulkan=native",
    "--use-angle=vulkan",
    "--ignore-gpu-blocklist",
    "--enable-gpu",
]
STATE = """() => {
    const s = window.__worldgenPlayer;
    const figures = window.__worldgenLane?.lane.report().scene?.figures;
    return {
        pace: Math.hypot(s.velocity[0], s.velocity[2]), grounded: s.grounded, seen: s.seen,
        climbing: s.climbing && Math.acos(s.climbing[1]) * 180 / Math.PI,
        position: [...s.position], stuck: s.stuck.length,
        contacts: s.contacts.map(({solid, model, height}) => ({solid, model, height})),
        source: figures?.source ?? null, plays: figures?.walkers?.[0]?.plays ?? [],
    };
}"""


def leading(state):
    """The clip that weighs most."""
    return max(state["plays"], key=lambda play: play[2])[0] if state["plays"] else None


def run_lane(browser, args, lane, cliff):
    page = browser.new_page(viewport={"width": 1280, "height": 720})
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    case = {"browser": args.browser, "lane": f"{lane} cliff" if cliff else lane, "shots": {}}
    out = args.out / lane
    out.mkdir(parents=True, exist_ok=True)
    place = f"view={args.view}" if args.view else "look=0,-10"
    if cliff:
        place = f"view={args.cliff}"
    page.goto(f"{args.url}?renderer={lane}&camera=behind&{place}")

    def shot(name, clip=None, pace=None):
        # The report the lane keeps is some frames old on WebGL 2.
        for _ in range(12):
            page.wait_for_timeout(50)
            state = page.evaluate(STATE)
            if clip is None or leading(state) in clip:
                break
        path = out / f"{'cliff-' if cliff else ''}{name}.png"
        page.screenshot(path=str(path))
        stddev = max(ImageStat.Stat(Image.open(path).convert("RGB")).stddev)
        case["shots"][name] = {**state, "stddev": stddev}
        assert stddev > 5, f"{name}: a flat picture"
        if clip:
            assert leading(state) in clip, f"{name}: plays {state['plays']}"
        if pace and not state["contacts"][1:]:
            assert abs(state["pace"] - pace) < 0.25 * pace, f"{name}: {state['pace']} m/s"

    try:
        page.wait_for_function(
            "window.__worldgenPlayer && !window.__worldgenPlayer.holding", timeout=120_000
        )
        page.wait_for_function(
            """window.__worldgenLane.lane.report().scene?.figures?.source === 'kits'
                && window.__worldgenLane.lane.pipelinesPending() === 0""",
            timeout=120_000, polling=500,
        )
        case["backend"] = page.evaluate("window.__worldgenLane.lane.backend")
        if lane != "auto":
            assert case["backend"] == lane, case["backend"]
        page.wait_for_timeout(4000)
        if cliff:
            climb(page, shot)
        else:
            walk(page, shot, case)
        assert not errors, errors
        case["ok"] = True
    except Exception as error:  # the report says which case failed
        case.update(ok=False, error=str(error), pageErrors=errors)
        page.screenshot(path=str(out / f"failed{'-cliff' if cliff else ''}.png"))
    page.close()
    return case


def climb(page, shot):
    """Up a cliff, across it, down and over its edge."""

    def go(keys, seconds, name, clip):
        for key in keys:
            page.keyboard.down(key)
        page.wait_for_timeout(int(seconds * 1000))
        shot(name, clip)
        for key in keys:
            page.keyboard.up(key)

    page.keyboard.down("KeyW")
    page.wait_for_function("window.__worldgenPlayer.climbing", timeout=20_000)
    page.keyboard.up("KeyW")
    go(["KeyW"], 1.5, "up", ["Climb_Up_Loop"])
    go(["KeyD"], 0.6, "right", ["Climb_Right_Loop"])
    go(["KeyA"], 0.6, "left", ["Climb_Left_Loop"])
    go(["KeyS"], 0.5, "down", ["Climb_Down_Loop"])
    page.wait_for_timeout(500)
    shot("hang", ["Climb_Idle_Loop"])
    page.keyboard.press("KeyB")
    shot("collision")
    page.keyboard.press("KeyB")
    page.keyboard.down("KeyW")
    page.wait_for_function("!window.__worldgenPlayer.climbing", timeout=30_000)
    shot("edge")
    page.wait_for_timeout(400)
    page.keyboard.up("KeyW")
    page.wait_for_timeout(1000)
    shot("top", ["Idle_Loop", "Climb_Idle_Loop"])


def walk(page, shot, case):
    """Every gait on the ground, the collision shapes, and the view through the eyes."""
    shot("idle", ["Idle_Loop"])
    page.keyboard.down("KeyC")
    page.keyboard.down("KeyW")
    page.wait_for_timeout(800)
    shot("stroll", ["Walk_Loop"], 1.6)
    page.keyboard.up("KeyC")
    page.wait_for_timeout(500)
    # 8 m/s is half way between the two cycles.
    shot("run", ["Run_Fwd_Loop", "Sprint_Loop"])
    page.keyboard.down("ShiftLeft")
    page.wait_for_timeout(300)
    shot("sprint", ["Sprint_Loop"])
    page.keyboard.up("ShiftLeft")
    page.wait_for_timeout(200)
    page.keyboard.press("Space")
    shot("jump", ["Jump_Loop"])
    page.keyboard.up("KeyW")
    page.wait_for_timeout(1200)
    page.keyboard.press("KeyB")
    shot("collision")
    page.keyboard.press("KeyB")
    page.keyboard.press("KeyV")
    shot("eyes")
    assert not case["shots"]["eyes"]["seen"], "the figure is drawn before its own eyes"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--url", default="http://localhost:4173/")
    parser.add_argument("--out", type=Path, default=Path("artifacts/figure-smoke"))
    parser.add_argument("--view", help="start at X,Z looking YAW,PITCH (degrees)")
    parser.add_argument(
        "--cliff", default="63,-79.5,0,-5", help="start of the climb, a cliff straight ahead"
    )
    parser.add_argument("--browser", choices=("chromium", "firefox"), default="chromium")
    parser.add_argument("--lanes", default="webgpu,webgl2")
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    with sync_playwright() as playwright:
        # A headed Firefox uses the platform's WebGPU availability and blocklist.
        browser = (
            playwright.firefox.launch(headless=False)
            if args.browser == "firefox"
            else playwright.chromium.launch(args=WEBGPU_ARGS)
        )
        cases = [
            run_lane(browser, args, lane, cliff)
            for lane in args.lanes.split(",")
            for cliff in (False, True)
        ]
        browser.close()
    (args.out / "report.json").write_text(json.dumps(cases, indent=2) + "\n")
    for case in cases:
        print(f"{'ok  ' if case['ok'] else 'FAIL'} {case['lane']}: {case.get('error', '')}")
        for name, state in case["shots"].items():
            print(f"     {name:10} {state['pace']:5.2f} m/s  {leading(state)}")
    sys.exit(0 if all(case["ok"] for case in cases) else 1)


if __name__ == "__main__":
    main()
