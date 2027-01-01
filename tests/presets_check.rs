use std::fs;
use std::path::Path;
use std::process::Command;

#[test]
fn check_every_json_preset() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let mut presets: Vec<_> = fs::read_dir(examples)
        .expect("应能读取 examples")
        .map(|entry| entry.expect("应能读取模板路径").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    assert!(!presets.is_empty(), "examples 中没有 JSON 模板");
    presets.sort();

    for preset in presets {
        let output = Command::new(env!("CARGO_BIN_EXE_mcseed-finder"))
            .args(["check", "0", "--format", "jsonl", "--config"])
            .arg(&preset)
            .output()
            .expect("应能运行 mcseed-finder");
        assert!(
            matches!(output.status.code(), Some(0 | 1)),
            "{} ({})\n{}",
            preset.display(),
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        let config: serde_json::Value =
            serde_json::from_slice(&fs::read(&preset).unwrap()).unwrap();
        let report: serde_json::Value = serde_json::from_slice(&output.stdout)
            .unwrap_or_else(|err| panic!("{} 未输出合法 JSON：{err}", preset.display()));
        assert_eq!(report["version"], config["version"], "{}", preset.display());
        assert_eq!(
            report["matched"],
            output.status.success(),
            "{}",
            preset.display()
        );
    }
}
