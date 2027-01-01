#!/usr/bin/env python3
"""在固定随机窗口上串行评测 MCSeed Finder，留存 JSON 和 Markdown 卡点分析。"""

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
DEFAULT_WARMUP = 64
SEED = 20270101
COUNT = 100_000
ORDER_TIME_LIMIT = 1.25
ORDER_ROUNDS = 3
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

# 直接使用 CLI 的单条件语法。下界双结构需要分别满足两个放置条件。
ISOLATED = {
    "26.2_spawn_biome": (4096, ("--spawn-biome", "plains,forest")),
    "26.2_biome_near_mushroom": (24, ("--biome-near", "overworld:mushroom_fields:1536:64")),
    "26.2_village": (4096, ("--structure-near", "village:384")),
    "26.2_village_blacksmith": (512, ("--piece-near", "village:blacksmith:384")),
    "26.2_stronghold_eyes": (256, ("--stronghold-eyes", "3..12")),
    "26.2_end_city_gateway": (1024, ("--structure-near", "end_city:512")),
    "1.16.5_bastion_fortress": (
        32768,
        ("--structure-near", "bastion_remnant:128", "--structure-near", "fortress:128"),
    ),
    "1.16.5_village_blacksmith": (1024, ("--piece-near", "village:blacksmith:384")),
    "1.12.2_village_blacksmith": (8192, ("--piece-near", "village:blacksmith:384")),
    "1.7.10_biome_near_mushroom": (24, ("--biome-near", "overworld:mushroom_fields:128:64")),
}

LATEST: dict[str, tuple[int, tuple[str, str]]] = {
    "26.4.1_cross_dim_spawn_nether_end": (
        32768,
        ("--config", "examples/cross_dim_26_4_1_speedrun.json"),
    ),
    "26.4.1_ice_caves": (512, ("--biome-near", "overworld:ice_caves:512:-16")),
    "26.4_ice_caves_abandoned_camp": (1024, ("--config", "examples/ice_caves_camp_26_4.json")),
    "26.3_dappled_forest_abandoned_camp": (
        1024,
        ("--config", "examples/dappled_forest_camp_26_3.json"),
    ),
    "26.2_sulfur_caves": (512, ("--biome-near", "overworld:sulfur_caves:512:-16")),
}


def structure(name: str, anchor: str, radius: int) -> dict[str, Any]:
    return {"type": "structure_near", "any_of": [name], "anchor": anchor, "radius": radius}


