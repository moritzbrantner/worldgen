"""Startup of the page's WebGPU (or WebGL 2) lane, one build against another (#207): how long the
main thread is blocked before the river route begins to fly, and when it begins.

    bun run build && cp -r dist /tmp/after        # and the same of the base into /tmp/before
    heavy --gpu bash <render-engine>/scripts/gpu-timing.sh run -- \
        timeout -k 6 600 uv run --with playwright apps/web-three/scripts/startup-bench.py \
        --dist before=/tmp/before --dist after=/tmp/after

`--dist LABEL=DIR` names a built app, any number of them; `--query` adds to the page's query
(`kitWorkers=0`). Each round starts Chromium once per build, in alternating order, uses its GPU
process once so that starting that is not counted, loads the page once to warm its caches and
then `--loads` times. Frames run at the display's rate, as a player's do: uncapped, the
page draws as fast as it can while it loads, competes with its own workers and starts a second
later at random. A long task is one of 50 ms or more (the Long Tasks API).

Prints each load, then per build the medians and the range of the blocked time. The route's own
`acceptanceViews` (about 0.45 s) is in every figure and in no player's page. Evidence, not a
gate: the tests hold what must not come back (`worldgen-scene`'s `supplied_maps`).
"""

import argparse
import functools
import http.server
import json
import statistics
import tempfile
import threading
from pathlib import Path

from playwright.sync_api import sync_playwright

GPU_ARGS = [
    "--enable-unsafe-webgpu",
    "--enable-features=Vulkan,WebGPU",
    "--use-vulkan=native",
    "--use-angle=vulkan",
    "--ignore-gpu-blocklist",
    "--enable-gpu",
]

# Long tasks until the route leaves its loading and settling phases.
OBSERVE = """
(() => {
  const startup = (window.__startup = { tasks: [], begins: null, error: null });
  new PerformanceObserver((list) => {
    if (startup.begins !== null) return;
    for (const task of list.getEntries()) startup.tasks.push(task.duration);
  }).observe({ type: "longtask", buffered: true });
  const tick = () => {
    const route = window.__worldgenRoute;
    if (route?.phase === "error") startup.error = route.error;
    else if (route && !["loading", "settling"].includes(route.phase)) startup.begins = performance.now();
    else requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
})();
"""

USE_GPU = """async () => {
  document.createElement("canvas").getContext("2d").fillRect(0, 0, 1, 1);
  await navigator.gpu?.requestAdapter();
}"""


class Files(http.server.SimpleHTTPRequestHandler):
    """A build, cached by the browser as a host's hashed assets are."""

    def end_headers(self):
        self.send_header("cache-control", "max-age=3600")
        super().end_headers()

    def log_message(self, *_):
        pass


def serve(directory):
    if not (Path(directory) / "index.html").exists():
        raise SystemExit(f"{directory} is no built app")
    handler = functools.partial(Files, directory=directory)
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return f"http://127.0.0.1:{server.server_port}/"


def load(context, url):
    page = context.new_page()
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.add_init_script(OBSERVE)
    page.goto(url)
    page.wait_for_function("window.__startup.begins || window.__startup.error", timeout=120_000)
    startup = page.evaluate("window.__startup")
    page.close()
    if startup["error"] or errors:
        raise SystemExit(f"{url}: {startup['error'] or errors}")
    tasks = startup["tasks"]
    return {
        "beginsMs": round(startup["begins"]),
        "blockedMs": round(sum(tasks)),
        "longestMs": round(max(tasks, default=0)),
        "tasks": [round(task) for task in tasks],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--dist", action="append", required=True, metavar="LABEL=DIR")
    parser.add_argument("--rounds", type=int, default=3)
    parser.add_argument("--loads", type=int, default=3)
    parser.add_argument("--renderer", choices=["webgpu", "webgl2"], default="webgpu")
    parser.add_argument("--query", default="")
    parser.add_argument("--json", type=Path, help="also write every load here")
    args = parser.parse_args()
    builds = {label: serve(path) for label, path in (d.split("=", 1) for d in args.dist)}
    query = f"?route=river&routeHold=1&renderer={args.renderer}"
    if args.query:
        query += f"&{args.query}"
    loads = {label: [] for label in builds}
    with sync_playwright() as playwright, tempfile.TemporaryDirectory() as profiles:
        for round_ in range(args.rounds):
            order = list(builds) if round_ % 2 == 0 else list(builds)[::-1]
            for label in order:
                context = playwright.chromium.launch_persistent_context(
                    f"{profiles}/{label}",
                    args=GPU_ARGS,
                    viewport={"width": 1920, "height": 1080},
                )
                warm = context.new_page()
                warm.goto(builds[label] + "favicon.ico")
                warm.evaluate(USE_GPU)
                load(context, builds[label] + query)
                for _ in range(args.loads):
                    result = load(context, builds[label] + query)
                    loads[label].append(result)
                    print(label, json.dumps(result), flush=True)
                context.close()
    print("\n| Build | Blocked, median (range) | Longest | Route begins |")
    print("| --- | ---: | ---: | ---: |")
    for label, results in loads.items():
        median = {k: statistics.median(r[k] for r in results) for k in results[0] if k != "tasks"}
        blocked = [r["blockedMs"] for r in results]
        print(
            f"| {label} | {median['blockedMs']:.0f} ms ({min(blocked)}–{max(blocked)}) "
            f"| {median['longestMs']:.0f} ms | {median['beginsMs']:.0f} ms |"
        )
    if args.json:
        args.json.write_text(json.dumps(loads, indent=1))


if __name__ == "__main__":
    main()
