//! Reads and checks `app.toml`, the file that describes an app.
//!
//! ```toml
//! manifest_version = 1
//!
//! [app]
//! name = "hello_world"
//! version = "0.1.0"
//!
//! [execution]
//! entry = "hello.wasm"
//!
//! [limits]
//! memory_mb = 64
//! timeout_ms = 3000
//!
//! [capabilities]
//! storage = false
//! data_points = ["person.full_name"]
//! ```
//!
//! Unknown keys are errors, so a typo such as `memroy_mb` is reported instead of being
//! ignored. The full format is in `docs/application-format.md`.

use std::collections::BTreeSet;
use std::fmt;
use std::path::Path;
use std::str::FromStr;

use serde::Deserialize;

/// The only `manifest_version` this crate understands.
pub const MANIFEST_VERSION: u32 = 1;

/// The largest `limits.memory_mb`. A wasm32 memory can't grow past 4 GiB.
pub const MAX_MEMORY_MB: u32 = 4096;
/// The largest `limits.timeout_ms`: ten minutes.
pub const MAX_TIMEOUT_MS: u64 = 600_000;

/// Something an app can ask to be allowed to do, beyond computing and logging.
///
/// Asking is not the same as being allowed: the host decides what to grant when it runs
/// the app. See `docs/capability-system.md`.
///
/// Some capabilities are *data points*: one piece of information about the person using
/// the app, named exactly as Omniport names it, such as `person.full_name`. An app asks
/// for them in `data_points = [...]` under `[capabilities]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Capability {
    /// Read and write the app's own key-value storage.
    Storage,
    /// Read the full name of the person using the app (data point `person.full_name`).
    PersonFullName,
}

impl Capability {
    /// Every capability.
    pub const ALL: &'static [Capability] = &[Capability::Storage, Capability::PersonFullName];

    /// The name used in `app.toml`, on the command line and in messages. For a data point,
    /// it is Omniport's name for it.
    pub fn name(self) -> &'static str {
        match self {
            Capability::Storage => "storage",
            Capability::PersonFullName => "person.full_name",
        }
    }

    /// Whether this capability is a data point about the person using the app.
    pub fn is_data_point(self) -> bool {
        match self {
            Capability::Storage => false,
            Capability::PersonFullName => true,
        }
    }

    /// The data point called `name`, if omnirt supports it.
    pub fn data_point(name: &str) -> Option<Capability> {
        Capability::ALL
            .iter()
            .copied()
            .find(|c| c.is_data_point() && c.name() == name)
    }

    /// The names of every data point omnirt supports, for messages.
    pub fn data_point_names() -> String {
        let names: Vec<_> = Capability::ALL
            .iter()
            .filter(|c| c.is_data_point())
            .map(|c| c.name())
            .collect();
        names.join(", ")
    }

    /// What to write under `[capabilities]` in `app.toml` to ask for this capability.
    pub fn how_to_ask(self) -> String {
        if self.is_data_point() {
            format!("data_points = [\"{self}\"]")
        } else {
            format!("{self} = true")
        }
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for Capability {
    type Err = String;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Capability::ALL
            .iter()
            .copied()
            .find(|c| c.name() == name)
            .ok_or_else(|| {
                let known: Vec<_> = Capability::ALL.iter().map(|c| c.name()).collect();
                format!(
                    "unknown capability `{name}` (known capabilities: {})",
                    known.join(", ")
                )
            })
    }
}

/// A checked `app.toml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    /// The app's name. It is also the name of its storage, and matches Omniport's
    /// `nomenclature.name` rules.
    pub name: String,
    /// The app's version.
    pub version: semver::Version,
    /// A one-line description, if given.
    pub description: Option<String>,
    /// Path of the app's WebAssembly module, relative to `app.toml`.
    pub entry: String,
    /// The `[limits]` table, with defaults filled in.
    pub limits: Limits,
    /// What the app asks to be allowed to do.
    pub capabilities: BTreeSet<Capability>,
    /// Optional `[build]` command run by `omnirt build` before bundling.
    pub build: Option<Build>,
}

