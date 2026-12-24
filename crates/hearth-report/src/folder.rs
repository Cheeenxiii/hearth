//! The folder of one report on the drive. Each start of a machine gets one.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context as _, ensure};
use serde::Serialize;

/// The machine and its start, in short.
const REPORT: &str = "report.toml";
/// The whole journal of the start, in the Journal Export Format.
const JOURNAL: &str = "journal.export";
/// Up to where the journal was written.
const CURSOR: &str = "journal.cursor";
const CORE_DUMPS: &str = "crashes";

pub struct Folder(PathBuf);

impl Folder {
    /// Makes the folder of a new report in `drive`: a number, which follows the last one
    /// whatever the clock says, then `label`.
    pub fn create(drive: &Path, label: &str) -> anyhow::Result<Self> {
        let context = || format!("cannot use {}", drive.display());
        let mut last = 0;
        for entry in fs::read_dir(drive).with_context(context)? {
            let name = entry.with_context(context)?.file_name();
            let number = name.to_str().and_then(|name| name.split('-').next());
            last = last.max(number.and_then(|number| number.parse().ok()).unwrap_or(0));
        }
        let path = drive.join(format!("{:03}-{label}", last + 1));
        fs::create_dir(&path).with_context(|| format!("cannot create {}", path.display()))?;
        sync(drive).with_context(context)?;
        Ok(Self(path))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// Replaces the short report if it says something else, in one step for a power cut.
    pub fn write_report(&self, report: &impl Serialize) -> anyhow::Result<()> {
        let report = toml::to_string(report)?;
        if fs::read_to_string(self.0.join(REPORT)).is_ok_and(|written| written == report) {
            return Ok(());
        }
        self.replace(REPORT, |path| fs::write(path, report))
    }

    /// Adds what the journal received since the last time.
    pub fn append_journal(&self) -> anyhow::Result<()> {
        let path = self.0.join(JOURNAL);
        let journal = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .with_context(|| format!("cannot open {}", path.display()))?;
        let status = Command::new("journalctl")
            .args(["--quiet", "--boot", "--output=export"])
            .arg(format!("--cursor-file={}", self.0.join(CURSOR).display()))
            .stdin(Stdio::null())
            .stdout(journal.try_clone()?)
            .status()
            .context("cannot start journalctl")?;
        ensure!(status.success(), "journalctl ended with {status}");
        journal
            .sync_all()
            .with_context(|| format!("cannot write {}", path.display()))
    }

    /// Copies the core dumps of `from` that this account may read, the session's, and that
    /// are not there yet.
    pub fn copy_core_dumps(&self, from: &Path) -> anyhow::Result<()> {
        let Ok(entries) = fs::read_dir(from) else {
            return Ok(());
        };
        let to = self.0.join(CORE_DUMPS);
        for entry in entries.flatten() {
            // systemd-coredump gives a dump its name once it is whole.
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let readable = File::open(entry.path()).is_ok();
            if name.starts_with('.') || !readable || to.join(name.as_ref()).exists() {
                continue;
            }
            fs::create_dir_all(&to).with_context(|| format!("cannot create {}", to.display()))?;
            Folder(to.clone()).replace(&name, |path| fs::copy(entry.path(), path).map(drop))?;
        }
        Ok(())
    }

    /// Has `write` write the file `name` under another name, which it loses once it is whole.
    fn replace(
        &self,
        name: &str,
        write: impl FnOnce(&Path) -> io::Result<()>,
    ) -> anyhow::Result<()> {
        let path = self.0.join(name);
        let new = self.0.join(format!("{name}.new"));
        write(&new)
            .and_then(|()| File::open(&new)?.sync_all())
            .and_then(|()| fs::rename(&new, &path))
            .and_then(|()| sync(&self.0))
            .with_context(|| format!("cannot write {}", path.display()))
    }
}

/// Has the names of the files of `directory` reach the drive.
fn sync(directory: &Path) -> io::Result<()> {
    File::open(directory)?.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_follows_the_last_one() -> anyhow::Result<()> {
        let drive = tempfile::tempdir()?;
        fs::create_dir(drive.path().join("System Volume Information"))?;
        let first = Folder::create(drive.path(), "jupiter")?;
        assert_eq!(first.path(), drive.path().join("001-jupiter"));
        fs::rename(first.path(), drive.path().join("011-jupiter"))?;
        let next = Folder::create(drive.path(), "unknown")?;
        assert_eq!(next.path(), drive.path().join("012-unknown"));
        Ok(())
    }

    #[test]
    fn a_report_is_replaced_whole() -> anyhow::Result<()> {
        let drive = tempfile::tempdir()?;
        let folder = Folder::create(drive.path(), "machine")?;
        for value in [1, 2] {
            folder.write_report(&toml::toml! { value = value })?;
        }
        let names: Vec<_> = fs::read_dir(folder.path())?
            .map(|entry| entry.map(|entry| entry.file_name()))
            .collect::<Result<_, _>>()?;
        assert_eq!(names, [REPORT]);
        Ok(())
    }

    #[test]
    fn whole_core_dumps_are_copied_once() -> anyhow::Result<()> {
        let drive = tempfile::tempdir()?;
        let dumps = tempfile::tempdir()?;
        let folder = Folder::create(drive.path(), "machine")?;
        folder.copy_core_dumps(&dumps.path().join("missing"))?;
        fs::write(dumps.path().join("core.shell.zst"), "first")?;
        fs::write(dumps.path().join(".#core.shell.zst"), "unfinished")?;
        folder.copy_core_dumps(dumps.path())?;
        fs::write(dumps.path().join("core.shell.zst"), "second")?;
        folder.copy_core_dumps(dumps.path())?;
        let copies = folder.path().join(CORE_DUMPS);
        assert_eq!(fs::read_dir(&copies)?.count(), 1);
        assert_eq!(fs::read_to_string(copies.join("core.shell.zst"))?, "first");
        Ok(())
    }
}
