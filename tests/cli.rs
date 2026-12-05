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
fn lists_all_26_2_structure_families() {
    let output = run(&["list", "structures", "--json"]);
    assert!(output.status.success());
    let entries: Vec<Value> = serde_json::from_slice(&output.stdout).expect("结构列表 JSON");
    assert_eq!(entries.len(), 22);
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
    let output = run(&["check", "0", "--stronghold-eyes", "2", "--format", "jsonl"]);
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
        .args(["find", "--config"])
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
        .args(["find", "--random", "--config"])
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
    assert!(String::from_utf8_lossy(&missing_mode.stderr).contains("can only be used in random mode"));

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
        include_str!("../native/gpu/abi.h"),
        include_str!("../native/gpu/placement.h"),
        include_str!("../native/gpu/reference.c"),
        include_str!("../native/gpu/backend.cu"),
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
    assert!(String::from_utf8_lossy(&default_short_help.stdout).contains("Minecraft Java seed finder"));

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
