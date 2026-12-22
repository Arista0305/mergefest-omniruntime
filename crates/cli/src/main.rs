//! `omnirt`: create, build, run and check OmniRuntime apps.
//!
//! The commands only read arguments and print results. The work is done by the library
//! crates.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, anyhow};
use clap::{Parser, Subcommand};
use omnirt_bundle::Bundle;
use omnirt_host::{ExecutionContext, HostError, Storage};
use omnirt_manifest::{Capability, Manifest};
use omnirt_runtime::{App, LimitExceeded, RunError, RunOptions, Runtime};
use serde_json::json;

mod person;
mod template;

use person::TestPerson;

#[derive(Parser)]
#[command(
    name = "omnirt",
    version,
    about = "Create, build, run and check OmniRuntime apps"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Create a new Rust app in a new folder.
    New {
        /// The app's name: lowercase letters, digits and underscores, such as `mess_menu`.
        name: String,
    },
    /// Check an app folder and pack it into a .omni bundle.
    Build {
        /// The app folder, with app.toml in it.
        #[arg(default_value = ".")]
        app: PathBuf,
        /// Where to write the bundle. Defaults to NAME-VERSION.omni in the app folder.
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Skip the `[build]` command in app.toml and bundle existing files as-is.
        #[arg(long)]
        no_build: bool,
    },
    /// Run an app from a .omni bundle or an app folder.
    Run {
        /// A .omni bundle, or an app folder with app.toml in it.
        #[arg(default_value = ".")]
        app: PathBuf,
        /// Allow a capability the app asks for, e.g. `--grant storage` or
        /// `--grant person.full_name`.
        #[arg(long = "grant", value_name = "CAPABILITY")]
        grants: Vec<Capability>,
        /// Run the app as the person in this file, for testing.
        #[arg(long, value_name = "FILE", conflicts_with = "as_person")]
        person: Option<PathBuf>,
        /// Run the app as a ready-made test person.
        #[arg(long = "as", value_name = "PERSON")]
        as_person: Option<TestPerson>,
        /// Run the app this many times. Each run starts with fresh memory; only storage
        /// is kept between runs.
        #[arg(long, default_value_t = 1)]
        repeat: u32,
        /// Don't print the summary after running.
        #[arg(short, long)]
        quiet: bool,
        /// Write one JSON result to stdout and send app logs to stderr.
        #[arg(long)]
        json: bool,
    },
    /// Check a .omni bundle or an app folder without running it.
    Verify {
        /// A .omni bundle, or an app folder with app.toml in it.
        #[arg(default_value = ".")]
        app: PathBuf,
        /// Write one JSON result to stdout.
        #[arg(long)]
        json: bool,
    },
}

// Keep these in sync with docs/getting-started.md. Clap also uses 2 for usage errors.
#[derive(Clone, Copy, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum Failure {
    Other = 1,
    Usage = 2,
    InvalidApp = 3,
    CapabilityDenied = 4,
    MemoryLimit = 5,
    FuelLimit = 6,
    TimeLimit = 7,
    Crash = 8,
    LogLimit = 9,
    Host = 10,
}

type Result<T> = std::result::Result<T, (Failure, anyhow::Error)>;

fn failure(kind: Failure, err: anyhow::Error, json: bool) -> ExitCode {
    let code = kind as u8;
    if json {
        // Some wrappers already include their source in their Display text.
        let mut message = err.to_string();
        for cause in err.chain().skip(1) {
            let detail = cause.to_string();
            if !message.ends_with(&detail) {
                message.push_str(": ");
                message.push_str(&detail);
            }
        }
        let result = json!({
            "ok": false,
            "exit_code": code,
            "error": kind,
            "message": message,
        });
        println!("{result}");
    } else {
        eprintln!("error: {err:#}");
    }
    ExitCode::from(code)
}

