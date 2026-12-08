"""Scene acceptance route (#129): one manifest, summary and contact sheets from the native and
browser river route runs, pinned to the seed, cameras, backends, preset, engine and asset revisions
and the hardware they ran on.

The runs come from the existing harness (`docs/scene-acceptance.md`):

    cargo run --release -p worldgen-wgpu-viewer -- --route OUT/native-timed --river
    cargo run --release -p worldgen-wgpu-viewer -- --route OUT/native-capture --river --capture
    uv run --with playwright apps/web-three/scripts/river-route.py --url URL --out OUT/browser

then, from the repository root:

    python3 scripts/scene-acceptance.py OUT --label baseline [--publish docs/acceptance/baseline]

Writes `OUT/manifest.json`, `OUT/summary.md`, `OUT/views.jpg` (rows: native, WebGPU, WebGL 2;
columns: the acceptance views) and `OUT/flight.jpg` (the same for the flight's four stills).
`--publish DIR` copies the manifest, summary and sheets there for committing. Needs ffmpeg.
Evidence, not a CI gate: nothing here compares pixels.
"""

import argparse
import datetime
import json
import platform
import re
import shutil
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
VIEWS = ["water", "grass", "rock", "house", "landscape"]
FLIGHT = ["low", "downstream", "rise", "overview"]
LANES = ["webgpu", "webgl2"]
TILE = 384


def git(*args):
    return subprocess.run(
        ["git", *args], cwd=ROOT, capture_output=True, text=True, check=True
    ).stdout.strip()


def pins():
    lock = (ROOT / "Cargo.lock").read_text()
    engine = re.search(r'name = "render-engine"\nversion = "[^"]*"\nsource = "([^"]+)"', lock)
    bun = (ROOT / "apps/web-three/bun.lock").read_text()
    browser = dict(re.findall(r'"(@moritzbrantner/[a-z-]+)": \["[^"@]*@[^"]*@([^"]+)"', bun))
    kit = ROOT / "apps/web-three/public/kits/greyhaven-meadow"
    kit_ref = json.loads((kit / "export.ref.json").read_text()) if kit.exists() else None
    return {
        "worldgen": {"commit": git("rev-parse", "HEAD"), "dirty": bool(git("status", "--porcelain", "--untracked-files=no"))},
        "renderEngine": engine.group(1) if engine else None,
        "browserPackages": browser,
        "meadowKit": {
            "release": "asset-tooling greyhaven-meadow (rolling)",
            "bundleSha256": kit_ref and kit_ref.get("sha256"),
        },
        # The forests' kits (#155), where fetched.
        "forestKits": {
            release: json.loads(ref.read_text()).get("sha256") if ref.exists() else None
            for release in ("greyhaven-trees", "greyhaven-pines", "greyhaven-nature")
            for ref in [ROOT / "apps/web-three/public/kits" / release / "export.ref.json"]
        },
    }


def cpu_model():
    try:
        for line in Path("/proc/cpuinfo").read_text().splitlines():
            if line.startswith("model name"):
                return line.split(":", 1)[1].strip()
    except OSError:
        pass
    return platform.processor() or None


def quantiles(summary, keys=("median", "p95", "max")):
    return {key: summary.get(key) for key in keys} if summary else None


