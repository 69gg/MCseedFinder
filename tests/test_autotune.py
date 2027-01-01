from __future__ import annotations

import json
import shlex
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from scripts import autotune


class AutotuneTests(unittest.TestCase):
    def test_ranges_and_invalid_options(self) -> None:
        self.assertEqual(autotune.thread_choices(None, 1), [1])
        self.assertEqual(autotune.thread_choices("1:6:2", 6), [1, 3, 5])
        self.assertEqual(autotune.thread_choices("1-3", 3), [1, 2, 3])
        self.assertEqual(autotune.thread_choices("4,1,4", 4), [4, 1])
        with self.assertRaises(ValueError):
            autotune.thread_choices("1:10", 4)
        for flag, value in [
            ("--threads-range", "3:1"),
            ("--batch-sizes", "2048,0"),
            ("--warmup-seeds", "0"),
            ("--probe-seconds", "nan"),
            ("--probe-seconds", "-1"),
            ("--gpu-memory-limits-mb", "0"),
            ("--gpu-memory-limit-mb", "-1"),
        ]:
            with self.subTest(flag=flag), patch("sys.stderr"), self.assertRaises(SystemExit):
                autotune.parse_args([flag, value])

    def test_gpu_defaults_and_unlimited_alias(self) -> None:
        for backend in ("cuda", "rocm"):
            args = autotune.parse_args(["--backend", backend])
            self.assertEqual(args.batch_sizes, [4096, 8192, 16384, 32768, 65536, 131072])
            self.assertEqual(args.limits, [128, 512, 1024, 2048, None])
            self.assertEqual(autotune.memory_limits("0,128,unlimited,0"), [None, 128])
            for options in (["--count", "5"], ["-n5"], ["--count=5"], ["-n", "5"]):
                args.flags = options
                trial = autotune.command("finder", args, 2, 131072, None, probe=True)
                self.assertEqual(trial[2:4], ["--count", "10000000"])
                self.assertEqual(trial[4], "--accelerator")
                self.assertNotIn("--gpu-memory-limit-mb", trial)
                self.assertEqual(args.flags, options)

    def test_gpu_grid_keeps_config_and_caps_memory(self) -> None:
        with (
            tempfile.TemporaryDirectory() as tmp,
            patch.object(autotune.os, "sched_getaffinity", return_value={0, 1}),
        ):
            config = Path(tmp) / "target config.json"
            config.write_text(
                '{"search":{"gpu_memory_limit_mb":16,"auto_tune":true}}', encoding="utf-8"
            )
            flags = [
                "--config",
                str(config),
                "--backend",
                "rocm",
                "--batch-sizes",
                "128,256",
                "--threads-range",
                "1,2",
                "--gpu-memory-limits-mb",
                "8,16,32,unlimited",
            ]
            args = autotune.parse_args(flags)
            self.assertEqual(args.limits, [8, 16])
            seen: list[tuple[str, int, int, int | None]] = []

            def trial(
                binary: str,
                options: object,
                stage: str,
                threads: int,
                batch: int,
                limit: int | None,
            ) -> dict[str, int | None]:
                seen.append((stage, threads, batch, limit))
                return {
                    "threads": threads,
                    "batch_size": batch,
                    "gpu_memory_limit_mb": limit,
                    "seeds_per_second": batch - threads - (limit or 0),
                }

            with patch.object(autotune, "measure", side_effect=trial):
                report = autotune.tune("finder", args)
            self.assertEqual(
                seen,
                [
                    ("batch", 2, 128, 8),
                    ("batch", 2, 128, 16),
                    ("batch", 2, 256, 8),
                    ("batch", 2, 256, 16),
                    ("threads", 1, 128, 8),
                    ("threads", 1, 128, 16),
                    ("threads", 1, 256, 8),
                    ("threads", 1, 256, 16),
                ],
            )
            self.assertEqual(
                report["search"],
                {
                    "accelerator": "rocm",
                    "threads": 1,
                    "batch_size": 256,
                    "gpu_memory_limit_mb": 8,
                    "auto_tune": False,
                },
            )
            self.assertEqual(shlex.split(report["best_command"]), report["argv"])
            self.assertIn(str(config), report["argv"])
            self.assertIn("--auto-tune=false", report["argv"])
            self.assertEqual(report["best"], report["results"][0])
            with patch("sys.stderr"), self.assertRaises(SystemExit):
                autotune.parse_args([*flags, "--gpu-memory-limits-mb", "20"])

    def test_probe_warmup_and_run_preserve_target(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            report = Path(tmp) / "report.json"
            flags = [
                "--binary",
                "finder",
                "--threads-range",
                "1",
                "--batch-sizes",
                "128",
                "--probe-seconds",
                "0.05",
                "--warmup-seeds",
                "7",
                "--out-json",
                str(report),
                "--run",
                "--spawn-biome",
                "forest",
                "--random",
                "--random-seed",
                "42",
                "--max-attempts",
                "50",
                "--format",
                "jsonl",
            ]
            stderr = (
                "Warmup: checked 7 seeds in 0.004200s\nSearch backend: cpu\n"
                "Probe batch_size=100\nDone: checked 500 seeds, found 0 matches in 0.050s (10000 seeds/s)\n"
            )
            trial = subprocess.CompletedProcess(["finder"], 0, "", stderr)
            formal = subprocess.CompletedProcess(["finder"], 1)
            with (
                patch.object(autotune.benchmark, "build", return_value=("finder", {})),
                patch.object(autotune.subprocess, "run", side_effect=[trial, formal]) as run,
                patch("sys.stderr"),
            ):
                self.assertEqual(autotune.main(flags), 1)
            probe, final = [call.args[0] for call in run.call_args_list]
            self.assertEqual(probe[probe.index("--count") + 1], "10000000")
            self.assertNotIn("--count", final)
            self.assertEqual(probe[probe.index("--probe-ms") + 1], "50")
            self.assertEqual(probe[probe.index("--warmup-seeds") + 1], "7")
            data = json.loads(report.read_text(encoding="utf-8"))
            self.assertEqual(data["best"]["warmup_s"], 0.0042)
            self.assertEqual(data["best"]["seeds_per_second"], 10000)
            self.assertEqual(data["search"]["batch_size"], 100)
            self.assertEqual(data["argv"], final)
            self.assertNotIn("--probe-ms", final)
            self.assertNotIn("--gpu-memory-limit-mb", final)
            self.assertIn(
                "--spawn-biome forest --random --random-seed 42 --max-attempts 50",
                shlex.join(final),
            )

    def test_reject_failed_or_incomplete_runs(self) -> None:
        args = autotune.parse_args([])
        for code, error in [(0, ValueError), (2, RuntimeError)]:
            proc = subprocess.CompletedProcess(["finder"], code, "", "invalid")
            with (
                patch.object(autotune.subprocess, "run", return_value=proc),
                self.assertRaises(error),
            ):
                autotune.measure("finder", args, "batch", 1, 2048, None)

    def test_reject_truncated_gpu_probe_before_ranking(self) -> None:
        args = autotune.parse_args(["--backend", "cuda", "--warmup-seeds", "64"])
        stderr = "Warmup: checked 64 seeds in 0.01s\nProbe batch_size=8192\n"
        proc = subprocess.CompletedProcess(["finder"], 0, "", stderr)
        stats = {"actual_backend": "cuda", "checked": 6200}
        with (
            patch.object(autotune.subprocess, "run", return_value=proc),
            patch.object(autotune.benchmark, "parse_stats", return_value=stats),
            self.assertRaisesRegex(ValueError, "未完成两批"),
        ):
            autotune.measure("finder", args, "batch", 12, 8192, None)