// Clap can reject an argument before it gives us a parsed command. Honour --json
// on those paths too, but never mistake a path after `--` for a flag.
fn parse_error(err: clap::Error) -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    if !matches!(
        args.next().as_deref().and_then(|s| s.to_str()),
        Some("run" | "verify")
    ) || !args
        .take_while(|arg| arg != "--")
        .any(|arg| arg == "--json")
    {
        err.exit();
    }
    if err.exit_code() == 0 {
        println!("{}", json!({"ok": true, "help": err.to_string()}));
        return ExitCode::SUCCESS;
    }
    // Clap's first line already includes the cause. Keep the help text for the terminal.
    let rendered = err.to_string();
    let first = rendered.lines().next().unwrap_or_default();
    let message = first.strip_prefix("error: ").unwrap_or(first);
    failure(Failure::Usage, anyhow!("{message}"), true)
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(err) => return parse_error(err),
    };
    let (json, result) = match cli.command {
        Command::New { name } => (false, new(&name)),
        Command::Build {
            app,
            output,
            no_build,
        } => (false, build(&app, output, no_build)),
        Command::Run {
            app,
            grants,
            person,
            as_person,
            repeat,
            quiet,
            json,
        } => (
            json,
            context(person.as_deref(), as_person)
                .and_then(|context| run(&app, grants, context, repeat, quiet, json)),
        ),
        Command::Verify { app, json } => (json, verify(&app, json)),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err((kind, err)) => failure(kind, err, json),
    }
}

fn new(name: &str) -> Result<()> {
    omnirt_manifest::check_name(name).map_err(|msg| (Failure::Usage, anyhow::Error::msg(msg)))?;
    template::create(Path::new(name), name).map_err(|err| (Failure::Other, err))?;
    println!("Created {name}. Next:");
    println!("  cd {name}");
    println!("  omnirt build");
    println!("  omnirt run");
    Ok(())
}

/// Reads an app from a bundle or a folder, then loads it. A folder goes through the same
/// checks as a bundle.
fn open(path: &Path) -> Result<(Bundle, App)> {
    let bundle = if path.is_dir() {
        Bundle::from_dir(path)
            .with_context(|| format!("couldn't read the app in {}", path.display()))
    } else {
        Bundle::read_path(path).with_context(|| format!("couldn't read {}", path.display()))
    }
    .map_err(|err| (Failure::InvalidApp, err))?;
    let app = Runtime::new()
        .map_err(|err| (Failure::Other, err.into()))?
        .load(&bundle)
        .context("the app can't be loaded")
        .map_err(|err| (Failure::InvalidApp, err))?;
    Ok((bundle, app))
}

fn run_build_command(dir: &Path, command: &[String]) -> Result<()> {
    let Some((program, args)) = command.split_first() else {
        return Err((
            Failure::InvalidApp,
            anyhow!("app.toml: `build.command` must not be empty"),
        ));
    };
    eprintln!("Running {}", command.join(" "));
    let status = std::process::Command::new(program)
        .args(args)
        .current_dir(dir)
        .status()
        .map_err(|err| {
            let msg = match err.kind() {
                std::io::ErrorKind::NotFound => anyhow!(
                    "couldn't find `{program}` to run the build command: make sure it is installed and on your PATH, or skip it with --no-build"
                ),
                _ => anyhow!("couldn't start build command `{program}`: {err}"),
            };
            (Failure::Other, msg)
        })?;
    if !status.success() {
        let msg = match status.code() {
            Some(code) => anyhow!(
                "build command `{}` failed with exit code {code}; fix the build error above or skip it with --no-build",
                command.join(" ")
            ),
            None => anyhow!(
                "build command `{}` was terminated by a signal",
                command.join(" ")
            ),
        };
        return Err((Failure::InvalidApp, msg));
    }
    Ok(())
}

fn build(dir: &Path, output: Option<PathBuf>, no_build: bool) -> Result<()> {
    if !dir.is_dir() {
        return Err((
            Failure::InvalidApp,
            anyhow!("{} is not an app folder", dir.display()),
        ));
    }
    if !no_build {
        let manifest = Manifest::from_path(dir.join("app.toml"))
            .with_context(|| format!("couldn't read the app in {}", dir.display()))
            .map_err(|err| (Failure::InvalidApp, err))?;
        if let Some(build_cfg) = &manifest.build {
            run_build_command(dir, &build_cfg.command)?;
        }
    }
    // Loading the app first means a bundle that can't run is never written.
    let (bundle, _) = open(dir)?;
    let output = output.unwrap_or_else(|| dir.join(bundle.file_name()));
    bundle
        .write_to_path(&output)
        .map_err(|err| (Failure::Other, err.into()))?;
    println!("Built {}", output.display());
    println!("Digest {}", bundle.digest());
    Ok(())
}

/// The execution context from `--person` or `--as`: who the app runs as.
fn context(file: Option<&Path>, test_person: Option<TestPerson>) -> Result<ExecutionContext> {
    Ok(match (file, test_person) {
        (Some(file), _) => ExecutionContext::for_person(
            person::from_path(file).map_err(|err| (Failure::Usage, err))?,
        ),
        (None, Some(test_person)) => ExecutionContext::for_person(test_person.person()),
        (None, None) => ExecutionContext::default(),
    })
}

