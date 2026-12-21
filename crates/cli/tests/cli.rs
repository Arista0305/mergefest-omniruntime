//! Runs the real `omnirt` command, as a user would.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn omnirt(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_omnirt"))
        .args(args)
        .current_dir(dir)
        .output()
        .expect("omnirt runs")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Makes app folder `name` in `dir`, running `tests/fixtures/<fixture>.wat`, with `extra`
/// added to its `app.toml`.
fn make_app(dir: &Path, name: &str, fixture: &str, extra: &str) {
    let app = dir.join(name);
    fs::create_dir(&app).unwrap();
    fs::write(
        app.join("app.toml"),
        format!(
            "manifest_version = 1\n[app]\nname = \"{name}\"\nversion = \"0.1.0\"\n\
             [execution]\nentry = \"app.wasm\"\n{extra}"
        ),
    )
    .unwrap();
    let wat = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../tests/fixtures/{fixture}.wat"));
    fs::write(app.join("app.wasm"), wat::parse_file(wat).unwrap()).unwrap();
}

#[test]
fn build_verify_and_run_hello_world() {
    let dir = tempfile::tempdir().unwrap();
    make_app(dir.path(), "hello_world", "hello", "");

    let built = omnirt(dir.path(), &["build", "hello_world"]);
    assert!(built.status.success(), "{}", stderr(&built));
    let bundle = "hello_world/hello_world-0.1.0.omni";

    let verified = omnirt(dir.path(), &["verify", bundle]);
    assert!(verified.status.success(), "{}", stderr(&verified));

    let ran = omnirt(dir.path(), &["run", "--quiet", bundle]);
    assert!(ran.status.success(), "{}", stderr(&ran));
    assert_eq!(stdout(&ran), "Hello from OmniRuntime!\n");
}

#[test]
fn new_creates_an_app_with_a_valid_manifest() {
    let dir = tempfile::tempdir().unwrap();
    let created = omnirt(dir.path(), &["new", "my_app"]);
    assert!(created.status.success(), "{}", stderr(&created));

    let manifest = omnirt_manifest::Manifest::from_path(dir.path().join("my_app/app.toml"));
    assert_eq!(manifest.unwrap().name, "my_app");
    assert!(dir.path().join("my_app/src/lib.rs").is_file());

    // Omniport app names can't have hyphens.
    let refused = omnirt(dir.path(), &["new", "my-app"]);
    assert_eq!(refused.status.code(), Some(2));
    assert!(
        stderr(&refused).contains("underscores"),
        "{}",
        stderr(&refused)
    );
}

const ASKS_FOR_NAME: &str = "[capabilities]\ndata_points = [\"person.full_name\"]\n";

#[test]
fn an_app_reads_the_test_persons_name_only_when_granted() {
    let dir = tempfile::tempdir().unwrap();
    make_app(dir.path(), "mess_menu", "person-name", ASKS_FOR_NAME);
    fs::write(
        dir.path().join("person.toml"),
        "full_name = \"Rahul Sharma\"\nenrolment_number = \"24117029\"\nroles = [\"Student\"]\n",
    )
    .unwrap();

    let granted = omnirt(
        dir.path(),
        &[
            "run",
            "mess_menu",
            "--person",
            "person.toml",
            "--grant",
            "person.full_name",
        ],
    );
    assert!(granted.status.success(), "{}", stderr(&granted));
    assert_eq!(stdout(&granted), "Rahul Sharma\n");
    assert!(stderr(&granted).contains("Ran as Rahul Sharma (test person)"));

    let as_student = omnirt(
        dir.path(),
        &[
            "run",
            "--quiet",
            "mess_menu",
            "--as",
            "student",
            "--grant",
            "person.full_name",
        ],
    );
    assert!(as_student.status.success(), "{}", stderr(&as_student));
    assert_eq!(stdout(&as_student), "Test Student\n");

    let refused = omnirt(dir.path(), &["run", "mess_menu", "--person", "person.toml"]);
    assert_eq!(refused.status.code(), Some(4));
    assert!(stdout(&refused).is_empty());
    assert!(
        stderr(&refused).contains("allow it with --grant person.full_name"),
        "{}",
        stderr(&refused)
    );
}

#[test]
fn an_app_that_doesnt_ask_for_a_data_point_is_told_how_to() {
    let dir = tempfile::tempdir().unwrap();
    make_app(dir.path(), "mess_menu", "person-name", "");

    let refused = omnirt(
        dir.path(),
        &[
            "run",
            "mess_menu",
            "--as",
            "student",
            "--grant",
            "person.full_name",
        ],
    );
    assert_eq!(refused.status.code(), Some(4));
    assert!(
        stderr(&refused)
            .contains(r#"add `data_points = ["person.full_name"]` under [capabilities]"#),
        "{}",
        stderr(&refused)
    );
}

#[test]
fn a_missing_or_malformed_person_file_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    make_app(dir.path(), "mess_menu", "person-name", ASKS_FOR_NAME);
    fs::write(dir.path().join("no-name.toml"), "roles = [\"Student\"]\n").unwrap();

    for (file, expected) in [
        ("missing.toml", "couldn't read the person file missing.toml"),
        ("no-name.toml", "full_name"),
    ] {
        let ran = omnirt(
            dir.path(),
            &[
                "run",
                "mess_menu",
                "--person",
                file,
                "--grant",
                "person.full_name",
            ],
        );
        assert_eq!(ran.status.code(), Some(2));
        assert!(stdout(&ran).is_empty());
        assert!(stderr(&ran).contains(expected), "{file}: {}", stderr(&ran));
    }
}

