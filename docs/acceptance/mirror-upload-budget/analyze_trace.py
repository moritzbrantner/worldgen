"""Long flight frames of a gl_frames.py trace: GL time by call class, bytes, links and slow calls."""
import json, sys
from collections import Counter

t = json.load(open(sys.argv[1]))
MiB = 1 << 20
print("KHR_parallel_shader_compile:", "KHR_parallel_shader_compile" in (t.get("extensions") or []))
frames = t["frames"]
slow = sorted(t["slow"], key=lambda s: s["t"])
links = t["links"]
print("links by phase:", Counter(l["phase"] for l in links))
print("\nprograms linked while flying:")
for l in links:
    if l["phase"] == "flying":
        print(f"  route {l['route']:5} step {l['step']:10} {' | '.join(l['names'])}")
print("\nflight animation frames over 50 ms:")
for i in range(len(frames) - 1):
    f = frames[i]
    if f["phase"] != "flying":
        continue
    dt = frames[i + 1]["t"] - f["t"]
    if dt < 50:
        continue
    gl = sum(f["ms"].values())
    parts = ", ".join(f"{k} {v:.0f}" for k, v in sorted(f["ms"].items(), key=lambda kv: -kv[1]) if v >= 1)
    print(f" route {f['route']:5} {dt:6.0f} ms  GL {gl:5.0f} ms ({parts})  {f['bytes']/MiB:5.2f} MiB  links {f['links']}")
    for s in slow:
        if f["t"] <= s["t"] < frames[i + 1]["t"]:
            prog = " | ".join(s["program"] or [])[:90]
            print(f"     {s['ms']:6.1f} ms {s['call']:22} {s['step']:10} {s['bytes']/MiB:5.2f} MiB {prog}  [{s['top']}]")
