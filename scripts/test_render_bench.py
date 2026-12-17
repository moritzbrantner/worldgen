"""CPU-only controls for the report gate. Run from the repository root with unittest."""
import importlib
import tempfile
import unittest
from copy import deepcopy
from pathlib import Path

bench = importlib.import_module("render-bench")


def summary(values):
    return {
        "inputs": {"plan": bench.PLAN, "budget": bench.BUDGET, "cpu": "test", "gpu": "test",
                   "kits": {"trees": "a"}, "desktopFilter": None},
        "results": {"test": {"device": {"browser": "v1"}, "samples": values}},
    }


class Comparison(unittest.TestCase):
    def test_moved_cameras_require_a_fresh_reference(self):
        old = summary({"cpuP95Ms": [2, 2]})
        new = deepcopy(old)
        new["results"]["test"]["cameras"] = {"house": [1, 2, 3, 0, 0]}
        with self.assertRaisesRegex(ValueError, "camera"):
            bench.compare(old, new)
        self.assertEqual(bench.compare(new, new)["regressions"], [])
        old = deepcopy(new)
        old["results"]["test"]["cameras"]["house"][3] = 0.1
        with self.assertRaisesRegex(ValueError, "camera"):
            bench.compare(old, new)

    def test_noise_and_overlapping_ranges_do_not_fail(self):
        before = summary({"cpuP95Ms": [2, 2.2], "drawsP95": [100, 140]})
        after = summary({"cpuP95Ms": [2.9, 3.2], "drawsP95": [130, 170]})
        self.assertEqual(bench.compare(before, after)["regressions"], [])

    def test_both_flight_and_view_regressions_fail(self):
        before = summary({"drawsP95": [300, 310], "forest.viewGpuMs": [4, 5]})
        after = summary({"drawsP95": [370, 375], "forest.viewGpuMs": [6, 8]})
        self.assertEqual(bench.compare(before, after)["regressions"],
                         ["test/drawsP95", "test/forest.viewGpuMs"])

    def test_changed_kit_requires_explicit_comparison(self):
        before = summary({"cpuP95Ms": [2, 3]})
        after = deepcopy(before)
        after["inputs"]["kits"]["trees"] = "b"
        with self.assertRaisesRegex(ValueError, "kit changes"):
            bench.compare(before, after)
        self.assertEqual(bench.compare(before, after, True)["changedKits"], ["trees"])

    def test_reject_incompatible_settings_and_incomplete_data(self):
        before = summary({"cpuP95Ms": [2, 3]})
        for path, replacement in [
            (("inputs", "gpu"), "different"),
            (("results", "test", "device"), {"browser": "v2"}),
            (("results", "test", "samples"), {"cpuP95Ms": [2]}),
            (("results", "test", "samples"), {"cpuP95Ms": [2, float("nan")]}),
            (("results",), {}),
        ]:
            after = deepcopy(before)
            field = after
            for key in path[:-1]:
                field = field[key]
            field[path[-1]] = replacement
            with self.assertRaises(ValueError):
                bench.compare(before, after)

    def test_a_covered_delay_and_an_exposed_cutout_are_distinct(self):
        with tempfile.TemporaryDirectory() as folder:
            out = Path(folder)
            csv = out / "frames.csv"
            csv.write_text("shown_chunks,absent_chunks,uncovered_chunks,resident_chunks\n"
                           "49,7,0,96\n49,0,1,95\n")
            bench.write(out / "report.json", {"frames": {"framesWithUncoveredChunks": 1,
                        "framesWithoutNearChunks": 1, "maxResidentChunks": 96}})
            self.assertEqual(bench.native_coverage(out), {"uncoveredFrames": 1,
                             "withoutNearFrames": 1, "maxResident": 96})
            csv.write_text(csv.read_text().replace("49,0,1", "49,0,0"))
            with self.assertRaisesRegex(ValueError, "coverage report and CSV disagree"):
                bench.native_coverage(out)

    def test_missing_and_duplicate_poses_fail_for_both_schemas(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "frames.csv"
            for native, keys in [(True, "cpu_ms,gpu_ms,missing_chunks,fallback_chunks"), (False, "cpuMs,intervalMs,missing,fallbackChunks,activeSnapshots,cachedSnapshots")]:
                text = f"frame,{keys},draws,triangles\n0," + "1," * len(keys.split(",")) + "10,20\n"
                path.write_text(text)
                with self.assertRaisesRegex(ValueError, "incomplete flight"):
                    bench.validate_frames(path, native)
                path.write_text(text + "0,1,2,3,4\n")
                with self.assertRaisesRegex(ValueError, "missing frame"):
                    bench.validate_frames(path, native)

    def test_browser_stage_times_account_for_rendering_work(self):
        gpu = dict(cpuMs="13.5", composeMs="1", prepareMs="2.5", encodeMs="10",
                   instanceUploads="24", uploadBytes="8192")
        gl = dict(cpuMs="14", applyMs="1", prepareMs="2.5", renderMs="10")
        for sample in [gpu, gl, {"cpuMs": "13.5"}]:  # also allow archived frames
            bench.check_browser_work(sample, 10)
        for sample in [dict(gpu, encodeMs="0"), dict(gpu, uploadBytes="-1"),
                       dict(gl, prepareMs="nan"), dict(gl, renderMs="14")]:
            with self.assertRaisesRegex(ValueError, "frame 10"):
                bench.check_browser_work(sample, 10)

    def test_contaminated_gpu_is_not_a_reference(self):
        with tempfile.TemporaryDirectory() as folder:
            (Path(folder) / "run.log").write_text("gpu-timing: CONTAMINATED")
            with self.assertRaisesRegex(ValueError, "contaminated"):
                bench.check_lease(Path(folder))

    def test_browser_view_cost_keeps_its_measurement_kind(self):
        for lane, key, wrong in [("webgpu", "viewGpuMs", "viewWallMs"),
                                 ("webgl2", "viewWallMs", "viewGpuMs")]:
            case = bench.PLAN["cases"][lane]
            report = {
                "backend": lane, "viewport": bench.BUDGET["resolution"], "pixelRatio": 1,
                "seed": bench.BUDGET["seed"], "frames": bench.BUDGET["frames"],
                "pageErrors": [], "browserVersion": "test", "framesMissingChunks": 0,
                "longFrames": 0, "uploads": {"ms": {"p95": 1}}, "startupMs": 1,
                "lane": {"backend": lane, "scene": {"quality": bench.BUDGET["quality"]},
                         "failed": None, "lost": None, "device": {"capabilities": {}}},
                "stills": [{"name": name, "measure": {"frames": 120, "gpuMs": 3, "wallMs": 8},
                            "forest": {"source": "kits"},
                            "meadow": {"field": {"tiles": 1}, "quality": bench.BUDGET["grass"]}}
                           for name in bench.scene.FLIGHT + bench.scene.VIEWS + ["view"]],
            }
            for metric in ("cpuMs", "intervalMs", "draws", "triangles"):
                report[metric] = {"p95": 10}
            metrics, _, _ = bench.browser_metrics(report, case)
            self.assertEqual(metrics["forest." + key], 3 if lane == "webgpu" else 8)
            self.assertNotIn("forest." + wrong, metrics)
            report["stills"].pop()
            with self.assertRaisesRegex(ValueError, "missing browser views"):
                bench.browser_metrics(report, case)

    def test_player_measurement_rejects_a_blocked_sprint(self):
        with tempfile.TemporaryDirectory() as folder:
            directory = Path(folder)
            bench.write(directory / "report.json", {
                "route": "reverse", "viewport": bench.BUDGET["resolution"], "pixelRatio": 1,
                "pageErrors": [], "browserVersion": "test", "diagnostics": [[49, 49, 96, 0, 9]] * 48,
                "lane": {"backend": "webgpu", "failed": None, "lost": None,
                         "scene": {"quality": "high", "forest": {"source": "kits"}},
                         "meadow": {"field": {"tiles": 1}, "quality": "medium"},
                         "device": {"capabilities": {}}},
            })
            text = "frame,intervalMs,cpuMs,draws,triangles,x,z\n"
            text += "".join(f"{i},10,4,50,10000,1,1\n" for i in range(1200))
            (directory / "frames.csv").write_text(text)
            with self.assertRaisesRegex(ValueError, "blocked"):
                bench.player_metrics(directory, bench.PLAN["cases"]["webgpu-reverse"])

    def test_root_coverage_requires_a_matching_clock_and_placement(self):
        stills = [
            {"name": name, "frame": frame, "sceneSeconds": seconds,
             "measure": {"grassRoots": {"count": 200, "fnv1a64": "1234567890abcdef"}}}
            for name, frame, seconds in [("low", 180, 3), ("rock", None, 30)]]
        original = bench.grass_coverage(stills)
        self.assertEqual(bench.grass_coverage(stills, original), original)
        changed = deepcopy(stills)
        changed[1]["measure"]["grassRoots"]["fnv1a64"] = "0123456789abcdef"
        with self.assertRaisesRegex(ValueError, "rock: placed grass roots changed"):
            bench.grass_coverage(changed, original)
        changed[1]["measure"]["grassRoots"] = None
        with self.assertRaisesRegex(ValueError, "missing placed"):
            bench.grass_coverage(changed)
        changed[1]["sceneSeconds"] = 31
        with self.assertRaisesRegex(ValueError, "wrong capture clock"):
            bench.grass_coverage(changed)
