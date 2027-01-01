use std::io::{self, Write};

use anyhow::{Context, Result};

use crate::accelerator::AcceleratorInfo;
use crate::cli::OutputFormat;
use crate::engine::{ConditionReport, SearchMode, SearchOutcome, SearchSettings, SeedReport};
use crate::i18n::{is_zh, tr};

pub fn write_versions(as_json: bool) -> Result<()> {
    let versions = crate::native::Version::all();
    if as_json {
        println!("{}", serde_json::to_string_pretty(&versions)?);
    } else {
        println!(
            "{}",
            tr(
                "Version   Overworld Y  Strongholds  End gateway  GPU spawn  GPU stronghold  GPU gateway",
                "版本      主世界 Y     要塞数       末地折跃门   GPU 出生点 GPU 要塞        GPU 折跃门",
            )
        );
        for v in versions {
            let marker = if v.default { "*" } else { " " };
            let range = format!("{}..={}", v.y_min, v.y_max);
            println!(
                "{:<9} {:<12} {:<12} {:<12} {:<10} {:<15} {}",
                format!("{}{marker}", v.name),
                range,
                v.stronghold_count,
                v.end_gateway,
                v.gpu_spawn,
                v.gpu_stronghold,
                v.gpu_end_gateway
            );
        }
        println!("{}", tr("* default version", "* 默认版本"));
    }
    Ok(())
}

pub fn write_search_start(settings: &SearchSettings, accelerator: &AcceleratorInfo) {
    if is_zh() {
        eprintln!("搜索后端：{}", accelerator.description());
    } else {
        eprintln!("Search backend: {}", accelerator.description());
    }
    if let Some(mb) = settings.gpu_memory_limit_mb
        && accelerator.device.is_some()
    {
        let label = tr("GPU memory limit: ", "GPU 显存上限：");
        eprintln!("{label}{mb} MiB, batch_size={}", settings.batch_size);
    }
    if let SearchMode::Random {
        random_seed,
        max_attempts,
    } = settings.mode
    {
        if is_zh() {
            eprintln!(
                "随机搜索：random_seed={random_seed}，目标 {} 个，最多检查 {max_attempts} 个不重复种子",
                settings.results
            );
        } else {
            eprintln!(
                "Random search: random_seed={random_seed}, target {} matches, max {max_attempts} unique seeds",
                settings.results
            );
        }
    }
}

pub fn write_seed(report: &SeedReport, format: OutputFormat) -> Result<()> {
    let stdout = io::stdout();
    let mut output = stdout.lock();
    match format {
        OutputFormat::Text => write_seed_text(&mut output, report),
        OutputFormat::Jsonl => {
            serde_json::to_writer(&mut output, report).context(tr(
                "failed to serialize JSON output",
                "无法序列化 JSON 输出",
            ))?;
            writeln!(output).context(tr("failed to write stdout", "无法写入标准输出"))
        }
    }
}

