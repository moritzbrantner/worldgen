"""CPU-profile one WebGL 2 river-route flight and name what the long render frames spend.

Usage: profile_route.py URL OUT.json  (then analyse with --analyse OUT.json, or
--breakdown OUT.json prepare render apply for where each function's time goes over the flight)
"""

import json
import sys
from collections import Counter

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


def record(url, out):
    from playwright.sync_api import sync_playwright

    with sync_playwright() as p:
        browser = p.chromium.launch(args=GPU_ARGS)
        page = browser.new_page(viewport={"width": 1920, "height": 1080}, device_scale_factor=1)
        cdp = page.context.new_cdp_session(page)
        cdp.send("Profiler.enable")
        cdp.send("Profiler.setSamplingInterval", {"interval": 200})
        page.goto(url)
        page.wait_for_function("() => window.__worldgenRoute && window.__worldgenRoute.phase === 'flying'", timeout=120000)
        cdp.send("Profiler.start")
        page.wait_for_function(
            "() => { const s = window.__worldgenRoute; if (s.still) s.resume(); return s.phase !== 'flying'; }",
            timeout=300000,
            polling=100,
        )
        profile = cdp.send("Profiler.stop")["profile"]
        browser.close()
    json.dump(profile, open(out, "w"))


def analyse(path, threshold_ms=40.0):
    profile = json.load(open(path))
    nodes = {n["id"]: n for n in profile["nodes"]}
    parent = {}
    for n in profile["nodes"]:
        for c in n.get("children", []):
            parent[c] = n["id"]

    def stack(node_id):
        names = []
        while node_id in nodes:
            f = nodes[node_id]["callFrame"]
            names.append(f"{f['functionName'] or '(anon)'}@{f['url'].rsplit('/', 1)[-1]}:{f['lineNumber']}")
            node_id = parent.get(node_id)
        return names

    samples, deltas = profile["samples"], profile["timeDeltas"]
    t, times = profile["startTime"], []
    for d in deltas:
        t += d
        times.append(t)
    # Runs of consecutive samples whose stack includes a function named `render` (Lighting.render).
    in_render = [any(s.startswith("render@") for s in stack(sid)) for sid in samples]
    runs, start = [], None
    for i, flag in enumerate(in_render + [False]):
        if flag and start is None:
            start = i
        elif not flag and start is not None:
            if (times[i - 1] - times[start]) / 1000 >= threshold_ms:
                runs.append((start, i))
            start = None
    print(f"{len(runs)} render stretches over {threshold_ms} ms")
    total_self, total_incl = Counter(), Counter()
    for a, b in runs:
        dur = (times[b - 1] - times[a]) / 1000
        self_c, incl_c = Counter(), Counter()
        for i in range(a, b):
            dt = (times[i + 1] - times[i]) / 1000 if i + 1 < len(times) else 0
            st = stack(samples[i])
            self_c[st[0]] += dt
            for name in set(st):
                incl_c[name] += dt
        total_self.update(self_c)
        total_incl.update(incl_c)
        print(f"\n-- {dur:.0f} ms; self: " + "; ".join(f"{k} {v:.0f}" for k, v in self_c.most_common(5)))
        print("   incl: " + "; ".join(f"{k} {v:.0f}" for k, v in incl_c.most_common(14)))
    print("\n== all stretches, self:", "; ".join(f"{k} {v:.0f}" for k, v in total_self.most_common(12)))
    print("== all stretches, inclusive:", "; ".join(f"{k} {v:.0f}" for k, v in total_incl.most_common(30)))


def breakdown(path, roots):
    """Where the whole flight's time under each named function (`prepare`, `render`, `apply`) goes."""
    profile = json.load(open(path))
    nodes = {n["id"]: n for n in profile["nodes"]}
    parent = {}
    for n in profile["nodes"]:
        for c in n.get("children", []):
            parent[c] = n["id"]

    def stack(node_id):
        names = []
        while node_id in nodes:
            f = nodes[node_id]["callFrame"]
            names.append(f"{f['functionName'] or '(anon)'}@{f['url'].rsplit('/', 1)[-1]}:{f['lineNumber']}")
            node_id = parent.get(node_id)
        return names

    samples, deltas = profile["samples"], profile["timeDeltas"]
    print(f"{sum(deltas) / 1000:.0f} ms profiled")
    for root in roots:
        total, self_c, child, incl = 0.0, Counter(), Counter(), Counter()
        for i, sid in enumerate(samples):
            dt = deltas[i + 1] / 1000 if i + 1 < len(deltas) else 0
            st = stack(sid)
            hits = [k for k, s in enumerate(st) if s.startswith(root + "@")]
            if not hits:
                continue
            top = hits[-1]  # the outermost call
            total += dt
            self_c[st[0]] += dt
            if top > 0:
                child[st[top - 1]] += dt
            for name in set(st[:top]):
                incl[name] += dt
        print(f"\n== {root}: {total:.0f} ms")
        print("   direct children: " + "; ".join(f"{k} {v:.0f}" for k, v in child.most_common(8)))
        print("   self: " + "; ".join(f"{k} {v:.0f}" for k, v in self_c.most_common(12)))
        print("   inclusive: " + "; ".join(f"{k} {v:.0f}" for k, v in incl.most_common(20)))


if __name__ == "__main__":
    if sys.argv[1] == "--analyse":
        analyse(sys.argv[2])
    elif sys.argv[1] == "--breakdown":
        breakdown(sys.argv[2], sys.argv[3:])
    else:
        record(sys.argv[1], sys.argv[2])
