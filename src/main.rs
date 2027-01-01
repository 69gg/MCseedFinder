mod accelerator;
mod cli;
mod config;
mod domain;
mod engine;
mod i18n;
mod native;
mod output;
mod tuning;

use std::process::ExitCode;
use std::sync::Arc;

use anyhow::{Result, bail};
use clap::FromArgMatches;
use serde_json::json;

use crate::accelerator::AcceleratorKind;
use crate::cli::{Cli, Command, FilterArgs, ListKind};
use crate::config::{CompiledFilter, SearchFileConfig, conditions_from_flags, load_file};
use crate::engine::{
    DEFAULT_BATCH_SIZE, DEFAULT_END, DEFAULT_RESULTS, DEFAULT_START, FULL_SEED_SPACE, SearchMode,
    SearchSettings, default_thread_count, evaluate_seed, generate_random_search_seed, search,
};
use crate::i18n::tr;
use crate::native::Version;

fn main() -> ExitCode {
    let initial_language = i18n::detect_initial_language();
    i18n::set_language(initial_language);

    match run(initial_language) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(error) => {
            eprintln!("{}{error:#}", tr("Error: ", "错误："));
            ExitCode::from(2)
        }
    }
}

fn run(initial_language: i18n::Language) -> Result<bool> {
    let matches = cli::localized_command(initial_language).get_matches();
    let cli = Cli::from_arg_matches(&matches)?;
    let language = i18n::resolve_runtime_language(cli.lang)?;
    i18n::set_language(language);

    match cli.command {
        Command::Find(arguments) => {
            let (file, filter) = load_filter(&arguments.filters, cli.mc_version.as_deref())?;
            let mut settings = search_settings(&arguments, &file)?;
            let filter = Arc::new(filter);
            let mut accelerator = settings.prepare(&filter)?;
            let tune = arguments.auto_tune.or(file.auto_tune).unwrap_or(true);
            if tune && arguments.probe_ms.is_none() {
                settings.threads = settings.threads.min(default_thread_count());
            }
            let seeds = arguments.warmup_seeds.or(file.warmup_seeds);
            let warmup = arguments.warmup.unwrap_or_else(|| {
                arguments.warmup_seeds.is_some() || file.warmup.unwrap_or(seeds.is_some())
            });
            if warmup || tune || arguments.probe_ms.is_some() {
                let rate = tuning::warmup(&filter, &settings, &mut accelerator, seeds)?;
                if let Some(ms) = arguments.probe_ms {
                    let duration = std::time::Duration::from_millis(ms.get().into());
                    output::write_probe_start(&settings, accelerator.info());
                    let outcome =
                        tuning::measure(&filter, &settings, &mut accelerator, duration, rate)?;
                    output::write_search_summary(&outcome);
                    return Ok(true);
                }
                if tune {
                    accelerator = tuning::tune(&filter, &mut settings, accelerator, rate)?;
                }
            }
            output::write_search_start(&settings, accelerator.info());
            let outcome = search(filter, &settings, &mut accelerator)?;
            for report in &outcome.reports {
                output::write_seed(report, arguments.format)?;
            }
            output::write_search_summary(&outcome);
            Ok(!outcome.reports.is_empty())
        }
        Command::Check(arguments) => {
            let (_, filter) = load_filter(&arguments.filters, cli.mc_version.as_deref())?;
            let report = evaluate_seed(arguments.seed, &filter)?;
            output::write_seed(&report, arguments.format)?;
            Ok(report.matched)
        }
        Command::List(arguments) => {
            let version = cli
                .mc_version
                .as_deref()
                .map(Version::resolve)
                .transpose()?
                .unwrap_or_default();
            match arguments.kind {
                ListKind::Versions => {
                    reject_piece_list_filter(arguments.structure.as_deref())?;
                    output::write_versions(arguments.json)?;
                }
                ListKind::Biomes => {
                    reject_piece_list_filter(arguments.structure.as_deref())?;
                    list_biomes(version, arguments.json)?;
                }
                ListKind::Structures => {
                    reject_piece_list_filter(arguments.structure.as_deref())?;
                    list_structures(version, arguments.json)?;
                }
                ListKind::Pieces => {
                    list_pieces(version, arguments.json, arguments.structure.as_deref())?
                }
            }
            Ok(true)
        }
    }
}