/// The optional `[build]` table.
///
/// Only `omnirt build` runs this command. `omnirt run` and `omnirt verify` never execute
/// it, so running a bundle can never run arbitrary host commands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Build {
    /// Program and arguments run directly (without a shell) inside the app folder.
    pub command: Vec<String>,
}

/// The `[limits]` table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    /// The most memory the app may use, in MiB.
    pub memory_mb: u32,
    /// The most time one run may take, in milliseconds.
    pub timeout_ms: u64,
    /// The most fuel one run may use. Fuel is roughly the number of WebAssembly
    /// instructions run.
    pub fuel: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            memory_mb: 64,
            timeout_ms: 3_000,
            fuel: 1_000_000_000,
        }
    }
}

/// Why an `app.toml` couldn't be used.
#[derive(Debug, thiserror::Error)]
pub enum ManifestError {
    /// The file couldn't be read.
    #[error("couldn't read {path}: {source}")]
    Io {
        /// The file.
        path: String,
        /// What went wrong.
        source: std::io::Error,
    },
    /// The text is not valid TOML, has unknown keys, or has values of the wrong type.
    #[error("app.toml is not in the expected format: {0}")]
    Syntax(#[from] toml::de::Error),
    /// A value is not allowed.
    #[error("app.toml: `{field}` {message}")]
    Invalid {
        /// The field, e.g. `app.name`.
        field: &'static str,
        /// What is wrong and how to fix it.
        message: String,
    },
}

fn invalid(field: &'static str, message: impl Into<String>) -> ManifestError {
    ManifestError::Invalid {
        field,
        message: message.into(),
    }
}

impl Manifest {
    /// Reads and checks the `app.toml` at `path`.
    pub fn from_path(path: impl AsRef<Path>) -> Result<Self, ManifestError> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path).map_err(|source| ManifestError::Io {
            path: path.display().to_string(),
            source,
        })?;
        text.parse()
    }

    /// Reads and checks `app.toml` from bytes, e.g. from inside a bundle.
    pub fn from_slice(bytes: &[u8]) -> Result<Self, ManifestError> {
        let text = std::str::from_utf8(bytes)
            .map_err(|_| invalid("app.toml", "is not valid UTF-8 text"))?;
        text.parse()
    }
}

