//! The folder of one report on the drive. Each start of a machine gets one.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context as _, ensure};
use serde::Serialize;

/// The machine and its start, in short.
const REPORT: &str = "report.toml";
/// The whole journal of the start, in the Journal Export Format.
const JOURNAL: &str = "journal.export";
const CORE_DUMPS: &str = "crashes";

pub struct Folder {
    path: PathBuf,
    /// The last entry of the journal that was written.
    cursor: Option<String>,
}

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
        Ok(Self { path, cursor: None })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Replaces the short report if it says something else, in one step for a power cut.
    pub fn write_report(&self, report: &impl Serialize) -> anyhow::Result<()> {
        let report = toml::to_string(report)?;
        if fs::read_to_string(self.path.join(REPORT)).is_ok_and(|written| written == report) {
            return Ok(());
        }
        replace(&self.path.join(REPORT), |path| fs::write(path, report))
    }

    /// Adds what the journal received since the last time.
    pub fn append_journal(&mut self) -> anyhow::Result<()> {
        let mut command = Command::new("journalctl");
        command.args(["--quiet", "--boot", "--output=export"]);
        if let Some(cursor) = &self.cursor {
            command.arg(format!("--after-cursor={cursor}"));
        }
        let output = command
            .stdin(Stdio::null())
            .stderr(Stdio::inherit())
            .output()
            .context("cannot start journalctl")?;
        ensure!(
            output.status.success(),
            "journalctl ended with {}",
            output.status
        );
        self.append_entries(&output.stdout)
    }

    /// Adds `entries` to the journal whole, or not at all: they then come again.
    fn append_entries(&mut self, entries: &[u8]) -> anyhow::Result<()> {
        let Some(cursor) = last_cursor(entries) else {
            return Ok(());
        };
        let path = self.path.join(JOURNAL);
        let append = || {
            let mut journal = OpenOptions::new().create(true).append(true).open(&path)?;
            let length = journal.metadata()?.len();
            journal
                .write_all(entries)
                .and_then(|()| journal.sync_all())
                .inspect_err(|_| {
                    let _ = journal.set_len(length);
                })
        };
        append().with_context(|| format!("cannot write {}", path.display()))?;
        self.cursor = Some(cursor);
        Ok(())
    }

    /// Copies the core dumps of `from` that this account may read, the session's, and that
    /// are not there yet. One that would leave less than `reserve` bytes on the drive for the
    /// rest of the report is left out.
    pub fn copy_core_dumps(&self, from: &Path, reserve: u64) -> anyhow::Result<()> {
        let to = self.path.join(CORE_DUMPS);
        let mut failures = Vec::new();
        for entry in fs::read_dir(from).into_iter().flatten().flatten() {
            // systemd-coredump gives a dump its name once it is whole.
            let name = fat_name(&entry.file_name().to_string_lossy());
            let readable = File::open(entry.path()).is_ok();
            if name.starts_with('.') || !readable || to.join(&name).exists() {
                continue;
            }
            if let Err(error) = copy(&entry.path(), &to, &name, reserve) {
                failures.push(format!("{error:#}"));
            }
        }
        ensure!(failures.is_empty(), failures.join("; "));
        Ok(())
    }
}

/// The cursor of the last of `entries`, each of which starts with its own.
fn last_cursor(entries: &[u8]) -> Option<String> {
    let cursor = entries
        .rsplit(|byte| *byte == b'\n')
        .find_map(|line| line.strip_prefix(b"__CURSOR="))?;
    String::from_utf8(cursor.to_vec()).ok()
}

/// `name` without the characters that FAT refuses, such as the `\` with which
/// systemd-coredump escapes the name of a program.
fn fat_name(name: &str) -> String {
    name.replace(['\\', '/', ':', '*', '?', '"', '<', '>', '|'], "_")
}

