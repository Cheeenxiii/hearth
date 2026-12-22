//! The record of the first boot: the last step completed, kept among the
//! player's data. A console without one starts at the first step; an
//! installer that asked for the language writes a record that says so
//! (`docs/design/lifecycle.md`, "First boot").

use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::files;

/// A step of the first boot, in their order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Step {
    Language,
    Controller,
    DateAndTime,
    InterfaceSize,
    Games,
}

impl Step {
    pub const ALL: [Self; 5] = [
        Self::Language,
        Self::Controller,
        Self::DateAndTime,
        Self::InterfaceSize,
        Self::Games,
    ];

    /// The step after it; none after the last.
    pub fn next(self) -> Option<Self> {
        let index = Self::ALL.iter().position(|&step| step == self)?;
        Self::ALL.get(index + 1).copied()
    }
}

#[derive(Serialize, Deserialize)]
struct Record {
    completed: Step,
}

/// The first step not completed, as `file` records it; none once all are. A
/// record that cannot be read counts as none: the steps show again, and
/// change nothing by themselves.
pub fn first_step(file: &Path) -> Option<Step> {
    let completed = match fs::read_to_string(file) {
        Ok(text) => toml::from_str::<Record>(&text)
            .inspect_err(|error| {
                warn!(file = %file.display(), %error, "the first-boot record is damaged");
            })
            .ok(),
        Err(error) => {
            if error.kind() != io::ErrorKind::NotFound {
                warn!(file = %file.display(), %error, "cannot read the first-boot record");
            }
            None
        }
    };
    match completed {
        Some(record) => record.completed.next(),
        None => Some(Step::Language),
    }
}

/// Records that the steps up to `completed` are done.
pub fn record(file: &Path, completed: Step) -> io::Result<()> {
    let text = toml::to_string(&Record { completed }).map_err(io::Error::other)?;
    files::replace(file, &text)
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn first_boot_resumes_at_the_first_step_not_completed() -> TestResult {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("first-boot.toml");
        assert_eq!(first_step(&file), Some(Step::Language));
        for (completed, first) in [
            (Step::Language, Some(Step::Controller)),
            (Step::InterfaceSize, Some(Step::Games)),
            (Step::Games, None),
        ] {
            record(&file, completed)?;
            assert_eq!(first_step(&file), first);
        }
        Ok(())
    }

    /// The installer writes this record.
    #[test]
    fn the_record_reads_as_written_here() -> TestResult {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("first-boot.toml");
        fs::write(&file, "completed = \"language\"\n")?;
        assert_eq!(first_step(&file), Some(Step::Controller));
        fs::write(&file, "completed = 3")?;
        assert_eq!(first_step(&file), Some(Step::Language));
        Ok(())
    }
}
