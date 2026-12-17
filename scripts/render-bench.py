"""Collect and compare Worldgen's existing timed routes. See docs/render-bench.md."""
import argparse
import csv
import hashlib
import importlib
import json
import math
import os
import re
from pathlib import Path
import subprocess
import sys
from urllib.request import urlopen

sys.dont_write_bytecode = True
scene = importlib.import_module("scene-acceptance")
vegetation = importlib.import_module("vegetation-acceptance")
ROOT = scene.ROOT
WEB = ROOT / "apps/web-three"
PLAN = json.loads(Path(__file__).with_suffix(".json").read_text())
BUDGET = json.loads((ROOT / "scripts/vegetation-acceptance.json").read_text())


ROUTES = list(PLAN["cases"])
for lane in scene.LANES:
    for route, seconds in [("orbit", 16), ("reverse", 12)]:
        PLAN["cases"][f"{lane}-{route}"] = {"lane": lane, "route": route, "seconds": seconds}


def selected_plan(names):
    return {**PLAN, "cases": {name: PLAN["cases"][name] for name in names}}


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def write(path, data):
    path.write_text(json.dumps(data, indent=2, allow_nan=False) + "\n")


def command(case, directory, binary, url):
    lane = case["lane"]
    if "route" in case:
        return ["uv", "run", "--offline", "--with", "playwright", "python", "-B",
                "apps/web-three/scripts/player-bench.py", "--url", url, "--lane", lane,
                "--out", str(directory), "--route", case["route"], "--seconds", str(case["seconds"])]
    if lane != "native":
        # Read the placed roots after timing each WebGPU still (#244).
        if lane == "webgpu" and case["grass"] == "field":
            url += "?grassProbe=1"
        return ["uv", "run", "--offline", "--with", "playwright", "python",
                "apps/web-three/scripts/river-route.py", "--url", url,
                "--out", str(directory), "--lanes", lane, "--grass", BUDGET["grass"],
                "--grass-source", case["grass"], "--view=" + PLAN["view"]]
    args = [str(binary), "--route", str(directory), "--workers", str(PLAN["workers"]),
            "--size", "x".join(map(str, BUDGET["resolution"]))]
    if "valley" in case:
        return args + ["--valley", case["valley"]]
    return args + ["--river", "--quality", BUDGET["quality"], "--seed", BUDGET["seed"],
                   "--grass", BUDGET["grass"], "--grass-source", case["grass"],
                   "--view", PLAN["view"], "--no-pipeline-cache"]


def collect(out, names, binary, url, resume=False):
    require(len(names) == len(set(names)), "duplicate cases")
    kit_root = WEB / "public/kits"
    kits = {p.parent.name: digest(p) for p in sorted(kit_root.glob("*/manifest.json"))}
    if not kits or os.getenv("WORLDGEN_KIT_ROOT"):
        raise ValueError("use the fetched Worldgen public kits without overrides")
    if any(PLAN["cases"][n]["lane"] != "native" for n in names):
        if not url or "?" in url or "#" in url:
            raise ValueError("supply --url for the local Vite preview without query overrides")
        with urlopen(url, timeout=10) as response:
            require(response.read() == (WEB / "dist/index.html").read_bytes(),
                    "preview does not match the local production index")
        for kit, sha in kits.items():
            if digest(WEB / "dist/kits" / kit / "manifest.json") != sha:
                raise ValueError(f"rebuild browser assets for {kit}")
    spec = {
        "plan": selected_plan(names), "budget": BUDGET, "cases": names, "sources": scene.pins(),
        "kits": kits, "cpu": scene.cpu_model(),
        "desktopFilter": os.getenv("GPU_TIMING_IGNORE"),
        "gpu": subprocess.check_output(["nvidia-smi", "--query-gpu=name,driver_version",
                                        "--format=csv,noheader"], text=True).strip(),
    }
    if any(PLAN["cases"][n]["lane"] == "native" for n in names):
        spec["binarySha256"] = digest(binary)
    if resume:
        require(json.loads((out / "inputs.json").read_text()) == spec,
                "inputs changed since interrupted run")
    else:
        out.mkdir(parents=True, exist_ok=False)
        write(out / "inputs.json", spec)
    for i in range(PLAN["rounds"]):
        for name in (names if i % 2 == 0 else reversed(names)):
            directory = out / str(i + 1) / name
            if resume and directory.exists():
                measure(directory, PLAN["cases"][name])
                continue
            directory.mkdir(parents=True)
            args = command(PLAN["cases"][name], directory, binary, url)
            print(f"Round {i + 1}: {name}", flush=True)
            write(directory / "command.json", args)
            with (directory / "run.log").open("w") as log:
                subprocess.run(["heavy", "--gpu", "bash", "../render-engine/scripts/gpu-timing.sh",
                                "run", "--", "timeout", "360", *args], cwd=ROOT, stdout=log,
                               stderr=subprocess.STDOUT, check=True)
            measure(directory, PLAN["cases"][name])


