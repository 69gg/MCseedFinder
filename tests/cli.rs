use std::collections::HashSet;
use std::path::PathBuf;
use std::process::{Command, Output};

use serde_json::Value;

fn run(arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mcseed-finder"))
        .args(arguments)
        .output()
        .expect("CLI 应能启动")
}

#[cfg(feature = "cuda")]
const COMPILED_GPU_BACKEND: &str = "cuda";
#[cfg(feature = "rocm")]
const COMPILED_GPU_BACKEND: &str = "rocm";

fn json_lines(output: &Output) -> Vec<Value> {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| serde_json::from_str(line).expect("每行应为 JSON"))
        .collect()
}

#[test]
fn lists_all_structure_families() {
    let output = run(&["list", "structures", "--json"]);
    assert!(output.status.success());
    let entries: Vec<Value> = serde_json::from_slice(&output.stdout).expect("结构列表 JSON");
    assert_eq!(entries.len(), 23);
    assert!(
        entries
            .iter()
            .any(|entry| entry["name"] == "abandoned_camp")
    );
    assert!(entries.iter().any(|entry| entry["name"] == "nether_fossil"));
    assert!(
        entries
            .iter()
            .any(|entry| entry["name"] == "trial_chambers")
    );
    assert!(entries.iter().any(|entry| entry["name"] == "stronghold"));
}

#[test]
fn lists_village_groups_and_exact_piece_names() {
    let output = run(&["list", "pieces", "--structure", "village", "--json"]);
    assert!(output.status.success());
    let entries: Vec<Value> = serde_json::from_slice(&output.stdout).expect("村庄子结构列表 JSON");
    assert!(entries.len() > 500);
    assert!(
        entries
            .iter()
            .any(|entry| { entry["name"] == "blacksmith" && entry["kind"] == "group" })
    );
    assert!(entries.iter().any(|entry| {
        entry["name"] == "village/plains/houses/plains_weaponsmith_1" && entry["kind"] == "piece"
    }));
}

