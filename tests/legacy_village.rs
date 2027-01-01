use std::process::{Command, Output};

use serde_json::{Value, json};

const LEGACY: [&str; 3] = ["1.7.10", "1.8.9", "1.12.2"];
const PIECES: [&str; 12] = [
    "village/blacksmith",
    "village/library",
    "village/church",
    "village/butcher",
    "village/wood_hut",
    "village/house_small",
    "village/house_large",
    "village/field_small",
    "village/field_large",
    "village/well",
    "village/road",
    "village/lamp",
];

fn run(version: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mcseed-finder"))
        .args(["--lang", "en", "--mc-version", version])
        .args(args)
        .output()
        .expect("启动 CLI")
}

fn json_output(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    serde_json::from_slice(&output.stdout).expect("解析命令输出")
}

fn catalog(version: &str) -> Vec<Value> {
    let output = run(
        version,
        &["list", "pieces", "--structure", "village", "--json"],
    );
    json_output(output).as_array().unwrap().clone()
}

#[test]
fn legacy_catalog_exposes_exact_pieces_and_versioned_groups() {
    for version in LEGACY {
        let entries = catalog(version);
        assert!(entries.iter().all(|e| e["structure"] == "village"
            && e["accuracy"] == "exact piece types and horizontal layout"));
        let has = |kind: &str, name: &str| {
            entries
                .iter()
                .any(|e| e["kind"] == kind && e["name"] == name)
        };
        assert_eq!(
            entries.iter().filter(|e| e["kind"] == "piece").count(),
            PIECES.len()
        );
        for name in PIECES {
            assert!(has("piece", name), "{version} {name}");
        }
        for group in [
            "blacksmith",
            "smith",
            "house",
            "library",
            "librarian",
            "church",
            "temple",
            "cleric",
            "butcher",
            "farm",
            "farmer",
            "well",
            "road",
            "street",
            "lamp",
        ] {
            assert!(has("group", group), "{version} {group}");
        }
        assert_eq!(has("group", "zombie"), version == "1.12.2");
    }
}

// Expected coordinates come from the minimum corners of the server JARs'
// MapGenVillage.Start components at chunk (-52, -32), before decoration.
#[test]
fn check_matches_java_professions_and_first_matching_piece() {
    for version in LEGACY {
        let report = json_output(run(
            version,
            &[
                "check",
                "13",
                "--piece-near",
                "village:blacksmith:1024",
                "--piece-near",
                "village:librarian:1024",
                "--piece-near",
                "village:cleric:1024",
                "--piece-near",
                "village:butcher:1024",
                "--piece-near",
                "village:library,church:1024",
                "--piece-near",
                "village:village/blacksmith:1024",
                "--piece-near",
                "village:house:1024",
                "--format",
                "jsonl",
            ],
        ));
        let positions = if version == "1.12.2" {
            [(-826, -529), (-835, -543), (-849, -518), (-850, -506)]
        } else {
            [(-836, -528), (-822, -506), (-826, -527), (-856, -520)]
        };
        let children = &report["filter"]["children"];
        let hit = |i: usize| &children[i]["hits"][0];
        for (i, (x, z)) in positions.into_iter().enumerate() {
            assert_eq!(hit(i)["name"], PIECES[i]);
            assert_eq!(hit(i)["position"], json!({"x": x, "y": 74, "z": z}));
            assert_eq!(hit(i)["parent_position"]["x"], -832);
            assert_eq!(hit(i)["parent_position"]["z"], -512);
        }
        assert_eq!(hit(4), hit(2));
        assert_eq!(hit(5), hit(0));
        assert_eq!(hit(6), if version == "1.12.2" { hit(2) } else { hit(0) });
    }
}

#[test]
fn find_blacksmith_is_deterministic_across_threads_and_aliases() {
    for version in LEGACY {
        let find = |threads: &str, selector: &str| {
            let output = run(
                version,
                &[
                    "find",
                    "--start",
                    "0",
                    "--end",
                    "16",
                    "--count",
                    "5",
                    "--threads",
                    threads,
                    "--batch-size",
                    "4",
                    "--piece-near",
                    selector,
                    "--format",
                    "jsonl",
                ],
            );
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8(output.stdout)
                .unwrap()
                .lines()
                .map(|line| {
                    let row: Value = serde_json::from_str(line).unwrap();
                    let hit = &row["filter"]["children"][0]["hits"][0];
                    assert_eq!(hit["name"], "village/blacksmith");
                    (row["seed"].as_i64().unwrap(), hit.clone())
                })
                .collect::<Vec<_>>()
        };
        let single = find("1", "village:blacksmith:1024");
        assert_eq!(single, find("3", "village:smith:1024"));
        let expected = if version == "1.12.2" {
            [0, 1, 3, 4, 7]
        } else {
            [0, 3, 4, 9, 11]
        };
        assert_eq!(single.iter().map(|r| r.0).collect::<Vec<_>>(), expected);
    }
}

