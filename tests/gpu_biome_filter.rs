//! Check table boundaries even in CPU-only builds. Device tests compare
//! ordered, complete reports (including Cubiomes' first quart witnesses).
use std::ffi::{CStr, c_char};

#[repr(C)]
#[derive(Default, Debug)]
struct Bounds {
    lo: [i32; 5],
    hi: [i32; 5],
}

#[link(name = "mcseed_worldgen", kind = "static")]
unsafe extern "C" {
    fn mcseed_version_id_from_name(name: *const c_char) -> i32;
    fn mcseed_biome_id_from_name(version: i32, name: *const c_char) -> i32;
    fn mcseed_gpu_biome_bounds(version: i32, ids: *const i32, len: usize, out: *mut Bounds) -> i32;
}

fn bounds(version: &CStr, names: &[&CStr]) -> Option<Bounds> {
    let version = unsafe { mcseed_version_id_from_name(version.as_ptr()) };
    assert!(version >= 0);
    let ids = names
        .iter()
        .map(|name| unsafe { mcseed_biome_id_from_name(version, name.as_ptr()) })
        .collect::<Vec<_>>();
    let mut b = Bounds::default();
    let status = unsafe { mcseed_gpu_biome_bounds(version, ids.as_ptr(), ids.len(), &mut b) };
    assert!(matches!(status, 0 | 1));
    (status == 1).then_some(b)
}

const MODERN: [&CStr; 8] = [
    c"1.18.2", c"1.19.4", c"1.20.1", c"1.20.6", c"1.21.1", c"1.21.4", c"1.21.11", c"26.2",
];

#[test]
fn versioned_boxes_preserve_outer_edges_and_cave_distance_advantages() {
    assert!(bounds(c"1.16.5", &[c"mushroom_fields"]).is_none());
    assert!(bounds(c"26.2", &[]).is_none());
    assert!(bounds(c"26.2", &[c"mushroom_fields", c"plains"]).is_none());
    for version in MODERN {
        let b = bounds(version, &[c"mushroom_fields"]).unwrap();
        assert_eq!(b.lo, [i32::MIN; 5]);
        assert!((-10500..=-10490).contains(&b.hi[2]));
        assert_eq!(b.hi[4], i32::MAX);
    }
    let winter = bounds(c"1.21.4", &[c"pale_garden"]).unwrap();
    let spring = bounds(c"1.21.11", &[c"pale_garden"]).unwrap();
    assert!(winter.lo[4] > 0);
    assert_eq!(spring.lo[4], i32::MIN);
    let sulfur = bounds(c"26.2", &[c"sulfur_caves"]).unwrap();
    assert!(sulfur.hi[4] > -8500 && sulfur.hi[4] < 0);
    let dark = bounds(c"26.2", &[c"deep_dark"]).unwrap();
    assert!(dark.hi[3] > -3750 && dark.hi[3] < 10000);
    for version in [c"26.3", c"26.4", c"26.4.1"] {
        let forest = bounds(version, &[c"dappled_forest"]).unwrap();
        assert!(forest.hi[0] < 0 && forest.hi[1] < 0);
        if version != c"26.3" {
            let ice = bounds(version, &[c"ice_caves"]).unwrap();
            assert!(ice.lo[4] < 0 && ice.lo[4] > i32::MIN);
        }
    }
}

#[cfg(any(feature = "cuda", feature = "rocm"))]
mod device {
    use super::MODERN;
    use serde_json::{Value, json};
    use std::process::{Command, Output};

    #[cfg(feature = "cuda")]
    const BACKEND: &str = "cuda";
    #[cfg(feature = "rocm")]
    const BACKEND: &str = "rocm";

    fn run(backend: &str, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_mcseed-finder"))
            .args([
                "--lang",
                "en",
                "find",
                "--format",
                "jsonl",
                "--threads",
                "4",
                "--accelerator",
                backend,
            ])
            .args(args)
            .output()
            .unwrap()
    }

    fn available() -> bool {
        let result = run(
            BACKEND,
            &[
                "--end",
                "1",
                "--biome-near",
                "overworld:mushroom_fields:0:64",
            ],
        );
        let log = String::from_utf8_lossy(&result.stderr);
        if log.contains("devices detected") || log.contains("detect GPU devices failed") {
            eprintln!("GPU unavailable: {log}");
            return false;
        }
        assert!(log.contains("biome climate filter"), "{log}");
        true
    }

    fn compare(version: &str, seed: i64, conditions: Value, backend: &str) {
        compare_window(version, seed, conditions, backend, true);
    }

