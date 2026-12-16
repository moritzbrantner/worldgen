"""Walk smoke (#200): the player walks away from its spawn on several seeds, on both lanes.

On `green hills` the player used to spawn at `y = 24`, fall through the loading frames before its
chunk's colliders arrived and hit the terrain heightfield at ~30 m/s, wedged between its
triangles: WASD reached the page but the body could not move. It now spawns on the ground
(`worldgen_core::spawn_point`) and is held there until Rapier has collision under it.

Against a built app (`bun run build`, then `bunx vite preview --port 4173`), on a machine with a
GPU:

    uv run --with playwright apps/web-three/scripts/walk-smoke.py \
        --url http://localhost:4173/ --out artifacts/walk-smoke

For each lane (`webgpu`, `webgl2`) and seed (`green hills`, `canyon`, `worldgen`, `river valley`
by default), in a fresh headless Chromium page with the pointer not captured:

- the seed is typed into the seed input; the new world's player is let go once Rapier has
  collision under its spawn (`window.__worldgenPlayer.holding`);
- `W` is held for `--seconds`; when the player is blocked (a rock ahead), `D`, `S` and `A` follow;
- the case fails unless one direction moved the player at least `--metres` on the ground, or the
  player was never let go.

Writes `report.json` with the spawns, positions and distances; exits non-zero when a case fails.
Evidence, not a CI gate (hosted runners have no GPU).
"""

import argparse
import json
import math
import subprocess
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
SEEDS = ["green hills", "canyon", "worldgen", "river valley"]
LANES = ["webgpu", "webgl2"]
KEYS = ["KeyW", "KeyD", "KeyS", "KeyA"]


def player(page):
    return page.evaluate(
        """() => {
            const status = window.__worldgenPlayer;
            if (!status) return null;
            return {
                position: [...status.position],
                spawn: [...status.spawn],
                holding: status.holding,
                spawns: status.spawns,
            };
        }"""
    )


def wait_player(page, spawned_before, timeout):
    """Waits for a player newer than `spawned_before` that Rapier has let go."""
    deadline = time.time() + timeout
    state = None
    while time.time() < deadline:
        state = player(page)
        if state and state["spawns"] > spawned_before and not state["holding"]:
            return state
        page.wait_for_timeout(100)
    raise AssertionError(f"the player was not let go after {timeout} s: {state}")


def ground_distance(a, b):
    return math.hypot(b[0] - a[0], b[2] - a[2])


def walk(page, key, seconds):
    before = player(page)["position"]
    page.keyboard.down(key)
    page.wait_for_timeout(int(seconds * 1000))
    page.keyboard.up(key)
    after = player(page)["position"]
    return {"key": key, "from": before, "to": after, "metres": ground_distance(before, after)}


def walk_house(page, case, house):
    """Walk in the generated doorway's local frame for any rotation."""
    case["house"] = house
    dx, dz = house["dx"], house["dz"]
    walks = []
    for key, direction, goal in [("KeyW", -1, 1.28), ("KeyS", 1, 4.38)]:
        before = player(page)["position"]
        page.keyboard.down(key)
        try:
            deadline = time.monotonic() + 12
            while time.monotonic() < deadline:
                page.wait_for_timeout(50)
                position = player(page)["position"]
                x, z = position[0] - house["cx"], position[2] - house["cz"]
                forward = x * dx + z * dz
                if direction * (forward - goal) >= 0:
                    break
        finally:
            page.keyboard.up(key)
        assert direction * (forward - goal) >= 0, f"{key} blocked at {position}"
        assert abs(x * dz - z * dx) < 0.3, f"missed doorway at {position}"
        if key == "KeyW":
            assert abs(position[1] - house["standing"]) < 0.1, f"off the floor at {position}"
        walks.append({"key": key, "from": before, "to": position,
                      "metres": ground_distance(before, position)})
    case.update(walks=walks, metres=min(w["metres"] for w in walks), ok=True)


def run_case(browser, args, lane, seed):
    context = browser.new_context(viewport={"width": 1280, "height": 720})
    page = context.new_page()
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    case = {"lane": lane, "seed": seed}
    try:
        view = "&view=" + args.target["view"] if args.house else ""
        page.goto(f"{args.url}?renderer={lane}{view}")
        # The default world's player first, then the seed's own.
        first = wait_player(page, 0, args.timeout)
        if seed != page.input_value("#seed"):
            page.fill("#seed", seed)
            page.press("#seed", "Enter")
            # The keys go to the world, not the seed input.
            page.evaluate("() => document.activeElement?.blur()")
            state = wait_player(page, first["spawns"], args.timeout)
        else:
            state = first
        # A moment on the ground before walking.
        page.wait_for_timeout(1000)
        case["backend"] = page.evaluate(
            "() => window.__worldgenLane?.lane.report().backend ?? null"
        )
        assert case["backend"] == lane, f"drew on {case['backend']}, asked {lane}"
        case["spawn"] = state["spawn"]
        case["settled"] = player(page)["position"]
        if args.house:
            walk_house(page, case, args.target)
            return case
        walks = []
        for key in KEYS:
            walks.append(walk(page, key, args.seconds))
            if walks[-1]["metres"] >= args.metres:
                break
        case["walks"] = walks
        best = max(w["metres"] for w in walks)
        case["metres"] = best
        assert best >= args.metres, (
            f"{seed} on {lane}: the player moved at most {best:.2f} m from "
            f"{case['settled']} in {len(walks)} directions"
        )
        case["ok"] = True
    except AssertionError as error:
        page.screenshot(path=str(args.out / f"{lane}-{seed.replace(' ', '-')}-failed.png"))
        case["ok"] = False
        case["error"] = str(error)
    finally:
        case["pageErrors"] = errors
        context.close()
    return case


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--url", default="http://localhost:4173/")
    parser.add_argument("--out", type=Path, default=Path("artifacts/walk-smoke"))
    parser.add_argument("--seeds", nargs="+", default=SEEDS)
    parser.add_argument("--lanes", nargs="+", default=LANES, choices=LANES)
    parser.add_argument("--seconds", type=float, default=1.5, help="how long each key is held")
    parser.add_argument("--metres", type=float, default=3.0, help="the least distance walked")
    parser.add_argument("--timeout", type=float, default=90.0)
    parser.add_argument("--headed", action="store_true", help="a headed Chromium")
    parser.add_argument(
        "--executable",
        help="a Chromium build to run (a headed one, `~/.cache/ms-playwright/chromium-*/…/chrome`)",
    )
    parser.add_argument("--house", action="store_true", help="enter and exit the green hills house")
    args = parser.parse_args()
    if args.house:
        args.seeds = ["green hills"]
        args.target = json.loads(subprocess.check_output(
            ["bun", "scripts/walk-interiors.ts", "--house-view"],
            cwd=Path(__file__).resolve().parents[1], text=True,
        ))
    args.out.mkdir(parents=True, exist_ok=True)

    cases = []
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(
            headless=not args.headed, args=WEBGPU_ARGS, executable_path=args.executable
        )
        try:
            for lane in args.lanes:
                for seed in args.seeds:
                    case = run_case(browser, args, lane, seed)
                    cases.append(case)
                    status = "ok" if case["ok"] else f"FAILED: {case['error']}"
                    print(f"{lane:7} {seed!r:16} {case.get('metres', 0):6.2f} m  {status}")
        finally:
            browser.close()

    (args.out / "report.json").write_text(json.dumps(cases, indent=2))
    failed = [case for case in cases if not case["ok"]]
    print(f"{len(cases) - len(failed)}/{len(cases)} cases walked; report in {args.out}")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