pub fn write_search_summary(outcome: &SearchOutcome) {
    let seconds = outcome.elapsed.as_secs_f64();
    let rate = outcome.checked as f64 / seconds.max(0.001);
    if is_zh() {
        eprintln!(
            "完成：检查 {} 个种子，找到 {} 个，用时 {:.3}s（{:.0} seeds/s）",
            outcome.checked,
            outcome.reports.len(),
            seconds,
            rate
        );
    } else {
        eprintln!(
            "Done: checked {} seeds, found {} matches in {:.3}s ({:.0} seeds/s)",
            outcome.checked,
            outcome.reports.len(),
            seconds,
            rate
        );
    }
    if outcome.gpu_candidates > 0 {
        let retained = outcome.gpu_survivors as f64 * 100.0 / outcome.gpu_candidates as f64;
        if outcome.gpu_pre_spawn_candidates > 0 {
            let pre_spawn_retained = outcome.gpu_pre_spawn_survivors as f64 * 100.0
                / outcome.gpu_pre_spawn_candidates as f64;
            if is_zh() {
                eprintln!(
                    "GPU 出生点前结构预筛：保留 {}/{}（{pre_spawn_retained:.3}%）",
                    outcome.gpu_pre_spawn_survivors, outcome.gpu_pre_spawn_candidates
                );
            } else {
                eprintln!(
                    "GPU pre-spawn structure filter: retained {}/{} ({pre_spawn_retained:.3}%)",
                    outcome.gpu_pre_spawn_survivors, outcome.gpu_pre_spawn_candidates
                );
            }
        }
        if outcome.gpu_outer_coarse_candidates > 0 {
            let retained = outcome.gpu_outer_coarse_survivors as f64 * 100.0
                / outcome.gpu_outer_coarse_candidates as f64;
            if is_zh() {
                eprintln!(
                    "GPU 外层出生点粗筛：保留 {}/{}（{retained:.3}%）",
                    outcome.gpu_outer_coarse_survivors, outcome.gpu_outer_coarse_candidates
                );
            } else {
                eprintln!(
                    "GPU outer spawn coarse filter: retained {}/{} ({retained:.3}%)",
                    outcome.gpu_outer_coarse_survivors, outcome.gpu_outer_coarse_candidates
                );
            }
        }
        if outcome.gpu_coarse_candidates > 0 {
            let coarse_retained =
                outcome.gpu_coarse_survivors as f64 * 100.0 / outcome.gpu_coarse_candidates as f64;
            if is_zh() {
                eprintln!(
                    "GPU 出生点粗筛：保留 {}/{}（{coarse_retained:.3}%）",
                    outcome.gpu_coarse_survivors, outcome.gpu_coarse_candidates
                );
            } else {
                eprintln!(
                    "GPU spawn coarse filter: retained {}/{} ({coarse_retained:.3}%)",
                    outcome.gpu_coarse_survivors, outcome.gpu_coarse_candidates
                );
            }
        }
        if is_zh() {
            eprintln!(
                "GPU 预筛选：{}，保留 {}/{}（{retained:.3}%）",
                outcome.accelerator.description(),
                outcome.gpu_survivors,
                outcome.gpu_candidates
            );
        } else {
            eprintln!(
                "GPU prefilter: {}, retained {}/{} ({retained:.3}%)",
                outcome.accelerator.description(),
                outcome.gpu_survivors,
                outcome.gpu_candidates
            );
        }
        if let Some(timings) = outcome.gpu_timings {
            let overhead = outcome.elapsed.saturating_sub(timings.measured());
            if is_zh() {
                eprintln!(
                    "GPU 流水线耗时：种子准备 {:.3}s，出生点前预筛 {:.3}s，外层出生点估算 {:.3}s，外层粗筛 {:.3}s，内层出生点细化 {:.3}s，精估粗筛 {:.3}s，地表出生点细化 {:.3}s，最终预筛 {:.3}s，CPU 精确复核 {:.3}s，其他 {:.3}s",
                    timings.candidate_preparation.as_secs_f64(),
                    timings.pre_spawn_filter.as_secs_f64(),
                    timings.spawn_outer_estimation.as_secs_f64(),
                    timings.outer_coarse_filter.as_secs_f64(),
                    timings.spawn_estimation.as_secs_f64(),
                    timings.coarse_filter.as_secs_f64(),
                    timings.spawn_refinement.as_secs_f64(),
                    timings.exact_filter.as_secs_f64(),
                    timings.cpu_validation.as_secs_f64(),
                    overhead.as_secs_f64(),
                );
            } else {
                eprintln!(
                    "GPU pipeline timings: candidate prep {:.3}s, pre-spawn filter {:.3}s, outer spawn est {:.3}s, outer coarse {:.3}s, inner spawn refine {:.3}s, estimate coarse {:.3}s, surface spawn refine {:.3}s, final prefilter {:.3}s, CPU exact validation {:.3}s, overhead {:.3}s",
                    timings.candidate_preparation.as_secs_f64(),
                    timings.pre_spawn_filter.as_secs_f64(),
                    timings.spawn_outer_estimation.as_secs_f64(),
                    timings.outer_coarse_filter.as_secs_f64(),
                    timings.spawn_estimation.as_secs_f64(),
                    timings.coarse_filter.as_secs_f64(),
                    timings.spawn_refinement.as_secs_f64(),
                    timings.exact_filter.as_secs_f64(),
                    timings.cpu_validation.as_secs_f64(),
                    overhead.as_secs_f64(),
                );
            }
        }
    }
    if outcome.exhausted {
        if is_zh() {
            eprintln!(
                "搜索空间或最大尝试次数已耗尽：目标 {} 个，实际找到 {} 个",
                outcome.requested_results,
                outcome.reports.len()
            );
        } else {
            eprintln!(
                "Search space or max attempts exhausted: requested {}, found {}",
                outcome.requested_results,
                outcome.reports.len()
            );
        }
    }
    if let SearchMode::Random { random_seed, .. } = outcome.mode {
        if is_zh() {
            eprintln!("可使用 --random --random-seed {random_seed} 复现相同遍历顺序");
        } else {
            eprintln!("Reproduce this traversal order with --random --random-seed {random_seed}");
        }
    }
}