    fn compare_window(version: &str, seed: i64, conditions: Value, backend: &str, hit: bool) {
        let config = json!({"version": version, "conditions": conditions});
        let path = std::env::temp_dir().join(format!(
            "mcseed-biome-{}-{:?}-{}-{seed}.json",
            std::process::id(),
            std::thread::current().id(),
            version
        ));
        std::fs::write(&path, config.to_string()).unwrap();
        // Odd-sized batches exercise compaction and the short final batch.
        let args = [
            "--config",
            path.to_str().unwrap(),
            "--start",
            &seed.to_string(),
            "--end",
            &(seed + 17).to_string(),
            "--count",
            "18",
            "--batch-size",
            "7",
            "--gpu-memory-limit-mb",
            "1",
        ];
        let cpu = run("cpu", &args);
        let gpu = run(backend, &args);
        std::fs::remove_file(path).unwrap();
        let log = String::from_utf8_lossy(&gpu.stderr);
        // An exhausted search with no hits has its own CLI exit code.
        let expected = Some(i32::from(!hit));
        assert_eq!(
            cpu.status.code(),
            expected,
            "{config} {}",
            String::from_utf8_lossy(&cpu.stderr)
        );
        assert_eq!(gpu.status.code(), expected, "{config} {log}");
        assert_eq!(!cpu.stdout.is_empty(), hit, "{config}");
        assert!(
            log.contains(&format!("Search backend: {BACKEND}:")),
            "{log}"
        );
        if conditions
            .as_array()
            .unwrap()
            .iter()
            .any(|c| matches!(c["type"].as_str(), Some("biome_near" | "spawn_biome")))
        {
            assert!(log.contains("biome climate filter"), "{log}");
        }
        assert_eq!(
            String::from_utf8(cpu.stdout).unwrap(),
            String::from_utf8(gpu.stdout).unwrap(),
            "{config} {log}"
        );
        let kept: usize = log
            .lines()
            .find(|line| line.starts_with("GPU prefilter:"))
            .unwrap()
            .split("retained ")
            .nth(1)
            .unwrap()
            .split('/')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert!(kept < 17, "{config} {log}");
    }

    #[test]
    fn mushroom_islands_keep_known_negative_seed_on_every_modern_generator() {
        if !available() {
            return;
        }
        for version in MODERN {
            compare(
                version.to_str().unwrap(),
                -1720121469026572750,
                json!([{"type":"biome_near","any_of":["mushroom_fields"],
                    "anchor":{"x":-1129,"z":-1041},"radius":23,"y":64}]),
                BACKEND,
            );
        }
    }

    #[test]
    fn exact_reports_match_for_rare_biomes_and_mixed_anchors() {
        if !available() {
            return;
        }
        for (version, name, seed, x, y, z) in [
            ("1.20.1", "cherry_grove", 18, -64, 64, 196),
            ("1.21.4", "pale_garden", 13, -133, 64, -217),
            ("1.21.11", "pale_garden", 8, -41, 64, -41),
            ("26.2", "sulfur_caves", 0, -189, 0, -349),
            ("26.2", "deep_dark", 2, -369, -52, -385),
            ("26.3", "dappled_forest", 1, 402, 64, -1374),
            ("26.4", "ice_caves", 6, -1258, -14, 902),
            ("26.4.1", "ice_caves", 6, -1258, -14, 902),
        ] {
            compare(
                version,
                seed,
                json!([{"type":"biome_near","any_of":[name],
                "anchor":{"x":x,"z":z},"radius":23,"y_min":y-6,"y_max":y+7}]),
                BACKEND,
            );
        }
        compare(
            "1.20.1",
            17,
            json!([
                {"type":"structure_piece_near","structure":"village","any_of":["blacksmith"],"radius":512},
                {"type":"biome_near","any_of":["cherry_grove"],"radius":256,"y":64}
            ]),
            BACKEND,
        );
        compare(
            "26.2",
            7,
            json!([
                {"type":"biome_near","any_of":["pale_garden"],"anchor":"origin","radius":193,"y":64},
                {"type":"biome_near","any_of":["pale_garden","cherry_grove"],"radius":192,"y":64}
            ]),
            "auto",
        );
        compare(
            "26.2",
            16,
            json!([
                {"type":"spawn_biome","any_of":["forest","plains"]},
                {"type":"biome_near","any_of":["cherry_grove"],"radius":257,"y":64}
            ]),
            "auto",
        );
    }