FORTRESS = structure("fortress", "nether_spawn", 192)
END_CITY = structure("end_city", "end_gateway", 512)
BLACKSMITH = {
    "type": "structure_piece_near",
    "structure": "village",
    "any_of": ["blacksmith"],
    "anchor": "spawn",
    "radius": 384,
}
# 与 SearchCosts 的顺序一致。宽半径的折跃门查询需要实算外岛地形。
ORDER_CONDITIONS = [
    FORTRESS,
    structure("trial_chambers", "spawn", 384),
    END_CITY,
    BLACKSMITH,
    {
        "type": "biome_near",
        "dimension": "overworld",
        "any_of": ["plains", "forest"],
        "anchor": "spawn",
        "radius": 256,
        "y": 64,
    },
]
CHEAP_FIRST = "26.2_mixed_cheap_first"
EXPENSIVE_FIRST = "26.2_mixed_expensive_first"
MIXED_WINDOW = 4096
GRADIENT = [
    structure("bastion_remnant", "nether_spawn", 160),
    structure("village", "spawn", 384),
    END_CITY,
    FORTRESS,
    BLACKSMITH,
]
MIXED = {
    CHEAP_FIRST: ORDER_CONDITIONS,
    EXPENSIVE_FIRST: ORDER_CONDITIONS[::-1],
    **{f"26.2_cross_dim_{n}_conditions": GRADIENT[:n] for n in range(2, len(GRADIENT) + 1)},
}
SUITES = {
    "core": tuple(SCENARIOS),
    "isolated": tuple(ISOLATED),
    "mixed": tuple(MIXED),
    "latest": tuple(LATEST),
    "all": (*SCENARIOS, *ISOLATED, *MIXED, *LATEST),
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


def parse_warmup(stderr: str, expected: int) -> float:
    match = re.search(r"^Warmup: checked (\d+) seeds in ([\d.]+)s$", stderr, re.M)
    if not match or int(match[1]) != expected:
        raise ValueError(f"预热窗口不符，期望 {expected} 个种子\n{stderr}")
    return float(match[2])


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


def case_options(name: str, args: argparse.Namespace) -> tuple[int, list[str], bool]:
    """返回窗口、筛选参数和是否有可下推的结构放置条件。"""
    version = name.split("_", 1)[0]
    options = ["--mc-version", version]
    if name in MIXED:
        config = args.out_dir / "configs" / f"{name}.json"
        config.parent.mkdir(parents=True, exist_ok=True)
        data = {"version": version, "conditions": MIXED[name]}
        config.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
        return MIXED_WINDOW, [*options, "--config", str(config.resolve())], True
    if case := ISOLATED.get(name) or LATEST.get(name):
        attempts, flags = case
        offload = any(flag in flags for flag in ("--structure-near", "--piece-near", "--config"))
        return attempts, [*options, *flags], offload
    attempts, preset = SCENARIOS[name]
    if preset:
        return attempts, [*options, "--config", f"examples/{preset}.json"], True
    return (
        attempts,
        [
            *options,
            "--spawn-biome",
            "plains,forest",
            "--biome-near",
            "overworld:mushroom_fields:1536:64",
        ],
        False,
    )


def run_case(binary: str, args: argparse.Namespace, name: str) -> dict[str, Any]:
    attempts, filters, offload = case_options(name, args)
    accelerator = "auto" if not offload and args.backend != "cpu" else args.backend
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
    command.append("--auto-tune=false")
    # 由同一进程完成预热，复用 GPU 上下文。短窗口通常对应高成本条件。
    warmup = (args.warmup_seeds or min(DEFAULT_WARMUP, max(1, attempts // 8))) if args.warmup else 0
    command.extend(["--warmup-seeds", str(warmup)] if warmup else ["--warmup=false"])
    command.extend(filters)
    start = time.monotonic()
    proc = subprocess.run(command, cwd=ROOT, capture_output=True, text=True)
    process_s = time.monotonic() - start
    if proc.returncode not in (0, 1):
        raise RuntimeError(f"{shlex.join(command)}\n{proc.stderr}")
    warmup_s = parse_warmup(proc.stderr, warmup) if warmup else 0.0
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
        "warmup_seeds": warmup,
        "warmup_s": warmup_s,
        "wall_s": round(max(0.0, process_s - warmup_s), 3),
        "exit_code": proc.returncode,
        "stderr": proc.stderr,
        "ordered_seeds_sha256": hashlib.sha256(json.dumps(seeds).encode()).hexdigest(),
        **({"conditions": MIXED[name]} if name in MIXED else {}),
    }


def run_suite(binary: str, args: argparse.Namespace) -> list[dict[str, Any]]:
    samples: dict[str, list[dict[str, Any]]] = {name: [] for name in SUITES[args.suite]}
    for name, runs in samples.items():
        runs.append(run_case(binary, args, name))
        if name == EXPENSIVE_FIRST:
            # 首轮已按正、逆序执行。随后交替起跑顺序，减少预热和后台负载的影响。
            pair = (CHEAP_FIRST, EXPENSIVE_FIRST)
            for index in range(1, ORDER_ROUNDS):
                for case in pair[::-1] if index % 2 else pair:
                    samples[case].append(run_case(binary, args, case))

    results = []
    for runs in samples.values():
        if len(runs) == 1:
            results.append(runs[0])
        else:
            # 保留中位耗时对应的整条实测记录，阶段计时、吞吐和 stderr 来自同一次运行。
            median = sorted(runs, key=lambda row: row["elapsed_s"])[len(runs) // 2]
            results.append({**median, "trials": runs})
    return results


def baseline_rates(directory: Path) -> dict[tuple[Any, ...], int]:
    """优先使用输出目录中的基线，缺失时查找仓库归档。"""
    rates = {}
    for folder in dict.fromkeys([ROOT / "docs/benchmarks", directory.resolve()]):
        # 同时存在 all 和单独套件的基线时，单独套件优先，保留原 core 的比较口径。
        for file in sorted(
            folder.glob("baseline_*.json"), key=lambda p: not p.stem.endswith("_all")
        ):
            report = json.loads(file.read_text(encoding="utf-8"))
            if not isinstance(report, dict) or report.get("suite") != "mcseed-finder":
                continue
            if report["tag"] == "baseline":
                for row in report["results"]:
                    rates[comparison_key(report, row)] = row["seeds_per_second"]
    return rates


def comparison_key(report: dict[str, Any], row: dict[str, Any]) -> tuple[Any, ...]:
    return (
        report["backend"],
        report["threads"],
        report["batch_size"],
        report["random_seed"],
        report["count"],
        row["name"],
        row["actual_backend"],
        row["checked"],
    )


def analyze(report: dict[str, Any], rates: dict[tuple[Any, ...], int]) -> dict[str, Any]:
    rows = {row["name"]: row for row in report["results"]}
    bottlenecks = {}
    for name, row in rows.items():
        timings = sorted(row["timings_s"].items(), key=lambda item: -item[1])
        rate = rates.get(comparison_key(report, row))
        bottlenecks[name] = {
            "top_stages": [
                {"stage": stage, "seconds": seconds} for stage, seconds in timings[:2] if seconds
            ],
            "retention_percent": row["gpu_retention"].get("prefilter", {}).get("percent"),
            "speedup": row["seeds_per_second"] / rate if rate else None,
        }

    comparison = None
    if CHEAP_FIRST in rows and EXPENSIVE_FIRST in rows:
        cheap, expensive = rows[CHEAP_FIRST], rows[EXPENSIVE_FIRST]
        forward, reverse = cheap["elapsed_s"], expensive["elapsed_s"]
        faster, slower = sorted((forward, reverse))
        comparison = {
            "seeds_match": all(
                cheap[key] == trial[key]
                for row in (cheap, expensive)
                for trial in row.get("trials", [row])
                for key in ("checked", "found", "ordered_seeds_sha256")
            ),
            "rounds": len(cheap.get("trials", [cheap])),
            "cheap_over_expensive": forward / reverse if faster else None,
            "time_limit": ORDER_TIME_LIMIT,
            "times_close": slower <= ORDER_TIME_LIMIT * faster if faster else None,
        }
    return {"bottlenecks": bottlenecks, "order_comparison": comparison}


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
        "## 各轮实测与卡点归因",
        "",
        "吞吐与耗时取自程序的搜索摘要。保留率为最终预筛保留数占总检查数的比例。"
        "列出耗时最长的两个非零阶段，CPU 后端仅报告总耗时。",
        "加速比按当前吞吐除以相同后端、线程数、批大小和种子窗口的 baseline 吞吐计算。"
        "缺少可比数据时显示 —。",
        "",
    ]
    rates = baseline_rates(directory)
    for file in sorted(directory.glob("*.json")):
        report = json.loads(file.read_text(encoding="utf-8"))
        if not isinstance(report, dict) or report.get("suite") != "mcseed-finder":
            continue
        analysis = report.get("analysis") or analyze(report, rates)
        lines.extend(
            [
                f"### [{file.stem}]({file.name})",
                "",
                f"{report['threads']} 线程，批大小 {report['batch_size']}，随机种子 {report['random_seed']}。",
                "",
                "| 场景 | 实际后端 | 检查 | 命中 | 秒 | seeds/s | 保留率 | 基线加速比 | 主要耗时（秒） |",
                "| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |",
            ]
        )
        for row in report["results"]:
            info = analysis["bottlenecks"][row["name"]]
            stages = (
                "、".join(
                    f"{STAGES.get(item['stage'], item['stage'])} {item['seconds']:.3f}"
                    for item in info["top_stages"]
                )
                or "—"
            )
            percent = info["retention_percent"]
            rate = f"{percent:.3f}%" if percent is not None else "—"
            speedup = f"{info['speedup']:.2f}×" if info["speedup"] is not None else "—"
            backend = row["actual_backend"]
            if backend != report["backend"]:
                backend += "（回退）"
            lines.append(
                f"| {row['name']} | {backend} | {row['checked']} | {row['found']} | "
                f"{row['elapsed_s']:.3f} | {row['seeds_per_second']} | {rate} | {speedup} | {stages} |"
            )
        lines.append("")
        if order := analysis["order_comparison"]:
            ratio = order["cheap_over_expensive"]
            ratio_text = f"{ratio:.3f}×" if ratio is not None else "—"
            timing = {True: "接近", False: "超出范围", None: "计时精度不足"}[order["times_close"]]
            parity = "一致" if order["seeds_match"] else "不一致"
            lines.extend(
                [
                    f"| 混合条件重排（{order.get('rounds', 1)} 轮中位数） | 正序 / 逆序耗时 | 有序种子摘要 | 耗时判定 |",
                    "| --- | ---: | --- | --- |",
                    f"| 低成本优先 / 高成本优先 | {ratio_text} | {parity} | {timing}"
                    f"（较慢一组耗时上限为较快一组的 {order['time_limit']:.2f} 倍） |",
                    "",
                ]
            )
    path.write_text("\n".join(lines), encoding="utf-8")


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description=__doc__,
        formatter_class=argparse.ArgumentDefaultsHelpFormatter,
        epilog=(
            "使用 --out-dir 指定新目录并配合 --tag baseline 建立基线。优先读取输出目录，再查找仓库基线。"
            "混合场景的 JSON 配置保存在输出目录的 configs/ 下。"
            f"正反序交替运行 {ORDER_ROUNDS} 轮，比较中位耗时。任一轮种子摘要不一致时，"
            f"程序保存报告后返回失败。耗时相差超过 {ORDER_TIME_LIMIT - 1:.0%} 时提示复测。"
        ),
    )
    parser.add_argument(
        "--backend", choices=("cpu", "rocm", "cuda"), default="cpu", help="目标后端"
    )
    parser.add_argument(
        "--suite",
        choices=SUITES,
        default="core",
        help="core 原有基线，isolated 模块微基准，mixed 重排与梯度压测，latest 26.x 专项，all 依次运行四组",
    )
    parser.add_argument("--binary", type=Path, help="使用已有二进制，跳过 release 构建")
    parser.add_argument("--offline", action="store_true", help="离线构建")
    parser.add_argument("--tag", default="run", help="输出文件名前缀")
    parser.add_argument("--out-dir", type=Path, default=Path("docs/benchmarks"), help="报告目录")
    parser.add_argument(
        "--threads", type=int, default=len(os.sched_getaffinity(0)), help="工作线程数"
    )
    parser.add_argument(
        "--no-warmup", dest="warmup", action="store_false", help="关闭每轮计时前的预热"
    )
    parser.add_argument(
        "--warmup-seeds", type=int, help="每轮预热种子数，默认按场景缩短至最多 64 个"
    )
    parser.add_argument("--batch-size", type=int, default=DEFAULT_BATCH, help="每批种子数")
    parser.add_argument("--gpu-device", type=int, default=0, help="GPU 设备索引，CPU 忽略")
    args = parser.parse_args(argv)
    if args.warmup_seeds is not None and not 0 < args.warmup_seeds < 2**32:
        parser.error("预热种子数须为正的 32 位整数")
    if args.threads <= 0 or args.batch_size <= 0 or args.gpu_device < 0:
        parser.error("线程数、批大小须为正，设备索引须非负")
    if not re.fullmatch(r"[\w.-]+", args.tag):
        parser.error("标签只能包含字母、数字、下划线、点和短横线")
    return args


def main() -> None:
    args = parse_args()
    suffix = "" if args.batch_size == DEFAULT_BATCH else f"_{args.batch_size}"
    if args.suite != "core":
        suffix += f"_{args.suite}"
    out = args.out_dir / f"{args.tag}_{args.backend}{suffix}.json"
    args.out_dir.mkdir(parents=True, exist_ok=True)
    binary, build_info = build(args)
    report = {
        "suite": "mcseed-finder",
        "scenario_suite": args.suite,
        "tag": args.tag,
        "backend": args.backend,
        "warmup": args.warmup,
        "warmup_seeds": (args.warmup_seeds or DEFAULT_WARMUP) if args.warmup else 0,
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
        "results": run_suite(binary, args),
    }
    report["analysis"] = analyze(report, baseline_rates(args.out_dir))
    out.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    write_summary(args.out_dir)
    print(out)
    if order := report["analysis"]["order_comparison"]:
        if not order["seeds_match"]:
            sys.exit("混合条件正反序命中种子不一致，详情见报告")
        if order["times_close"] is False:
            print("混合条件正反序耗时差异超过阈值，建议复测", file=sys.stderr)


if __name__ == "__main__":
    main()
