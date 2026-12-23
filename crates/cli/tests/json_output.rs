//! Regression checks for the machine-readable CLI output.
use std::fs;
use std::path::Path;
use std::process::Command;

fn json(dir: &Path, args: &[&str], code: i32) -> serde_json::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_omnirt"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn json_reports_peak_memory_across_runs_and_the_configured_limit() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("app.toml"),
        r#"manifest_version = 1
[app]
name = "grow"
version = "0.1.0"
[execution]
entry = "app.wasm"
[limits]
memory_mb = 8
"#,
    )
    .unwrap();
    let wasm = wat::parse_str(include_str!("../../../tests/fixtures/memory-grow.wat")).unwrap();
    fs::write(dir.path().join("app.wasm"), wasm).unwrap();
    for (repeat, peak) in [("3", 1024 * 1024), ("0", 0)] {
        let value = json(dir.path(), &["run", "--json", "--repeat", repeat], 0);
        assert_eq!(value["peak_memory_bytes"], peak);
        assert_eq!(value["memory_limit_bytes"], 8 * 1024 * 1024);
    }
}

#[test]
fn json_usage_errors_only_include_claps_first_line() {
    let dir = tempfile::tempdir().unwrap();
    for args in [
        &["run", "--grant", "nonsense"][..],
        &["verify", "--bad-option"],
    ] {
        let plain = Command::new(env!("CARGO_BIN_EXE_omnirt"))
            .args(args)
            .current_dir(dir.path())
            .output()
            .unwrap();
        let error = String::from_utf8(plain.stderr).unwrap();
        let message = error
            .lines()
            .next()
            .unwrap()
            .strip_prefix("error: ")
            .unwrap();
        let value = json(
            dir.path(),
            &[&args[..1], &["--json"], &args[1..]].concat(),
            2,
        );
        assert_eq!(value["error"], "usage");
        assert_eq!(value["message"], message);
    }
}
