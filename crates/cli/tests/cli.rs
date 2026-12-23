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
fn build_and_verify_refuse_an_undeclared_storage_import() {
    let dir = tempfile::tempdir().unwrap();
    make_app(dir.path(), "counter", "counter", "");
    let app = dir.path().join("counter");
    let bundle = "counter/counter-0.1.0.omni";

    let built = omnirt(dir.path(), &["build", "counter"]);
    assert!(!built.status.success());
    assert!(!dir.path().join(bundle).exists());
    let verified_folder = omnirt(dir.path(), &["verify", "counter"]);

    // A bundle made without the load-time check must also be refused.
    omnirt_bundle::Bundle::from_dir(&app)
        .unwrap()
        .write_to_path(dir.path().join(bundle))
        .unwrap();
    let verified_bundle = omnirt(dir.path(), &["verify", bundle]);

    for refused in [built, verified_folder, verified_bundle] {
        assert!(!refused.status.success());
        let error = stderr(&refused);
        assert!(error.contains("omnirt.storage_get"), "{error}");
        assert_eq!(
            error.matches("needs the `storage` capability").count(),
            1,
            "{error}"
        );
        assert!(
            error.contains("add `storage = true` under [capabilities] in app.toml"),
            "{error}"
        );
    }
}

#[test]
fn verify_reports_all_manifest_value_problems_once() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("app.toml"),
        r#"
manifest_version = 1

[app]
name = "Hello World"
version = "0.1.0"

[execution]
entry = "../app.wasm"

[limits]
memory_mb = 0
"#,
    )
    .unwrap();

    let output = omnirt(dir.path(), &["verify"]);
    assert_eq!(output.status.code(), Some(3));
    let error = stderr(&output);
    let lines: Vec<_> = error.lines().collect();
    assert_eq!(lines.len(), 4, "{error}");
    assert!(lines[0].ends_with("app.toml has 3 problems:"), "{error}");
    assert!(lines[1].starts_with("  - `app.name`: "), "{error}");
    assert!(lines[2].starts_with("  - `execution.entry`: "), "{error}");
    assert_eq!(lines[3], "  - `limits.memory_mb`: must be from 1 to 4096");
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

