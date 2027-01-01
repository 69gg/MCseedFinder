import argparse
import json
import subprocess
import tempfile
import unittest
from itertools import product
from pathlib import Path
from typing import Any
from unittest.mock import patch

from scripts import benchmark


class BenchmarkTests(unittest.TestCase):
    def archive(self, name: str) -> Path:
        path = benchmark.ROOT / "docs/benchmarks" / name
        if not path.is_file():
            self.skipTest(f"缺少本地归档 {name}")
        return path

    def test_warmup_excluded_from_fixed_window(self) -> None:
        name = "26.2_biome_near_heavy"
        attempts, _ = benchmark.SCENARIOS[name]
        for flags, count in [
            ([], attempts // 8),
            (["--warmup-seeds", "9"], 9),
            (["--no-warmup"], 0),
        ]:
            args = benchmark.parse_args(flags)
            stderr = (
                (f"Warmup: checked {count} seeds in 0.250000s\n" if count else "")
                + "Search backend: cpu\n"
                + f"Random search: random_seed=20270101, target 100000 matches, max {attempts} unique seeds\n"
                + f"Done: checked {attempts} seeds, found 0 matches in 1.000s ({attempts} seeds/s)\n"
            )
            proc = subprocess.CompletedProcess(["finder"], 1, "", stderr)
            with (
                patch.object(benchmark.subprocess, "run", return_value=proc),
                patch.object(benchmark.time, "monotonic", side_effect=[0.0, 1.5]),
            ):
                row = benchmark.run_case("finder", args, name)
            self.assertIn("--auto-tune=false", row["command"])
            self.assertIn(f"--warmup-seeds {count}" if count else "--warmup=false", row["command"])
            self.assertEqual(row["warmup_seeds"], count)
            self.assertEqual(row["wall_s"], 1.25 if count else 1.5)
            self.assertEqual(row["checked"], attempts)
            self.assertEqual(row["elapsed_s"], 1.0)
        with self.assertRaises(ValueError):
            benchmark.parse_warmup(stderr, 1)
        with patch("sys.stderr"), self.assertRaises(SystemExit):
            benchmark.parse_args(["--warmup-seeds", "0"])

    def test_suite_selection(self) -> None:
        self.assertEqual(benchmark.parse_args([]).suite, "core")
        combined: list[str] = []
        for suite, size in (("core", 8), ("isolated", 10), ("mixed", 6), ("latest", 5)):
            args = benchmark.parse_args(["--suite", suite])
            names = benchmark.SUITES[args.suite]
            self.assertEqual(len(names), size)
            combined.extend(names)
        self.assertEqual(tuple(combined), benchmark.SUITES["all"])
        self.assertEqual(len(set(combined)), len(combined))
        with patch("sys.stderr"), self.assertRaises(SystemExit) as invalid:
            benchmark.parse_args(["--suite", "unknown"])
        self.assertEqual(invalid.exception.code, 2)

    def test_all_cases_pin_the_named_release(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            args = benchmark.parse_args(["--suite", "all", "--out-dir", directory])
            for name in benchmark.SUITES[args.suite]:
                with self.subTest(name=name):
                    version = name.split("_", 1)[0]
                    _, flags, _ = benchmark.case_options(name, args)
                    self.assertEqual(flags.count("--mc-version"), 1)
                    self.assertEqual(flags[flags.index("--mc-version") + 1], version)
                    if "--config" in flags:
                        path = benchmark.ROOT / flags[flags.index("--config") + 1]
                        self.assertEqual(
                            json.loads(path.read_text(encoding="utf-8"))["version"], version
                        )

    def test_latest_biomes_and_structures(self) -> None:
        args = benchmark.parse_args(["--suite", "latest"])
        expected: dict[str, set[str]] = {
            "26.4.1_cross_dim_spawn_nether_end": {
                "blacksmith",
                "bastion_remnant",
                "fortress",
                "ship",
            },
            "26.4.1_ice_caves": {"ice_caves"},
            "26.4_ice_caves_abandoned_camp": {"ice_caves", "abandoned_camp"},
            "26.3_dappled_forest_abandoned_camp": {"dappled_forest", "abandoned_camp"},
            "26.2_sulfur_caves": {"sulfur_caves"},
        }
        self.assertEqual(benchmark.SUITES[args.suite], tuple(expected))
        for name, targets in expected.items():
            with self.subTest(name=name):
                attempts, flags, offload = benchmark.case_options(name, args)
                self.assertTrue(0 < attempts < benchmark.COUNT)
                if len(targets) == 1:
                    biome = next(iter(targets))
                    self.assertEqual(flags[2:], ["--biome-near", f"overworld:{biome}:512:-16"])
                    self.assertFalse(offload)
                else:
                    self.assertTrue(offload)
                    self.assertEqual(flags[2], "--config")
                    config = json.loads((benchmark.ROOT / flags[3]).read_text(encoding="utf-8"))
                    self.assertEqual(
                        {t for c in config["conditions"] for t in c["any_of"]}, targets
                    )

    def test_isolated_filters_and_gpu_fallback(self) -> None:
        args = benchmark.parse_args(["--suite", "isolated", "--backend", "rocm"])
        cpu_only = {
            "26.2_spawn_biome",
            "26.2_biome_near_mushroom",
            "26.2_stronghold_eyes",
            "1.7.10_biome_near_mushroom",
        }
        for name in benchmark.SUITES[args.suite]:
            with self.subTest(name=name):
                attempts, flags, offload = benchmark.case_options(name, args)
                self.assertTrue(0 < attempts < benchmark.COUNT)
                self.assertEqual(flags[:2], ["--mc-version", name.split("_")[0]])
                self.assertEqual(offload, name not in cpu_only)
                if name == "1.16.5_bastion_fortress":
                    self.assertEqual(
                        flags[2:],
                        [
                            "--structure-near",
                            "bastion_remnant:128",
                            "--structure-near",
                            "fortress:128",
                        ],
                    )
                else:
                    self.assertEqual(len(flags[2:]), 2)

    def test_mixed_configs_reverse_and_extend_the_same_window(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            args = benchmark.parse_args(["--suite", "mixed", "--out-dir", directory])
            configs: list[list[dict[str, Any]]] = []
            for name in benchmark.SUITES[args.suite]:
                attempts, flags, offload = benchmark.case_options(name, args)
                self.assertEqual(attempts, benchmark.MIXED_WINDOW)
                self.assertTrue(offload)
                self.assertEqual(flags[:3], ["--mc-version", "26.2", "--config"])
                data = json.loads(Path(flags[3]).read_text(encoding="utf-8"))
                self.assertEqual(data["version"], "26.2")
                configs.append(data["conditions"])
            cheap, expensive, *gradient = configs
            self.assertEqual(cheap, expensive[::-1])
            self.assertEqual(expensive[0]["type"], "biome_near")
            self.assertEqual(expensive[1]["any_of"], ["blacksmith"])
            self.assertEqual({c["anchor"] for c in cheap}, {"spawn", "nether_spawn", "end_gateway"})
            for n, conditions in enumerate(gradient, 2):
                self.assertEqual(conditions, gradient[-1][:n])
                self.assertEqual(len(conditions), n)
                self.assertGreaterEqual(len({c["anchor"] for c in conditions}), 2)

    @staticmethod
    def sample_report(tag: str, backend: str = "rocm") -> dict[str, Any]:
        row = {
            "name": "village",
            "actual_backend": backend,
            "checked": 100,
            "found": 1,
            "elapsed_s": 0.02,
            "seeds_per_second": 5089 if tag == "baseline" else 9115,
            "timings_s": {"CPU exact validation": 0.008, "overhead": 0.001},
            "gpu_retention": {"prefilter": {"percent": 10.0}},
        }
        fallback = {
            **row,
            "name": "26.2_biome_near_heavy",
            "actual_backend": "cpu",
            "timings_s": {},
            "gpu_retention": {},
        }
        return {
            "suite": "mcseed-finder",
            "tag": tag,
            "backend": backend,
            "threads": 2,
            "batch_size": 256,
            "random_seed": benchmark.SEED,
            "count": benchmark.COUNT,
            "results": [row, fallback],
        }

    def test_bottlenecks_and_matched_baseline(self) -> None:
        baseline = self.sample_report("baseline")
        report = self.sample_report("opt1_crossdim")
        rates = {
            benchmark.comparison_key(baseline, r): r["seeds_per_second"]
            for r in baseline["results"]
        }
        analysis = benchmark.analyze(report, rates)
        self.assertIsNone(analysis["order_comparison"])
        row = report["results"][0]
        info = analysis["bottlenecks"][row["name"]]
        self.assertAlmostEqual(info["speedup"], 9115 / 5089)
        self.assertEqual(info["retention_percent"], row["gpu_retention"]["prefilter"]["percent"])
        self.assertEqual(info["top_stages"][0]["stage"], "CPU exact validation")
        self.assertEqual(
            [entry["seconds"] for entry in info["top_stages"]],
            sorted(row["timings_s"].values(), reverse=True)[:2],
        )
        fallback = analysis["bottlenecks"]["26.2_biome_near_heavy"]
        self.assertEqual(fallback["top_stages"], [])
        self.assertIsNone(fallback["retention_percent"])
        for field in ("threads", "batch_size", "random_seed", "count"):
            other = benchmark.analyze({**report, field: report[field] + 1}, rates)
            self.assertIsNone(other["bottlenecks"][row["name"]]["speedup"])
        row["actual_backend"] = "cpu"
        self.assertIsNone(benchmark.analyze(report, rates)["bottlenecks"][row["name"]]["speedup"])

    def test_local_baseline_priorities_and_fixed_window(self) -> None:
        report = self.sample_report("baseline", "cpu")
        row = report["results"][0]
        key = benchmark.comparison_key(report, row)
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory)
            row["seeds_per_second"] = 100
            (output / "baseline_cpu_all.json").write_text(json.dumps(report), encoding="utf-8")
            self.assertEqual(benchmark.baseline_rates(output)[key], 100)
            row["seeds_per_second"] = 200
            (output / "baseline_cpu.json").write_text(json.dumps(report), encoding="utf-8")
            rates = benchmark.baseline_rates(output)
            self.assertEqual(rates[key], 200)
            row["checked"] -= 1
            self.assertIsNone(
                benchmark.analyze(report, rates)["bottlenecks"][row["name"]]["speedup"]
            )

    def test_legacy_summary_preserves_intro_and_archives(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory)
            path = output / "opt1_crossdim_rocm.json"
            (output / "baseline_rocm.json").write_text(
                json.dumps(self.sample_report("baseline")), encoding="utf-8"
            )
            original = json.dumps(self.sample_report("opt1_crossdim")).encode()
            path.write_bytes(original)
            readme = output / "README.md"
            readme.write_text("# 保留说明\n<!-- benchmark.py -->\n旧表", encoding="utf-8")
            benchmark.write_summary(output)
            markdown = readme.read_text(encoding="utf-8")
            self.assertTrue(markdown.startswith("# 保留说明"))
            self.assertNotIn("旧表", markdown)
            self.assertIn("CPU 精确验证", markdown)
            self.assertIn("cpu（回退）", markdown)
            self.assertIn("1.79×", markdown)
            self.assertEqual(original, path.read_bytes())

    def test_all_alternates_order_and_checks_every_trial(self) -> None:
        args = benchmark.parse_args(["--suite", "all"])
        cheap, expensive = benchmark.CHEAP_FIRST, benchmark.EXPENSIVE_FIRST
        times = {cheap: iter([9.0, 1.0, 2.0]), expensive: iter([1.8, 2.1, 2.0])}

        def run(binary: str, options: argparse.Namespace, name: str) -> dict[str, Any]:
            seconds = next(times[name]) if name in times else 1.0
            return {
                "name": name,
                "elapsed_s": seconds,
                "seeds_per_second": 100 / seconds,
                "ordered_seeds_sha256": "different" if seconds == 9.0 else "same",
                "checked": 100,
                "found": 2,
                "actual_backend": "cpu",
                "timings_s": {},
                "gpu_retention": {},
            }

        with patch.object(benchmark, "run_case", side_effect=run) as mocked:
            results = benchmark.run_suite("finder", args)
        calls = [call.args[2] for call in mocked.call_args_list]
        self.assertEqual(
            [name for name in calls if name in times],
            [cheap, expensive, expensive, cheap, cheap, expensive],
        )
        self.assertEqual(tuple(row["name"] for row in results), benchmark.SUITES["all"])
        self.assertEqual(len(calls), len(results) + 4)
        median = next(row for row in results if row["name"] == cheap)
        self.assertEqual((median["elapsed_s"], median["seeds_per_second"]), (2.0, 50))
        self.assertEqual([r["elapsed_s"] for r in median["trials"]], [9, 1, 2])
        report = {
            **vars(args),
            "random_seed": benchmark.SEED,
            "count": benchmark.COUNT,
            "results": results,
        }
        order = benchmark.analyze(report, {})["order_comparison"]
        self.assertFalse(order["seeds_match"])
        self.assertTrue(order["times_close"])
        self.assertEqual(order["rounds"], 3)

    def test_mixed_parity_failure_keeps_reports(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory)
            args = benchmark.parse_args(["--suite", "mixed", "--out-dir", directory])
            rows = [
                {
                    "name": name,
                    "actual_backend": "cpu",
                    "checked": 4096,
                    "found": 2,
                    "elapsed_s": 1.0,
                    "seeds_per_second": 4096,
                    "timings_s": {},
                    "gpu_retention": {},
                    "ordered_seeds_sha256": "abc",
                }
                for name in benchmark.SUITES["mixed"]
            ]
            rows[1].update(ordered_seeds_sha256="def", elapsed_s=2.0)
            with (
                patch.object(benchmark, "parse_args", return_value=args),
                patch.object(benchmark, "build", return_value=("finder", {})),
                patch.object(benchmark, "hardware", return_value={}),
                patch.object(benchmark, "probe", return_value=""),
                patch.object(benchmark, "run_suite", return_value=rows),
                self.assertRaisesRegex(SystemExit, "种子不一致"),
            ):
                benchmark.main()
            report = json.loads((output / "run_cpu_mixed.json").read_text(encoding="utf-8"))
            self.assertEqual(report["suite"], "mcseed-finder")
            self.assertEqual(report["scenario_suite"], "mixed")
            self.assertTrue(report["warmup"])
            self.assertEqual(report["warmup_seeds"], benchmark.DEFAULT_WARMUP)
            order = report["analysis"]["order_comparison"]
            self.assertFalse(order["seeds_match"])
            self.assertFalse(order["times_close"])
            self.assertEqual(order["cheap_over_expensive"], 0.5)
            markdown = (output / "README.md").read_text(encoding="utf-8")
            self.assertIn("0.500× | 不一致 | 超出范围", markdown)
            del order["rounds"]
            (output / "single_run.json").write_text(json.dumps(report), encoding="utf-8")
            benchmark.write_summary(output)
            self.assertEqual(
                (output / "README.md").read_text(encoding="utf-8").count("1 轮中位数"), 2
            )
            rows[1].update(ordered_seeds_sha256="abc", elapsed_s=1.1)
            report["results"] = rows
            order = benchmark.analyze(report, {})["order_comparison"]
            self.assertTrue(order["seeds_match"])
            self.assertTrue(order["times_close"])
            rows[1]["elapsed_s"] = 0.0
            order = benchmark.analyze(report, {})["order_comparison"]
            self.assertIsNone(order["cheap_over_expensive"])
            self.assertIsNone(order["times_close"])

    def test_archived_windows_match_phase_one(self) -> None:
        windows: dict[str, tuple[int, int, str]] = {}
        configurations: tuple[tuple[str, int, str], ...] = (
            ("cpu", 4096, ""),
            ("rocm", 4096, ""),
            ("rocm", 32768, "_32768"),
        )
        for tag, (backend, batch, suffix) in product(("baseline", "opt1_crossdim"), configurations):
            path = self.archive(f"{tag}_{backend}{suffix}.json")
            report = json.loads(path.read_text(encoding="utf-8"))
            self.assertEqual((report["tag"], report["threads"]), (tag, 12))
            self.assertEqual((report["backend"], report["batch_size"]), (backend, batch))
            self.assertEqual((report["random_seed"], report["count"]), (20270101, 100000))
            self.assertEqual([r["name"] for r in report["results"]], list(benchmark.SCENARIOS))
            for row in report["results"]:
                name = row["name"]
                with self.subTest(archive=path.name, scenario=name):
                    attempts, preset = benchmark.SCENARIOS[name]
                    self.assertEqual(row["actual_backend"], backend if preset else "cpu")
                    self.assertEqual(row["checked"], attempts)
                    for key, value in benchmark.parse_stats(row["stderr"]).items():
                        self.assertEqual(row[key], value)
                    hits = (row["checked"], row["found"], row["ordered_seeds_sha256"])
                    self.assertEqual(hits, windows.setdefault(name, hits))

    def test_cross_dimension_report_parity(self) -> None:
        reference = json.loads(
            self.archive("supplemental/phase1_replay.json").read_text(encoding="utf-8")
        )
        current = json.loads(
            self.archive("supplemental/report_parity.json").read_text(encoding="utf-8")
        )
        self.assertEqual(len(reference), 3)
        self.assertEqual([row["name"] for row in current["results"]], list(benchmark.SCENARIOS))
        for replay in reference:
            for old, new in zip(replay["results"], current["results"], strict=True):
                with self.subTest(
                    backend=replay["backend"], batch=replay["batch_size"], name=new["name"]
                ):
                    self.assertEqual(old["name"], new["name"])
                    self.assertEqual(old["jsonl_sha256"], new["jsonl_sha256"])

    def test_legacy_supplemental_runs(self) -> None:
        classic = json.loads(
            self.archive("supplemental/legacy_1_8_9.json").read_text(encoding="utf-8")
        )
        origin = json.loads(
            self.archive("supplemental/legacy_origin_results.json").read_text(encoding="utf-8")
        )
        self.assertEqual(len(classic), 6)
        groups = [classic]
        for version in ("1.7.10", "1.8.9"):
            runs = [row for row in origin if row["version"] == version]
            self.assertEqual(len(runs), 4)
            groups.append(runs)
            gpu = next(row for row in runs if row["label"] == "opt1_crossdim_rocm")
            stage = gpu["gpu_retention"]["pre-spawn structure filter"]
            self.assertEqual(stage["candidates"], gpu["checked"])
            self.assertLess(stage["retained"], gpu["checked"])
            self.assertGreaterEqual(stage["retained"], gpu["found"])
        for group in groups:
            for key in ("checked", "found", "ordered_seeds_sha256", "jsonl_sha256"):
                self.assertEqual(len({row[key] for row in group}), 1, key)

    def test_gpu_stages(self) -> None:
        stderr = """Search backend: cuda:1 (GPU), 3 conservative prefilter predicates
Done: checked 100 seeds, found 1 matches in 2.500s (40 seeds/s)
GPU pre-spawn structure filter: retained 80/100 (80.000%)
GPU outer spawn coarse filter: retained 40/80 (50.000%)
GPU spawn coarse filter: retained 10/40 (25.000%)
GPU prefilter: cuda:1 (GPU), 3 conservative prefilter predicates, retained 5/100 (5.000%)
GPU pipeline timings: candidate prep 0.010s, pre-spawn filter 0.090s, outer spawn est 0.300s, outer coarse 0.100s, inner spawn refine 0.200s, estimate coarse 0.100s, surface spawn refine 0.300s, final prefilter 0.100s, CPU exact validation 1.200s, overhead 0.100s
"""
        stats = benchmark.parse_stats(stderr)
        self.assertEqual(stats["actual_backend"], "cuda")
        self.assertEqual(stats["seeds_per_second"], 40)
        self.assertEqual(stats["timings_s"]["CPU exact validation"], 1.2)
        self.assertEqual(
            stats["gpu_retention"]["outer spawn coarse filter"],
            {"retained": 40, "candidates": 80, "percent": 50.0},
        )
        self.assertEqual(stats["gpu_retention"]["prefilter"]["percent"], 5)
        with self.assertRaises(ValueError):
            benchmark.parse_stats(stderr.split("GPU pipeline timings")[0])

    def test_fixed_window_and_fallback(self) -> None:
        args = argparse.Namespace(
            backend="rocm", threads=2, batch_size=4096, gpu_device=1, warmup=False
        )
        name = "26.2_biome_near_heavy"
        attempts, _ = benchmark.SCENARIOS[name]
        stderr = (
            "Search backend: cpu (no structure placement predicates can be safely offloaded)\n"
            f"Random search: random_seed=20270101, target 100000 matches, max {attempts} unique seeds\n"
            f"Done: checked {attempts} seeds, found 0 matches in 8.000s (12 seeds/s)\n"
        )
        proc = subprocess.CompletedProcess(["finder"], 1, "", stderr)
        with patch("scripts.benchmark.subprocess.run", return_value=proc):
            row = benchmark.run_case("finder", args, name)
            self.assertEqual(row["actual_backend"], "cpu")
            self.assertIn("--accelerator auto --gpu-device 1", row["command"])
            self.assertEqual(row["gpu_retention"], {})
            proc.stderr = stderr.replace(f"checked {attempts}", "checked 1")
            with self.assertRaisesRegex(ValueError, "窗口"):
                benchmark.run_case("finder", args, name)
            proc.stderr = stderr.replace("20270101", "20270102")
            with self.assertRaisesRegex(ValueError, "随机搜索参数"):
                benchmark.run_case("finder", args, name)

    def test_explicit_gpu_and_cpu_commands(self) -> None:
        name = "26.2_cross_dim_spawn_nether_end"
        attempts, _ = benchmark.SCENARIOS[name]
        stderr = (
            "Search backend: cpu\n"
            f"Random search: random_seed=20270101, target 100000 matches, max {attempts} unique seeds\n"
            f"Done: checked {attempts} seeds, found 1 matches in 5.000s (6554 seeds/s)\n"
        )
        proc = subprocess.CompletedProcess(["finder"], 0, '{"seed": 42}\n', stderr)
        args = argparse.Namespace(
            backend="cpu", threads=4, batch_size=32768, gpu_device=1, warmup=False
        )
        with patch("scripts.benchmark.subprocess.run", return_value=proc) as run:
            row = benchmark.run_case("finder", args, name)
            self.assertNotIn("--gpu-device", row["command"])
            self.assertIn("--config examples/cross_dim_26_2_speedrun.json", row["command"])
            for backend in ("cuda", "rocm"):
                args.backend = backend
                with self.assertRaisesRegex(ValueError, "实际后端"):
                    benchmark.run_case("finder", args, name)
                cmd = run.call_args.args[0]
                self.assertEqual(cmd[cmd.index("--accelerator") + 1], backend)
                self.assertEqual(cmd[cmd.index("--max-attempts") + 1], str(attempts))