def check_lease(directory):
    log = (directory / "run.log").read_text()
    if "gpu-timing: clean" not in log or "CONTAMINATED" in log:
        raise ValueError(f"contaminated or unverified timing in {directory}/run.log")


def require(ok, message):
    if not ok:
        raise ValueError(message)


def check_browser_work(row, frame):
    """WebGPU splits the full CPU timer. WebGL also has work between stages."""
    gpu = "composeMs" in row or "encodeMs" in row
    if not gpu and "renderMs" not in row:
        return  # Archived WebGPU frames have only the total.
    fields = ("composeMs", "prepareMs", "encodeMs") if gpu else ("applyMs", "prepareMs", "renderMs")
    parts = [float(row.get(key) or "nan") for key in fields]
    require(all(math.isfinite(x) and x >= 0 for x in parts), f"invalid stage at frame {frame}")
    residual = float(row["cpuMs"]) - sum(parts)
    require(residual >= -1e-6 and (not gpu or residual <= 1e-6),
            f"CPU stages disagree at frame {frame}")
    if gpu:
        for key in ("instanceUploads", "uploadBytes"):
            require((row.get(key) or "").isdecimal(), f"bad {key} at frame {frame}")


def validate_frames(path, native):
    # The browser route CSV contains one sample per pose. Animation intervals
    # include intervening callbacks too, so use the report for their quantiles.
    columns = ["cpu_ms", "gpu_ms"] if native else ["cpuMs", "intervalMs"]
    count = 0
    cpu = []
    missing = fallback = visible = cache = 0
    with path.open() as stream:
        for i, row in enumerate(csv.DictReader(stream)):
            require(int(row["frame"]) == i, f"out of order or missing frame {i}")
            for key in [*columns, "draws", "triangles"]:
                value = float(row[key])
                require(math.isfinite(value) and value >= 0, f"bad {key} at {i}")
            cpu.append(float(row[columns[0]]))
            missing += int(row["missing_chunks" if native else "missing"]) > 0
            fallback += int(row["fallback_chunks" if native else "fallbackChunks"]) > 0
            if not native:
                check_browser_work(row, i)
                visible = max(visible, int(row["activeSnapshots"]))
                cache = max(cache, int(row["cachedSnapshots"]))
            count += 1
    require(count == BUDGET["frames"], f"incomplete flight ({count} rows)")
    cpu.sort()
    data = {"poseCpuP99Ms": cpu[int(.99 * count)], "poseCpuMaxMs": cpu[-1],
            "fallbackFrames": fallback, "missingFrames": missing}
    if not native:
        data.update(maxVisible=visible, maxCache=cache)
    return data


def native_coverage(directory):
    """Check timed footprints separately from timings shared with older archives."""
    frames = json.loads((directory / "report.json").read_text())["frames"]
    with (directory / "frames.csv").open() as stream:
        rows = csv.DictReader(stream)
        keys = {"uncovered_chunks", "absent_chunks", "resident_chunks"}
        if not keys.intersection(rows.fieldnames) and "framesWithUncoveredChunks" not in frames:
            return None
        require(keys.issubset(rows.fieldnames), "incomplete terrain coverage trace")
        uncovered = absent = peak = 0
        for i, row in enumerate(rows):
            gaps, near, resident = (int(row[k]) for k in
                                    ("uncovered_chunks", "absent_chunks", "resident_chunks"))
            require(min(gaps, near) >= 0 and resident >= int(row["shown_chunks"]) > 0,
                    f"invalid terrain coverage at {i}")
            uncovered += gaps > 0
            absent += near > 0
            peak = max(peak, resident)
    require((uncovered, absent, peak) == (frames["framesWithUncoveredChunks"],
            frames["framesWithoutNearChunks"], frames["maxResidentChunks"]),
            "terrain coverage report and CSV disagree")
    return {"uncoveredFrames": uncovered, "withoutNearFrames": absent, "maxResident": peak}


