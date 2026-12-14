"""Count GL buffers created/deleted and bytes sent per route phase and per lane step (apply, prepare, render).

Usage: gl_buffers.py URL OUT.json
The init script wraps WebGL2RenderingContext's createBuffer, deleteBuffer, bufferData and bufferSubData.
Each call is put in the step the lane's `frame` method called (the stack frame just inside it:
prepare, render or apply), and the route phase at the time. Instrumented runs are not timed.
"""
import json, sys
from playwright.sync_api import sync_playwright

GPU_ARGS = ["--enable-unsafe-webgpu", "--enable-features=Vulkan,WebGPU", "--use-vulkan=native",
            "--use-angle=vulkan", "--ignore-gpu-blocklist", "--enable-gpu", "--disable-gpu-vsync",
            "--disable-frame-rate-limit"]

INIT = r"""
(() => {
  const P = WebGL2RenderingContext.prototype;
  const counts = {};
  const samples = [];
  window.__glCount = { counts, samples };
  const step = () => {
    const limit = Error.stackTraceLimit;
    Error.stackTraceLimit = Infinity;
    const stack = new Error().stack.split("\n").slice(2);
    Error.stackTraceLimit = limit;
    let frameAt = -1;
    for (let i = stack.length - 1; i >= 0; i--) {
      if (/at \S*\.frame \(/.test(stack[i])) { frameAt = i; break; }
    }
    if (frameAt <= 0) return { step: "other", stack };
    const callee = stack[frameAt - 1];
    const m = /at (?:\S*\.)?(#?[\w$]+) \(/.exec(callee);
    return { step: m ? m[1] : "?", stack };
  };
  const bucket = (op, bytes, ms) => {
    const route = window.__worldgenRoute;
    const phase = route ? route.phase : "loading";
    const s = step();
    const key = `${phase}|${s.step}`;
    const c = (counts[key] ??= { created: 0, deleted: 0, bufferData: 0, bufferDataBytes: 0, bufferDataMs: 0, subData: 0, subDataBytes: 0 });
    if (op === "create") c.created++;
    else if (op === "delete") c.deleted++;
    else if (op === "data") { c.bufferData++; c.bufferDataBytes += bytes; c.bufferDataMs += ms; }
    else if (op === "sub") { c.subData++; c.subDataBytes += bytes; }
    if (samples.length < 40 && phase === "flying" && op === "create" && Math.random() < 0.002) samples.push(s.stack.slice(0, 40).join("\n"));
  };
  const size = (a) => (a && typeof a === "object" ? a.byteLength ?? 0 : typeof a === "number" ? a : 0);
  const create = P.createBuffer, del = P.deleteBuffer, data = P.bufferData, sub = P.bufferSubData;
  P.createBuffer = function () { bucket("create", 0, 0); return create.apply(this, arguments); };
  P.deleteBuffer = function () { bucket("delete", 0, 0); return del.apply(this, arguments); };
  P.bufferData = function (t, src) {
    const t0 = performance.now();
    const r = data.apply(this, arguments);
    bucket("data", size(src), performance.now() - t0);
    return r;
  };
  P.bufferSubData = function (t, off, src, srcOff, len) {
    bucket("sub", len ? len * (src.BYTES_PER_ELEMENT ?? 1) : size(src), 0);
    return sub.apply(this, arguments);
  };
})();
"""

def main():
    url, out = sys.argv[1], sys.argv[2]
    with sync_playwright() as p:
        browser = p.chromium.launch(args=GPU_ARGS)
        page = browser.new_page(viewport={"width": 1920, "height": 1080}, device_scale_factor=1)
        page.add_init_script(INIT)
        errors = []
        page.on("pageerror", lambda e: errors.append(str(e)))
        page.goto(url)
        page.wait_for_function(
            "() => { const s = window.__worldgenRoute; if (!s) return false; if (s.phase === 'error') return true; "
            "if (s.still) s.resume(); return s.phase === 'done'; }",
            timeout=600000, polling=100)
        result = page.evaluate("() => ({ phase: window.__worldgenRoute.phase, error: window.__worldgenRoute.error, ...window.__glCount })")
        browser.close()
    result["pageErrors"] = errors
    json.dump(result, open(out, "w"), indent=1)
    MiB = 1 << 20
    for key, c in sorted(result["counts"].items(), key=lambda kv: -kv[1]["created"]):
        print(f"{key:28} created {c['created']:6} deleted {c['deleted']:6} bufferData {c['bufferData']:6} "
              f"{c['bufferDataBytes']/MiB:8.1f} MiB {c['bufferDataMs']:7.0f} ms  subData {c['subDataBytes']/MiB:8.1f} MiB")

main()
