use std::collections::HashSet;
use std::process::{Command, Output};

use serde_json::{Value, json};

const VERSIONS: [&str; 12] = [
    "1.16.5", "1.18.2", "1.19.4", "1.20.1", "1.20.6", "1.21.1", "1.21.4", "1.21.11", "26.2",
    "26.3", "26.4", "26.4.1",
];
const CAMEL: &str = "village/desert/camel_spawn";
const PROFESSIONS: [(&str, &str); 13] = [
    ("armorer", "armorer"),
    ("weaponsmith", "weaponsmith"),
    ("toolsmith", "tool_smith"),
    ("butcher", "butcher"),
    ("cartographer", "cartographer"),
    ("fisherman", "fisher"),
    ("fletcher", "fletcher"),
    ("librarian", "library"),
    ("mason", "mason"),
    ("shepherd", "shepherd"),
    ("leatherworker", "tannery"),
    ("cleric", "temple"),
    ("farmer", "farm"),
];

fn run(version: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mcseed-finder"))
        .args(["--mc-version", version])
        .args(args)
        .output()
        .expect("启动 CLI")
}

fn read_json(output: Output) -> Value {
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).expect("应输出一个 JSON 结果")
}

#[test]
fn village_catalogs_expose_version_specific_templates_and_groups() {
    for version in VERSIONS {
        let catalog = read_json(run(
            version,
            &["list", "pieces", "--structure", "village", "--json"],
        ));
        let mut groups = HashSet::new();
        let mut pieces = HashSet::new();
        for item in catalog.as_array().unwrap() {
            assert_eq!(item["structure"], "village", "{version}");
            let name = item["name"].as_str().unwrap();
            let names = match item["kind"].as_str() {
                Some("group") => &mut groups,
                Some("piece") => &mut pieces,
                _ => panic!("{version} 未知部件类型 {item}"),
            };
            assert!(names.insert(name), "{version} 重复名称 {name}");
        }
        let has_camel = !matches!(version, "1.16.5" | "1.18.2");
        assert_eq!(pieces.len(), 490 + usize::from(has_camel), "{version}");
        assert_eq!(pieces.contains(CAMEL), has_camel, "{version}");
        for group in ["blacksmith", "house", "profession_house", "residential"]
            .into_iter()
            .chain(PROFESSIONS.map(|(group, _)| group))
        {
            assert!(groups.contains(group), "{version} 缺少 {group}");
        }
        for name in [
            "village/plains/houses/plains_weaponsmith_1",
            "village/desert/houses/desert_fisher_1",
            "village/savanna/houses/savanna_weaponsmith_1",
            "village/snowy/houses/snowy_weapon_smith_1",
            "village/taiga/houses/taiga_tool_smith_1",
        ] {
            assert!(pieces.contains(name), "{version} 缺少 {name}");
        }
    }
}

#[test]
fn seed_zero_finds_the_same_smith_by_group_and_template_in_every_release() {
    for version in VERSIONS {
        let (smith, [x, y, z], [px, pz], house) = match version {
            "1.16.5" => (
                "village/plains/houses/plains_armorer_house_1",
                [-854, 64, -270],
                [-848, -256],
                "village/plains/houses/plains_armorer_house_1",
            ),
            "1.18.2" => (
                "village/savanna/houses/savanna_weaponsmith_1",
                [642, 70, 706],
                [608, 720],
                "village/plains/houses/plains_accessory_1",
            ),
            _ => (
                "village/plains/houses/plains_weaponsmith_1",
                [267, 71, 960],
                [272, 944],
                "village/plains/houses/plains_cartographer_1",
            ),
        };
        let report = read_json(run(
            version,
            &[
                "check",
                "0",
                "--format",
                "jsonl",
                "--piece-near",
                "village:blacksmith:1024",
                "--piece-near",
                "village:house:1024",
                "--piece-near",
                &format!("village:{smith}:1024"),
            ],
        ));
        assert_eq!(report["version"], version);
        assert_eq!(report["matched"], true, "{version}");
        let conditions = &report["filter"]["children"];
        let hit = &conditions[0]["hits"][0];
        assert_eq!(hit["name"], smith, "{version}");
        assert_eq!(
            hit["position"],
            json!({"x": x, "y": y, "z": z}),
            "{version}"
        );
        assert_eq!(hit["parent_position"]["x"], px, "{version}");
        assert_eq!(hit["parent_position"]["z"], pz, "{version}");
        assert_eq!(conditions[1]["hits"][0]["name"], house, "{version}");
        assert_eq!(&conditions[2]["hits"][0], hit, "{version}");
    }
}

#[test]
fn seed_53_tracks_the_desert_camel_connector_change() {
    for version in VERSIONS {
        let output = run(
            version,
            &[
                "check",
                "53",
                "--format",
                "jsonl",
                "--piece-near",
                &format!("village:{CAMEL}:512"),
            ],
        );
        let x = match version {
            "1.16.5" | "1.18.2" => {
                assert_eq!(output.status.code(), Some(2), "{version}");
                assert!(String::from_utf8_lossy(&output.stderr).contains(CAMEL));
                continue;
            }
            "1.19.4" | "1.20.1" => -391,
            _ => -392,
        };
        let report = read_json(output);
        let hit = &report["filter"]["children"][0]["hits"][0];
        assert_eq!(hit["name"], CAMEL, "{version}");
        assert_eq!(
            hit["position"],
            json!({"x": x, "y": 69, "z": 52}),
            "{version}"
        );
        assert_eq!(hit["parent_position"]["x"], -400, "{version}");
        assert_eq!(hit["parent_position"]["z"], 48, "{version}");
    }
}

#[test]
fn find_matches_all_village_professions_by_alias() {
    let mut args = vec![
        "find",
        "--start",
        "0",
        "--end",
        "1",
        "--count",
        "1",
        "--threads",
        "1",
        "--accelerator",
        "cpu",
        "--format",
        "jsonl",
    ];
    let selectors = PROFESSIONS.map(|(group, _)| format!("village:{group}:3072"));
    for selector in &selectors {
        args.extend(["--piece-near", selector]);
    }
    let report = read_json(run("1.16.5", &args));
    assert_eq!(report["seed"], 0);
    let conditions = report["filter"]["children"].as_array().unwrap();
    assert_eq!(conditions.len(), PROFESSIONS.len());
    for (condition, (group, part)) in conditions.iter().zip(PROFESSIONS) {
        let name = condition["hits"][0]["name"].as_str().unwrap();
        assert!(
            name.contains("/houses/") && name.contains(part),
            "{group} 命中了 {name}"
        );
    }
}