/// `app.toml` exactly as written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawManifest {
    manifest_version: Option<u32>,
    app: RawApp,
    execution: RawExecution,
    #[serde(default)]
    limits: Limits,
    #[serde(default)]
    capabilities: RawCapabilities,
    #[serde(default)]
    build: Option<RawBuild>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBuild {
    command: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawApp {
    name: String,
    version: String,
    description: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawExecution {
    entry: String,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawCapabilities {
    #[serde(default)]
    storage: bool,
    #[serde(default)]
    data_points: Vec<String>,
}

impl FromStr for Manifest {
    type Err = ManifestError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let raw: RawManifest = toml::from_str(text)?;

        match raw.manifest_version {
            Some(MANIFEST_VERSION) => {}
            Some(other) => {
                return Err(invalid(
                    "manifest_version",
                    format!("is {other}, but this omnirt only understands {MANIFEST_VERSION}"),
                ));
            }
            None => {
                return Err(invalid(
                    "manifest_version",
                    format!("is missing: add `manifest_version = {MANIFEST_VERSION}` at the top"),
                ));
            }
        }

        check_name(&raw.app.name).map_err(|message| invalid("app.name", message))?;
        let version = semver::Version::parse(&raw.app.version).map_err(|err| {
            invalid(
                "app.version",
                format!("`{}` is not a version like `0.1.0`: {err}", raw.app.version),
            )
        })?;
        check_entry(&raw.execution.entry).map_err(|message| invalid("execution.entry", message))?;

        let limits = raw.limits;
        if limits.memory_mb == 0 || limits.memory_mb > MAX_MEMORY_MB {
            return Err(invalid(
                "limits.memory_mb",
                format!("must be from 1 to {MAX_MEMORY_MB}"),
            ));
        }
        if limits.timeout_ms == 0 || limits.timeout_ms > MAX_TIMEOUT_MS {
            return Err(invalid(
                "limits.timeout_ms",
                format!("must be from 1 to {MAX_TIMEOUT_MS}"),
            ));
        }
        if limits.fuel == 0 {
            return Err(invalid("limits.fuel", "must be at least 1"));
        }

        let mut capabilities = BTreeSet::new();
        if raw.capabilities.storage {
            capabilities.insert(Capability::Storage);
        }
        for name in &raw.capabilities.data_points {
            let data_point = Capability::data_point(name).ok_or_else(|| {
                invalid(
                    "capabilities.data_points",
                    format!(
                        "has `{name}`, which is not a data point omnirt supports (supported: {})",
                        Capability::data_point_names()
                    ),
                )
            })?;
            capabilities.insert(data_point);
        }

        let build = match raw.build {
            Some(raw_build) => {
                let Some(program) = raw_build.command.first() else {
                    return Err(invalid(
                        "build.command",
                        "must have at least one word, starting with the program to run",
                    ));
                };
                if program.trim().is_empty() {
                    return Err(invalid(
                        "build.command",
                        "first item (the program to run) must not be empty",
                    ));
                }
                Some(Build {
                    command: raw_build.command,
                })
            }
            None => None,
        };

        Ok(Manifest {
            name: raw.app.name,
            version,
            description: raw.app.description,
            entry: raw.execution.entry,
            limits,
            capabilities,
            build,
        })
    }
}

/// Checks an app name: 1 to 64 lowercase letters, digits and underscores, starting with a
/// letter, such as `mess_menu`. These are the names Omniport gives its apps
/// (`nomenclature.name`), which it also uses as Python module names, so hyphens aren't
/// allowed. Names are also used as file names, so they are kept simple.
pub fn check_name(name: &str) -> Result<(), String> {
    let valid = !name.is_empty()
        && name.len() <= 64
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if valid {
        Ok(())
    } else {
        Err(format!(
            "`{name}` is not a valid app name: use 1 to 64 lowercase letters, digits and underscores, starting with a letter, such as `mess_menu`"
        ))
    }
}

/// Checks the entry path: a relative path to a `.wasm` file that stays inside the app.
fn check_entry(path: &str) -> Result<(), String> {
    let leaves_the_app = path.starts_with('/')
        || path.contains('\\')
        || path.contains(':')
        || path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..");
    if leaves_the_app {
        return Err(format!(
            "`{path}` must be a path inside the app, with `/` between folders and no `.` or `..`"
        ));
    }
    if !path.ends_with(".wasm") {
        return Err(format!("`{path}` must be a .wasm file"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL: &str = r#"
manifest_version = 1

[app]
name = "hello_world"
version = "0.1.0"

[execution]
entry = "hello.wasm"
"#;

    #[test]
    fn reads_a_manifest_and_fills_in_defaults() {
        let manifest: Manifest = MINIMAL.parse().unwrap();
        assert_eq!(manifest.name, "hello_world");
        assert_eq!(manifest.version, semver::Version::new(0, 1, 0));
        assert_eq!(manifest.entry, "hello.wasm");
        assert_eq!(manifest.limits, Limits::default());
        assert!(manifest.capabilities.is_empty());

        let with_storage: Manifest = format!("{MINIMAL}\n[capabilities]\nstorage = true\n")
            .parse()
            .unwrap();
        assert!(with_storage.capabilities.contains(&Capability::Storage));
    }

    #[test]
    fn data_points_are_asked_for_by_their_omniport_names() {
        let manifest: Manifest =
            format!("{MINIMAL}\n[capabilities]\ndata_points = [\"person.full_name\"]\n")
                .parse()
                .unwrap();
        assert_eq!(
            manifest.capabilities,
            BTreeSet::from([Capability::PersonFullName])
        );
        assert_eq!(
            "person.full_name".parse::<Capability>(),
            Ok(Capability::PersonFullName)
        );
    }

    #[test]
    fn unsupported_data_points_are_refused() {
        // `person.email` is an Omniport data point omnirt doesn't support yet, `storage`
        // isn't a data point, and `full_name` isn't Omniport's name for one.
        for name in ["person.email", "storage", "full_name"] {
            let text = format!("{MINIMAL}\n[capabilities]\ndata_points = [\"{name}\"]\n");
            match text.parse::<Manifest>() {
                Err(ManifestError::Invalid { field, message }) => {
                    assert_eq!(field, "capabilities.data_points");
                    assert!(message.contains(name), "{message}");
                }
                other => panic!("{name}: expected it to be refused, got {other:?}"),
            }
        }
    }

    #[test]
    fn app_names_follow_omniports_rules() {
        for good in ["mess_menu", "a", "app2", "people_search"] {
            assert_eq!(check_name(good), Ok(()), "{good}");
        }
        for bad in ["mess-menu", "Mess_menu", "_menu", "2app", "", "mess menu"] {
            assert!(check_name(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn unknown_keys_are_errors() {
        let typo = MINIMAL.replace("[execution]", "[limits]\nmemroy_mb = 8\n\n[execution]");
        let err = typo.parse::<Manifest>().unwrap_err();
        assert!(err.to_string().contains("memroy_mb"), "{err}");
    }

    #[test]
    fn bad_values_are_refused() {
        let cases = [
            ("manifest_version = 1", "", "manifest_version"),
            ("hello_world", "Hello World", "app.name"),
            ("hello_world", "hello-world", "app.name"),
            ("0.1.0", "v1", "app.version"),
            ("hello.wasm", "../hello.wasm", "execution.entry"),
            ("hello.wasm", "hello.wat", "execution.entry"),
            (
                "[execution]",
                "[limits]\nmemory_mb = 0\n[execution]",
                "limits.memory_mb",
            ),
        ];
        for (from, to, field) in cases {
            match MINIMAL.replace(from, to).parse::<Manifest>() {
                Err(ManifestError::Invalid { field: got, .. }) => assert_eq!(got, field),
                other => panic!("{to}: expected a problem with {field}, got {other:?}"),
            }
        }
    }

    #[test]
    fn build_section_is_optional_and_validated() {
        let minimal: Manifest = MINIMAL.parse().unwrap();
        assert_eq!(minimal.build, None);

        let with_build: Manifest = format!(
            "{MINIMAL}\n[build]\ncommand = [\"cargo\", \"build\", \"--target\", \"wasm32-unknown-unknown\", \"--release\"]\n"
        )
        .parse()
        .unwrap();
        assert_eq!(
            with_build.build,
            Some(Build {
                command: vec![
                    "cargo".into(),
                    "build".into(),
                    "--target".into(),
                    "wasm32-unknown-unknown".into(),
                    "--release".into(),
                ],
            })
        );

        for bad in ["[]", "[\"\"]", "[\"   \"]"] {
            let text = format!("{MINIMAL}\n[build]\ncommand = {bad}\n");
            match text.parse::<Manifest>() {
                Err(ManifestError::Invalid { field, .. }) => assert_eq!(field, "build.command"),
                other => panic!("{bad}: expected build.command error, got {other:?}"),
            }
        }

        let unknown_key = format!("{MINIMAL}\n[build]\ncmd = [\"cargo\"]\n");
        assert!(unknown_key.parse::<Manifest>().is_err());
    }
}