def native_metrics(r, case):
    frames = r["frames"]
    count = BUDGET["frames"]
    require(r["adapter"]["timestampQueries"], "missing timestamp support")
    require(r["run"] == "timed" and r["mode"] == "lod" and r["resolution"] == BUDGET["resolution"]
            and r["workers"] == PLAN["workers"] and r["routeFps"] == BUDGET["fps"]
            and r["routeFrames"] == count, "wrong native preset")
    require(frames["gpuTimedFrames"] == frames["cpuMs"]["count"] == frames["gpuMs"]["count"] == count,
            "incomplete native timings")
    metrics = {
        "cpuP95Ms": frames["cpuMs"]["p95"], "gpuP95Ms": frames["gpuMs"]["p95"],
        "drawsP95": frames["draws"]["p95"], "trianglesP95": frames["submittedTriangles"]["p95"],
        "missingFrames": frames["framesWithMissingChunks"],
        "uploadP95Ms": r["streaming"]["uploadChunkMs"]["p95"],
        "requestP95Ms": r["streaming"]["requestToResidentMs"]["p95"],
        "initialLoadMs": r["initialLoad"]["wallMs"], "warmUpMs": r["warmUp"]["ms"],
        "rssHighWaterKiB": r["memory"]["rssHighWaterKiB"],
        "residentUploadBytes": r["memory"]["peakResidentUploadBytes"],
    }
    for key, ms in frames["gpuPassMs"].items():
        metrics[f"pass.{key}.medianMs"] = ms
    if "valley" in case:
        require(r["source"] == "geologicalValley" and r["tier"] == case["valley"]
                and r["seed"] == "geological valley", "wrong valley scene")
        return metrics, [], r["adapter"]
    require(r["meadow"]["source"] == case["grass"] and r["scene"]["antiAliasing"] == "taa"
            and r["scene"]["light"] == "daylight" and r["farTerrain"], "wrong river scene")
    result = vegetation.check(r, BUDGET)
    metrics.update(result["costs"])
    views = r["acceptance"]["views"]
    require([v["name"] for v in views] == scene.VIEWS + ["view"], "missing native views")
    x, z, yaw, pitch = map(float, PLAN["view"].split(","))
    pose = views[-1]["pose"]
    require(pose["position"][::2] == [x, z]
            and math.isclose(pose["yaw"], math.radians(yaw), abs_tol=1e-5)
            and math.isclose(pose["pitch"], math.radians(pitch), abs_tol=1e-5), "wrong forest pose")
    for v in views:
        require(v["frames"] == v["gpuMs"]["count"] == v["cpuMs"]["count"] == 120,
                "incomplete native view")
        # Native close views include arrival work. Keep their median separate from flight p95.
        name = "forest" if v["name"] == "view" else v["name"]
        metrics[f"{name}.viewGpuMs"] = v["gpuMs"]["median"]
        metrics[f"{name}.viewCpuMs"] = v["cpuMs"]["median"]
    return metrics, result["failures"], r["adapter"]


def browser_device(r, case):
    lane = r["lane"]
    require(lane["backend"] == case["lane"] and r["viewport"] == BUDGET["resolution"]
            and r["pixelRatio"] == 1
            and lane["scene"]["quality"] == BUDGET["quality"], "wrong browser preset")
    require(not (r["pageErrors"] or lane["failed"] or lane["lost"] or lane.get("gpuErrors")),
            "browser or GPU errors")
    device = lane["device"]
    return {"browser": r["browserVersion"], "backend": device.get("backend"),
            "renderer": device.get("renderer"), "capabilities": device["capabilities"]}


def browser_metrics(r, case):
    device = browser_device(r, case)
    require(r["backend"] == case["lane"] and r["seed"] == BUDGET["seed"]
            and r["frames"] == BUDGET["frames"], "wrong browser flight")
    metrics = {
        "cpuP95Ms": r["cpuMs"]["p95"], "intervalP95Ms": r["intervalMs"]["p95"],
        "drawsP95": r["draws"]["p95"], "trianglesP95": r["triangles"]["p95"],
        "missingFrames": r["framesMissingChunks"], "longFrames": r["longFrames"],
        "uploadP95Ms": r["uploads"]["ms"]["p95"], "startupMs": r["startupMs"],
    }
    require([s["name"] for s in r["stills"]] == scene.FLIGHT + scene.VIEWS + ["view"],
            "missing browser views")
    for still in r["stills"]:
        m = still["measure"]
        require(m["frames"] == 120 and still["forest"]["source"] == "kits"
                and still["meadow"]["quality"] == BUDGET["grass"]
                and bool(still["meadow"].get("field")) == (case["grass"] == "field"),
                "wrong browser layers or timing count")
        name = "forest" if still["name"] == "view" else still["name"]
        if case["lane"] == "webgpu":
            metrics[f"{name}.viewGpuMs"] = m["gpuMs"]
        else:
            metrics[f"{name}.viewWallMs"] = m["wallMs"]
    return metrics, [], device


