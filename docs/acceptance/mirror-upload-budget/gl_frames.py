"""Per-animation-frame WebGL 2 call profile of one river route flight, and the programs that link.

Usage: gl_frames.py URL OUT.json
The init script wraps WebGL2RenderingContext's upload, compile/link, program-status and draw calls.
Every animation frame gets its GL time and bytes by call class; each call over 2 ms is logged with
the lane step it ran in (apply, prepare, render: the stack frame just inside the lane's `frame`),
the program it touched (three's `SHADER_NAME`s) and the route frame. Each linked program's shader
names and the frame it was linked in are logged too. Instrumented runs are not timed.
"""
import json, sys
from playwright.sync_api import sync_playwright

GPU_ARGS = ["--enable-unsafe-webgpu", "--enable-features=Vulkan,WebGPU", "--use-vulkan=native",
            "--use-angle=vulkan", "--ignore-gpu-blocklist", "--enable-gpu", "--disable-gpu-vsync",
            "--disable-frame-rate-limit"]

INIT = r"""
(() => {
  const P = WebGL2RenderingContext.prototype;
  const frames = [];
  const slow = [];
  const links = [];
  let cur = null;
  const tick = (now) => {
    const r = window.__worldgenRoute;
    cur = { t: now, phase: r ? r.phase : "loading", route: r ? r.frame : -1, ms: {}, bytes: 0, links: 0, n: 0 };
    frames.push(cur);
    requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
  window.__glFrames = { frames, slow, links };
  const shaderName = new WeakMap();
  const programNames = new WeakMap();
  let used = null;
  const step = () => {
    const stack = new Error().stack.split("\n").slice(2);
    let at = -1;
    for (let i = stack.length - 1; i >= 0; i--) if (/at \S*\.frame \(/.test(stack[i])) { at = i; break; }
    const inner = at > 0 ? /at (?:\S*\.)?(#?[\w$]+) \(/.exec(stack[at - 1]) : null;
    const top = stack.slice(0, 6).map((l) => (/at (?:\S*\.)?(#?[\w$]+) \(/.exec(l) || [])[1]).filter(Boolean).join("<");
    return { step: inner ? inner[1] : "other", top };
  };
  const size = (a) => (a && typeof a === "object" ? a.byteLength ?? 0 : typeof a === "number" ? a : 0);
  const wrap = (name, cls, opts = {}) => {
    const f = P[name];
    if (!f) return;
    P[name] = function () {
      const t0 = performance.now();
      const r = f.apply(this, arguments);
      const ms = performance.now() - t0;
      const c = cur;
      if (c) {
        c.ms[cls] = (c.ms[cls] ?? 0) + ms;
        c.n++;
        if (opts.bytes) c.bytes += opts.bytes(arguments);
      }
      if (ms > 2) {
        const s = step();
        const prog = opts.program ? opts.program(arguments) : used;
        const route = window.__worldgenRoute;
        slow.push({ t: t0, ms: +ms.toFixed(2), call: name, step: s.step, top: s.top,
          program: prog ? programNames.get(prog) ?? null : null,
          route: route ? route.frame : -1, phase: route ? route.phase : "loading",
          bytes: opts.bytes ? opts.bytes(arguments) : 0 });
      }
      return r;
    };
  };
  const src = P.shaderSource;
  P.shaderSource = function (sh, text) {
    const m = /#define SHADER_NAME (.*)/.exec(text);
    const ty = /#define SHADER_TYPE (.*)/.exec(text);
    const defs = [...text.slice(0, 6000).matchAll(/#define (USE_INSTANCING|USE_SKINNING|DEPTH_PACKING \d|USE_SHADOWMAP|USE_MAP|USE_ALPHATEST|USE_FOG|DOUBLE_SIDED|FLAT_SHADED|USE_BATCHING|USE_INSTANCING_COLOR|USE_MORPHTARGETS|USE_TRANSMISSION|[A-Z_]*(?:FADE|WIND|GRASS|WATER|TERRAIN|IMPOSTOR|LAYER|SKY|CASCADE|PARALLAX|MOSS|IVY|DETAIL)[A-Z_]*)\b/g)].map((x) => x[1]);
    const name = [(ty ? ty[1].trim() : "?") + (m && m[1].trim() ? ":" + m[1].trim() : ""), ...new Set(defs)].join(" ");
    shaderName.set(sh, name);
    return src.apply(this, arguments);
  };
  const attach = P.attachShader;
  P.attachShader = function (p, sh) {
    const names = programNames.get(p) ?? [];
    const n = shaderName.get(sh);
    if (n && !names.includes(n)) names.push(n);
    programNames.set(p, names);
    return attach.apply(this, arguments);
  };
  const link = P.linkProgram;
  P.linkProgram = function (p) {
    if (cur) cur.links++;
    const route = window.__worldgenRoute;
    links.push({ t: performance.now(), names: programNames.get(p) ?? [], route: route ? route.frame : -1,
      phase: route ? route.phase : "loading", step: step().step });
    return link.apply(this, arguments);
  };
  const use = P.useProgram;
  P.useProgram = function (p) { used = p; return use.apply(this, arguments); };
  const bytes3 = (a) => size(a[1]);
  const subBytes = (a) => (a[4] ? a[4] * (a[2].BYTES_PER_ELEMENT ?? 1) : size(a[2]));
  wrap("bufferData", "bufferData", { bytes: bytes3 });
  wrap("bufferSubData", "bufferSubData", { bytes: subBytes });
  for (const n of ["texImage2D", "texSubImage2D", "texImage3D", "texSubImage3D", "compressedTexImage2D",
    "compressedTexSubImage2D", "compressedTexImage3D", "compressedTexSubImage3D", "texStorage2D", "texStorage3D", "generateMipmap"])
    wrap(n, "texture");
  wrap("compileShader", "compile");
  wrap("linkProgram", "link", { program: (a) => a[0] });
  wrap("getProgramParameter", "programStatus", { program: (a) => a[0] });
  wrap("getShaderParameter", "programStatus");
  wrap("getProgramInfoLog", "programStatus", { program: (a) => a[0] });
  wrap("getShaderInfoLog", "programStatus");
  wrap("getUniformLocation", "programStatus", { program: (a) => a[0] });
  wrap("getActiveUniform", "programStatus", { program: (a) => a[0] });
  wrap("getActiveAttrib", "programStatus", { program: (a) => a[0] });
  wrap("getAttribLocation", "programStatus", { program: (a) => a[0] });
  for (const n of ["drawElements", "drawArrays", "drawElementsInstanced", "drawArraysInstanced", "drawRangeElements", "clear"])
    wrap(n, "draw");
  for (const n of ["readPixels", "clientWaitSync", "getError", "finish", "flush", "getQueryParameter", "getBufferSubData", "blitFramebuffer", "invalidateFramebuffer"])
    wrap(n, "sync");
  wrap("createBuffer", "create");
  wrap("deleteBuffer", "delete");
  wrap("createVertexArray", "create");
  wrap("deleteVertexArray", "delete");
  wrap("useProgram", "bind");
  wrap("bindVertexArray", "bind");
  wrap("vertexAttribPointer", "bind");
  wrap("uniformMatrix4fv", "uniform");
  wrap("uniform4fv", "uniform");
  wrap("uniform3fv", "uniform");
  wrap("uniform1i", "uniform");
  wrap("uniform1f", "uniform");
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
        result = page.evaluate(
            "() => { const g = window.__glFrames; const r = window.__worldgenRoute.report;"
            " return { phase: window.__worldgenRoute.phase, frames: g.frames, slow: g.slow, links: g.links,"
            " samples: r.samples, held: r.lane && r.lane.held,"
            " extensions: document.createElement('canvas').getContext('webgl2').getSupportedExtensions() }; }")
        browser.close()
    result["pageErrors"] = errors
    json.dump(result, open(out, "w"))


main()
