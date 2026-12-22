//! The clock: an app reads the time only when it asks for it and the host grants it.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use omnirt_host::Storage;
use omnirt_manifest::Capability;
use omnirt_runtime::{LoadError, RunError, RunOptions};

use crate::support::{Logs, bundle, load, storage};

const ASKS_FOR_CLOCK: &str = "[capabilities]\nclock = true\n";

fn clock() -> BTreeSet<Capability> {
    BTreeSet::from([Capability::Clock])
}

/// What the `clock` fixture logs when the host's clock says `time`.
fn logged_at(time: SystemTime) -> Vec<String> {
    let logs = Logs::default();
    let app = load(&bundle("clock", ASKS_FOR_CLOCK)).unwrap();
    app.run(RunOptions {
        clock: Arc::new(move || time),
        ..logs.options(clock(), &Storage::new())
    })
    .unwrap();
    logs.lines()
}

#[test]
fn a_granted_clock_gives_whole_seconds() {
    let time = SystemTime::UNIX_EPOCH + Duration::from_millis(1_798_000_000_999);
    assert_eq!(logged_at(time), ["1798000000"]);
}

#[test]
fn the_clock_works_after_2038_and_stops_at_its_limits() {
    let after_2038 = SystemTime::UNIX_EPOCH + Duration::from_secs(3_000_000_000);
    assert_eq!(logged_at(after_2038), ["3000000000"]);

    let too_late = SystemTime::UNIX_EPOCH + Duration::from_secs(5_000_000_000);
    assert_eq!(logged_at(too_late), ["4294967295"]);

    let before_1970 = SystemTime::UNIX_EPOCH - Duration::from_secs(1);
    assert_eq!(logged_at(before_1970), ["0"]);
}

#[test]
fn without_the_grant_the_app_stops_before_the_time_is_read() {
    let app = load(&bundle("clock", ASKS_FOR_CLOCK)).unwrap();

    // Another capability doesn't give the clock either.
    for allowed in [BTreeSet::new(), storage()] {
        let logs = Logs::default();
        let err = app
            .run(RunOptions {
                clock: Arc::new(|| panic!("the time was read without the clock capability")),
                ..logs.options(allowed, &Storage::new())
            })
            .unwrap_err();

        assert!(
            matches!(&err, RunError::CapabilityDenied(d)
                if d.capability == Capability::Clock && d.function == "omnirt.clock_now"),
            "{err:?}"
        );
        assert!(logs.lines().is_empty());
    }
}

#[test]
fn an_app_that_doesnt_ask_for_the_clock_isnt_loaded() {
    let err = load(&bundle("clock", "")).err().unwrap();
    assert!(
        matches!(&err, LoadError::MissingCapability { capability, .. }
            if *capability == Capability::Clock),
        "{err}"
    );
}