    #[test]
    fn surface_tile_partitions_match_a_single_block_and_cpu_on_short_batches() {
        if !available() {
            return;
        }
        // The first witness for this seed is outside the top-left tile.
        // A batch of one has no spare mask bytes. The partial batch has
        // room for several independent tile masks per candidate.
        let args = [
            "--mc-version",
            "26.2",
            "--start=-3941311258379851937",
            "--end=-3941311258379851930",
            "--count",
            "8",
            "--biome-near",
            "overworld:mushroom_fields:1536:64",
        ];
        let cpu = run("cpu", &args);
        assert!(cpu.status.success() && !cpu.stdout.is_empty());
        for batch in ["1", "32"] {
            let gpu = run(BACKEND, &[&args[..], &["--batch-size", batch]].concat());
            assert!(
                gpu.status.success(),
                "{}",
                String::from_utf8_lossy(&gpu.stderr)
            );
            assert_eq!(cpu.stdout, gpu.stdout, "batch={batch}");
        }
    }

    #[test]
    fn cave_grids_preserve_reports_across_tile_edges_heights_and_compaction() {
        if !available() {
            return;
        }
        for (version, name, radius, low, high) in [
            ("1.18.2", "lush_caves", 127, -64, -64),
            ("1.19.4", "deep_dark", 132, -60, -17),
            ("26.2", "sulfur_caves", 512, -16, -16),
            ("26.3", "sulfur_caves", 261, -17, -9),
            ("26.4", "dripstone_caves", 377, -16, -13),
            ("26.4", "deep_dark", 531, -16, -16),
            ("26.4", "lush_caves", 241, 319, 319),
            ("26.4.1", "ice_caves", 537, -16, -16),
            ("26.4.1", "ice_caves", 71, -17, -9),
            ("26.2", "sulfur_caves", 72, -17, -9),
        ] {
            let args = [
                "--mc-version",
                version,
                "--random",
                "--random-seed",
                "20270101",
                "--max-attempts",
                "37",
                "--count",
                "38",
                "--batch-size",
                "13",
                "--gpu-memory-limit-mb",
                "1",
                "--biome-near",
                &format!("overworld:{name}:{radius}:{low}..{high}"),
            ];
            let cpu = run("cpu", &args);
            let gpu = run(BACKEND, &args);
            let log = String::from_utf8_lossy(&gpu.stderr);
            assert!(matches!(cpu.status.code(), Some(0 | 1)), "{args:?} {log}");
            assert_eq!(gpu.status.code(), cpu.status.code(), "{args:?} {log}");
            assert!(log.contains("biome climate filter"), "{log}");
            assert_eq!(cpu.stdout, gpu.stdout, "{args:?} {log}");
            if name == "ice_caves" || name == "sulfur_caves" {
                assert!(!cpu.stdout.is_empty());
                assert!(!log.contains("retained 37/37"), "{log}");
            }
        }
    }

    #[test]
    fn cave_unions_and_distinct_queries_keep_their_own_witnesses() {
        if !available() {
            return;
        }
        compare(
            "26.4.1",
            6,
            json!([{"type":"biome_near","any_of":["ice_caves","sulfur_caves"],
                "anchor":{"x":-1258,"z":902},"radius":47,"y_min":-19,"y_max":-9,"min_count":2}]),
            BACKEND,
        );
        // The second disk must never consume the first disk's grid.
        compare(
            "26.4",
            6,
            json!([
                {"type":"biome_near","any_of":["ice_caves"],
                    "anchor":{"x":-1258,"z":902},"radius":39,"y":-14},
                {"type":"biome_near","any_of":["ice_caves"],
                    "anchor":{"x":-1242,"z":887},"radius":79,"y_min":-17,"y_max":-13}
            ]),
            BACKEND,
        );
        compare_window(
            "26.4",
            6,
            json!([{"type":"biome_near","any_of":["ice_caves"],
                "anchor":{"x":-1258,"z":902},"radius":39,"y":319}]),
            BACKEND,
            false,
        );
    }

    #[test]
    fn fused_disks_preserve_independent_grids_and_exact_anchors() {
        if !available() {
            return;
        }
        // The first grid is exported. Its vertices can be shared with the
        // second query, but the height tests and first witnesses cannot.
        let cave = |y| {
            json!({"type":"biome_near","any_of":["ice_caves"],
                "anchor":{"x":-1258,"z":902},"radius":47,"y":y})
        };
        compare("26.4", 6, json!([cave(-14), cave(-13)]), BACKEND);
        compare_window("26.4", 6, json!([cave(-14), cave(319)]), BACKEND, false);
        compare(
            "26.4.1",
            181_523_342_844_343_101,
            json!([
                {"type":"biome_near","any_of":["dappled_forest"],"radius":512,"y":64},
                {"type":"biome_near","any_of":["ice_caves"],"radius":512,"y":-16}
            ]),
            BACKEND,
        );
        compare(
            "26.4",
            4_766_646_759_451_320_089,
            json!([
                {"type":"spawn_biome","any_of":["forest","plains"]},
                {"type":"biome_near","any_of":["ice_caves"],"radius":256,"y":-16},
                {"type":"biome_near","any_of":["lush_caves"],"radius":256,"y":-8}
            ]),
            BACKEND,
        );
        compare(
            "26.2",
            1_955_329_570_247_763_826,
            json!([
                {"type":"structure_near","any_of":["village"],"radius":640},
                {"type":"biome_near","any_of":["sulfur_caves"],"radius":384,"y":-16},
                {"type":"biome_near","any_of":["mushroom_fields"],"radius":768,"y":64}
            ]),
            BACKEND,
        );
    }

