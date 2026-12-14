"""Summarise the upload-budget sweep: one line per run, then per budget the fastest run, spread and sums."""
import csv, json, statistics, sys
from pathlib import Path

root = Path(sys.argv[1] if len(sys.argv) > 1 else Path.home() / ".cache/mirror-budget/runs")
MiB = 1 << 20


def q(values, p):
    values = sorted(values)
    if not values:
        return 0
    return values[min(len(values) - 1, int(p * len(values)))]


def run(dir):
    report = json.loads((dir / "webgl2/report.json").read_text())
    rows = list(csv.DictReader((dir / "webgl2/frames.csv").open()))
    f = lambda r, k: float(r[k]) if r.get(k) not in (None, "") else 0.0
    prep = [f(r, "prepareMs") for r in rows]
    rend = [f(r, "renderMs") for r in rows]
    up = [f(r, "heldUploadBytes") for r in rows]
    stall = [r for r in rows if int(r["frame"]) >= 100 and 50 <= f(r, "intervalMs") <= 110]
    lane = report["lane"] or {}
    return {
        "budgetMiB": lane.get("held", {}).get("uploadBudget", 0) / MiB,
        "p50": round(report["intervalMs"]["p50"], 1),
        "p95": round(report["intervalMs"]["p95"], 1),
        "over50": report["longFrames"],
        "stall50_110": len(stall),
        "stallInPrepare": sum(1 for r in stall if f(r, "prepareMs") > 0.5 * f(r, "intervalMs")),
        "prepareOver50": sum(1 for v in prep if v > 50),
        "renderOver50": sum(1 for v in rend if v > 50),
        "worstMs": round(report["intervalMs"]["max"], 1),
        "maxUploadMiB": round(max(up) / MiB, 1),
        "uploadP99MiB": round(q(up, 0.99) / MiB, 2),
        "framesUploading": sum(1 for v in up if v > 0),
        "uploadedMiB": round(lane.get("held", {}).get("uploadedBytes", 0) / MiB),
        "startupS": round(report["startupMs"] / 1000, 2),
        "settleS": round(report["settleMs"] / 1000, 2),
        "startupWorstMs": round(report["startupFrames"]["longestMs"], 1),
        "prepare": [round(q(prep, 0.5), 1), round(q(prep, 0.95), 1), round(sum(prep) / 1000, 2)],
        "render": [round(q(rend, 0.5), 1), round(q(rend, 0.95), 1), round(sum(rend) / 1000, 2)],
        "missing": report["framesMissingChunks"],
        "grassPendingFrames": sum(1 for r in rows if f(r, "grassPending") > 0),
        "grassPendingSum": int(sum(f(r, "grassPending") for r in rows)),
        "grassPendingMax": int(max(f(r, "grassPending") for r in rows)),
        "draws": round(report["draws"]["p50"]),
        "pageErrors": len(report["pageErrors"]),
    }


results = {}
for bdir in sorted(root.glob("b*"), key=lambda p: int(p.name[1:])):
    for rdir in sorted(bdir.glob("run*")):
        if (rdir / "webgl2/report.json").exists():
            r = run(rdir)
            results.setdefault(bdir.name, []).append(r)
            print(f"{bdir.name}/{rdir.name}/webgl2 {json.dumps(r)}")

print()
keys = ["p50", "p95", "over50", "stall50_110", "prepareOver50", "renderOver50", "worstMs", "maxUploadMiB",
        "startupS", "startupWorstMs", "missing", "grassPendingFrames", "grassPendingSum"]
summed = {"over50", "stall50_110", "prepareOver50", "renderOver50", "missing", "grassPendingFrames", "grassPendingSum"}
for b, runs in results.items():
    print(f"== {b}: {len(runs)} runs")
    for k in keys:
        vals = [r[k] for r in runs]
        line = f"  {k:20} best {min(vals):>8} ({min(vals)}–{max(vals)}) median {statistics.median(vals)}"
        if k in summed:
            line += f" sum {sum(vals)}"
        print(line)
