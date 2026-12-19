//! The made-up person `omnirt run` runs an app as, for testing: `--person person.toml` or
//! `--as student`.
//!
//! This is for development only. Anyone can write any name in a file, so nothing here
//! proves who someone is. When Omniport runs apps, it will supply the person itself, after
//! its own login.

use std::path::Path;

use anyhow::{Context, Result, bail};
use clap::ValueEnum;
use omnirt_host::Person;
use serde::Deserialize;

/// `person.toml` exactly as written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPerson {
    full_name: String,
    enrolment_number: Option<String>,
    #[serde(default)]
    roles: Vec<String>,
}

/// Reads and checks a person file such as:
///
/// ```toml
/// full_name = "Rahul Sharma"
/// enrolment_number = "24117029"
/// roles = ["Student"]
/// ```
pub fn from_path(path: &Path) -> Result<Person> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("couldn't read the person file {}", path.display()))?;
    from_str(&text).with_context(|| format!("{} is not a valid person file", path.display()))
}

/// Reads and checks the text of a person file.
pub fn from_str(text: &str) -> Result<Person> {
    let raw: RawPerson = toml::from_str(text)?;
    if raw.full_name.trim().is_empty() {
        bail!("`full_name` is empty");
    }
    if raw
        .enrolment_number
        .as_deref()
        .is_some_and(|n| n.trim().is_empty())
    {
        bail!("`enrolment_number` is empty: leave it out instead");
    }
    if raw.roles.iter().any(|r| r.trim().is_empty()) {
        bail!("`roles` has an empty role name");
    }
    Ok(Person {
        full_name: raw.full_name,
        enrolment_number: raw.enrolment_number,
        roles: raw.roles,
    })
}

/// Ready-made people for `--as`, so trying an app doesn't need a file.
#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum TestPerson {
    /// A student: "Test Student", enrolment number 00000000.
    Student,
    /// A faculty member: "Test Faculty Member".
    Faculty,
}

impl TestPerson {
    /// The person.
    pub fn person(self) -> Person {
        match self {
            TestPerson::Student => Person {
                full_name: "Test Student".to_owned(),
                enrolment_number: Some("00000000".to_owned()),
                roles: vec!["Student".to_owned()],
            },
            TestPerson::Faculty => Person {
                full_name: "Test Faculty Member".to_owned(),
                enrolment_number: None,
                roles: vec!["FacultyMember".to_owned()],
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_person() {
        let person = from_str(
            "full_name = \"Rahul Sharma\"\nenrolment_number = \"24117029\"\nroles = [\"Student\"]\n",
        )
        .unwrap();
        assert_eq!(person.full_name, "Rahul Sharma");
        assert_eq!(person.enrolment_number.as_deref(), Some("24117029"));
        assert_eq!(person.roles, ["Student"]);

        // Only the name is required.
        let minimal = from_str("full_name = \"Asha\"\n").unwrap();
        assert_eq!(minimal.enrolment_number, None);
        assert!(minimal.roles.is_empty());
    }

    #[test]
    fn refuses_missing_or_malformed_information() {
        let cases = [
            ("", "full_name"),
            ("enrolment_number = \"24117029\"\n", "full_name"),
            ("full_name = \"  \"\n", "full_name"),
            ("full_name = 42\n", "string"),
            ("full_name = \"Asha\"\nfullname = \"Asha\"\n", "fullname"),
            (
                "full_name = \"Asha\"\nenrolment_number = \"\"\n",
                "enrolment_number",
            ),
            ("full_name = \"Asha\"\nroles = \"Student\"\n", "sequence"),
            ("full_name = \"Asha\"\nroles = [\"\"]\n", "roles"),
            ("full_name = \"Asha", "string"),
        ];
        for (text, expected) in cases {
            let err = format!("{:#}", from_str(text).unwrap_err());
            assert!(err.contains(expected), "{text:?}: {err}");
        }
    }
}