def player_metrics(directory, case):
    r = json.loads((directory / "report.json").read_text())
    require(r["route"] == case["route"], "wrong player route")
    device = browser_device(r, case)
    require(r["lane"]["scene"]["forest"]["source"] == "kits"
            and r["lane"]["meadow"]["quality"] == BUDGET["grass"]
            and r["lane"]["meadow"]["field"], "wrong player layers")
    with (directory / "frames.csv").open() as stream:
        frames = list(csv.DictReader(stream))
    require(len(frames) >= 60 and all(int(row["frame"]) == i for i, row in enumerate(frames)),
            "incomplete player sample")

    def values(key):
        numbers = [float(row[key]) for row in frames]
        require(all(math.isfinite(x) for x in numbers), f"invalid {key}")
        return numbers

    def p95(key):
        data = sorted(values(key))
        require(data[0] >= 0 and data[int(len(data) * .95)] > 0, f"invalid {key}")
        return data[int(len(data) * .95)]

    intervals = values("intervalMs")
    elapsed = sum(intervals)
    require(-.01 <= elapsed - case["seconds"] * 1000 <= max(intervals) + .01
            and len(r["diagnostics"]) >= case["seconds"] * 2,
            "incomplete player duration or HUD counters")
    x, z = values("x"), values("z")
    distance = sum(math.hypot(x[i] - x[i - 1], z[i] - z[i - 1]) for i in range(1, len(frames)))
    if case["route"] == "orbit":
        require(distance < 1 and len(set(values("draws"))) > 1, "orbit moved or view stayed static")
    elif case["route"] == "reverse":
        # The default player looks down -Z. A long one-way slide is not a reversal.
        steps = [b - a for a, b in zip(z, z[1:])]
        require(sum(max(0, d) for d in steps) > 10 and sum(max(0, -d) for d in steps) > 10,
                "player blocked or failed to reverse")
    else:
        require(distance > 10, "player blocked, cannot treat a stationary view as traversal")
    visible, desired, cache, queue, colliders = zip(*r["diagnostics"])
    require(all(type(v) is int and v >= 0 for row in r["diagnostics"] for v in row)
            and max(visible) > 0 and max(colliders) > 0, "invalid streaming diagnostics")
    warnings = []
    for key, counts, cap in [("active", visible, 49), ("cache", cache, 96), ("colliders", colliders, 9)]:
        if max(counts) > cap:
            warnings.append(f"{key} above {cap}")
    return {
        "intervalP95Ms": p95("intervalMs"), "cpuP95Ms": p95("cpuMs"),
        "drawsP95": p95("draws"), "trianglesP95": p95("triangles"),
        "longFrames": sum(ms > 50 for ms in intervals), "pathMetres": distance,
        "maxVisible": max(visible), "maxDesired": max(desired), "maxCache": max(cache),
        "maxQueue": max(queue), "maxColliders": max(colliders), "callbacks": len(frames),
    }, warnings, device


def measure(directory, case):
    check_lease(directory)
    if "route" in case:
        return player_metrics(directory, case)
    native = case["lane"] == "native"
    if not native:
        directory = directory / case["lane"]
    counters = validate_frames(directory / "frames.csv", native)
    report = json.loads((directory / "report.json").read_text())
    metrics, failures, device = (native_metrics if native else browser_metrics)(report, case)
    require(metrics["missingFrames"] == counters["missingFrames"], "report and CSV disagree")
    metrics.update(counters)
    if not native and (metrics["maxVisible"] > 49 or metrics["maxCache"] > 96):
        failures.append("browser chunk budget exceeded")
    for key, value in metrics.items():
        require(type(value) in (float, int) and math.isfinite(value) and value >= 0, f"invalid {key}")
        if key not in ("missingFrames", "fallbackFrames", "longFrames", "uploadP95Ms") and not key.startswith("pass."):
            require(value > 0, f"empty {key}")
    return metrics, failures, device


