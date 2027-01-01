import argparse
import json
import subprocess
import unittest
from unittest.mock import patch

from scripts import benchmark


class BenchmarkTests(unittest.TestCase):
    def test_phase_one_archives(self) -> None:
        directory = benchmark.ROOT / "docs/benchmarks"
        windows: dict[str, tuple[int, int, str]] = {}
        for backend, batch, suffix in (
            ("cpu", 4096, ""),
            ("rocm", 4096, ""),
            ("rocm", 32768, "_32768"),
        ):
            path = directory / f"baseline_{backend}{suffix}.json"
            report = json.loads(path.read_text(encoding="utf-8"))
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
        args = argparse.Namespace(backend="rocm", threads=2, batch_size=4096, gpu_device=1)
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
        args = argparse.Namespace(backend="cpu", threads=4, batch_size=32768, gpu_device=1)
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