fn run(
    path: &Path,
    grants: Vec<Capability>,
    context: ExecutionContext,
    repeat: u32,
    quiet: bool,
    json: bool,
) -> Result<()> {
    let (_, app) = open(path)?;
    let allowed: BTreeSet<Capability> = grants.into_iter().collect();
    if context.person.is_none() && allowed.iter().any(|c| c.is_data_point()) {
        eprintln!(
            "note: a data point was granted, but there is no person to read it from, so the app gets nothing. Add --person FILE or --as student."
        );
    }
    // One storage for every run, so the app can keep data from one run to the next.
    let storage = Storage::new();

    let mut fuel = 0;
    let mut elapsed = Duration::ZERO;
    // Unlike fuel and time, memory is not added up over runs: each run starts fresh.
    let mut peak_memory = 0;
    let mut granted = None;
    for _ in 0..repeat {
        let options = RunOptions {
            allowed: allowed.clone(),
            storage: storage.clone(),
            context: context.clone(),
            log: Arc::new(move |line: &str| {
                if json {
                    eprintln!("{line}");
                } else {
                    println!("{line}");
                }
            }),
        };
        let report = app.run(options).map_err(|err| run_failure(err, &app))?;
        fuel += report.fuel_used;
        elapsed += report.elapsed;
        peak_memory = peak_memory.max(report.peak_memory_bytes);
        granted = Some(report.granted);
    }

    let manifest = app.manifest();
    let memory_limit = app.limits().memory_bytes;
    if json {
        let granted = granted.unwrap_or_default();
        let capabilities: Vec<_> = manifest
            .capabilities
            .iter()
            .filter(|&&c| granted.allows(c))
            .map(|c| c.name())
            .collect();
        let result = json!({
            "ok": true,
            "name": manifest.name,
            "version": manifest.version.to_string(),
            "runs": repeat,
            "fuel_used": fuel,
            "elapsed_ms": elapsed.as_millis(),
            "peak_memory_bytes": peak_memory,
            "memory_limit_bytes": memory_limit,
            "granted": capabilities,
        });
        println!("{result}");
    } else if let Some(granted) = granted.filter(|_| !quiet) {
        let person = context
            .person
            .as_ref()
            .map(|p| format!(" Ran as {} (test person).", p.full_name))
            .unwrap_or_default();
        let mib = omnirt_runtime::mib;
        eprintln!(
            "\n{} {} finished in {} ms, using {fuel} fuel and peak memory {:.1} of {:.0} MiB. Granted: {granted}.{person}",
            manifest.name,
            manifest.version,
            elapsed.as_millis(),
            mib(peak_memory),
            mib(memory_limit),
        );
    }
    Ok(())
}

fn run_failure(err: RunError, app: &App) -> (Failure, anyhow::Error) {
    let kind = match &err {
        RunError::CapabilityDenied(denied) => {
            let capability = denied.capability;
            let hint = if app.manifest().capabilities.contains(&capability) {
                format!("If you trust this app, allow it with --grant {capability}")
            } else {
                format!(
                    "The app doesn't ask for it: add `{}` under [capabilities] in app.toml",
                    capability.how_to_ask()
                )
            };
            return (Failure::CapabilityDenied, anyhow!("{denied}\n{hint}"));
        }
        RunError::Limit(LimitExceeded::Memory { .. }) => Failure::MemoryLimit,
        RunError::Limit(LimitExceeded::Fuel { .. }) => Failure::FuelLimit,
        RunError::Limit(LimitExceeded::Timeout { .. }) => Failure::TimeLimit,
        RunError::Crashed(_) => Failure::Crash,
        RunError::Host(HostError::LogLimit) => Failure::LogLimit,
        RunError::Host(_) => Failure::Host,
    };
    (kind, err.into())
}

fn verify(path: &Path, json: bool) -> Result<()> {
    let (bundle, app) = open(path)?;
    let manifest = app.manifest();
    if json {
        let result = json!({
            "ok": true,
            "name": manifest.name,
            "version": manifest.version.to_string(),
            "digest": bundle.digest().to_string(),
        });
        println!("{result}");
    } else {
        println!("{} {} is ok", manifest.name, manifest.version);
        println!("Digest {}", bundle.digest());
    }
    Ok(())
}