def grass_coverage(stills, previous=None):
    """Check cold repeats on the same device, never hashes across devices or builds."""
    roots = {}
    for still in stills:
        name = still["name"]
        frame = still["frame"]
        expected = (BUDGET["frames"] if frame is None else frame) / 60
        require(still.get("sceneSeconds") == expected, f"{name}: wrong capture clock")
        sample = still["measure"].get("grassRoots")
        require(isinstance(sample, dict) and type(sample.get("count")) is int
                and sample["count"] > 0 and isinstance(sample.get("fnv1a64"), str)
                and re.fullmatch("[0-9a-f]{16}", sample["fnv1a64"]),
                f"{name}: missing placed grass roots")
        if previous is not None:
            require(previous.get(name) == sample, f"{name}: placed grass roots changed across rounds")
        roots[name] = sample
    return roots


def camera_poses(directory, case):
    """Pin measured views. Old browser archives carry only still names."""
    if "valley" in case or "route" in case:
        return None
    if case["lane"] == "native":
        views = json.loads((directory / "report.json").read_text())["acceptance"]["views"]
        poses = {v["name"]: [*v["pose"]["position"], v["pose"]["yaw"], v["pose"]["pitch"]]
                 for v in views}
    else:
        views = json.loads((directory / case["lane"] / "report.json").read_text())["stills"]
        if not any("cameraPose" in v for v in views):
            return None
        poses = {v["name"]: v.get("cameraPose") for v in views}
    require(all(isinstance(p, list) and len(p) == 5 and
                all(type(n) in (float, int) and math.isfinite(n) for n in p)
                for p in poses.values()), "invalid camera pose")
    return poses


def summarize(out):
    spec = json.loads((out / "inputs.json").read_text())
    require(spec["plan"] == selected_plan(spec["cases"]) and spec["budget"] == BUDGET,
            "preset changed since capture")
    require(spec["cases"] and len(set(spec["cases"])) == len(spec["cases"]), "invalid case selection")
    result = {"inputs": spec, "results": {}}
    for name in spec["cases"]:
        samples, warnings = {}, set()
        roots = None
        coverage = []
        for i in range(PLAN["rounds"]):
            directory = out / str(i + 1) / name
            costs, failures, device = measure(directory, PLAN["cases"][name])
            if i:
                require(device == first_device and costs.keys() == samples.keys(),
                        f"{name}: device or metric set changed across rounds")
            else:
                first_device = device
            case = PLAN["cases"][name]
            poses = camera_poses(directory, case)
            if i:
                require(poses == cameras, f"{name}: cameras changed across rounds")
            else:
                cameras = poses
            if case["lane"] == "native":
                trace = native_coverage(directory)
                if trace is not None:
                    coverage.append(trace)
                    if trace["uncoveredFrames"]:
                        warnings.add("uncovered terrain")
                    if "valley" not in case and trace["maxResident"] > 96:
                        warnings.add("native world cache budget exceeded")
            if case["lane"] == "webgpu" and case.get("grass") == "field":
                # Old archives did not request root readback. Never mix the two formats.
                command_args = json.loads((directory / "command.json").read_text())
                probed = any("?grassProbe=1" in arg for arg in command_args)
                require(not i or probed == (roots is not None), "mixed grass probe settings")
                if probed:
                    report = json.loads((directory / "webgpu/report.json").read_text())
                    roots = grass_coverage(report["stills"], roots)
            warnings.update(failures)
            for key, value in costs.items():
                samples.setdefault(key, []).append(round(value, 3))
        for key in ("cpuP95Ms", "gpuP95Ms", "intervalP95Ms"):
            if key in samples and max(samples[key]) > 1000 / BUDGET["fps"]:
                warnings.add(f"{key} over frame budget")
        result["results"][name] = {
            "device": first_device, "samples": samples, "warnings": sorted(warnings),
        }
        if cameras is not None:
            result["results"][name]["cameras"] = cameras
        if coverage:
            require(len(coverage) == PLAN["rounds"], "mixed terrain coverage formats")
            result["results"][name]["coverage"] = coverage
        if roots is not None:
            result["results"][name]["grassRoots"] = roots
    return result


