//! The report of the tests in a file, which `hearth-report` copies to the drive
//! within seconds.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::state::Report;

/// The path of the file, in the state directory that the unit gives: it
/// outlives the session, which starts again after a failure.
pub fn path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("STATE_DIRECTORY")?).join("self-test.toml"))
}

/// Writes the report in one step for who reads it.
pub fn write(path: &Path, report: &Report) -> io::Result<()> {
    let new = path.with_extension("new");
    fs::write(&new, toml::to_string(report).map_err(io::Error::other)?)?;
    fs::rename(&new, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Verdict;

    #[test]
    fn each_outcome_is_a_table_of_its_own() -> io::Result<()> {
        let state = tempfile::tempdir()?;
        let path = state.path().join("self-test.toml");
        let mut report = Report::default();
        report.outcomes.truncate(2);
        report.outcomes[1].verdict = Verdict::Failed;
        report.outcomes[1].controller = Some("Pad".into());
        report.outcomes[1].answered = vec!["right"];
        write(&path, &report)?;
        assert_eq!(
            fs::read_to_string(&path)?,
            "finished = false\n\n\
             [[outcomes]]\ntest = \"picture\"\nverdict = \"blocked\"\n\n\
             [[outcomes]]\ntest = \"sound\"\npart = \"left\"\nverdict = \"failed\"\n\
             controller = \"Pad\"\nanswered = [\"right\"]\n"
        );
        Ok(())
    }
}
