//! The execution context and data points: an app reads `person.full_name` only when it
//! asks for it, the host grants it, and there is a person to read it from.

use std::collections::BTreeSet;

use omnirt_host::{ExecutionContext, HostError, Person, Storage};
use omnirt_manifest::Capability;
use omnirt_runtime::RunError;

use crate::support::{Logs, bundle, load, storage};

const ASKS_FOR_NAME: &str = "[capabilities]\ndata_points = [\"person.full_name\"]\n";

fn rahul() -> ExecutionContext {
    ExecutionContext::for_person(Person {
        full_name: "Rahul Sharma".to_owned(),
        enrolment_number: Some("24117029".to_owned()),
        roles: vec!["Student".to_owned()],
    })
}

fn full_name() -> BTreeSet<Capability> {
    BTreeSet::from([Capability::PersonFullName])
}

#[test]
fn a_granted_data_point_is_read_from_the_person() {
    let app = load(&bundle("person-name", ASKS_FOR_NAME)).unwrap();
    let logs = Logs::default();

    let report = app
        .run(logs.options_with(full_name(), &Storage::new(), rahul()))
        .unwrap();

    assert_eq!(logs.lines(), ["Rahul Sharma"]);
    assert!(report.granted.allows(Capability::PersonFullName));
}

#[test]
fn a_data_point_needs_both_the_manifest_and_the_host_to_allow_it() {
    let asks = load(&bundle("person-name", ASKS_FOR_NAME)).unwrap();
    let does_not_ask = load(&bundle("person-name", "")).unwrap();
    let logs = Logs::default();

    // Asked for but not granted, then granted but never asked for. Either way the call is
    // refused before anything about the person is read.
    for (app, allowed) in [(&asks, BTreeSet::new()), (&does_not_ask, full_name())] {
        match app.run(logs.options_with(allowed, &Storage::new(), rahul())) {
            Err(RunError::CapabilityDenied(denied)) => {
                assert_eq!(denied.capability, Capability::PersonFullName);
                assert_eq!(denied.function, "omnirt.data_point_get");
            }
            other => panic!("expected the data point to be refused, got {other:?}"),
        }
    }
    assert!(logs.lines().is_empty());
}

#[test]
fn an_unsupported_data_point_stops_the_app() {
    // Even with person.full_name asked for and granted, another data point isn't given.
    let app = load(&bundle("person-email", ASKS_FOR_NAME)).unwrap();
    let logs = Logs::default();

    let err = app
        .run(logs.options_with(full_name(), &Storage::new(), rahul()))
        .unwrap_err();

    assert!(
        matches!(&err, RunError::Host(HostError::UnknownDataPoint(name)) if name == "person.email"),
        "{err:?}"
    );
    assert!(logs.lines().is_empty());
}

#[test]
fn without_a_person_a_granted_data_point_has_no_value() {
    let app = load(&bundle("person-name", ASKS_FOR_NAME)).unwrap();
    let logs = Logs::default();

    app.run(logs.options_with(full_name(), &Storage::new(), ExecutionContext::default()))
        .unwrap();

    assert_eq!(logs.lines(), ["no name"]);
}

#[test]
fn storage_and_data_points_are_granted_separately() {
    // Storage granted doesn't give the name...
    let name_app = load(&bundle("person-name", "[capabilities]\nstorage = true\n")).unwrap();
    let err = name_app
        .run(Logs::default().options_with(storage(), &Storage::new(), rahul()))
        .unwrap_err();
    assert!(
        matches!(&err, RunError::CapabilityDenied(d) if d.capability == Capability::PersonFullName),
        "{err:?}"
    );

    // ...and the name granted doesn't give storage.
    let counter = load(&bundle("counter", ASKS_FOR_NAME)).unwrap();
    let err = counter
        .run(Logs::default().options_with(full_name(), &Storage::new(), rahul()))
        .unwrap_err();
    assert!(
        matches!(&err, RunError::CapabilityDenied(d) if d.capability == Capability::Storage),
        "{err:?}"
    );
}
