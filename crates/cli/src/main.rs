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
    },
    /// Check a .omni bundle or an app folder without running it.
    Verify {
        /// A .omni bundle, or an app folder with app.toml in it.
        #[arg(default_value = ".")]
        app: PathBuf,
    },
}

// Keep these in sync with docs/getting-started.md. Clap also uses 2 for usage errors.
enum Failure {
    Other = 1,
    Usage = 2,
    InvalidApp = 3,
    Denied = 4,
    Memory = 5,
    Fuel = 6,
    Timeout = 7,
    Crash = 8,
    LogLimit = 9,
    Host = 10,
}

type Result<T> = std::result::Result<T, (Failure, anyhow::Error)>;

fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Command::New { name } => new(&name),
        Command::Build {
            app,
            output,
            no_build,
        } => build(&app, output, no_build),
        Command::Run {
            app,
            grants,
            person,
            as_person,
            repeat,
            quiet,
        } => context(person.as_deref(), as_person)
            .and_then(|context| run(&app, grants, context, repeat, quiet)),
        Command::Verify { app } => verify(&app),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err((kind, err)) => {
            eprintln!("error: {err:#}");
            ExitCode::from(kind as u8)
        }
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
            log: Arc::new(|line: &str| println!("{line}")),
            ..RunOptions::default()
        };
        let report = app.run(options).map_err(|err| run_failure(err, &app))?;
        fuel += report.fuel_used;
        elapsed += report.elapsed;
        peak_memory = peak_memory.max(report.peak_memory_bytes);
        granted = Some(report.granted);
    }

    if let Some(granted) = granted.filter(|_| !quiet) {
        let manifest = app.manifest();
        let person = context
            .person
            .as_ref()
            .map(|p| format!(" Ran as {} (test person).", p.full_name))
            .unwrap_or_default();
        let mib = omnirt_runtime::mib;
        let memory_limit = app.limits().memory_bytes;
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
            return (Failure::Denied, anyhow!("{denied}\n{hint}"));
        }
        RunError::Limit(LimitExceeded::Memory { .. }) => Failure::Memory,
        RunError::Limit(LimitExceeded::Fuel { .. }) => Failure::Fuel,
        RunError::Limit(LimitExceeded::Timeout { .. }) => Failure::Timeout,
        RunError::Crashed(_) => Failure::Crash,
        RunError::Host(HostError::LogLimit) => Failure::LogLimit,
        RunError::Host(_) => Failure::Host,
    };
    (kind, err.into())
}

fn verify(path: &Path) -> Result<()> {
    let (bundle, app) = open(path)?;
    let manifest = app.manifest();
    println!("{} {} is ok", manifest.name, manifest.version);
    println!("Digest {}", bundle.digest());
    Ok(())
}