fn write_seed_text(output: &mut impl Write, report: &SeedReport) -> Result<()> {
    let marker = if report.matched {
        tr("MATCH", "匹配")
    } else {
        tr("NO MATCH", "不匹配")
    };
    let spawn = &report.spawn.position;
    let y = spawn
        .y
        .map(|value| value.to_string())
        .unwrap_or_else(|| "?".to_owned());
    writeln!(
        output,
        "seed={} [{}] spawn=({}, {}, {}) biome={}",
        report.seed, marker, spawn.x, y, spawn.z, report.spawn.biome
    )
    .context(tr("failed to write stdout", "无法写入标准输出"))?;
    write_condition(output, &report.filter, 0)
}

fn write_condition(output: &mut impl Write, report: &ConditionReport, depth: usize) -> Result<()> {
    let indent = "  ".repeat(depth + 1);
    let marker = if report.matched { "✓" } else { "✗" };
    writeln!(output, "{indent}{marker} {}", report.description)
        .context(tr("failed to write stdout", "无法写入标准输出"))?;
    for hit in &report.hits {
        let y = hit
            .position
            .y
            .map(|value| format!(", {value}"))
            .unwrap_or_default();
        let parent = hit
            .parent_position
            .map(|position| {
                if is_zh() {
                    format!("；父结构起点 ({}, {})", position.x, position.z)
                } else {
                    format!("; parent origin ({}, {})", position.x, position.z)
                }
            })
            .unwrap_or_default();
        let eyes = hit
            .eye_count
            .zip(hit.eye_mask)
            .map(|(count, mask)| {
                if is_zh() {
                    format!("；已有末影之眼 {count}/12（mask={mask:#05x}）")
                } else {
                    format!("; preset eyes {count}/12 (mask={mask:#05x})")
                }
            })
            .unwrap_or_default();
        if is_zh() {
            writeln!(
                output,
                "{indent}  - {} {} ({x}{y}, {z}){parent}{eyes} 距离 {distance:.1}",
                hit.dimension,
                hit.name,
                x = hit.position.x,
                z = hit.position.z,
                distance = hit.distance,
            )
        } else {
            writeln!(
                output,
                "{indent}  - {} {} ({x}{y}, {z}){parent}{eyes}, distance {distance:.1}",
                hit.dimension,
                hit.name,
                x = hit.position.x,
                z = hit.position.z,
                distance = hit.distance,
            )
        }
        .context(tr("failed to write stdout", "无法写入标准输出"))?;
    }
    for child in &report.children {
        write_condition(output, child, depth + 1)?;
    }
    Ok(())
}

pub fn write_probe_start(settings: &SearchSettings, accelerator: &AcceleratorInfo) {
    let label = tr("Search backend: ", "搜索后端：");
    eprintln!("{label}{}", accelerator.description());
    eprintln!("{} batch_size={}", tr("Probe", "试跑"), settings.batch_size);
}

pub fn write_warmup(outcome: &SearchOutcome) {
    let count = outcome.checked;
    let seconds = outcome.elapsed.as_secs_f64();
    if is_zh() {
        eprintln!("预热完成：检查 {count} 个种子，用时 {seconds:.6}s");
    } else {
        eprintln!("Warmup: checked {count} seeds in {seconds:.6}s");
    }
}

pub fn write_tuning(settings: &SearchSettings, trials: usize, rate: f64) {
    let budget = settings.gpu_memory_limit_mb.map_or_else(
        || tr("unlimited", "不额外限制").to_owned(),
        |mb| mb.to_string(),
    );
    let threads = settings.threads;
    let batch = settings.batch_size;
    if is_zh() {
        eprintln!(
            "自动调参：实测 {trials} 组，最快 threads={threads}, batch_size={batch}, gpu_memory_limit_mb={budget}（{rate:.0} seeds/s）"
        );
    } else {
        eprintln!(
            "Auto-tune: best of {trials} trials: threads={threads}, batch_size={batch}, gpu_memory_limit_mb={budget} ({rate:.0} seeds/s)"
        );
    }
}
