#!/usr/bin/env python3
"""GPU 逐组比较线程数、批大小和显存预算。CPU 先选批大小，再微调线程数。

探测独立设置结果上限，正式搜索保留原始条件、窗口和结果数。
"""

from __future__ import annotations

import argparse
import json
import math
import os
import re
import shlex
import subprocess
import sys
from itertools import product
from pathlib import Path
from typing import Any

if __package__:
    from . import benchmark
else:
    import benchmark


def positive_list(value: str) -> list[int]:
    numbers = list(dict.fromkeys(int(part) for part in value.split(",")))
    if not all(0 < number < 2**32 for number in numbers):
        raise ValueError("列表中的值须为正的 32 位整数")
    return numbers


def memory_limits(value: str) -> list[int | None]:
    limits: list[int | None] = []
    for part in value.split(","):
        part = part.strip().lower()
        limit = None if part in ("0", "unlimited") else positive_list(part)[0]
        if limit not in limits:
            limits.append(limit)
    return limits


def thread_choices(value: str | None, available: int) -> list[int]:
    if value is None:
        return sorted({max(1, available // 2), max(1, available * 3 // 4), available})
    interval = re.fullmatch(r"(\d+)[:-](\d+)(?::(\d+))?", value)
    if interval:
        lo, hi, step = int(interval[1]), int(interval[2]), int(interval[3] or 1)
        if not 1 <= lo <= hi <= available or not step:
            raise ValueError(f"线程范围须在 1..{available} 内，步长须为正")
        return list(range(lo, hi + 1, step))
    choices = positive_list(value)
    if max(choices) > available:
        raise ValueError(f"线程数超过可用 CPU 数 {available}")
    return choices


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("-c", "--config", type=Path, help="目标 JSON，保留正式搜索窗口")
    parser.add_argument("--backend", choices=["cpu", "rocm", "cuda"], default="cpu")
    parser.add_argument("--binary", type=Path, help="已有二进制，省略时构建 release")
    parser.add_argument("--offline", action="store_true", help="离线构建")
    parser.add_argument("--threads-range", help="逗号列表或含两端的 MIN:MAX[:STEP]")
    parser.add_argument("--batch-sizes", type=positive_list, help="逗号分隔的候选批大小")
    parser.add_argument(
        "--gpu-memory-limits-mb",
        type=memory_limits,
        help="候选 MiB，默认 128,512,1024,2048,unlimited，0 也表示不限",
    )
    parser.add_argument("--gpu-memory-limit-mb", type=int, help="覆盖 JSON 中的显存上限")
    parser.add_argument("--warmup-seeds", type=int, default=benchmark.DEFAULT_WARMUP)
    parser.add_argument(
        "--probe-seconds", type=float, default=0.5, help="每组目标秒数，GPU 至少完成两批"
    )
    parser.add_argument("--out-json", type=Path, help="报告路径，默认保存在 docs/benchmarks")
    parser.add_argument("--run", action="store_true", help="按最快配置执行正式搜索")
    args, flags = parser.parse_known_args(argv)
    if flags[:1] == ["--"]:
        flags = flags[1:]
    controlled = {
        "-t",
        "--threads",
        "--batch-size",
        "--accelerator",
        "--auto-tune",
        "--warmup",
        "--probe-ms",
        "--lang",
        "--config",
        "-c",
        "--gpu-memory-limit-mb",
    }
    if any(flag.partition("=")[0] in controlled for flag in flags):
        parser.error("请用脚本选项设置后端、调参范围和预热参数")
    if not 0 < args.warmup_seeds < 2**32 or not 0.001 <= args.probe_seconds <= (2**32 - 1) / 1000:
        parser.error("预热种子数须为正，试跑时长须在 1 毫秒至 2^32−1 毫秒之间")
    try:
        available = (
            len(os.sched_getaffinity(0))
            if hasattr(os, "sched_getaffinity")
            else os.cpu_count() or 1
        )
        args.threads = thread_choices(args.threads_range, available)
        cap = args.gpu_memory_limit_mb
        if args.config:
            data = json.loads(args.config.read_text(encoding="utf-8"))
            if not isinstance(data, dict) or not isinstance(data.get("search", {}), dict):
                parser.error("配置和 search 必须是 JSON 对象")
            if cap is None:
                cap = data.get("search", {}).get("gpu_memory_limit_mb")
            flags = ["--config", str(args.config), *flags]
        if cap is not None and (type(cap) is not int or not 0 < cap < 2**32):
            parser.error("显存上限须为正的 32 位整数")
    except (ValueError, OSError) as error:
        parser.error(str(error))
    args.flags = flags
    args.batch_sizes = args.batch_sizes or (
        [2048, 4096, 8192] if args.backend == "cpu" else [4096, 8192, 16384, 32768, 65536, 131072]
    )
    limits = args.gpu_memory_limits_mb
    if args.backend == "cpu":
        if limits:
            parser.error("CPU 后端无需设置显存候选列表")
        args.limits = [None]
    else:
        if limits is None:
            limits = list(dict.fromkeys([128, 512, 1024, 2048, cap]))
        args.limits = [
            limit for limit in limits if cap is None or (limit is not None and limit <= cap)
        ]
        if not args.limits:
            parser.error("所有候选显存预算均超过上限")
    args.out_json = (
        args.out_json or benchmark.ROOT / f"docs/benchmarks/autotune_{args.backend}.json"
    )
    if args.config and args.out_json.resolve() == args.config.resolve():
        parser.error("报告路径不能覆盖目标配置")
    return args


def command(
    binary: str,
    args: argparse.Namespace,
    threads: int,
    batch: int,
    limit: int | None,
    *,
    probe: bool = False,
) -> list[str]:
    flags = args.flags
    if probe:
        # clap 不接受重复的 --count。仅替换试跑参数，保留正式命令的 -n 和 --count。
        flags = []
        source = iter(args.flags)
        for flag in source:
            if flag in ("--count", "-n"):
                next(source, None)
            elif not flag.startswith("--count=") and not re.fullmatch(r"-n=?\d+", flag):
                flags.append(flag)
        flags.extend(["--count", "10000000"])
    cmd = [
        binary,
        "find",
        *flags,
        "--accelerator",
        args.backend,
        "--auto-tune=false",
        "--threads",
        str(threads),
        "--batch-size",
        str(batch),
    ]
    if limit is not None:
        cmd.extend(["--gpu-memory-limit-mb", str(limit)])
    return cmd


def measure(
    binary: str, args: argparse.Namespace, stage: str, threads: int, batch: int, limit: int | None
) -> dict[str, Any]:
    cmd = command(binary, args, threads, batch, limit, probe=True)
    cmd.extend(
        [
            "--lang",
            "en",
            "--warmup-seeds",
            str(args.warmup_seeds),
            "--probe-ms",
            str(math.ceil(args.probe_seconds * 1000)),
        ]
    )
    proc = subprocess.run(cmd, capture_output=True, text=True)
    if proc.returncode:
        raise RuntimeError(f"{shlex.join(cmd)}\n{proc.stderr}")
    warmup = benchmark.parse_warmup(proc.stderr, args.warmup_seeds)
    stats = benchmark.parse_stats(proc.stderr)
    actual = re.search(r"^Probe batch_size=(\d+)$", proc.stderr, re.M)
    if not actual or not int(actual[1]) or stats["actual_backend"] != args.backend or not stats["checked"]:
        raise ValueError(f"试跑后端、批大小或检查数异常\n{proc.stderr}")
    if args.backend != "cpu" and stats["checked"] < 2 * int(actual[1]):
        raise ValueError(f"GPU 探测未完成两批，请检查二进制版本\n{proc.stderr}")
    return {
        "stage": stage,
        "threads": threads,
        "batch_size": int(actual[1]),
        "requested_batch_size": batch,
        "gpu_memory_limit_mb": limit,
        "warmup_s": warmup,
        "checked": stats["checked"],
        "elapsed_s": stats["elapsed_s"],
        "seeds_per_second": stats["seeds_per_second"],
        "command": shlex.join(cmd),
    }


def tune(binary: str, args: argparse.Namespace) -> dict[str, Any]:
    threads = max(args.threads)
    rows = [
        measure(binary, args, "batch", threads, batch, limit)
        for batch, limit in product(args.batch_sizes, args.limits)
    ]
    coarse = max(rows, key=lambda row: row["seeds_per_second"])
    for n in args.threads:
        if n != threads:
            choices = (
                [(coarse["batch_size"], coarse["gpu_memory_limit_mb"])]
                if args.backend == "cpu" else product(args.batch_sizes, args.limits)
            )
            rows.extend(
                measure(binary, args, "threads", n, batch, limit) for batch, limit in choices
            )
    rows.sort(key=lambda row: row["seeds_per_second"], reverse=True)
    best = rows[0]
    search = {
        "accelerator": args.backend,
        "auto_tune": False,
        "threads": best["threads"],
        "batch_size": best["batch_size"],
    }
    limit = best["gpu_memory_limit_mb"]
    if limit is not None:
        search["gpu_memory_limit_mb"] = limit
    cmd = command(binary, args, best["threads"], best["batch_size"], limit)
    return {
        "backend": args.backend,
        "warmup_seeds": args.warmup_seeds,
        "probe_seconds": args.probe_seconds,
        "results": rows,
        "best": best,
        "search": search,
        "best_command": shlex.join(cmd),
        "argv": cmd,
    }


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    stream = sys.stderr if args.run else sys.stdout
    binary, _ = benchmark.build(args)
    if not args.binary:
        binary = str(benchmark.ROOT / binary)
    print(
        f"每组先预热 {args.warmup_seeds} 个种子，再试跑约 {args.probe_seconds:g} 秒",
        file=stream,
        flush=True,
    )
    report = tune(binary, args)
    args.out_json.parent.mkdir(parents=True, exist_ok=True)
    args.out_json.write_text(
        json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    print("阶段      线程    批大小   显存 MiB    检查数     seeds/s", file=stream)
    for row in report["results"]:
        print(
            f"{row['stage']:<8} {row['threads']:>4} {row['batch_size']:>9} "
            f"{row['gpu_memory_limit_mb'] or ('—' if args.backend == 'cpu' else 'unlimited'):>8} "
            f"{row['checked']:>10} "
            f"{row['seeds_per_second']:>11}",
            file=stream,
        )
    print(f"报告 {args.out_json}\n最佳命令\n{report['best_command']}", file=stream)
    print(json.dumps({"search": report["search"]}, indent=2), file=stream, flush=True)
    return subprocess.run(report["argv"]).returncode if args.run else 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, RuntimeError, ValueError, subprocess.CalledProcessError) as exc:
        sys.exit(str(exc))