fn copy(dump: &Path, to: &Path, name: &str, reserve: u64) -> anyhow::Result<()> {
    fs::create_dir_all(to).with_context(|| format!("cannot create {}", to.display()))?;
    let drive = rustix::fs::statvfs(to).context("cannot ask for the room left")?;
    ensure!(
        fs::metadata(dump)?.len() + reserve <= drive.f_bavail * drive.f_frsize,
        "no room for {name}"
    );
    replace(&to.join(name), |new| fs::copy(dump, new).map(drop))
}

/// Has `write` write the file `path` under another name, which it loses once it is whole.
fn replace(path: &Path, write: impl FnOnce(&Path) -> io::Result<()>) -> anyhow::Result<()> {
    let mut new = path.as_os_str().to_owned();
    new.push(".new");
    let new = Path::new(&new);
    write(new)
        .and_then(|()| File::open(new)?.sync_all())
        .and_then(|()| fs::rename(new, path))
        .and_then(|()| path.parent().map_or(Ok(()), sync))
        .inspect_err(|_| {
            let _ = fs::remove_file(new);
        })
        .with_context(|| format!("cannot write {}", path.display()))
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
    fn the_journal_goes_on_after_its_last_entry() -> anyhow::Result<()> {
        let drive = tempfile::tempdir()?;
        let mut folder = Folder::create(drive.path(), "machine")?;
        folder.append_entries(b"__CURSOR=a\nMESSAGE=1\n\n__CURSOR=b\nMESSAGE=2\n\n")?;
        assert_eq!(folder.cursor.as_deref(), Some("b"));
        folder.append_entries(b"")?;
        folder.append_entries(b"__CURSOR=c\nMESSAGE=3\n\n")?;
        assert_eq!(folder.cursor.as_deref(), Some("c"));
        let journal = fs::read_to_string(folder.path().join(JOURNAL))?;
        assert_eq!(journal.matches("MESSAGE=").count(), 3);
        Ok(())
    }

    #[test]
    fn whole_core_dumps_are_copied_once() -> anyhow::Result<()> {
        let drive = tempfile::tempdir()?;
        let dumps = tempfile::tempdir()?;
        let folder = Folder::create(drive.path(), "machine")?;
        folder.copy_core_dumps(&dumps.path().join("missing"), 0)?;
        let dump = dumps.path().join("core.Game\\x2eexe.zst");
        fs::write(&dump, "first")?;
        fs::write(dumps.path().join(".#core.shell.zst"), "unfinished")?;
        folder.copy_core_dumps(dumps.path(), 0)?;
        fs::write(&dump, "second")?;
        folder.copy_core_dumps(dumps.path(), 0)?;
        let copies = folder.path().join(CORE_DUMPS);
        assert_eq!(fs::read_dir(&copies)?.count(), 1);
        let copy = fs::read_to_string(copies.join("core.Game_x2eexe.zst"))?;
        assert_eq!(copy, "first");
        Ok(())
    }

    #[test]
    fn a_core_dump_leaves_room_for_the_rest() -> anyhow::Result<()> {
        let drive = tempfile::tempdir()?;
        let dumps = tempfile::tempdir()?;
        let folder = Folder::create(drive.path(), "machine")?;
        fs::write(dumps.path().join("core.shell.zst"), "dump")?;
        let error = folder.copy_core_dumps(dumps.path(), u64::MAX / 2).err();
        assert!(error.is_some_and(|error| error.to_string() == "no room for core.shell.zst"));
        assert_eq!(fs::read_dir(folder.path().join(CORE_DUMPS))?.count(), 0);
        Ok(())
    }

    #[test]
    fn a_failed_write_leaves_nothing() -> io::Result<()> {
        let drive = tempfile::tempdir()?;
        let written = replace(&drive.path().join("file"), |new| {
            fs::write(new, "half")?;
            Err(io::ErrorKind::StorageFull.into())
        });
        assert!(written.is_err());
        assert_eq!(fs::read_dir(drive.path())?.count(), 0);
        Ok(())
    }
}
