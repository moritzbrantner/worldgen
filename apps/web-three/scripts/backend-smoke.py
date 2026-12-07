"""Backend smoke (#123): render-engine draws the world on WebGPU, or on WebGL 2 when WebGPU is
unavailable, chosen by render-engine's `selectBackend`; each lane recovers from a lost device.

Against a built app (`bun run build`, then `bunx vite preview --port 4173`), on a machine with a
GPU:

    uv run --with playwright --with pillow apps/web-three/scripts/backend-smoke.py \
        --url http://localhost:4173/ --out artifacts/backend-smoke

Cases, each in a fresh Chromium page:

- `auto`: WebGPU starts and draws streamed chunks.
- `no-webgpu`: `navigator.gpu` removed before the page loads; `auto` falls back to WebGL 2, keeps
  WebGPU's reason, and draws the same chunks.
- `webgl2`: `?renderer=webgl2` starts WebGL 2 without trying WebGPU.
- `webgpu-only`: `?renderer=webgpu` without WebGPU shows the failure, not a blank canvas.
- `webgpu-loss` / `webgl2-loss`: the lane's device or context is lost and the world draws again.

Each drawing case saves a screenshot and checks it is not a flat colour. Writes `report.json`;
exits non-zero when a case fails. Evidence, not a CI gate (hosted runners have no GPU).
"""

import argparse
import json
import statistics
import sys
import time
from pathlib import Path

from PIL import Image
from playwright.sync_api import sync_playwright

WEBGPU_ARGS = [
    "--enable-unsafe-webgpu",
    "--enable-features=Vulkan,WebGPU",
    "--use-vulkan=native",
    "--use-angle=vulkan",
    "--ignore-gpu-blocklist",
    "--enable-gpu",
]
# Looking a little up from the spawn: trees, rocks and their shadows on the hills.
VIEW = "look=0,10"
NO_WEBGPU = """
Object.defineProperty(Navigator.prototype, 'gpu', { get: () => undefined, configurable: true });
"""


def lane(page):
    return page.evaluate(
        """() => {
            const started = window.__worldgenLane;
            if (!started) return null;
            return { report: started.lane.report(), attempts: started.attempts };
        }"""
    )


def wait_drawing(page, frames=60, chunks=9, timeout=90.0):
    """Waits until the lane drew `frames` more frames with at least `chunks` chunks shown."""
    deadline = time.time() + timeout
    first = None
    state = None
    while time.time() < deadline:
        state = lane(page)
        if state and state["report"].get("shownChunks", 0) >= chunks:
            drawn = state["report"].get("frames", 0)
            first = drawn if first is None else first
            if drawn - first >= frames:
                return state
        page.wait_for_timeout(250)
    raise AssertionError(f"not drawing after {timeout} s: {json.dumps(state)[:600]}")


def not_flat(path):
    """The screenshot has detail: not one colour (a blank or cleared canvas)."""
    # The world below the overlays: the middle of the frame.
    full = Image.open(path).convert("L")
    width, height = full.size
    image = full.crop((0, height // 4, width, height * 7 // 8)).resize((160, 70))
    values = list(image.get_flattened_data())
    spread = statistics.pstdev(values)
    assert spread > 8, f"{path.name} is nearly flat (stddev {spread:.1f})"
    return spread


def run_case(browser, url, out, name, query, init=None, check=None):
    context = browser.new_context(viewport={"width": 1280, "height": 720})
    page = context.new_page()
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    if init:
        page.add_init_script(init)
    page.goto(f"{url}?{query}" if query else url)
    try:
        result = check(page)
        result["pageErrors"] = errors
        return {"case": name, "ok": True, **result}
    except AssertionError as error:
        page.screenshot(path=str(out / f"{name}-failed.png"))
        return {"case": name, "ok": False, "error": str(error), "pageErrors": errors}
    finally:
        context.close()


def drawing(out, name, backend, fell_back):
    def check(page):
        state = wait_drawing(page)
        report = state["report"]
        assert report["backend"] == backend, f"drew on {report['backend']}, wanted {backend}"
        attempts = state["attempts"]
        if fell_back:
            assert attempts and attempts[0]["backend"] == "webgpu", f"no WebGPU reason: {attempts}"
        else:
            assert not attempts, f"tried before: {attempts}"
        shot = out / f"{name}.png"
        page.screenshot(path=str(shot))
        return {
            "backend": report["backend"],
            "attempts": attempts,
            "chunks": report["shownChunks"],
            "device": report.get("device"),
            "screenshotStddev": not_flat(shot),
        }

    return check


def failure(page):
    page.wait_for_selector("[data-render-failure]", timeout=60_000)
    text = page.inner_text("[data-render-failure]")
    assert "WebGPU" in text, text
    return {"message": text}


def loss(out, name, backend):
    def check(page):
        before = wait_drawing(page)["report"]
        assert before["backend"] == backend, before["backend"]
        page.evaluate("() => window.__worldgenLane.lane.loseDevice()")
        page.wait_for_timeout(1500)
        after = wait_drawing(page, frames=60, timeout=60)["report"]
        if backend == "webgpu":
            assert after["generation"] == before["generation"] + 1, (
                f"device generation {before['generation']} -> {after['generation']}"
            )
        assert after["shownChunks"] == before["shownChunks"] or after["shownChunks"] > 0
        shot = out / f"{name}.png"
        page.screenshot(path=str(shot))
        return {
            "before": {k: before.get(k) for k in ("generation", "frames", "shownChunks")},
            "after": {k: after.get(k) for k in ("generation", "frames", "shownChunks")},
            "screenshotStddev": not_flat(shot),
        }

    return check


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--url", default="http://localhost:4173/")
    parser.add_argument("--out", type=Path, default=Path("artifacts/backend-smoke"))
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    cases = [
        ("auto", VIEW, None, drawing(args.out, "auto", "webgpu", False)),
        ("no-webgpu", VIEW, NO_WEBGPU, drawing(args.out, "no-webgpu", "webgl2", True)),
        ("webgl2", f"{VIEW}&renderer=webgl2", None, drawing(args.out, "webgl2", "webgl2", False)),
        ("webgpu-only", "renderer=webgpu", NO_WEBGPU, failure),
        ("webgpu-loss", VIEW, None, loss(args.out, "webgpu-loss", "webgpu")),
        ("webgl2-loss", f"{VIEW}&renderer=webgl2", None, loss(args.out, "webgl2-loss", "webgl2")),
    ]
    results = []
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(args=WEBGPU_ARGS)
        for name, query, init, check in cases:
            result = run_case(browser, args.url, args.out, name, query, init, check)
            print(f"{'ok  ' if result['ok'] else 'FAIL'} {name}: {result.get('error', '')}")
            results.append(result)
        browser.close()
    (args.out / "report.json").write_text(json.dumps(results, indent=2))
    sys.exit(0 if all(result["ok"] for result in results) else 1)


if __name__ == "__main__":
    main()