#[test]
fn new_pins_the_guest_crate_to_this_omnirts_release() {
    let dir = tempfile::tempdir().unwrap();
    let created = omnirt(dir.path(), &["new", "my_app"]);
    assert!(created.status.success(), "{}", stderr(&created));

    let version = stdout(&omnirt(dir.path(), &["--version"]));
    let version = version.trim().strip_prefix("omnirt ").unwrap();
    let text = fs::read_to_string(dir.path().join("my_app/Cargo.toml")).unwrap();
    let cargo: toml::Table = text.parse().unwrap();
    let guest = &cargo["dependencies"]["omnirt-guest"];
    assert_eq!(guest["tag"].as_str(), Some(&*format!("v{version}")));
    assert_eq!(
        guest["git"].as_str(),
        Some("https://github.com/IMGIITRoorkee/mergefest-omniruntime")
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
fn an_app_reads_the_time_only_when_granted() {
    let dir = tempfile::tempdir().unwrap();
    make_app(
        dir.path(),
        "what_time",
        "clock",
        "[capabilities]\nclock = true\n",
    );
    let seconds = || {
        let now = std::time::SystemTime::now();
        now.duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
    };

    let before = seconds();
    let granted = omnirt(
        dir.path(),
        &["run", "--quiet", "what_time", "--grant", "clock"],
    );
    assert!(granted.status.success(), "{}", stderr(&granted));
    let time: u64 = stdout(&granted).trim().parse().unwrap();
    assert!((before..=seconds()).contains(&time), "{time}");

    let refused = omnirt(dir.path(), &["run", "what_time"]);
    assert_eq!(refused.status.code(), Some(4));
    assert!(stdout(&refused).is_empty());
    assert!(
        stderr(&refused).contains("allow it with --grant clock"),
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
    assert_eq!(refused.status.code(), Some(3));
    assert!(stdout(&refused).is_empty());
    let error = stderr(&refused);
    assert!(error.contains("omnirt.data_point_get"), "{error}");
    assert!(error.contains("asks for no data points"), "{error}");
    assert!(
        error.contains(r#"`data_points = ["person.full_name"]`"#),
        "{error}"
    );
    assert!(error.contains("supported: person.full_name"), "{error}");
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
    for (name, fixture, limits, code) in [
        ("memory", "memory-hog", "memory_mb = 1", 5),
        ("fuel", "spin", "fuel = 1000", 6),
        (
            "timeout",
            "spin",
            "timeout_ms = 10\nfuel = 9000000000000",
            7,
        ),
        ("crash", "crash", "", 8),
        ("log_limit", "log-limit", "", 9),
        (
            "host",
            "person-email",
            "[capabilities]\ndata_points = [\"person.full_name\"]\n",
            10,
        ),
    ] {
        make_app(dir.path(), name, fixture, &format!("[limits]\n{limits}"));
        let ran = omnirt(dir.path(), &["run", name]);
        assert_eq!(ran.status.code(), Some(code), "{name}: {}", stderr(&ran));
    }
}

#[test]
fn build_runs_the_build_command_inside_the_app_folder() {
    let dir = tempfile::tempdir().unwrap();
    let bin = env!("CARGO_BIN_EXE_omnirt");
    let extra = format!("[build]\ncommand = ['{bin}', 'new', 'built_marker']\n");
    make_app(dir.path(), "hello_world", "hello", &extra);

    let built = omnirt(dir.path(), &["build", "hello_world"]);
    assert!(built.status.success(), "{}", stderr(&built));
    assert!(
        dir.path()
            .join("hello_world/built_marker/app.toml")
            .is_file()
    );
    assert!(
        dir.path()
            .join("hello_world/hello_world-0.1.0.omni")
            .is_file()
    );
}

#[test]
fn build_stops_when_the_build_command_fails() {
    let dir = tempfile::tempdir().unwrap();
    let bin = env!("CARGO_BIN_EXE_omnirt");
    let extra = format!("[build]\ncommand = ['{bin}', 'verify', 'does_not_exist.omni']\n");
    make_app(dir.path(), "hello_world", "hello", &extra);

    let built = omnirt(dir.path(), &["build", "hello_world"]);
    assert_eq!(built.status.code(), Some(3), "{}", stderr(&built));
    assert!(
        stderr(&built).contains("failed with exit code"),
        "{}",
        stderr(&built)
    );
    assert!(
        !dir.path()
            .join("hello_world/hello_world-0.1.0.omni")
            .exists()
    );
}

#[test]
fn build_reports_missing_program_and_no_build_skips_it() {
    let dir = tempfile::tempdir().unwrap();
    let extra = "[build]\ncommand = [\"definitely_not_a_real_program_omnirt_test\"]\n";
    make_app(dir.path(), "hello_world", "hello", extra);

    let missing = omnirt(dir.path(), &["build", "hello_world"]);
    assert_eq!(missing.status.code(), Some(1), "{}", stderr(&missing));
    assert!(
        stderr(&missing).contains("couldn't find"),
        "{}",
        stderr(&missing)
    );
    assert!(
        stderr(&missing).contains("--no-build"),
        "{}",
        stderr(&missing)
    );
    assert!(
        !dir.path()
            .join("hello_world/hello_world-0.1.0.omni")
            .exists()
    );

    let skipped = omnirt(dir.path(), &["build", "--no-build", "hello_world"]);
    assert!(skipped.status.success(), "{}", stderr(&skipped));
    assert!(
        dir.path()
            .join("hello_world/hello_world-0.1.0.omni")
            .is_file()
    );
}

#[test]
fn run_and_verify_never_run_the_build_command() {
    let dir = tempfile::tempdir().unwrap();
    let extra = "[build]\ncommand = [\"definitely_not_a_real_program_omnirt_test\"]\n";
    make_app(dir.path(), "hello_world", "hello", extra);

    let built = omnirt(dir.path(), &["build", "--no-build", "hello_world"]);
    assert!(built.status.success(), "{}", stderr(&built));
    let bundle = "hello_world/hello_world-0.1.0.omni";

    for target in ["hello_world", bundle] {
        let verified = omnirt(dir.path(), &["verify", target]);
        assert!(verified.status.success(), "{target}: {}", stderr(&verified));

        let ran = omnirt(dir.path(), &["run", "--quiet", target]);
        assert!(ran.status.success(), "{target}: {}", stderr(&ran));
        assert_eq!(stdout(&ran), "Hello from OmniRuntime!\n");
    }
}