def sheet(rows, out):
    """One ffmpeg call: `rows` is a list of image path lists of equal length; missing tiles are grey."""
    inputs, filters, labels = [], [], []
    index = 0
    for row_index, row in enumerate(rows):
        tiles = []
        for path in row:
            if path.exists():
                inputs += ["-i", str(path)]
                filters.append(f"[{index}]scale={TILE}:-2,setsar=1[t{index}]")
                tiles.append(f"[t{index}]")
                index += 1
            else:
                inputs += ["-f", "lavfi", "-i", f"color=c=gray:s={TILE}x{TILE * 9 // 16}"]
                filters.append(f"[{index}]setsar=1[t{index}]")
                tiles.append(f"[t{index}]")
                index += 1
        filters.append(f"{''.join(tiles)}hstack={len(tiles)}[r{row_index}]")
        labels.append(f"[r{row_index}]")
    filters.append(f"{''.join(labels)}vstack={len(labels)}")
    subprocess.run(
        ["ffmpeg", "-loglevel", "error", "-y", *inputs, "-filter_complex", ";".join(filters),
         "-frames:v", "1", "-q:v", "4", str(out)],
        check=True,
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("out", type=Path, help="holds native-timed/, native-capture/ and browser/")
    parser.add_argument("--label", default="candidate", help="baseline, or the slice's candidate name")
    parser.add_argument("--publish", type=Path, help="copy manifest, summary and sheets here")
    args = parser.parse_args()
    out = args.out
    native = json.loads((out / "native-timed/report.json").read_text())
    browser = {
        lane: json.loads((out / "browser" / lane / "report.json").read_text())
        for lane in LANES
        if (out / "browser" / lane / "report.json").exists()
    }
    adapter = native["adapter"]
    manifest = {
        "label": args.label,
        "date": datetime.datetime.now(datetime.UTC).strftime("%Y-%m-%d"),
        "concept": "every image is a capture of actual output; no concept art or generated images",
        "seed": native["seed"],
        "resolution": native["resolution"],
        "preset": {
            "quality": native["scene"]["quality"],
            "light": native["scene"].get("light"),
            "atmosphere": native["scene"].get("atmosphere"),
            "ev100": native["scene"].get("ev100"),
            "hour": native["scene"]["hour"],
            "grass": native["meadow"].get("grass"),
            "degradations": native["scene"]["degradations"],
        },
        "cameras": {
            "flight": "worldgen_core::river_route, 1800 frames at 60 fps; stills at "
            + ", ".join(f"{name} {frame}" for name, frame in zip(FLIGHT, (180, 720, 1440, 1740))),
            "views": [
                {key: view[key] for key in ("name", "pose", "subject", "nearby")}
                for view in native["acceptance"]["views"]
            ],
        },
        "pins": pins(),
        "hardware": {
            "gpu": adapter["name"],
            "driver": adapter["driverInfo"],
            "nativeBackend": adapter["backend"],
            "cpu": cpu_model(),
            "kernel": platform.release(),
            "browser": next((r.get("browserVersion") for r in browser.values()), None),
            "browserDevices": {lane: r.get("lane", {}).get("device") for lane, r in browser.items()},
        },
        "sameSeed": native["sameSeed"],
        "native": {
            "startupMs": native["initialLoad"]["wallMs"],
            "cpuMs": quantiles(native["frames"]["cpuMs"]),
            "gpuMs": quantiles(native["frames"]["gpuMs"]),
            "draws": quantiles(native["frames"]["draws"]),
            "visibleInstances": quantiles(native["frames"]["visibleInstances"]),
            "triangles": quantiles(native["frames"]["submittedTriangles"]),
            "uploadChunkMs": quantiles(native["streaming"]["uploadChunkMs"]),
            "framesWithMissingChunks": native["frames"]["framesWithMissingChunks"],
            "processVramPeakMiB": native["memory"]["processVramPeakMiB"],
            "rssHighWaterKiB": native["memory"]["rssHighWaterKiB"],
            "views": {
                view["name"]: {
                    "gpuMs": quantiles(view["gpuMs"], ("median", "p95")),
                    "cpuMs": quantiles(view["cpuMs"], ("median", "p95")),
                    "draws": view["draws"],
                    "visibleInstances": view["visibleInstances"],
                    "triangles": view["triangles"],
                    "shadowTriangles": view["shadowTriangles"],
                    "meadowPatches": view["meadowPatches"],
                }
                for view in native["acceptance"]["views"]
            },
        },
        "browser": {
            lane: {
                "startupMs": report.get("startupMs"),
                "intervalMs": report["intervalMs"],
                "cpuMs": report["cpuMs"],
                "draws": report["draws"],
                "framesMissingChunks": report["framesMissingChunks"],
                "longFrames": report["longFrames"],
                "uploads": report["uploads"],
                "gpuMemoryMiB": report.get("gpuMemoryMiB"),
                "stills": {
                    still["name"]: {k: v for k, v in (still.get("measure") or {}).items()}
                    for still in report["stills"]
                },
            }
            for lane, report in browser.items()
        },
    }
    (out / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")

    def view_cell(lane, name):
        if lane == "native":
            view = manifest["native"]["views"].get(name)
            return f"{view['gpuMs']['median']:.2f} / {view['gpuMs']['p95']:.2f}" if view else "–"
        still = manifest["browser"].get(lane, {}).get("stills", {}).get(name, {})
        gpu = still.get("gpuMs")
        return f"{gpu:.2f}" if gpu is not None else f"wall {still.get('wallMs', 0):.1f}"

    lines = [
        f"Scene acceptance ({args.label}, {manifest['date']}): seed `{manifest['seed']}`, "
        f"{manifest['resolution'][0]} × {manifest['resolution'][1]}, quality {manifest['preset']['quality']}, "
        f"light {manifest['preset'].get('light') or 'day clock'}, hour {manifest['preset']['hour']}, {manifest['hardware']['gpu']} ({manifest['hardware']['driver']}).",
        "",
        "| GPU ms at the view | " + " | ".join(VIEWS) + " |",
        "| --- |" + " --- |" * len(VIEWS),
        "| native (median / p95 of 120 frames) | "
        + " | ".join(view_cell("native", name) for name in VIEWS) + " |",
    ]
    for lane in browser:
        lines.append(
            f"| {lane} (median of 120 frames) | "
            + " | ".join(view_cell(lane, name) for name in VIEWS) + " |"
        )
    (out / "summary.md").write_text("\n".join(lines) + "\n")
    print("\n".join(lines))

    lane_dirs = [out / "native-capture/stills", *(out / "browser" / lane for lane in LANES)]
    sheet([[d / f"{name}.png" for name in VIEWS] for d in lane_dirs], out / "views.jpg")
    sheet([[d / f"{name}.png" for name in FLIGHT] for d in lane_dirs], out / "flight.jpg")
    if args.publish:
        args.publish.mkdir(parents=True, exist_ok=True)
        for name in ("manifest.json", "summary.md", "views.jpg", "flight.jpg"):
            shutil.copy(out / name, args.publish / name)


if __name__ == "__main__":
    main()