fn search_settings(
    arguments: &crate::cli::FindArgs,
    file: &SearchFileConfig,
) -> Result<SearchSettings> {
    let random = arguments.random || file.random.unwrap_or(false);
    let configured_start = arguments.start.or(file.start);
    let configured_end = arguments.end.or(file.end);
    let configured_random_seed = arguments.random_seed.or(file.random_seed);
    let configured_max_attempts = arguments.max_attempts.or(file.max_attempts);

    let mode = if random {
        if arguments.start.is_some() || arguments.end.is_some() {
            bail!(
                "{}",
                tr(
                    "random mode cannot set start/end; use --max-attempts to limit the number of checks",
                    "随机模式不能设置 start/end；请使用 --max-attempts 限制检查数量",
                )
            );
        }
        if !arguments.random && (file.start.is_some() || file.end.is_some()) {
            bail!(
                "{}",
                tr(
                    "JSON random mode cannot also set start/end",
                    "JSON 随机模式不能同时设置 start/end",
                )
            );
        }
        SearchMode::Random {
            random_seed: configured_random_seed.unwrap_or_else(generate_random_search_seed),
            max_attempts: configured_max_attempts.unwrap_or(FULL_SEED_SPACE),
        }
    } else {
        if configured_random_seed.is_some() || configured_max_attempts.is_some() {
            bail!(
                "{}",
                tr(
                    "random_seed/max_attempts can only be used in random mode; pass --random as well",
                    "random_seed/max_attempts 只能用于随机模式；请同时设置 --random",
                )
            );
        }
        SearchMode::Sequential {
            start: configured_start.unwrap_or(DEFAULT_START),
            end: configured_end.unwrap_or(DEFAULT_END),
        }
    };

    let settings = SearchSettings {
        mode,
        results: arguments
            .results
            .or(file.results)
            .unwrap_or(DEFAULT_RESULTS),
        threads: arguments
            .threads
            .or(file.threads)
            .unwrap_or_else(default_thread_count),
        batch_size: arguments
            .batch_size
            .or(file.batch_size)
            .unwrap_or(DEFAULT_BATCH_SIZE),
        accelerator: arguments
            .accelerator
            .or(file.accelerator)
            .unwrap_or(AcceleratorKind::Auto),
        gpu_device: arguments.gpu_device.or(file.gpu_device),
        gpu_memory_limit_mb: arguments.gpu_memory_limit_mb.or(file.gpu_memory_limit_mb),
        probe_duration: None,
        progress: arguments.progress,
    };
    settings.validate()?;
    Ok(settings)
}

fn load_filter(
    arguments: &FilterArgs,
    mc_version: Option<&str>,
) -> Result<(SearchFileConfig, CompiledFilter)> {
    let mut file = load_file(arguments.config.as_deref())?;
    let version = Version::resolve(mc_version.unwrap_or(&file.version))?;
    file.conditions.extend(conditions_from_flags(
        &arguments.spawn_biome,
        &arguments.biome_near,
        &arguments.structure_near,
        &arguments.piece_near,
        &arguments.stronghold_eyes,
    )?);
    let filter = CompiledFilter::compile(version, file.conditions)?;
    Ok((file.search, filter))
}

fn list_biomes(version: Version, as_json: bool) -> Result<()> {
    let mut entries = native::biomes(version)?;
    entries.sort_by(|left, right| {
        left.dimension
            .as_raw()
            .cmp(&right.dimension.as_raw())
            .then_with(|| left.name.cmp(&right.name))
    });
    if as_json {
        let values: Vec<_> = entries
            .iter()
            .map(|entry| {
                json!({
                    "name": entry.name,
                    "dimension": entry.dimension,
                    "id": entry.id,
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&values)?);
    } else {
        for entry in entries {
            println!("{:<10} {}", entry.dimension, entry.name);
        }
    }
    Ok(())
}

fn list_structures(version: Version, as_json: bool) -> Result<()> {
    let mut entries = native::structures(version)?;
    entries.sort_by(|left, right| {
        left.dimension
            .as_raw()
            .cmp(&right.dimension.as_raw())
            .then_with(|| left.name.cmp(&right.name))
    });
    if as_json {
        let values: Vec<_> = entries
            .iter()
            .map(|entry| {
                json!({
                    "name": entry.name,
                    "dimension": entry.dimension,
                    "accuracy": entry.accuracy.description(),
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&values)?);
    } else {
        for entry in entries {
            println!(
                "{:<10} {:<24} {}",
                entry.dimension,
                entry.name,
                entry.accuracy.description()
            );
        }
    }
    Ok(())
}

fn reject_piece_list_filter(structure: Option<&str>) -> Result<()> {
    if structure.is_some() {
        bail!(
            "{}",
            tr(
                "--structure can only be used with `list pieces`",
                "--structure 只能与 `list pieces` 一起使用",
            )
        );
    }
    Ok(())
}

fn list_pieces(version: Version, as_json: bool, structure: Option<&str>) -> Result<()> {
    let selected_structure = structure
        .map(|name| native::structure_by_name(version, name))
        .transpose()?;
    let structures = native::structures(version)?;
    let mut entries = native::pieces(version)?;
    if let Some(parent) = &selected_structure {
        entries.retain(|entry| entry.structure_id == parent.id);
    }
    entries.sort_by(|left, right| {
        let left_parent = structures
            .iter()
            .find(|entry| entry.id == left.structure_id)
            .map(|entry| entry.name.as_str())
            .unwrap_or("");
        let right_parent = structures
            .iter()
            .find(|entry| entry.id == right.structure_id)
            .map(|entry| entry.name.as_str())
            .unwrap_or("");
        left_parent
            .cmp(right_parent)
            .then_with(|| right.is_group.cmp(&left.is_group))
            .then_with(|| left.name.cmp(&right.name))
    });
    if as_json {
        let values = entries
            .iter()
            .map(|entry| {
                let parent = structures
                    .iter()
                    .find(|candidate| candidate.id == entry.structure_id)
                    .map(|candidate| candidate.name.as_str())
                    .unwrap_or("unknown");
                json!({
                    "structure": parent,
                    "name": entry.name,
                    "kind": if entry.is_group { "group" } else { "piece" },
                    "accuracy": entry.accuracy.description(),
                })
            })
            .collect::<Vec<_>>();
        println!("{}", serde_json::to_string_pretty(&values)?);
    } else {
        for entry in entries {
            let parent = structures
                .iter()
                .find(|candidate| candidate.id == entry.structure_id)
                .map(|candidate| candidate.name.as_str())
                .unwrap_or("unknown");
            println!(
                "{:<20} {:<6} {:<64} {}",
                parent,
                if entry.is_group { "group" } else { "piece" },
                entry.name,
                entry.accuracy.description()
            );
        }
    }
    Ok(())
}