    #[test]
    fn partial_perlin_cache_matches_cpu_after_compaction() {
        if !available() {
            return;
        }
        // More seeds than the one-MiB cache can hold, plus a short tail.
        // Equal disks exercise the per-lane shift cache across surface tests.
        let args = [
            "--mc-version",
            "26.3",
            "--start",
            "-120",
            "--end",
            "121",
            "--count",
            "242",
            "--batch-size",
            "113",
            "--gpu-memory-limit-mb",
            "1",
            "--biome-near",
            "overworld:forest:64:64",
            "--biome-near",
            "overworld:plains:64:68",
        ];
        let cpu = run("cpu", &args);
        let gpu = run(BACKEND, &args);
        let log = String::from_utf8_lossy(&gpu.stderr);
        assert!(cpu.status.success() && gpu.status.success(), "{log}");
        assert!(log.contains("2 conservative prefilter predicates"), "{log}");
        assert_eq!(cpu.stdout, gpu.stdout, "{log}");
    }

    #[test]
    fn spawn_climate_and_end_foundations_keep_complete_reports() {
        if !available() {
            return;
        }
        let check = |version: &str, flags: &[&str]| {
            let mut args = vec![
                "--mc-version",
                version,
                "--start",
                "-128",
                "--end",
                "129",
                "--count",
                "258",
                "--batch-size",
                "67",
                "--gpu-memory-limit-mb",
                "1",
            ];
            args.extend_from_slice(flags);
            let cpu = run("cpu", &args);
            let gpu = run(BACKEND, &args);
            let log = String::from_utf8_lossy(&gpu.stderr);
            assert!(
                cpu.status.success() && gpu.status.success(),
                "{args:?} {log}"
            );
            assert!(
                log.contains(&format!("Search backend: {BACKEND}:")),
                "{log}"
            );
            let summary = log
                .lines()
                .find(|s| s.starts_with("GPU prefilter:"))
                .unwrap();
            assert!(!summary.contains("retained 257/257"), "{log}");
            assert_eq!(
                String::from_utf8(cpu.stdout).unwrap(),
                String::from_utf8(gpu.stdout).unwrap(),
                "{args:?} {log}"
            );
        };
        for version in [
            "1.12.2", "1.16.5", "1.18.2", "1.21.1", "26.2", "26.3", "26.4", "26.4.1",
        ] {
            check(version, &["--structure-near", "end_city:512"]);
        }
        for version in ["1.18.2", "26.2", "26.3", "26.4", "26.4.1"] {
            check(version, &["--spawn-biome", "plains,forest"]);
        }
        // Seed zero gains this city when 26.3 removes the overflow rings.
        for version in ["26.2", "26.3", "26.4", "26.4.1"] {
            compare_window(
                version,
                0,
                json!([{"type":"structure_near","any_of":["end_city"],
                    "anchor":{"x":384096,"z":656},"radius":0}]),
                BACKEND,
                version != "26.2",
            );
        }
        check(
            "26.4.1",
            &[
                "--spawn-biome",
                "forest,plains",
                "--structure-near",
                "abandoned_camp:384",
                "--structure-near",
                "end_city:512",
            ],
        );
    }

    #[test]
    fn timed_probe_runs_two_full_batches_despite_small_results() {
        if !available() {
            return;
        }
        let gpu = run(
            BACKEND,
            &[
                "--config",
                "examples/cross_dim_26_2_speedrun.json",
                "--warmup-seeds",
                "2",
                "--probe-ms",
                "1",
                "--batch-size",
                "256",
            ],
        );
        let log = String::from_utf8_lossy(&gpu.stderr);
        assert!(gpu.status.success() && gpu.stdout.is_empty(), "{log}");
        let checked: usize = log
            .split("Done: checked ")
            .nth(1)
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert!(checked >= 512 && checked.is_multiple_of(256), "{log}");
    }
}
