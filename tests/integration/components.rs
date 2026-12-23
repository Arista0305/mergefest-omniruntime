use super::support::{bundle, bundle_of, load};
use omnirt_runtime::{LimitExceeded, LoadError, RunError, RunOptions, Runtime};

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