// Radius zero isolates one village. A maximum above the expected count makes
// the bridge enumerate all matching pieces even when only eight hits are shown.
fn at_start(version: &str, seed: i64, x: i32, z: i32, selectors: &[&str]) -> Value {
    let config = json!({"conditions": [{
        "type": "structure_near", "any_of": ["village"],
        "anchor": {"x": x, "z": z}, "radius": 0, "min_count": 0, "max_count": 1
    }, {
        "type": "structure_piece_near", "structure": "village", "any_of": selectors,
        "anchor": {"x": x, "z": z}, "radius": 0, "min_count": 0, "max_count": 100
    }]});
    let file = std::env::temp_dir().join(format!(
        "mcseed-legacy-{}-{:?}.json",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::write(&file, config.to_string()).unwrap();
    let result = run(
        version,
        &[
            "check",
            &seed.to_string(),
            "--config",
            file.to_str().unwrap(),
            "--format",
            "jsonl",
        ],
    );
    std::fs::remove_file(file).unwrap();
    let mut report = json_output(result);
    let children = &mut report["filter"]["children"];
    // Every valid start has exactly one well, even at a biome boundary.
    if selectors.contains(&"well") || selectors.contains(&"village/well") {
        assert_eq!(
            children[0]["observed_count"],
            u64::from(children[1]["observed_count"].as_u64().unwrap() > 0),
            "{version} seed {seed} ({x}, {z})"
        );
    }
    children[1].take()
}

#[test]
fn pre_1_10_village_checks_the_start_biome_independently_of_the_well() {
    for version in ["1.7.10", "1.8.9"] {
        // Plains at the generation-layer center, beach at the well.
        let village = at_start(version, 115, -320, -512, &PIECES);
        assert_eq!(village["observed_count"], 17, "{version}");
        let well = &village["hits"][0];
        assert_eq!(well["name"], "village/well");
        assert_eq!(well["position"], json!({"x": -318, "y": 64, "z": -510}));
        assert_eq!(well["parent_position"]["x"], -320);
        assert_eq!(well["parent_position"]["z"], -512);

        // Forest at the center disallows a start despite a plains well.
        assert_eq!(
            at_start(version, 21, 560, 208, &PIECES)["observed_count"],
            0
        );
    }
}

#[test]
fn overlapping_groups_count_each_component_once() {
    for version in LEGACY {
        let all = at_start(version, 13, -832, -512, &PIECES);
        let groups = at_start(
            version,
            13,
            -832,
            -512,
            &[
                "house",
                "profession_house",
                "smith",
                "village/blacksmith",
                "farm",
                "farmer",
                "street",
                "road",
                "lamp",
                "well",
            ],
        );
        assert_eq!(
            all["observed_count"],
            if version == "1.12.2" { 34 } else { 12 }
        );
        assert_eq!(groups["observed_count"], all["observed_count"]);
        assert_eq!(groups["hits"], all["hits"]);
        let houses = at_start(version, 13, -832, -512, &["house"]);
        let fields = at_start(version, 13, -832, -512, &["farmer", "farm"]);
        assert_eq!(
            houses["observed_count"],
            if version == "1.12.2" { 14 } else { 6 }
        );
        assert_eq!(
            fields["observed_count"],
            if version == "1.12.2" { 7 } else { 2 }
        );
        assert_eq!(
            fields["hits"][0]["name"],
            if version == "1.12.2" {
                "village/field_small"
            } else {
                "village/field_large"
            }
        );
        assert_eq!(all["hits"][0]["name"], "village/well");
        assert_eq!(
            all["hits"][0]["position"],
            json!({"x": -830, "y": 64, "z": -510})
        );
        assert_eq!(all["hits"][1]["name"], "village/road");
        assert_eq!(
            all["hits"][1]["position"]["x"],
            if version == "1.12.2" { -851 } else { -858 }
        );
    }
}

#[test]
fn biome_boundaries_invalid_starts_and_zombies_follow_java() {
    for version in ["1.7.10", "1.8.9"] {
        // Savanna is already viable. A plains candidate with too few
        // non-road pieces must not return even its starting well.
        assert_eq!(
            at_start(version, 11, -384, 336, &PIECES)["observed_count"],
            5
        );
        assert_eq!(
            at_start(version, 24, -144, 144, &["well"])["observed_count"],
            0
        );
        assert_eq!(
            at_start(version, 21, -160, 80, &["well"])["observed_count"],
            0
        );
        assert_eq!(
            at_start(version, -1, -192, -976, &["village/house_large"])["hits"][0]["position"]["x"],
            -199
        );
    }
    assert_eq!(
        at_start("1.12.2", 24, -144, 144, &PIECES)["observed_count"],
        23
    );
    assert_eq!(
        at_start("1.12.2", 21, -160, 80, &PIECES)["observed_count"],
        24
    );
    assert_eq!(
        at_start("1.12.2", 42, 688, -336, &["zombie"])["observed_count"],
        29
    );
    assert_eq!(
        at_start("1.12.2", 13, -832, -512, &["zombie"])["observed_count"],
        0
    );
}

#[test]
fn legacy_and_jigsaw_selectors_stay_separate() {
    let modern = "village/plains/houses/plains_weaponsmith_1";
    let entries = catalog("26.2");
    assert!(entries.iter().any(|e| e["name"] == modern));
    assert!(!entries.iter().any(|e| e["name"] == "village/blacksmith"));
    for (version, name) in [
        ("26.2", "village/blacksmith"),
        ("1.12.2", modern),
        ("1.8.9", "zombie"),
    ] {
        let output = run(
            version,
            &[
                "check",
                "0",
                "--piece-near",
                &format!("village:{name}:1024"),
            ],
        );
        assert_eq!(output.status.code(), Some(2));
    }
    let report = json_output(run(
        "26.2",
        &[
            "check",
            "0",
            "--piece-near",
            "village:blacksmith:1024",
            "--format",
            "jsonl",
        ],
    ));
    let hit = &report["filter"]["children"][0]["hits"][0];
    assert_eq!(hit["name"], modern);
    assert_eq!(hit["position"], json!({"x": 267, "y": 71, "z": 960}));
}
