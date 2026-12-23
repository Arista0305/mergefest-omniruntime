use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use super::support::{Logs, bundle, bundle_of, load, storage, wasm};
use omnirt_host::Storage;
use omnirt_manifest::Capability;
use omnirt_runtime::{LimitExceeded, LoadError, RunError, RunOptions, Runtime};

const STORAGE_AND_CLOCK: &str = "[capabilities]\nstorage = true\nclock = true\n";

fn component(text: &str, extra: &str) -> omnirt_bundle::Bundle {
    bundle_of("component", wat::parse_str(text).unwrap(), extra)
}

#[test]
fn memories_share_the_run_budget() {
    let app = load(&bundle("component-memory", "[limits]\nmemory_mb = 1")).unwrap();
    assert!(matches!(
        app.run(RunOptions::default()),
        Err(RunError::Limit(LimitExceeded::Memory { .. }))
    ));
    let app = load(&bundle("component-memory", "[limits]\nmemory_mb = 2")).unwrap();
    for _ in 0..2 {
        app.run(RunOptions::default()).unwrap();
    }
}

#[test]
fn check_interfaces_before_running() {
    let check = |name: &str| {
        let text = format!(r#"(component (import "{name}" (instance)))"#);
        load(&component(&text, ""))
    };
    let err = check("omnirt:app/storage@0.1.0").err().unwrap();
    assert!(matches!(err, LoadError::MissingCapability { .. }));
    let message = err.to_string();
    assert!(message.contains("`omnirt:app/storage`"), "{message}");
    assert!(message.contains("`storage = true`"), "{message}");
    assert!(matches!(
        check("omnirt:app/clock@0.1.0"),
        Err(LoadError::MissingCapability {
            name: "omnirt:app/clock",
            capability: Capability::Clock
        })
    ));
    assert!(matches!(
        check("omnirt:app/data-points@0.1.0"),
        Err(LoadError::MissingDataPoints)
    ));
    assert!(matches!(
        check("wasi:cli/environment@0.2.0"),
        Err(LoadError::UnknownImport { .. })
    ));
    assert!(load(&component("(component)", "")).is_err());
}

#[test]
fn both_binary_formats_run_on_one_engine() {
    let runtime = Runtime::new().unwrap();
    for fixture in ["hello", "component-memory", "hello"] {
        runtime
            .load(&bundle(fixture, ""))
            .unwrap()
            .run(RunOptions::default())
            .unwrap();
    }
}

#[test]
fn component_loops_stop_on_fuel_or_time() {
    let text = r#"(component
        (core module $m (func (export "run") (loop br 0)))
        (core instance $i (instantiate $m))
        (func (export "run") (canon lift (core func $i "run"))))"#;
    let run = |limits: &str| {
        load(&component(text, limits))
            .unwrap()
            .run(RunOptions::default())
    };
    assert!(matches!(
        run("[limits]\nfuel = 1000"),
        Err(RunError::Limit(LimitExceeded::Fuel { .. }))
    ));
    assert!(matches!(
        run("[limits]\ntimeout_ms = 10\nfuel = 9000000000000"),
        Err(RunError::Limit(LimitExceeded::Timeout { .. }))
    ));
}

/// `component-delete-clock`, named like the `counter` fixture so that they share their data.
fn delete_clock() -> omnirt_runtime::App {
    let wasm = wasm("component-delete-clock");
    load(&bundle_of("counter", wasm, STORAGE_AND_CLOCK)).unwrap()
}

#[test]
fn a_granted_component_deletes_keys_and_reads_the_time() {
    let counter = load(&bundle("counter", "[capabilities]\nstorage = true\n")).unwrap();
    let (logs, data) = (Logs::default(), Storage::new());
    counter.run(logs.options(storage(), &data)).unwrap();

    // Past 2106, where the core modules' 32-bit time ends.
    let time = SystemTime::UNIX_EPOCH + Duration::from_millis(5_000_000_000_999);
    let allowed = BTreeSet::from([Capability::Storage, Capability::Clock]);
    delete_clock()
        .run(RunOptions {
            clock: Arc::new(move || time),
            ..logs.options(allowed, &data)
        })
        .unwrap();

    counter.run(logs.options(storage(), &data)).unwrap();
    assert_eq!(
        logs.lines(),
        ["count: 1", "deleted", "deleted", "5000000000", "count: 1"]
    );
}

#[test]
fn a_component_without_the_storage_grant_deletes_nothing() {
    let counter = load(&bundle("counter", "[capabilities]\nstorage = true\n")).unwrap();
    let (logs, data) = (Logs::default(), Storage::new());
    counter.run(logs.options(storage(), &data)).unwrap();

    let err = delete_clock()
        .run(logs.options(BTreeSet::from([Capability::Clock]), &data))
        .unwrap_err();

    assert!(
        matches!(&err, RunError::CapabilityDenied(d)
            if d.capability == Capability::Storage && d.function == "omnirt.storage_delete"),
        "{err:?}"
    );
    counter.run(logs.options(storage(), &data)).unwrap();
    assert_eq!(logs.lines(), ["count: 1", "count: 2"]);
}

#[test]
fn a_component_without_the_clock_grant_never_reads_the_time() {
    let logs = Logs::default();
    let err = delete_clock()
        .run(RunOptions {
            clock: Arc::new(|| panic!("the time was read without the clock capability")),
            ..logs.options(storage(), &Storage::new())
        })
        .unwrap_err();

    assert!(
        matches!(&err, RunError::CapabilityDenied(d)
            if d.capability == Capability::Clock && d.function == "omnirt.clock_now"),
        "{err:?}"
    );
    assert_eq!(logs.lines(), ["missing", "deleted"]);
}
