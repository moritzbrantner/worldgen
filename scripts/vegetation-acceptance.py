"""Check timed native river reports against the vegetation budgets in docs/grass-lab.md."""
import argparse
import json
import math
from pathlib import Path


def positive(value, name):
    if type(value) not in (int, float) or not math.isfinite(value) or value <= 0:
        raise ValueError(f"missing or invalid {name}")
    return value


def measure(report, source):
    frames, meadow, forest = report["frames"], report["meadow"], report["forest"]
    if report["run"] != "timed" or report["source"] != "riverWorld" or report["studio"] is not None:
        raise ValueError("use a timed river route without preview objects")
    if meadow.get("source") != source or meadow["grass"] == "off" or forest.get("source") != "kits":
        raise ValueError(f"expected forest kits and {source} grass")
    count = positive(report["routeFrames"], "frame count")
    if frames["gpuTimedFrames"] != count or any(frames[k]["count"] != count for k in ("gpuMs", "cpuMs")):
        raise ValueError("incomplete frame timings")
    views = {v["name"]: v for v in report["acceptance"]["views"]}
    if not {"grass", "landscape"} <= views.keys() or not sum(forest["views"]["grass"]["levels"]):
        raise ValueError("missing vegetation views")
    costs = {
        "forestInstances": sum(forest["views"]["grass"]["levels"]),
        "drawsP95": frames["draws"]["p95"],
        "forestUploadBytes": forest["uploadBytes"],
        "meadowAtlasBytes": meadow["atlasBytes"],
        "forestLoadMs": forest["loadMs"],
        "meadowLoadMs": meadow["loadMs"],
        "cpuP95Ms": frames["cpuMs"]["p95"],
        "gpuP95Ms": frames["gpuMs"]["p95"],
        "trianglesP95": frames["submittedTriangles"]["p95"],
        "shadowTrianglesP95": frames["shadowTriangles"]["p95"],
    }
    if source == "field":
        # The indirect blade strips are separate from submitted mesh triangles.
        blades = views["grass"]["grassBlades"]
        if any(type(blades[k]) is not int or blades[k] < 0 for k in ("near", "far")):
            raise ValueError("invalid grass counters")
        costs["bladeVertices"] = 15 * blades["near"] + 7 * blades["far"]
        costs["blades"] = blades["near"] + blades["far"]
    else:
        costs["patches"] = views["grass"]["meadowPatches"]
    return {name: positive(value, name) for name, value in costs.items()}


def check(report, budget):
    source = report["meadow"]["source"]
    if (report["resolution"] != budget["resolution"] or report["scene"]["quality"] != budget["quality"]
            or report["meadow"]["grass"] != budget["grass"] or report["seed"] != budget["seed"]
            or report["routeFrames"] != budget["frames"] or report["routeFps"] != budget["fps"]):
        raise ValueError("route does not match the budget preset")
    costs = measure(report, source)
    limits = dict(budget["max"], **budget["sources"][source]["max"])
    limits["gpuP95Ms"] = limits["cpuP95Ms"] = 1000 / budget["fps"]
    failures = [f"{k} above {v}" for k, v in limits.items() if costs[k] > positive(v, k)]
    for key, floor in budget["sources"][source]["min"].items():
        if costs[key] < positive(floor, key):
            failures.append(f"{key} below {floor}")
    return {"source": source, "costs": costs, "failures": failures}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reports", nargs="+", type=Path)
    parser.add_argument("--budget", type=Path, default=Path(__file__).with_suffix(".json"))
    args = parser.parse_args()
    budget = json.loads(args.budget.read_text())
    results = {}
    for path in args.reports:
        try:
            results[str(path)] = check(json.loads(path.read_text()), budget)
        except (ValueError, KeyError, TypeError) as error:
            parser.error(f"{path} rejected ({error})")
    missing = set(budget["sources"]) - {result["source"] for result in results.values()}
    print(json.dumps(results, indent=2))
    if missing:
        parser.error(f"missing runs for {sorted(missing)}")
    if any(result["failures"] for result in results.values()):
        raise SystemExit(1)


if __name__ == "__main__":
    main()
