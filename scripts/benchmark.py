#!/usr/bin/env python3
"""在相同的随机种子窗口上运行 MCSeed Finder 跨版本基准。"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import platform
import re
import shlex
import subprocess
import sys
import time
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[1]
DEFAULT_BATCH = 4096
SEED = 20270101
COUNT = 100_000
# 窗口按场景固定，不能根据后端、批大小或实测速度调整。
SCENARIOS = {
    "26.2_cross_dim_spawn_nether_end": (32768, "cross_dim_26_2_speedrun"),
    "26.2_spawn_blacksmith_eyes": (3072, "spawn_blacksmith_stronghold_26_2"),
    "26.2_biome_near_heavy": (96, None),
    "1.21.1_cross_dim_trial_bastion_end": (131072, "cross_dim_1_21_1_all_in_one"),
    "1.20.1_cross_dim_blacksmith_bastion": (1024, "cross_dim_1_20_1_survival"),
    "1.16.5_speedrun_cross_dim": (32768, "speedrun_1_16_5_fsg"),
    "1.12.2_legacy_blacksmith_fortress_end": (32768, "legacy_1_12_2_blacksmith_end"),
    "1.7.10_legacy_blacksmith_temple_fortress": (98304, "legacy_1_7_10_classic"),
}
STAGES = {
    "candidate prep": "候选准备",
    "pre-spawn filter": "出生点前预筛",
    "outer spawn est": "外层估算",
    "outer coarse": "外层粗筛",
    "inner spawn refine": "内层细化",
    "estimate coarse": "估计点粗筛",
    "surface spawn refine": "地表细化",
    "final prefilter": "最终预筛",
    "CPU exact validation": "CPU 精确验证",
    "overhead": "其他开销",
}


def probe(*command: str) -> str:
    """硬件和工具链探测允许缺少可选命令。"""
    try:
        return subprocess.check_output(
            command,
            cwd=ROOT,
            text=True,
            stderr=subprocess.DEVNULL,
            env={**os.environ, "LC_ALL": "C"},
            timeout=10,
        ).strip()
    except (OSError, subprocess.SubprocessError):
        return ""


def hardware() -> dict[str, Any]:
    cpu = dict(line.split(":", 1) for line in probe("lscpu").splitlines() if ":" in line)
    cores = {
        line for line in probe("lscpu", "-p=socket,core").splitlines() if not line.startswith("#")
    }
    gpu = probe(
        "nvidia-smi", "--query-gpu=name,memory.total,driver_version", "--format=csv,noheader"
    ).splitlines()
    for agent in re.split(r"^\s*Agent \d+", probe("rocminfo"), flags=re.M):
        name = re.search(r"Marketing Name:\s*(.+)", agent)
        if name and re.search(r"Name:\s+gfx", agent):
            gpu.append(name[1].strip())
    return {
        "platform": platform.platform(),
        "cpu_model": cpu.get("Model name", platform.processor()).strip(),
        "physical_cores": len(cores) or None,
        "logical_cpus": os.cpu_count(),
        "available_cpus": len(os.sched_getaffinity(0)),
        "gpu": gpu,
        "environment": {
            key: os.environ[key]
            for key in (
                "HSA_OVERRIDE_GFX_VERSION",
                "ROCM_PATH",
                "HIP_VISIBLE_DEVICES",
                "CUDA_VISIBLE_DEVICES",
                "AMDGPU_TARGETS",
                "CUDAARCHS",
                "RUSTFLAGS",
            )
            if key in os.environ
        },
    }


def build(args: argparse.Namespace) -> tuple[str, dict[str, Any]]:
    command: list[str] = []
    seconds = None
    if args.binary:
        binary = args.binary.resolve()
    else:
        target = Path("target/benchmark") / args.backend
        command = ["cargo", "build", "--release", "--locked", "--target-dir", str(target)]
        if args.offline:
            command.append("--offline")
        if args.backend != "cpu":
            command.extend(["--features", args.backend])
        start = time.monotonic()
        subprocess.run(command, cwd=ROOT, check=True)
        seconds = round(time.monotonic() - start, 3)
        binary = target / "release/mcseed-finder"
    path = ROOT / binary
    return str(binary), {
        "command": shlex.join(command) or None,
        "duration_s": seconds,
        "binary_mtime_utc": datetime.fromtimestamp(path.stat().st_mtime, timezone.utc).isoformat(),
        "binary_sha256": hashlib.sha256(path.read_bytes()).hexdigest(),
        "rustc": probe("rustc", "--version"),
        "cargo": probe("cargo", "--version"),
        "gpu_compiler": probe("hipconfig", "--version")
        if args.backend == "rocm"
        else probe("nvcc", "--version")
        if args.backend == "cuda"
        else None,
    }


def parse_stats(stderr: str) -> dict[str, Any]:
    backend = re.search(r"^Search backend: (.+)$", stderr, re.M)
    done = re.search(
        r"^Done: checked (\d+) seeds, found (\d+) matches in ([\d.]+)s \((\d+) seeds/s\)$",
        stderr,
        re.M,
    )
    if not backend or not done:
        raise ValueError(f"缺少后端或完成摘要\n{stderr}")
    retention = {}
    for line in stderr.splitlines():
        if line.startswith("GPU ") and "retained " in line:
            stage, values = line[4:].split(": ", 1)
            match = re.search(r"retained (\d+)/(\d+) \(([\d.]+)%\)$", values)
            if not match:
                raise ValueError(f"无法解析保留数 {line}")
            retention[stage] = {
                "retained": int(match[1]),
                "candidates": int(match[2]),
                "percent": float(match[3]),
            }
    timings: dict[str, float] = {}
    pipeline = re.search(r"^GPU pipeline timings: (.+)$", stderr, re.M)
    if pipeline:
        for field in pipeline[1].split(", "):
            name, seconds = field.rsplit(" ", 1)
            timings[name] = float(seconds.removesuffix("s"))
    actual = backend[1].split()[0].split(":")[0]
    if actual != "cpu" and ("prefilter" not in retention or timings.keys() != STAGES.keys()):
        raise ValueError(f"GPU 阶段统计不完整\n{stderr}")
    return {
        "backend_description": backend[1],
        "actual_backend": actual,
        "checked": int(done[1]),
        "found": int(done[2]),
        "elapsed_s": float(done[3]),
        "seeds_per_second": int(done[4]),
        "gpu_retention": retention,
        "timings_s": timings,
    }


def run_case(binary: str, args: argparse.Namespace, name: str) -> dict[str, Any]:
    attempts, preset = SCENARIOS[name]
    # 纯生物群系没有可下推的结构谓词，显式指定 GPU 会被 CLI 拒绝。
    accelerator = "auto" if preset is None and args.backend != "cpu" else args.backend
    command = [
        binary,
        "--lang",
        "en",
        "find",
        "--format",
        "jsonl",
        "--random",
        "--random-seed",
        str(SEED),
        "--max-attempts",
        str(attempts),
        "--count",
        str(COUNT),
        "--threads",
        str(args.threads),
        "--batch-size",
        str(args.batch_size),
        "--accelerator",
        accelerator,
    ]
    if args.backend != "cpu":
        command.extend(["--gpu-device", str(args.gpu_device)])
    if preset:
        command.extend(["--config", f"examples/{preset}.json"])
    else:
        command.extend(
            [
                "--mc-version",
                "26.2",
                "--spawn-biome",
                "plains,forest",
                "--biome-near",
                "overworld:mushroom_fields:1536:64",
            ]
        )
    start = time.monotonic()
    proc = subprocess.run(command, cwd=ROOT, capture_output=True, text=True)
    wall = round(time.monotonic() - start, 3)
    if proc.returncode not in (0, 1):
        raise RuntimeError(f"{shlex.join(command)}\n{proc.stderr}")
    stats = parse_stats(proc.stderr)
    window = (
        f"Random search: random_seed={SEED}, target {COUNT} matches, max {attempts} unique seeds"
    )
    if window not in proc.stderr.splitlines():
        raise ValueError(f"{name} 随机搜索参数不符\n{proc.stderr}")
    if stats["actual_backend"] != args.backend and not (
        accelerator == "auto" and stats["actual_backend"] == "cpu"
    ):
        raise ValueError(f"{name} 实际后端不符\n{proc.stderr}")
    if stats["checked"] != attempts or stats["found"] >= COUNT:
        raise ValueError(f"{name} 未完成固定窗口\n{proc.stderr}")
    seeds = [json.loads(line)["seed"] for line in proc.stdout.splitlines()]
    if len(seeds) != stats["found"] or proc.returncode != int(not seeds):
        raise ValueError(f"{name} 命中数、退出码或 JSONL 不一致\n{proc.stderr}")
    print(
        f"{name}  {stats['backend_description']}  {stats['seeds_per_second']} seeds/s  "
        f"{stats['elapsed_s']}s  {len(seeds)}/{attempts}",
        flush=True,
    )
    return {
        "name": name,
        "max_attempts": attempts,
        "command": shlex.join(command),
        **stats,
        "wall_s": wall,
        "exit_code": proc.returncode,
        "stderr": proc.stderr,
        "ordered_seeds_sha256": hashlib.sha256(json.dumps(seeds).encode()).hexdigest(),
    }


def write_summary(directory: Path) -> None:
    path = directory / "README.md"
    marker = "<!-- benchmark.py -->"
    intro = (
        path.read_text(encoding="utf-8").partition(marker)[0] if path.exists() else "# 跨版本基准"
    )
    lines = [
        intro.rstrip(),
        "",
        marker,
        "",
        "## 各轮实测",
        "",
        "吞吐与耗时取自程序的搜索摘要。保留率为最终预筛保留数占总检查数的比例。"
        "最后一列列出累计耗时最长的两项，单位为秒。",
        "",
    ]
    for file in sorted(directory.glob("*.json")):
        report = json.loads(file.read_text(encoding="utf-8"))
        if not isinstance(report, dict) or report.get("suite") != "mcseed-finder":
            continue
        lines.extend(
            [
                f"### [{file.stem}]({file.name})",
                "",
                f"{report['threads']} 线程，批大小 {report['batch_size']}，随机种子 {report['random_seed']}。",
                "",
                "| 场景 | 实际后端 | 检查 | 命中 | 秒 | seeds/s | 保留率 | 主要耗时（秒） |",
                "| --- | --- | ---: | ---: | ---: | ---: | ---: | --- |",
            ]
        )
        for row in report["results"]:
            top = sorted(row["timings_s"].items(), key=lambda item: -item[1])[:2]
            stages = "、".join(f"{STAGES.get(k, k)} {v:.3f}" for k, v in top if v) or "—"
            final = row["gpu_retention"].get("prefilter")
            rate = f"{final['percent']:.3f}%" if final else "—"
            backend = row["actual_backend"]
            if backend != report["backend"]:
                backend += "（回退）"
            lines.append(
                f"| {row['name']} | {backend} | {row['checked']} | {row['found']} | "
                f"{row['elapsed_s']:.3f} | {row['seeds_per_second']} | {rate} | {stages} |"
            )
        lines.append("")
    path.write_text("\n".join(lines), encoding="utf-8")


def main() -> None:
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.ArgumentDefaultsHelpFormatter
    )
    parser.add_argument(
        "--backend", choices=("cpu", "rocm", "cuda"), default="cpu", help="目标后端"
    )
    parser.add_argument("--binary", type=Path, help="使用已有二进制，跳过 release 构建")
    parser.add_argument("--offline", action="store_true", help="离线构建")
    parser.add_argument("--tag", default="run", help="输出文件名前缀")
    parser.add_argument("--out-dir", type=Path, default=Path("docs/benchmarks"), help="报告目录")
    parser.add_argument(
        "--threads", type=int, default=len(os.sched_getaffinity(0)), help="工作线程数"
    )
    parser.add_argument("--batch-size", type=int, default=DEFAULT_BATCH, help="每批种子数")
    parser.add_argument("--gpu-device", type=int, default=0, help="GPU 设备索引，CPU 忽略")
    args = parser.parse_args()
    if args.threads <= 0 or args.batch_size <= 0 or args.gpu_device < 0:
        parser.error("线程数、批大小须为正，设备索引须非负")
    if not re.fullmatch(r"[\w.-]+", args.tag):
        parser.error("标签只能包含字母、数字、下划线、点和短横线")
    suffix = "" if args.batch_size == DEFAULT_BATCH else f"_{args.batch_size}"
    out = args.out_dir / f"{args.tag}_{args.backend}{suffix}.json"
    args.out_dir.mkdir(parents=True, exist_ok=True)
    binary, build_info = build(args)
    report = {
        "suite": "mcseed-finder",
        "tag": args.tag,
        "backend": args.backend,
        "threads": args.threads,
        "batch_size": args.batch_size,
        "gpu_device": args.gpu_device if args.backend != "cpu" else None,
        "random_seed": SEED,
        "count": COUNT,
        "git_commit": probe("git", "rev-parse", "HEAD") or None,
        "command": shlex.join(["python3", *sys.argv]),
        "build": build_info,
        "hardware": hardware(),
        "started_utc": datetime.now(timezone.utc).isoformat(),
        "results": [run_case(binary, args, name) for name in SCENARIOS],
    }
    out.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    write_summary(args.out_dir)
    print(out)


if __name__ == "__main__":
    main()