#[test]
fn checks_known_village_blacksmith_and_reports_its_parent() {
    let output = run(&[
        "check",
        "0",
        "--piece-near",
        "village:blacksmith:1024",
        "--format",
        "jsonl",
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = &json_lines(&output)[0];
    let condition = &report["filter"]["children"][0];
    assert_eq!(condition["condition"], "structure_piece_near");
    assert_eq!(
        condition["hits"][0]["name"],
        "village/plains/houses/plains_weaponsmith_1"
    );
    assert_eq!(condition["hits"][0]["position"]["x"], 267);
    assert_eq!(condition["hits"][0]["position"]["y"], 71);
    assert_eq!(condition["hits"][0]["position"]["z"], 960);
    assert_eq!(condition["hits"][0]["parent_position"]["x"], 272);
    assert_eq!(condition["hits"][0]["parent_position"]["z"], 944);
}

#[test]
fn checks_end_city_from_the_first_gateway_outer_island_exit() {
    let output = run(&[
        "check",
        "2",
        "--structure-near",
        "end_city:500",
        "--format",
        "jsonl",
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = &json_lines(&output)[0];
    let condition = &report["filter"]["children"][0];
    assert_eq!(condition["condition"], "structure_near");
    assert!(
        condition["description"]
            .as_str()
            .expect("条件说明")
            .contains("end_gateway (-865, 637)")
    );
    assert_eq!(condition["hits"][0]["position"]["x"], -1232);
    assert_eq!(condition["hits"][0]["position"]["z"], 416);
}

#[test]
fn reports_and_filters_the_eye_located_stronghold_portal() {
    let output = run(&[
        "--mc-version",
        "26.2",
        "check",
        "0",
        "--stronghold-eyes",
        "2",
        "--format",
        "jsonl",
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = &json_lines(&output)[0];
    let condition = &report["filter"]["children"][0];
    assert_eq!(condition["condition"], "stronghold_eyes");
    assert_eq!(condition["observed_count"], 2);
    assert_eq!(condition["hits"][0]["eye_count"], 2);
    assert_eq!(condition["hits"][0]["eye_mask"], 0x030);
    assert_eq!(condition["hits"][0]["position"]["x"], -196);
    assert_eq!(condition["hits"][0]["position"]["z"], -1728);
    assert_eq!(condition["hits"][0]["parent_position"]["x"], -204);
    assert_eq!(condition["hits"][0]["parent_position"]["z"], -1692);

    let no_match = run(&["check", "0", "--stronghold-eyes", "3"]);
    assert_eq!(no_match.status.code(), Some(1));

    let invalid = run(&["check", "0", "--stronghold-eyes", "13"]);
    assert_eq!(invalid.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("cannot exceed 12"));

    let reversed = run(&["check", "0", "--stronghold-eyes", "5..2"]);
    assert_eq!(reversed.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&reversed.stderr).contains("cannot be less than"));
}

#[test]
fn rejects_a_piece_selector_not_owned_by_the_parent_structure() {
    let output = run(&["check", "0", "--piece-near", "shipwreck:blacksmith:1024"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("does not support piece selector"));
}

#[test]
fn checks_known_seed_with_tracked_example_config() {
    let config = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/village_and_nether.json");
    let output = Command::new(env!("CARGO_BIN_EXE_mcseed-finder"))
        .args(["check", "0", "--config"])
        .arg(config)
        .args(["--format", "jsonl"])
        .output()
        .expect("CLI 应能启动");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = &json_lines(&output)[0];
    assert_eq!(report["matched"], true);
    assert_eq!(report["spawn"]["position"]["x"], -32);
    assert_eq!(report["spawn"]["biome"], "forest");
}

#[test]
fn parallel_search_keeps_numeric_result_order() {
    let common = [
        "find",
        "--auto-tune=false",
        "--start",
        "0",
        "--end",
        "64",
        "--count",
        "3",
        "--batch-size",
        "16",
        "--spawn-biome",
        "forest",
        "--format",
        "jsonl",
    ];
    let mut single_arguments = common.to_vec();
    single_arguments.extend(["--threads", "1"]);
    let mut parallel_arguments = common.to_vec();
    parallel_arguments.extend(["--threads", "4"]);

    let single = run(&single_arguments);
    let parallel = run(&parallel_arguments);
    assert!(single.status.success());
    assert!(parallel.status.success());
    let single_seeds: Vec<i64> = json_lines(&single)
        .iter()
        .map(|value| value["seed"].as_i64().expect("seed"))
        .collect();
    let parallel_seeds: Vec<i64> = json_lines(&parallel)
        .iter()
        .map(|value| value["seed"].as_i64().expect("seed"))
        .collect();
    assert_eq!(single_seeds, vec![0, 1, 2]);
    assert_eq!(parallel_seeds, single_seeds);
}

#[test]
fn village_piece_search_is_reproducible_across_threads() {
    let common = [
        "find",
        "--auto-tune=false",
        "--start",
        "0",
        "--end",
        "16",
        "--count",
        "3",
        "--batch-size",
        "4",
        "--piece-near",
        "village:blacksmith:1024",
        "--format",
        "jsonl",
    ];
    let mut single_arguments = common.to_vec();
    single_arguments.extend(["--threads", "1"]);
    let mut parallel_arguments = common.to_vec();
    parallel_arguments.extend(["--threads", "4"]);

    let single = run(&single_arguments);
    let parallel = run(&parallel_arguments);
    assert!(single.status.success());
    assert!(parallel.status.success());
    let seeds = |output: &Output| -> Vec<i64> {
        json_lines(output)
            .iter()
            .map(|value| value["seed"].as_i64().expect("seed"))
            .collect()
    };
    assert_eq!(seeds(&single).len(), 3);
    assert_eq!(seeds(&single), seeds(&parallel));
}

#[test]
fn stronghold_eye_search_is_reproducible_across_threads() {
    let common = [
        "find",
        "--auto-tune=false",
        "--start",
        "0",
        "--end",
        "8",
        "--count",
        "3",
        "--batch-size",
        "2",
        "--stronghold-eyes",
        "0..12",
        "--format",
        "jsonl",
    ];
    let mut single_arguments = common.to_vec();
    single_arguments.extend(["--threads", "1"]);
    let mut parallel_arguments = common.to_vec();
    parallel_arguments.extend(["--threads", "4"]);

    let single = run(&single_arguments);
    let parallel = run(&parallel_arguments);
    assert!(single.status.success());
    assert!(parallel.status.success());
    let seeds = |output: &Output| -> Vec<i64> {
        json_lines(output)
            .iter()
            .map(|value| value["seed"].as_i64().expect("seed"))
            .collect()
    };
    assert_eq!(seeds(&single), vec![0, 1, 2]);
    assert_eq!(seeds(&parallel), seeds(&single));
}

#[test]
fn random_search_is_reproducible_across_thread_counts() {
    let common = [
        "find",
        "--auto-tune=false",
        "--random",
        "--random-seed",
        "42",
        "--max-attempts",
        "128",
        "--count",
        "3",
        "--batch-size",
        "16",
        "--spawn-biome",
        "forest",
        "--format",
        "jsonl",
    ];
    let mut single_arguments = common.to_vec();
    single_arguments.extend(["--threads", "1"]);
    let mut parallel_arguments = common.to_vec();
    parallel_arguments.extend(["--threads", "4"]);

    let single = run(&single_arguments);
    let parallel = run(&parallel_arguments);
    assert!(single.status.success());
    assert!(parallel.status.success());
    let seeds = |output: &Output| -> Vec<i64> {
        json_lines(output)
            .iter()
            .map(|value| value["seed"].as_i64().expect("seed"))
            .collect()
    };
    assert_eq!(seeds(&single).len(), 3);
    assert_eq!(seeds(&single), seeds(&parallel));
    assert!(String::from_utf8_lossy(&single.stderr).contains("random_seed=42"));
}

#[test]
fn random_search_honors_requested_count_without_duplicates() {
    let output = run(&[
        "find",
        "--auto-tune=false",
        "--random",
        "--random-seed",
        "20260725",
        "--max-attempts",
        "64",
        "--count",
        "7",
        "--threads",
        "4",
        "--batch-size",
        "16",
        "--format",
        "jsonl",
    ]);
    assert!(output.status.success());
    let seeds: Vec<i64> = json_lines(&output)
        .iter()
        .map(|value| value["seed"].as_i64().expect("seed"))
        .collect();
    assert_eq!(seeds.len(), 7);
    assert_eq!(seeds.iter().copied().collect::<HashSet<_>>().len(), 7);
}

#[cfg(any(feature = "cuda", feature = "rocm"))]
#[test]
fn gpu_pipeline_matches_cpu_across_batch_thread_and_gateway_anchors_when_available() {
    let probe = run(&[
        "find",
        "--auto-tune=false",
        "--start",
        "0",
        "--end",
        "1",
        "--count",
        "1",
        "--accelerator",
        COMPILED_GPU_BACKEND,
        "--structure-near",
        "village:1024",
        "--format",
        "jsonl",
    ]);
    if !probe.status.success() {
        let error = String::from_utf8_lossy(&probe.stderr);
        if error.contains("没有检测到") || error.contains("运行时不可用") {
            return;
        }
        panic!("GPU 探测失败：{error}");
    }

    let common = [
        "find",
        "--auto-tune=false",
        "--start",
        "-16",
        "--end",
        "128",
        "--count",
        "8",
        "--structure-near",
        "village:1024",
        "--format",
        "jsonl",
    ];
    let mut cpu_arguments = common.to_vec();
    cpu_arguments.extend([
        "--accelerator",
        "cpu",
        "--threads",
        "4",
        "--batch-size",
        "7",
    ]);
    let mut single_gpu_arguments = common.to_vec();
    single_gpu_arguments.extend([
        "--accelerator",
        COMPILED_GPU_BACKEND,
        "--threads",
        "1",
        "--batch-size",
        "1",
    ]);
    let mut parallel_gpu_arguments = common.to_vec();
    parallel_gpu_arguments.extend([
        "--accelerator",
        COMPILED_GPU_BACKEND,
        "--threads",
        "4",
        "--batch-size",
        "9",
    ]);

    let cpu = run(&cpu_arguments);
    let single_gpu = run(&single_gpu_arguments);
    let parallel_gpu = run(&parallel_gpu_arguments);
    for output in [&cpu, &single_gpu, &parallel_gpu] {
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let expected = json_lines(&cpu);
    assert_eq!(expected.len(), 8);
    assert_eq!(json_lines(&single_gpu), expected);
    assert_eq!(json_lines(&parallel_gpu), expected);

    let random_common = [
        "find",
        "--auto-tune=false",
        "--random",
        "--random-seed",
        "20260726",
        "--max-attempts",
        "64",
        "--count",
        "6",
        "--structure-near",
        "village:1024",
        "--format",
        "jsonl",
    ];
    let mut random_cpu_arguments = random_common.to_vec();
    random_cpu_arguments.extend([
        "--accelerator",
        "cpu",
        "--threads",
        "3",
        "--batch-size",
        "5",
    ]);
    let mut random_gpu_arguments = random_common.to_vec();
    random_gpu_arguments.extend([
        "--accelerator",
        COMPILED_GPU_BACKEND,
        "--threads",
        "4",
        "--batch-size",
        "7",
    ]);
    let random_cpu = run(&random_cpu_arguments);
    let random_gpu = run(&random_gpu_arguments);
    assert!(
        random_cpu.status.success(),
        "{}",
        String::from_utf8_lossy(&random_cpu.stderr)
    );
    assert!(
        random_gpu.status.success(),
        "{}",
        String::from_utf8_lossy(&random_gpu.stderr)
    );
    assert_eq!(json_lines(&random_gpu), json_lines(&random_cpu));

    let gateway_common = [
        "find",
        "--auto-tune=false",
        "--start",
        "0",
        "--end",
        "128",
        "--count",
        "8",
        "--threads",
        "4",
        "--batch-size",
        "16",
        "--structure-near",
        "end_city:500",
        "--format",
        "jsonl",
    ];
    let mut gateway_cpu_arguments = gateway_common.to_vec();
    gateway_cpu_arguments.extend(["--accelerator", "cpu"]);
    let mut gateway_gpu_arguments = gateway_common.to_vec();
    gateway_gpu_arguments.extend(["--accelerator", COMPILED_GPU_BACKEND]);
    let gateway_cpu = run(&gateway_cpu_arguments);
    let gateway_gpu = run(&gateway_gpu_arguments);
    assert!(
        gateway_cpu.status.success(),
        "{}",
        String::from_utf8_lossy(&gateway_cpu.stderr)
    );
    assert!(
        gateway_gpu.status.success(),
        "{}",
        String::from_utf8_lossy(&gateway_gpu.stderr)
    );
    assert_eq!(json_lines(&gateway_gpu), json_lines(&gateway_cpu));
}

#[test]
fn random_search_settings_can_come_from_json_config() {
    let config = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/random_search.json");
    let output = Command::new(env!("CARGO_BIN_EXE_mcseed-finder"))
        .args(["find", "--auto-tune=false", "--config"])
        .arg(config)
        .args(["--count", "1", "--threads", "2", "--format", "jsonl"])
        .output()
        .expect("CLI 应能启动");
    assert!(output.status.success());
    assert_eq!(json_lines(&output).len(), 1);
    assert!(String::from_utf8_lossy(&output.stderr).contains("random_seed=20260725"));
}

#[test]
fn explicit_random_mode_overrides_a_configs_sequential_range() {
    let config = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/village_and_nether.json");
    let output = Command::new(env!("CARGO_BIN_EXE_mcseed-finder"))
        .args(["find", "--auto-tune=false", "--random", "--config"])
        .arg(config)
        .args([
            "--random-seed",
            "20260725",
            "--max-attempts",
            "128",
            "--count",
            "1",
            "--threads",
            "2",
            "--format",
            "jsonl",
        ])
        .output()
        .expect("CLI 应能启动");
    assert!(output.status.success());
    assert_eq!(json_lines(&output).len(), 1);
}

#[test]
fn random_only_options_reject_sequential_or_mixed_modes() {
    let mixed = run(&["find", "--random", "--start", "0"]);
    assert_eq!(mixed.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&mixed.stderr).contains("cannot set start/end"));

    let missing_mode = run(&["find", "--random-seed", "42"]);
    assert_eq!(missing_mode.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&missing_mode.stderr).contains("can only be used in random mode")
    );

    let zero_attempts = run(&["find", "--random", "--max-attempts", "0"]);
    assert_eq!(zero_attempts.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&zero_attempts.stderr).contains("must be greater than 0"));
}

#[test]
fn cpu_accelerator_rejects_a_gpu_device_and_reports_selection() {
    let invalid = run(&[
        "find",
        "--start",
        "0",
        "--end",
        "1",
        "--accelerator",
        "cpu",
        "--gpu-device",
        "0",
    ]);
    assert_eq!(invalid.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("gpu-device"));

    let cpu = run(&[
        "find",
        "--auto-tune=false",
        "--start",
        "0",
        "--end",
        "1",
        "--accelerator",
        "cpu",
        "--format",
        "jsonl",
    ]);
    assert!(cpu.status.success());
    assert!(String::from_utf8_lossy(&cpu.stderr).contains("Search backend: cpu"));

    let portable_auto = run(&[
        "find",
        "--auto-tune=false",
        "--start",
        "0",
        "--end",
        "1",
        "--accelerator",
        "auto",
        "--gpu-device",
        "0",
        "--structure-near",
        "village:1024",
        "--format",
        "jsonl",
    ]);
    assert!(
        portable_auto.status.success(),
        "{}",
        String::from_utf8_lossy(&portable_auto.stderr)
    );
}

#[cfg(not(any(feature = "cuda", feature = "rocm")))]
#[test]
fn explicit_gpu_acceleration_requires_a_gpu_build() {
    let output = run(&[
        "find",
        "--start",
        "0",
        "--end",
        "1",
        "--accelerator",
        "cuda",
        "--structure-near",
        "village:128",
    ]);
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("--features cuda"));
}

#[cfg(any(feature = "cuda", feature = "rocm"))]
#[test]
fn compiled_gpu_search_matches_cpu_on_a_small_fixed_range_when_available() {
    let backend = if cfg!(feature = "cuda") {
        "cuda"
    } else {
        "rocm"
    };
    let common = [
        "find",
        "--auto-tune=false",
        "--start",
        "0",
        "--end",
        "64",
        "--count",
        "5",
        "--threads",
        "4",
        "--batch-size",
        "32",
        "--structure-near",
        "village:1024",
        "--format",
        "jsonl",
    ];
    let mut cpu_arguments = common.to_vec();
    cpu_arguments.extend(["--accelerator", "cpu"]);
    let mut gpu_arguments = common.to_vec();
    gpu_arguments.extend(["--accelerator", backend]);
    let mut gpu_single_thread_arguments = common.to_vec();
    let thread_count = gpu_single_thread_arguments
        .iter_mut()
        .skip_while(|argument| **argument != "--threads")
        .nth(1)
        .expect("测试参数应包含线程数");
    *thread_count = "1";
    gpu_single_thread_arguments.extend(["--accelerator", backend]);
    let cpu = run(&cpu_arguments);
    let gpu = run(&gpu_arguments);
    if gpu.status.code() == Some(2) {
        let stderr = String::from_utf8_lossy(&gpu.stderr);
        if stderr.contains("devices detected")
            || stderr.contains("runtime unavailable")
            || stderr.contains("detect GPU devices failed")
        {
            return;
        }
    }
    assert!(cpu.status.success());
    assert!(
        gpu.status.success(),
        "{}",
        String::from_utf8_lossy(&gpu.stderr)
    );
    assert_eq!(json_lines(&gpu), json_lines(&cpu));
    let gpu_single_thread = run(&gpu_single_thread_arguments);
    assert!(
        gpu_single_thread.status.success(),
        "{}",
        String::from_utf8_lossy(&gpu_single_thread.stderr)
    );
    assert_eq!(json_lines(&gpu_single_thread), json_lines(&gpu));
    let gpu_stderr = String::from_utf8_lossy(&gpu.stderr);
    assert!(gpu_stderr.contains(&format!("Search backend: {backend}:")));
    assert!(gpu_stderr.contains("GPU pre-spawn structure filter:"));
    assert!(gpu_stderr.contains("GPU outer spawn coarse filter:"));
    assert!(gpu_stderr.contains("GPU spawn coarse filter:"));
    assert!(gpu_stderr.contains("GPU prefilter:"));
    assert!(gpu_stderr.contains("outer spawn est"));
    assert!(gpu_stderr.contains("inner spawn refine"));
}

#[test]
fn build_and_runtime_inputs_do_not_reference_ignored_game_sources() {
    let tracked_inputs = [
        include_str!("../Cargo.toml"),
        include_str!("../build.rs"),
        include_str!("../src/main.rs"),
        include_str!("../src/accelerator.rs"),
        include_str!("../src/cli.rs"),
        include_str!("../src/config.rs"),
        include_str!("../src/engine.rs"),
        include_str!("../src/i18n.rs"),
        include_str!("../src/native.rs"),
        include_str!("../src/output.rs"),
        include_str!("../native/bridge.c"),
        include_str!("../native/jigsaw.c"),
        include_str!("../native/jigsaw.h"),
        include_str!("../native/version.h"),
        include_str!("../native/version.c"),
        include_str!("../native/gpu/spawn_config.c"),
        include_str!("../native/gpu/spawn.h"),
        include_str!("../native/gpu/abi.h"),
        include_str!("../native/gpu/placement.h"),
        include_str!("../native/gpu/reference.c"),
        include_str!("../native/gpu/backend.cu"),
        include_str!("../native/generated/village_26_4_1.inc"),
        include_str!("../native/generated/village_26_4.inc"),
        include_str!("../native/generated/village_26_3.inc"),
        include_str!("../native/generated/village_26_2.inc"),
    ];
    for input in tracked_inputs {
        assert!(!input.contains("sources/"));
        assert!(!input.contains("server.jar"));
        assert!(!input.contains("client.jar"));
    }
}

#[test]
fn exit_codes_distinguish_no_match_from_invalid_input() {
    let no_match = run(&["check", "0", "--spawn-biome", "desert", "--format", "jsonl"]);
    assert_eq!(no_match.status.code(), Some(1));
    assert_eq!(json_lines(&no_match)[0]["matched"], false);

    let invalid = run(&["check", "0", "--structure-near", "not_a_structure:64"]);
    assert_eq!(invalid.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("unknown structure"));
}

#[test]
fn cli_language_defaults_to_english_and_switches_between_en_and_zh() {
    let default_short_help = Command::new(env!("CARGO_BIN_EXE_mcseed-finder"))
        .arg("-h")
        .env_remove("MCSEED_LANG")
        .output()
        .expect("CLI should start");
    assert!(default_short_help.status.success());
    assert!(
        String::from_utf8_lossy(&default_short_help.stdout).contains("Minecraft Java seed finder")
    );

    let default_help = Command::new(env!("CARGO_BIN_EXE_mcseed-finder"))
        .arg("--help")
        .env_remove("MCSEED_LANG")
        .output()
        .expect("CLI should start");
    assert!(default_help.status.success());
    assert!(String::from_utf8_lossy(&default_help.stdout).contains("Search Minecraft Java seeds"));

    let zh_help = Command::new(env!("CARGO_BIN_EXE_mcseed-finder"))
        .args(["--lang", "zh", "-h"])
        .env_remove("MCSEED_LANG")
        .output()
        .expect("CLI should start");
    assert!(zh_help.status.success());
    assert!(String::from_utf8_lossy(&zh_help.stdout).contains("Minecraft Java 种子筛选器"));

    let env_zh_check = Command::new(env!("CARGO_BIN_EXE_mcseed-finder"))
        .args(["check", "0", "--spawn-biome", "forest"])
        .env("MCSEED_LANG", "zh")
        .output()
        .expect("CLI should start");
    assert!(env_zh_check.status.success());
    let env_zh_stdout = String::from_utf8_lossy(&env_zh_check.stdout);
    assert!(env_zh_stdout.contains("[匹配]"));
    assert!(env_zh_stdout.contains("出生生物群系 forest"));

    let cli_en_override = Command::new(env!("CARGO_BIN_EXE_mcseed-finder"))
        .args(["check", "0", "--spawn-biome", "forest", "--lang", "en"])
        .env("MCSEED_LANG", "zh")
        .output()
        .expect("CLI should start");
    assert!(cli_en_override.status.success());
    let cli_en_stdout = String::from_utf8_lossy(&cli_en_override.stdout);
    assert!(cli_en_stdout.contains("[MATCH]"));
    assert!(cli_en_stdout.contains("spawn biome forest"));

    let zh_error = Command::new(env!("CARGO_BIN_EXE_mcseed-finder"))
        .args([
            "check",
            "0",
            "--structure-near",
            "not_a_structure:64",
            "--lang",
            "zh",
        ])
        .output()
        .expect("CLI should start");
    assert_eq!(zh_error.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&zh_error.stderr).contains("错误：未知结构"));
}

const VERSIONS: [&str; 15] = [
    "26.4.1", "26.4", "26.3", "26.2", "1.21.11", "1.21.4", "1.21.1", "1.20.6", "1.20.1", "1.19.4",
    "1.18.2", "1.16.5", "1.12.2", "1.8.9", "1.7.10",
];
const JIGSAW_SMITH: &str = "village/plains/houses/plains_weaponsmith_1";
const LEGACY_SMITH: &str = "village/blacksmith";

fn list_json(kind: &str, version: &str) -> Vec<Value> {
    let output = run(&["list", kind, "--json", "--mc-version", version]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn version_registry_matches_available_biomes_structures_and_pieces() {
    let versions = list_json("versions", "26.2");
    assert_eq!(versions.len(), VERSIONS.len());
    for (index, name) in VERSIONS.into_iter().enumerate() {
        let since = |release: &str| index <= VERSIONS.iter().position(|&v| v == release).unwrap();
        let version = versions.iter().find(|v| v["name"] == name).unwrap();
        let modern = since("1.18.2");
        let gateway = since("1.12.2");
        assert_eq!(version["default"], index == 0);
        assert_eq!(version["y_min"], if modern { -64 } else { 0 });
        assert_eq!(version["y_max"], if modern { 319 } else { 255 });
        assert_eq!(version["stronghold_count"], if gateway { 128 } else { 3 });
        assert_eq!(version["end_gateway"], gateway);
        assert_eq!(version["gpu_end_gateway"], gateway);
        assert_eq!(version["gpu_stronghold"], since("1.19.4"));
        assert_eq!(version["gpu_spawn"], modern);

        let biomes = list_json("biomes", name);
        let has_biome = |key: &str| biomes.iter().any(|v| v["name"] == key);
        assert!(has_biome("forest") && has_biome("the_end"));
        assert_eq!(has_biome("sulfur_caves"), since("26.2"));
        assert_eq!(has_biome("dappled_forest"), since("26.3"));
        assert_eq!(has_biome("ice_caves"), since("26.4"));
        assert_eq!(has_biome("pale_garden"), since("1.21.4"));
        assert_eq!(has_biome("cherry_grove"), since("1.20.1"));
        assert_eq!(has_biome("deep_dark"), since("1.19.4"));
        assert_eq!(has_biome("lush_caves"), modern);
        assert_eq!(has_biome("basalt_deltas"), since("1.16.5"));

        let structures = list_json("structures", name);
        let has_structure = |key: &str| structures.iter().any(|v| v["name"] == key);
        for key in [
            "village",
            "fortress",
            "stronghold",
            "mineshaft",
            "desert_pyramid",
        ] {
            assert!(has_structure(key), "{name} {key}");
        }
        assert_eq!(has_structure("trial_chambers"), since("1.21.1"));
        assert_eq!(has_structure("trail_ruins"), since("1.20.1"));
        assert_eq!(has_structure("ancient_city"), since("1.19.4"));
        assert_eq!(has_structure("nether_fossil"), since("1.16.5"));
        assert_eq!(has_structure("abandoned_camp"), since("26.3"));
        assert_eq!(has_structure("end_city"), gateway);
        assert_eq!(has_structure("monument"), name != "1.7.10");

        let pieces = list_json("pieces", name);
        assert!(
            pieces
                .iter()
                .all(|p| has_structure(p["structure"].as_str().unwrap()))
        );
        assert!(pieces.iter().any(|p| p["name"] == "stronghold/portal_room"));
        let village_has = |kind: &str, key: &str| {
            pieces
                .iter()
                .any(|p| p["structure"] == "village" && p["kind"] == kind && p["name"] == key)
        };
        let jigsaw = since("1.16.5");
        assert!(village_has("group", "blacksmith"), "{name}");
        assert_eq!(village_has("piece", JIGSAW_SMITH), jigsaw, "{name}");
        assert_eq!(village_has("piece", LEGACY_SMITH), !jigsaw, "{name}");
        assert_eq!(village_has("group", "zombie"), since("1.12.2"), "{name}");
        assert_eq!(
            village_has("piece", "village/desert/camel_spawn"),
            since("1.19.4"),
            "{name}"
        );
    }
}

#[test]
fn json_version_drives_generation_and_cli_overrides_it_before_validation() {
    let path = std::env::temp_dir().join(format!("mcseed-versions-{}.json", std::process::id()));
    let config = path.to_str().unwrap();
    for version in VERSIONS {
        std::fs::write(
            &path,
            serde_json::json!({
                "version": version,
                "conditions": [{"type": "stronghold_eyes", "min_eyes": 0, "max_eyes": 12}]
            })
            .to_string(),
        )
        .unwrap();
        let output = run(&["check", "0", "--config", config, "--format", "jsonl"]);
        assert!(
            output.status.success(),
            "{version}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report = &json_lines(&output)[0];
        assert_eq!(report["version"], version);
        let (x, y, z, biome, mask) = match version {
            "1.7.10" => (44, 67, 176, "plains", 0),
            "1.8.9" => (44, 67, 176, "plains", 16),
            "1.12.2" => (44, 67, 176, "plains", 1025),
            "1.16.5" => (16, 67, 32, "forest", 128),
            "1.18.2" => (-32, 65, 0, "forest", 512),
            "26.3" | "26.4" | "26.4.1" => (-32, 65, 0, "forest", 0),
            _ => (-32, 65, 0, "forest", 48),
        };
        assert_eq!(
            report["spawn"]["position"],
            serde_json::json!({"x":x,"y":y,"z":z})
        );
        assert_eq!(report["spawn"]["biome"], biome);
        let portal = &report["filter"]["children"][0]["hits"][0];
        assert_eq!(portal["eye_mask"], mask);
        assert_eq!(portal["eye_count"], (mask as u32).count_ones());
    }
    std::fs::write(&path, r#"{"version":"1.7.10","conditions":[{"type":"biome_near","any_of":["the_end"],"anchor":"end_gateway","radius":0,"min_count":0,"max_count":1}]}"#).unwrap();
    let invalid = run(&["check", "0", "--config", config]);
    assert_eq!(invalid.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("end_gateway"));
    let override_version = run(&[
        "--mc-version",
        "1.20.1",
        "check",
        "0",
        "--config",
        config,
        "--format",
        "jsonl",
    ]);
    assert!(override_version.status.success());
    assert_eq!(json_lines(&override_version)[0]["version"], "1.20.1");
    std::fs::write(&path, r#"{"version":"unknown"}"#).unwrap();
    assert_eq!(
        run(&["check", "0", "--config", config]).status.code(),
        Some(2)
    );
    let forced = run(&[
        "find",
        "--auto-tune=false",
        "--mc-version",
        "1.20.6",
        "--config",
        config,
        "--end",
        "1",
        "--count",
        "1",
        "--format",
        "jsonl",
    ]);
    assert!(forced.status.success());
    assert_eq!(json_lines(&forced)[0]["version"], "1.20.6");
    std::fs::remove_file(path).unwrap();
}

#[test]
fn runtime_version_preserves_defaults_and_rejects_unavailable_targets() {
    for kind in ["biomes", "structures", "pieces"] {
        let default = run(&["list", kind, "--json"]);
        let explicit = run(&["--mc-version", "26.4.1", "list", kind, "--json"]);
        assert_eq!(default.stdout, explicit.stdout);
    }
    let default = run(&["check", "1", "--format", "jsonl"]);
    let explicit = run(&["check", "1", "--mc-version", "26.4.1", "--format", "jsonl"]);
    assert_eq!(default.stdout, explicit.stdout);
    assert_eq!(json_lines(&default)[0]["version"], "26.4.1");
    let version = run(&["-V"]);
    assert!(version.status.success());
    assert_eq!(version.stdout, run(&["--version"]).stdout);
    for language in ["zh", "en"] {
        let help = run(&["--lang", language, "check", "--help"]);
        let text = String::from_utf8_lossy(&help.stdout);
        assert!(text.contains("--mc-version <VERSION>") && text.contains("26.4.1"));
    }
    for (version, y, valid) in [
        ("1.16.5", "-1", false),
        ("1.16.5", "0..255", true),
        ("1.12.2", "256", false),
        ("1.18.2", "-64..319", true),
        ("1.21.1", "320", false),
    ] {
        let spec = format!("overworld:forest:0:{y}");
        let result = run(&["check", "0", "--mc-version", version, "--biome-near", &spec]);
        assert_eq!(result.status.code() == Some(2), !valid, "{version} {y}");
    }
    let invalid = run(&["--lang", "zh", "--mc-version", "unknown", "list", "biomes"]);
    assert_eq!(invalid.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("不支持 Minecraft 版本"));
    for (version, flag, value) in [
        ("1.12.2", "--structure-near", "bastion:64"),
        ("1.7.10", "--structure-near", "ocean_monument:64"),
        ("1.8.9", "--piece-near", "end_city:ship:512"),
        ("1.21.11", "--spawn-biome", "sulfur_caves"),
    ] {
        assert_eq!(
            run(&["check", "0", "--mc-version", version, flag, value])
                .status
                .code(),
            Some(2)
        );
    }
}

#[test]
fn village_selectors_distinguish_valid_misses_from_unknown_names() {
    for version in VERSIONS {
        let (valid, unavailable) = match version {
            "1.7.10" | "1.8.9" | "1.12.2" => (LEGACY_SMITH, JIGSAW_SMITH),
            _ => (JIGSAW_SMITH, LEGACY_SMITH),
        };
        let check = |selector: &str| {
            run(&[
                "check",
                "0",
                "--mc-version",
                version,
                "--piece-near",
                &format!("village:{selector}:64"),
                "--format",
                "jsonl",
            ])
        };
        for selector in ["blacksmith", valid] {
            let output = check(selector);
            assert_eq!(output.status.code(), Some(1), "{version} {selector}");
            assert_eq!(json_lines(&output)[0]["matched"], false);
        }
        for selector in [unavailable, "village/missing"] {
            let output = check(selector);
            assert_eq!(output.status.code(), Some(2), "{version} {selector}");
            assert!(String::from_utf8_lossy(&output.stderr).contains(selector));
        }
    }
}

#[test]
fn legacy_scans_support_fortress_pieces_and_origin_in_the_end() {
    for version in ["1.7.10", "1.8.9"] {
        let output = run(&[
            "--mc-version",
            version,
            "check",
            "0",
            "--format",
            "jsonl",
            "--biome-near",
            "end:the_end:0",
            "--structure-near",
            "village:4096",
            "--structure-near",
            "fortress:512",
            "--structure-near",
            "desert_pyramid:4096",
            "--piece-near",
            "fortress:blaze_spawner:512",
            "--piece-near",
            "stronghold:portal_room:4096",
        ]);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report = &json_lines(&output)[0];
        let children = report["filter"]["children"].as_array().unwrap();
        let end = children
            .iter()
            .find(|c| c["condition"] == "biome_near")
            .unwrap();
        assert_eq!(
            end["hits"][0]["position"],
            serde_json::json!({"x":0,"y":64,"z":0})
        );
        assert!(end["description"].as_str().unwrap().contains("origin"));
    }
}

#[cfg(any(feature = "cuda", feature = "rocm"))]
#[test]
fn new_climate_filters_keep_known_matches_on_device() {
    let path = std::env::temp_dir().join(format!("mcseed-26-biomes-{}.json", std::process::id()));
    for version in ["26.3", "26.4", "26.4.1"] {
        for (name, seed, x, y, z, radius) in [
            ("dappled_forest", 1, 402, 64, -1374, 23),
            ("sulfur_caves", 0, -1374, -16, -2046, 23),
            ("ice_caves", 6, -1258, -14, 902, 0),
        ] {
            if version == "26.3" && name == "ice_caves" {
                continue;
            }
            let config = serde_json::json!({"version":version,"conditions":[{
                "type":"biome_near","any_of":[name],"anchor":{"x":x,"z":z},"radius":radius,"y":y
            }]});
            std::fs::write(&path, config.to_string()).unwrap();
            let search = |backend: &str| {
                run(&[
                    "--lang",
                    "en",
                    "find",
                    "--auto-tune=false",
                    "--config",
                    path.to_str().unwrap(),
                    "--start",
                    &seed.to_string(),
                    "--end",
                    &(seed + 9).to_string(),
                    "--batch-size",
                    "7",
                    "--count",
                    "10",
                    "--format",
                    "jsonl",
                    "--accelerator",
                    backend,
                ])
            };
            let gpu = search(COMPILED_GPU_BACKEND);
            let cpu = search("cpu");
            std::fs::remove_file(&path).unwrap();
            let log = String::from_utf8_lossy(&gpu.stderr);
            if log.contains("devices detected") || log.contains("detect GPU devices failed") {
                return;
            }
            assert!(
                cpu.status.success(),
                "{}",
                String::from_utf8_lossy(&cpu.stderr)
            );
            assert!(gpu.status.success(), "{config} {log}");
            assert!(
                log.contains(&format!("Search backend: {COMPILED_GPU_BACKEND}:")),
                "{log}"
            );
            assert!(log.contains("biome climate filter"), "{config} {log}");
            assert_eq!(json_lines(&cpu)[0]["seed"], seed, "{config}");
            assert_eq!(cpu.stdout, gpu.stdout, "{config} {log}");
        }
    }
}

#[cfg(any(feature = "cuda", feature = "rocm"))]
#[test]
fn gpu_and_cpu_search_match_for_all_runtime_versions_when_available() {
    for version in VERSIONS {
        for (flag, filter, start, end) in [
            ("--structure-near", "village:512", "-12", "12"),
            // Seed zero has a smith in every version. Keep terrain work small.
            ("--piece-near", "village:blacksmith:1024", "0", "2"),
        ]
        .into_iter()
        .chain(matches!(version, "26.3" | "26.4" | "26.4.1").then_some((
            "--structure-near",
            "abandoned_camp:2048",
            "1443",
            "1451",
        ))) {
            let search = |backend: &str| {
                run(&[
                    "find",
                    "--auto-tune=false",
                    "--mc-version",
                    version,
                    "--start",
                    start,
                    "--end",
                    end,
                    "--threads",
                    "3",
                    "--batch-size",
                    "8",
                    "--count",
                    "24",
                    flag,
                    filter,
                    "--accelerator",
                    backend,
                    "--format",
                    "jsonl",
                ])
            };
            let gpu = search(COMPILED_GPU_BACKEND);
            let stderr = String::from_utf8_lossy(&gpu.stderr);
            if stderr.contains("devices detected") || stderr.contains("detect GPU devices failed") {
                return;
            }
            assert!(gpu.status.success(), "{version} {filter}: {stderr}");
            let cpu = search("cpu");
            assert!(cpu.status.success());
            let expected = json_lines(&cpu);
            assert!(!expected.is_empty(), "{version} {filter}");
            assert_eq!(json_lines(&gpu), expected, "{version} {filter}");
            assert!(stderr.contains(&format!("Search backend: {COMPILED_GPU_BACKEND}:")));
            let modern = !matches!(version, "1.7.10" | "1.8.9" | "1.12.2" | "1.16.5");
            assert_eq!(
                stderr.contains("GPU outer spawn coarse filter:"),
                modern,
                "{version} {filter}"
            );
        }
    }
}

#[test]
fn auto_tune_preserves_ordered_stdout_and_formal_window() {
    for mode in [
        vec!["--start", "-32", "--end", "96"],
        vec!["--random", "--random-seed", "42", "--max-attempts", "128"],
    ] {
        let mut args = vec![
            "find",
            "--accelerator",
            "cpu",
            "--format",
            "jsonl",
            "--spawn-biome",
            "forest,plains",
            "--threads",
            "2",
            "--batch-size",
            "7",
            "--count",
            "129",
        ];
        args.extend(mode);
        let tuned = run(&args);
        assert!(tuned.status.success());
        assert!(json_lines(&tuned).len() > 1);
        let log = String::from_utf8_lossy(&tuned.stderr);
        assert!(log.find("Warmup:").unwrap() < log.find("Auto-tune:").unwrap());
        assert!(log.contains("threads=") && log.contains("gpu_memory_limit_mb="));
        assert_eq!(log.matches("Done: checked 128 seeds").count(), 1);
        args.push("--auto-tune=false");
        let plain = run(&args);
        assert_eq!(plain.status.code(), tuned.status.code());
        assert_eq!(plain.stdout, tuned.stdout);
        let log = String::from_utf8_lossy(&plain.stderr);
        assert!(!log.contains("Warmup") && !log.contains("Auto-tune"));
    }
}

#[test]
fn tuning_flags_override_json_and_validate_positive_counts() {
    for flag in ["--gpu-memory-limit-mb", "--warmup-seeds"] {
        for invalid in ["0", "-1", "4294967296"] {
            assert_eq!(run(&["find", flag, invalid]).status.code(), Some(2));
        }
    }
    let path = std::env::temp_dir().join(format!("mcseed-tuning-{}.json", std::process::id()));
    std::fs::write(&path, r#"{"search":{"auto_tune":true,"warmup":true,"warmup_seeds":12,"gpu_memory_limit_mb":4,"end":4,"results":4}}"#).unwrap();
    let common = [
        "find",
        "-c",
        path.to_str().unwrap(),
        "--accelerator",
        "cpu",
        "--gpu-memory-limit-mb",
        "1",
        "--auto-tune=false",
    ];
    let mut args = common.to_vec();
    args.push("--warmup=false");
    let plain = run(&args);
    let mut args = common.to_vec();
    args.extend(["--warmup-seeds", "3", "--lang", "zh"]);
    let warm = run(&args);
    let mut args = common.to_vec();
    args.pop();
    let tuned = run(&args);
    std::fs::remove_file(path).unwrap();
    assert!(plain.status.success() && warm.status.success() && tuned.status.success());
    let log = String::from_utf8_lossy(&plain.stderr);
    assert!(!log.contains("Auto-tune") && !log.contains("Warmup"));
    let log = String::from_utf8_lossy(&warm.stderr);
    assert!(log.contains("预热完成：检查 3 个种子") && !log.contains("自动调参"));
    let log = String::from_utf8_lossy(&tuned.stderr);
    assert!(log.contains("Warmup: checked 12 seeds") && log.contains("gpu_memory_limit_mb=1 "));
    assert_eq!(plain.stdout, tuned.stdout);
}

#[cfg(any(feature = "cuda", feature = "rocm"))]
#[test]
fn tiny_gpu_budget_preserves_results_with_partial_and_disabled_cache() {
    let mut args = vec![
        "find",
        "--auto-tune=false",
        "--structure-near",
        "village:128",
        "--format",
        "jsonl",
        "--end",
        "256",
        "--count",
        "257",
        "--accelerator",
        COMPILED_GPU_BACKEND,
    ];
    let plain = run(&args);
    let log = String::from_utf8_lossy(&plain.stderr);
    if log.contains("devices detected") || log.contains("detect GPU devices failed") {
        return;
    }
    assert!(plain.status.success(), "{log}");
    args.extend(["--gpu-memory-limit-mb", "1", "--batch-size", "256"]);
    for batch in ["256", "65536"] {
        *args.last_mut().unwrap() = batch;
        let limited = run(&args);
        assert!(
            limited.status.success(),
            "{}",
            String::from_utf8_lossy(&limited.stderr)
        );
        let stderr = String::from_utf8_lossy(&limited.stderr);
        let capacity: usize = stderr
            .lines()
            .find_map(|line| line.strip_prefix("GPU memory limit: 1 MiB, batch_size="))
            .unwrap()
            .parse()
            .unwrap();
        if batch == "65536" {
            assert!((1..65536).contains(&capacity));
        } else {
            assert_eq!(capacity, 256);
        }
        assert_eq!(limited.stdout, plain.stdout);
    }
}

#[test]
fn interleaved_flags_keep_declaration_order_across_permutations_and_workers() {
    let flags = [
        ["--biome-near", "overworld:forest,plains:96:64"],
        ["--structure-near", "village:1024"],
        ["--spawn-biome", "forest,plains"],
    ];
    let names = ["biome_near", "structure_near", "spawn_biome"];
    let mut expected = None;
    for (order, threads) in [([0, 1, 2], "1"), ([2, 1, 0], "5"), ([1, 2, 0], "3")] {
        let mut args = vec![
            "--lang",
            "en",
            "find",
            "--auto-tune=false",
            "--accelerator",
            "cpu",
            "--random",
            "--random-seed",
            "20270101",
            "--max-attempts",
            "93",
            "--count",
            "17",
            "--threads",
            threads,
            "--batch-size",
            "7",
            "--format",
            "jsonl",
        ];
        for index in order {
            args.extend(flags[index]);
        }
        let output = run(&args);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let mut rows = json_lines(&output);
        assert_eq!(rows.len(), 17);
        for row in &mut rows {
            let children = row["filter"]["children"].as_array_mut().unwrap();
            assert_eq!(children.len(), order.len());
            for (child, index) in children.iter().zip(order) {
                assert_eq!(child["condition"], names[index]);
            }
            children.sort_by_key(|child| child["condition"].as_str().unwrap().to_owned());
        }
        let normalized = serde_json::to_vec(&rows).unwrap();
        assert_eq!(
            expected.get_or_insert_with(|| normalized.clone()),
            &normalized
        );
    }
}

#[test]
fn nested_json_and_text_preserve_all_children_even_after_short_circuit() {
    let path = std::env::temp_dir().join(format!("r4_w2_order_{}.json", std::process::id()));
    let config = serde_json::json!({"conditions":[
        {"type":"any","conditions":[
            {"type":"structure_near","any_of":["village"],"radius":1024},
            {"type":"all","conditions":[
                {"type":"biome_near","any_of":["forest"],"radius":32,"y":64},
                {"type":"spawn_biome","any_of":["forest"]}
            ]}
        ]},
        {"type":"spawn_biome","any_of":["forest","plains"]}
    ]});
    std::fs::write(&path, config.to_string()).unwrap();
    let search = |format: &str, threads: &str| {
        run(&[
            "--lang",
            "en",
            "find",
            "--auto-tune=false",
            "--accelerator",
            "cpu",
            "--end",
            "65",
            "--threads",
            threads,
            "--count",
            "66",
            "--batch-size",
            "5",
            "--format",
            format,
            "-c",
            path.to_str().unwrap(),
        ])
    };
    let single = search("jsonl", "1");
    let parallel = search("jsonl", "4");
    let text = search("text", "3");
    std::fs::remove_file(path).unwrap();
    assert!(single.status.success() && parallel.status.success() && text.status.success());
    assert_eq!(single.stdout, parallel.stdout);
    let report = &json_lines(&single)[0]["filter"]["children"];
    assert_eq!(report[0]["condition"], "any");
    assert_eq!(report[1]["condition"], "spawn_biome");
    let branches = &report[0]["children"];
    assert_eq!(branches[0]["condition"], "structure_near");
    let all = &branches[1]["children"];
    assert_eq!(all[0]["condition"], "biome_near");
    assert_eq!(all[1]["condition"], "spawn_biome");
    let stdout = String::from_utf8(text.stdout).unwrap();
    let mut remaining = stdout.as_str();
    for child in [&branches[0], &all[0], &all[1], &report[1]] {
        remaining = remaining
            .split_once(child["description"].as_str().unwrap())
            .unwrap()
            .1;
    }
}

#[cfg(any(feature = "cuda", feature = "rocm"))]
#[test]
fn redundant_gpu_masks_can_sleep_and_reprobe_without_changing_reports() {
    let path = std::env::temp_dir().join(format!("r4_w2_skip_{}.json", std::process::id()));
    let config = serde_json::json!({"version":"26.2","conditions":[
        {"type":"structure_near","any_of":["ruined_portal"],"anchor":"origin","radius":1024},
        {"type":"biome_near","any_of":["plains","forest"],"anchor":"origin","radius":192,"y":64},
        {"type":"any","conditions":[
            {"type":"biome_near","any_of":["cherry_grove"],"anchor":"origin","radius":144,"y":64},
            {"type":"not","condition":{"type":"not","condition":{
                "type":"biome_near","any_of":["cherry_grove"],"anchor":"origin","radius":96,"y":64
            }}}
        ]}
    ]});
    std::fs::write(&path, config.to_string()).unwrap();
    let search = |backend: &str| {
        run(&[
            "--lang",
            "en",
            "find",
            "--auto-tune=false",
            "-c",
            path.to_str().unwrap(),
            "--accelerator",
            backend,
            "--random",
            "--random-seed",
            "20270101",
            "--max-attempts",
            "257",
            "--count",
            "258",
            "--threads",
            "4",
            "--batch-size",
            "8",
            "--progress",
            "--format",
            "jsonl",
        ])
    };
    let gpu = search(COMPILED_GPU_BACKEND);
    let cpu = search("cpu");
    std::fs::remove_file(path).unwrap();
    let log = String::from_utf8_lossy(&gpu.stderr);
    if log.contains("devices detected") || log.contains("detect GPU devices failed") {
        return;
    }
    assert!(gpu.status.success() && cpu.status.success(), "{log}");
    assert_eq!(cpu.stdout, gpu.stdout);
    assert!(!gpu.stdout.is_empty());
    assert!(log.contains("GPU skipping low-yield stage"), "{log}");
    assert!(log.contains("biome climate filter"), "{log}");
    assert!(!log.contains("Warmup:") && !log.contains("Auto-tune:"));
}

#[cfg(any(feature = "cuda", feature = "rocm"))]
#[test]
fn bypassed_spawn_envelopes_keep_exact_anchors_across_reprobes() {
    let search = |backend: &str| {
        run(&[
            "--lang",
            "en",
            "find",
            "--auto-tune=false",
            "--start",
            "-80",
            "--end",
            "83",
            "--count",
            "164",
            "--threads",
            "3",
            "--batch-size",
            "7",
            "--accelerator",
            backend,
            "--structure-near",
            "village:1024",
            "--format",
            "jsonl",
            "--progress",
        ])
    };
    let gpu = search(COMPILED_GPU_BACKEND);
    let log = String::from_utf8_lossy(&gpu.stderr);
    if log.contains("devices detected") || log.contains("detect GPU devices failed") {
        return;
    }
    let cpu = search("cpu");
    assert!(cpu.status.success() && gpu.status.success(), "{log}");
    assert_eq!(cpu.stdout, gpu.stdout);
    assert!(
        log.matches("GPU skipping low-yield stage spawn envelopes")
            .count()
            >= 2,
        "{log}"
    );
}