def compare(reference, candidate, allow_kit_changes=False):
    a, b = reference["inputs"], candidate["inputs"]
    for field in ("plan", "budget", "cpu", "gpu"):
        require(a[field] == b[field], f"incomparable {field}")
    changed = sorted(k for k in a["kits"].keys() | b["kits"].keys()
                     if a["kits"].get(k) != b["kits"].get(k))
    require(not changed or allow_kit_changes, f"kit changes require --allow-kit-changes: {changed}")
    require(candidate["results"] and reference["results"].keys() == candidate["results"].keys(),
            "case set changed")
    deltas, regressions = {}, []
    for name, result in candidate["results"].items():
        old = reference["results"][name]
        require(result.get("cameras") == old.get("cameras"),
                f"{name}: cameras differ, capture a fresh matching reference")
        require(result["device"] == old["device"], f"{name}: incomparable device or browser")
        require(result["samples"].keys() == old["samples"].keys(), f"{name}: metric set changed")
        deltas[name] = {}
        for key, values in result["samples"].items():
            before = old["samples"][key]
            for series in (before, values):
                require(len(series) == PLAN["rounds"] and all(
                    type(v) in (float, int) and math.isfinite(v) and v >= 0 for v in series),
                    f"{name}: invalid series for {key}")
            deltas[name][key] = round(min(values) - min(before), 3)
            limit = PLAN["limits"].get(key.split(".")[-1])
            if limit:
                relative, floor = limit
                # A repeatable slowdown must clear the entire observed noise range.
                if min(values) - max(before) > max(floor, max(before) * relative):
                    regressions.append(f"{name}/{key}")
    return {"changedKits": changed, "bestDeltas": deltas, "regressions": regressions,
            "desktopFilterChanged": a["desktopFilter"] != b["desktopFilter"]}


def table(result):
    rows = ["# Rendering benchmark", "",
            f'{result["inputs"]["gpu"]} · {result["inputs"]["cpu"]}', "",
            "Each cell shows the fastest and slowest run. Times are milliseconds.", "",
            "| Case | CPU p95 | GPU p95 | Browser interval p95 | Draws p95 | Triangles p95 | Missing frames |",
            "|---|---:|---:|---:|---:|---:|---:|"]

    def span(values):
        return f"{min(values):,}–{max(values):,}" if values else "—"

    for name, case in result["results"].items():
        keys = ("cpuP95Ms", "gpuP95Ms", "intervalP95Ms", "drawsP95", "trianglesP95", "missingFrames")
        rows.append(f"| {name} | " + " | ".join(span(case["samples"].get(k)) for k in keys) + " |")
    for name, case in result["results"].items():
        rows.extend(["", f"## {name}", "", *[f"- {s}" for s in case["warnings"]], "",
                     "| Metric | Range |", "|---|---:|"])
        rows.extend(f"| {k} | {span(v)} |" for k, v in case["samples"].items())
        if case.get("coverage"):
            for key in case["coverage"][0]:
                rows.append(f"| {key} | {span([r[key] for r in case['coverage']])} |")
    return "\n".join(rows) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--url", help="Vite preview URL of the production build")
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/worldgen-wgpu-viewer")
    parser.add_argument("--cases", nargs="+", choices=list(PLAN["cases"]), default=ROUTES)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--resume", action="store_true", help="reuse verified rounds with identical inputs")
    mode.add_argument("--report-only", action="store_true", help="recheck existing raw rounds")
    parser.add_argument("--baseline", type=Path, help="previous summary.json")
    parser.add_argument("--allow-kit-changes", action="store_true")
    parser.add_argument("--strict", action="store_true", help="fail also on absolute budget misses")
    args = parser.parse_args()
    out = args.out.resolve()
    try:
        if args.baseline:
            require(args.baseline.resolve() != out / "summary.json", "baseline must be a separate file")
            baseline = json.loads(args.baseline.read_text())
        if not args.report_only:
            collect(out, args.cases, args.binary.resolve(), args.url, args.resume)
        result = summarize(out)
        write(out / "summary.json", result)
        (out / "summary.md").write_text(table(result))
        print(table(result).split("\n## ")[0])
        for name, case in result["results"].items():
            for warning in case["warnings"]:
                print(f"{name}: {warning}")
        if args.baseline:
            comparison = compare(baseline, result, args.allow_kit_changes)
            write(out / "comparison.json", comparison)
            if comparison["desktopFilterChanged"]:
                print("Desktop process filters differ. Review both inputs before interpreting timings.")
            print("Regressions:", comparison["regressions"])
            if comparison["regressions"]:
                return 1
        if args.strict and any(c["warnings"] for c in result["results"].values()):
            return 1
    except (OSError, ValueError, KeyError, TypeError, subprocess.CalledProcessError) as error:
        parser.error(str(error))
    return 0


if __name__ == "__main__":
    sys.exit(main())
