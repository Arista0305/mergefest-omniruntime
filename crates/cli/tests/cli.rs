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
    assert!(!refused.status.success());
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
    assert!(!refused.status.success());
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
    assert!(!refused.status.success());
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
        assert!(!ran.status.success());
        assert!(stdout(&ran).is_empty());
        assert!(stderr(&ran).contains(expected), "{file}: {}", stderr(&ran));
    }
}

#[test]
fn an_unknown_data_point_cant_be_granted() {
    let dir = tempfile::tempdir().unwrap();
    let ran = omnirt(dir.path(), &["run", "--grant", "person.email"]);
    assert!(!ran.status.success());
    assert!(
        stderr(&ran).contains("unknown capability `person.email`"),
        "{}",
        stderr(&ran)
    );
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
    assert!(!built.status.success());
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
    assert!(!missing.status.success());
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
