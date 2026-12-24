//! The files `omnirt new` creates.

use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};

/// Where apps get `omnirt-guest` from until it is published on crates.io.
const GUEST_GIT: &str = "https://github.com/IMGIITRoorkee/mergefest-omniruntime";

/// The release of `omnirt-guest` new apps use: the one with this omnirt's version, so an app
/// doesn't change when the default branch does. Every release needs a tag with this name.
const GUEST_TAG: &str = concat!("v", env!("CARGO_PKG_VERSION"));

/// The template files, with `{name}` and `{crate_name}` to fill in.
const FILES: &[(&str, &str)] = &[
    (
        "app.toml",
        r#"manifest_version = 1

[app]
name = "{name}"
version = "0.1.0"
description = "A new OmniRuntime app"

[build]
command = ["cargo", "build", "--target", "wasm32-unknown-unknown", "--release"]

[execution]
entry = "target/wasm32-unknown-unknown/release/{crate_name}.wasm"

[limits]
memory_mb = 64
timeout_ms = 3000

[capabilities]
storage = false
clock = false
# Data points about the person using the app, by their Omniport names.
# For example: data_points = ["person.full_name"]
data_points = []
"#,
    ),
    (
        "Cargo.toml",
        r#"[package]
name = "{name}"
version = "0.1.0"
edition = "2024"
rust-version = "1.97"
publish = false

[lib]
crate-type = ["cdylib"]

[dependencies]
omnirt-guest = { git = "{guest_git}", tag = "{guest_tag}" }

[profile.release]
opt-level = "s"
lto = true
strip = true

# Keeps this app out of any Cargo workspace it is created inside.
[workspace]
"#,
    ),
    (
        "src/lib.rs",
        r#"//! {name}: an OmniRuntime app.

/// omnirt calls this when the app runs.
#[unsafe(no_mangle)]
pub extern "C" fn run() {
    omnirt_guest::log("Hello from {name}!");
}
"#,
    ),
    (".gitignore", "target/\n*.omni\n*.key\n.omnirt/\n"),
    (
        "README.md",
        r#"# {name}

An app for [OmniRuntime]({guest_git}).

```sh
rustup target add wasm32-unknown-unknown   # once
omnirt build    # compile and pack it into {name}-0.1.0.omni
omnirt run      # run it
```
"#,
    ),
];

/// Creates a new app called `name` in `dir`, which must not exist yet.
pub fn create(dir: &Path, name: &str) -> Result<()> {
    if dir.exists() {
        bail!("{} already exists", dir.display());
    }
    for (path, text) in FILES {
        let target = dir.join(path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("couldn't create {}", parent.display()))?;
        }
        let text = text
            .replace("{name}", name)
            // App names are already valid crate names: lowercase letters, digits and
            // underscores.
            .replace("{crate_name}", name)
            .replace("{guest_git}", GUEST_GIT)
            .replace("{guest_tag}", GUEST_TAG);
        fs::write(&target, text).with_context(|| format!("couldn't write {}", target.display()))?;
    }
    Ok(())
}