#[test]
fn an_unknown_data_point_cant_be_granted() {
    let dir = tempfile::tempdir().unwrap();
    let ran = omnirt(dir.path(), &["run", "--grant", "person.email"]);
    assert_eq!(ran.status.code(), Some(2));
    assert!(
        stderr(&ran).contains("unknown capability `person.email`"),
        "{}",
        stderr(&ran)
    );
}

#[test]
fn invalid_input_and_output_failures_have_different_codes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("bad.omni"), "broken").unwrap();
    make_app(root, "unsupported", "wasi", "");
    make_app(root, "hello", "hello", "");
    assert_eq!(omnirt(root, &["verify", "bad.omni"]).status.code(), Some(3));
    assert_eq!(omnirt(root, &["run", "unsupported"]).status.code(), Some(3));
    assert_eq!(
        omnirt(root, &["build", "hello", "-o", "missing/out.omni"])
            .status
            .code(),
        Some(1)
    );
}

#[test]
fn run_distinguishes_limits_crashes_and_host_errors() {
    let dir = tempfile::tempdir().unwrap();
    for (name, fixture, limits, code, kind) in [
        ("memory", "memory-hog", "memory_mb = 1", 5, "memory_limit"),
        ("fuel", "spin", "fuel = 1000", 6, "fuel_limit"),
        (
            "timeout",
            "spin",
            "timeout_ms = 10\nfuel = 9000000000000",
            7,
            "time_limit",
        ),
        ("crash", "crash", "", 8, "crash"),
        ("log_limit", "log-limit", "", 9, "log_limit"),
        ("host", "person-email", "", 10, "host"),
    ] {
        make_app(dir.path(), name, fixture, &format!("[limits]\n{limits}"));
        let ran = omnirt(dir.path(), &["run", name]);
        assert_eq!(ran.status.code(), Some(code), "{name}: {}", stderr(&ran));
        let (value, _) = json_result(dir.path(), &["run", "--json", name], code);
        assert_eq!(value["error"], kind);
    }
}

/// Parse the entire stream so extra lines or a second JSON object fail the test.
fn json_result(dir: &Path, args: &[&str], code: i32) -> (serde_json::Value, String) {
    let output = omnirt(dir, args);
    assert_eq!(
        output.status.code(),
        Some(code),
        "{args:?}: {}",
        stderr(&output)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|e| panic!("{args:?}: {e}, stdout: {}", stdout(&output)));
    assert_eq!(value["ok"], code == 0);
    if code != 0 {
        assert_eq!(value["exit_code"], code);
        assert!(!value["message"].as_str().unwrap().is_empty());
    }
    (value, stderr(&output))
}

#[test]
fn json_run_reports_all_repeats_once_and_logs_to_stderr() {
    let dir = tempfile::tempdir().unwrap();
    make_app(
        dir.path(),
        "counter",
        "counter",
        "[capabilities]\nstorage = true\n",
    );
    let (value, logs) = json_result(
        dir.path(),
        &[
            "run", "counter", "--grant", "storage", "--repeat", "2", "--json",
        ],
        0,
    );
    assert_eq!(logs, "count: 1\ncount: 2\n");
    assert_eq!(value["name"], "counter");
    assert_eq!(value["version"], "0.1.0");
    assert_eq!(value["runs"], 2);
    assert_eq!(value["granted"], serde_json::json!(["storage"]));
    assert!(value["fuel_used"].as_u64().unwrap() > 0);
    assert!(value["elapsed_ms"].is_u64());
}

#[test]
fn json_verify_checks_a_bundle_without_running_it() {
    let dir = tempfile::tempdir().unwrap();
    make_app(dir.path(), "hello", "hello", "");
    let built = omnirt(dir.path(), &["build", "hello"]);
    assert!(built.status.success());
    let (value, logs) = json_result(
        dir.path(),
        &["verify", "--json", "hello/hello-0.1.0.omni"],
        0,
    );
    assert!(logs.is_empty());
    assert_eq!(value["name"], "hello");
    assert_eq!(value["version"], "0.1.0");
    let digest = value["digest"].as_str().unwrap();
    assert!(stdout(&built).contains(&format!("Digest {digest}\n")));
}

#[test]
fn json_errors_keep_the_plain_exit_codes() {
    let dir = tempfile::tempdir().unwrap();
    make_app(
        dir.path(),
        "counter",
        "counter",
        "[capabilities]\nstorage = true\n",
    );
    for (args, kind) in [
        (&["run", "counter"][..], "capability_denied"),
        (&["verify", "missing.omni"], "invalid_app"),
        (&["run", "--person", "missing.toml"], "usage"),
        (&["run", "--grant", "unknown"], "usage"),
        (&["verify", "--bad-option"], "usage"),
    ] {
        let code = omnirt(dir.path(), args).status.code().unwrap();
        assert_ne!(code, 0);
        let (value, _) = json_result(dir.path(), &[args, &["--json"]].concat(), code);
        assert_eq!(value["error"], kind);
    }
}

#[test]
fn json_handles_help_quiet_and_zero_runs() {
    let dir = tempfile::tempdir().unwrap();
    make_app(dir.path(), "hello", "hello", "");
    let (help, _) = json_result(dir.path(), &["verify", "--json", "--help"], 0);
    assert!(help["help"].as_str().unwrap().contains("Usage:"));
    let (value, logs) = json_result(
        dir.path(),
        &["run", "--quiet", "--json", "--repeat", "0", "hello"],
        0,
    );
    assert_eq!(value["runs"], 0);
    assert_eq!(value["granted"], serde_json::json!([]));
    assert!(logs.is_empty());

    // A literal path named --json must not turn an ordinary error into JSON.
    let plain = omnirt(dir.path(), &["verify", "--bad-option", "--", "--json"]);
    assert_eq!(plain.status.code(), Some(2));
    assert!(plain.stdout.is_empty());
}
