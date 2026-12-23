"""Opens the page at its main menu, as a first visit does, and plays from it.

Run against a production build (`bunx vite preview`) with Chromium from Playwright:

    uv run --with playwright python scripts/menu-smoke.py \\
        --url http://localhost:4173/ --out artifacts/menu-smoke

Checks that the world loads behind the menu, that WASD does not move the player there, that Play
pressed too soon enters by itself once nothing is missing from the picture, that `Menu` comes back
to it, that a random seed loads another world behind it, and that a page opened with a switch goes
straight in. Writes screenshots and `report.json`: the seconds until each step of the loading and
until play began, in a fresh browser profile with NVIDIA's shader cache off (a first visit).
"""

import argparse
import json
import os
import pathlib
import time

from playwright.sync_api import sync_playwright

ARGS = [
    "--enable-unsafe-webgpu",
    "--enable-features=Vulkan,WebGPU",
    "--use-vulkan=native",
    "--use-angle=vulkan",
    "--ignore-gpu-blocklist",
    "--enable-gpu",
]
STEPS = ["world", "shaders", "scenery", "ready"]
STEP = "() => document.querySelector('[data-main-menu]')?.dataset.loadStep ?? null"
PLAYER = "() => [...window.__worldgenPlayer.position]"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--url", default="http://localhost:4173/")
    parser.add_argument("--out", type=pathlib.Path, default=pathlib.Path("artifacts/menu-smoke"))
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    report = {}
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(
            args=ARGS, env={**os.environ, "__GL_SHADER_DISK_CACHE": "0"}
        )
        page = browser.new_page(viewport={"width": 1280, "height": 720})
        errors = []
        page.on("pageerror", lambda error: errors.append(str(error)))

        def shot(name):
            page.screenshot(path=str(args.out / f"{name}.png"))

        started = time.monotonic()
        page.goto(args.url)
        page.wait_for_selector("[data-play]")
        report["menu"] = round(time.monotonic() - started, 2)
        shot("1-first")
        assert page.evaluate(STEP) != "ready", "the world cannot be ready with the page"
        # Too soon: it waits, and enters by itself.
        page.click("[data-play]")
        assert page.inner_text("[data-play]") == "Enter now"
        seen = {}
        while (step := page.evaluate(STEP)) is not None:
            if step not in seen:
                seen[step] = round(time.monotonic() - started, 2)
                shot(f"2-{step}")
            assert time.monotonic() - started < 120, f"never entered: {seen}"
            page.wait_for_timeout(50)
        report["steps"] = seen
        report["play"] = round(time.monotonic() - started, 2)
        work = page.evaluate("() => window.__worldgenLane.lane.frameWork()")
        report["leftOutAtPlay"] = work["leftOut"]
        share = work["leftOut"] / (work["draws"] + work["leftOut"])
        assert share < 0.1, f"{share:.0%} of the picture was missing when play began"
        page.wait_for_timeout(300)
        shot("3-play")

        # Esc: the page has the mouse.
        page.evaluate("() => document.exitPointerLock()")
        page.wait_for_function("() => document.pointerLockElement === null")
        # Back to the menu: the world runs on, the keys do not reach the player.
        page.click("text=Menu")
        page.wait_for_selector("[data-main-menu]")
        assert page.inner_text("[data-play]") == "Continue"
        page.wait_for_timeout(1500)
        before = page.evaluate(PLAYER)
        page.keyboard.down("KeyW")
        page.wait_for_timeout(800)
        page.keyboard.up("KeyW")
        after = page.evaluate(PLAYER)
        moved = max(abs(a - b) for a, b in zip(before, after))
        assert moved < 0.05, f"the player walked {moved:.2f} m behind the menu"
        shot("4-menu-again")

        # Another world loads behind the menu.
        seed = page.input_value("#menu-seed")
        page.click("text=Random")
        page.wait_for_function(f"({STEP})() !== 'ready'")
        assert page.input_value("#menu-seed") != seed
        changed = time.monotonic()
        page.wait_for_function(f"({STEP})() === 'ready'", timeout=120_000)
        report["otherWorld"] = round(time.monotonic() - changed, 2)
        shot("5-other-world")

        # The settings and seeds open over it; Escape returns to it.
        page.click("text=All settings")
        page.wait_for_selector("[data-settings-menu]")
        shot("6-settings")
        page.keyboard.press("Escape")
        page.wait_for_selector("[data-settings-menu]", state="detached")
        page.click("[data-play]")
        page.wait_for_selector("[data-main-menu]", state="detached")
        before = page.evaluate(PLAYER)
        page.keyboard.down("KeyW")
        page.wait_for_timeout(1200)
        page.keyboard.up("KeyW")
        after = page.evaluate(PLAYER)
        moved = max(abs(a - b) for a, b in zip(before, after))
        assert moved > 0.5, f"the player only moved {moved:.2f} m after Play"

        # A capture's page has no menu.
        page.goto(f"{args.url}?renderer=webgpu")
        page.wait_for_function("() => window.__worldgenLane !== undefined", timeout=60_000)
        assert page.evaluate(STEP) is None, "a page opened with a switch shows the menu"

        assert set(seen) <= set(STEPS)
        assert not errors, errors
        browser.close()
    (args.out / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report))


if __name__ == "__main__":
    main()
