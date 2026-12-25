//! What the programs of an installation do, as `/proc` shows it: how far they
//! have read the installer, and whether they work at all.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::Context as _;

/// How long an installer may do nothing before it is taken to wait for an
/// answer.
const PATIENCE: Duration = Duration::from_secs(60);

/// Of an environment whose programs all wait, how often one is seen to work, at
/// most, and what they read and write in [`PATIENCE`].
const IDLE_LOOKS_PERCENT: u32 = 10;
const IDLE_BYTES: u64 = 1 << 20;

const PROC: &str = "/proc";

/// How far the files of the installer were read.
pub struct Reading {
    /// Of each file, its size and the farthest position in it.
    files: HashMap<PathBuf, (u64, u64)>,
}

impl Reading {
    /// Of `installer` and of the files beside it.
    pub fn of(installer: &Path) -> anyhow::Result<Reading> {
        let directory = installer
            .parent()
            .context("the installer has no directory")?;
        let mut files = HashMap::new();
        for entry in fs::read_dir(directory)
            .with_context(|| format!("cannot read {}", directory.display()))?
        {
            let entry = entry?;
            files.insert(entry.path(), (entry.metadata()?.len(), 0));
        }
        Ok(Reading { files })
    }

    /// Looks at the files that programs have open. Whether one was read further.
    pub fn advance(&mut self) -> bool {
        let mut advanced = false;
        for process in processes(Path::new(PROC)) {
            for descriptor in fs::read_dir(process.join("fd"))
                .into_iter()
                .flatten()
                .flatten()
            {
                let Ok(path) = fs::read_link(descriptor.path()) else {
                    continue;
                };
                let Some((size, farthest)) = self.files.get_mut(&path) else {
                    continue;
                };
                let information = process.join("fdinfo").join(descriptor.file_name());
                let position = field(&information, "pos:").unwrap_or(0).min(*size);
                if position > *farthest {
                    *farthest = position;
                    advanced = true;
                }
            }
        }
        advanced
    }

    pub fn thousandths(&self) -> u32 {
        let size: u64 = self.files.values().map(|(size, _)| size).sum();
        let read: u64 = self.files.values().map(|(_, farthest)| farthest).sum();
        u32::try_from(u128::from(read) * 1000 / u128::from(size.max(1))).unwrap_or(1000)
    }
}

/// Whether the programs work, or all wait for an answer.
pub struct Activity {
    proc: PathBuf,
    patience: Duration,
    since: Instant,
    advanced: bool,
    looks: u32,
    /// The looks at which a program wanted a processor or the storage. One
    /// that a game leaves neither still wants them.
    busy_looks: u32,
    /// What each program had read and written.
    bytes: HashMap<PathBuf, u64>,
}

impl Activity {
    pub fn new() -> Activity {
        Activity::of(Path::new(PROC), PATIENCE)
    }

    fn of(proc: &Path, patience: Duration) -> Activity {
        Activity {
            proc: proc.to_owned(),
            patience,
            since: Instant::now(),
            advanced: false,
            looks: 0,
            busy_looks: 0,
            bytes: storage_bytes(proc),
        }
    }

    /// Looks at the programs, and says whether they did nothing for as long as
    /// an installer may. `advanced` says that the installer has read further
    /// since the last look.
    pub fn has_stopped(&mut self, advanced: bool) -> bool {
        self.advanced |= advanced;
        self.looks += 1;
        self.busy_looks += u32::from(processes(&self.proc).any(|process| is_busy(&process)));
        if self.since.elapsed() < self.patience {
            return false;
        }
        let next = Activity::of(&self.proc, self.patience);
        let before = std::mem::replace(self, next);
        !before.advanced
            && before.busy_looks * 100 < before.looks * IDLE_LOOKS_PERCENT
            && used_since(&before.bytes, &self.bytes) < IDLE_BYTES
    }
}

/// What was used between two measures. A program that has ended counts for
/// nothing, and a new one for all it has used.
fn used_since(before: &HashMap<PathBuf, u64>, now: &HashMap<PathBuf, u64>) -> u64 {
    now.iter()
        .map(|(process, used)| used.saturating_sub(before.get(process).copied().unwrap_or(0)))
        .sum()
}

/// The directories in `proc` of the processes but this one.
fn processes(proc: &Path) -> impl Iterator<Item = PathBuf> {
    let own = std::process::id().to_string();
    fs::read_dir(proc)
        .into_iter()
        .flatten()
        .flatten()
        .filter(move |entry| {
            let name = entry.file_name();
            name.to_str()
                .is_some_and(|name| name != own && name.bytes().all(|b| b.is_ascii_digit()))
        })
        .map(|entry| entry.path())
}

/// Wine's program that notes a shortcut, which it starts for each one made.
const SHORTCUT_NOTER: &str = r"\winemenubuilder.exe";

/// Whether shortcuts are being noted.
pub fn notes_shortcuts() -> bool {
    is_running(Path::new(PROC), SHORTCUT_NOTER)
}

/// Whether the command line of a process starts with a Windows program whose
/// path ends with `program`. A process that has ended has none.
fn is_running(proc: &Path, program: &str) -> bool {
    processes(proc).any(|process| {
        fs::read(process.join("cmdline")).is_ok_and(|line| {
            let path = line.split(|&byte| byte == 0).next().unwrap_or_default();
            path.ends_with(program.as_bytes())
        })
    })
}

/// Whether a thread of a process runs, waits for a processor or waits for the
/// storage.
fn is_busy(process: &Path) -> bool {
    fs::read_dir(process.join("task"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|thread| fs::read_to_string(thread.path().join("stat")).ok())
        .any(|stat| {
            // The name before may hold anything.
            stat.rsplit_once(") ")
                .is_some_and(|(_, state)| state.starts_with(['R', 'D']))
        })
}

/// What each process had read from the storage and written to it.
fn storage_bytes(proc: &Path) -> HashMap<PathBuf, u64> {
    processes(proc)
        .filter_map(|process| {
            let file = process.join("io");
            let read = field(&file, "read_bytes:").ok()?;
            let written = field(&file, "write_bytes:").ok()?;
            Some((process, read + written))
        })
        .collect()
}

/// The number after `name` in a file of one field per line.
fn field(file: &Path, name: &str) -> io::Result<u64> {
    fs::read_to_string(file)?
        .lines()
        .find_map(|line| line.strip_prefix(name)?.trim().parse().ok())
        .ok_or_else(|| io::ErrorKind::InvalidData.into())
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io::{Seek as _, SeekFrom};
    use std::process::Command;

    use super::*;

    #[test]
    fn the_farthest_position_of_another_program_in_the_files_is_the_progress() -> anyhow::Result<()>
    {
        let directory = tempfile::tempdir()?;
        let installer = directory.path().canonicalize()?.join("setup.exe");
        fs::write(&installer, [0; 300])?;
        fs::write(installer.with_file_name("setup-1.bin"), [0; 700])?;
        let mut reading = Reading::of(&installer)?;
        assert!(!reading.advance());

        let mut file = File::open(&installer)?;
        file.seek(SeekFrom::Start(200))?;
        let mut reader = Command::new("sleep").arg("60").stdin(file).spawn()?;
        assert!(reading.advance());
        assert_eq!(reading.thousandths(), 200);
        assert!(!reading.advance());
        reader.kill()?;
        reader.wait()?;
        Ok(())
    }

    #[test]
    fn a_program_runs_until_it_has_no_command_line() -> anyhow::Result<()> {
        let proc = tempfile::tempdir()?;
        let line = proc.path().join("7/cmdline");
        fs::create_dir(proc.path().join("7"))?;
        fs::write(&line, b"C:\\windows\\winemenubuilder.exe\0-w\0a.lnk\0")?;
        assert!(is_running(proc.path(), SHORTCUT_NOTER));
        fs::write(&line, b"")?;
        assert!(!is_running(proc.path(), SHORTCUT_NOTER));
        fs::write(&line, b"C:\\setup.exe\0C:\\winemenubuilder.exe\0")?;
        assert!(!is_running(proc.path(), SHORTCUT_NOTER));
        Ok(())
    }

    /// Whether a program in `state`, which has written `written` bytes, is
    /// taken to do nothing.
    fn has_stopped(state: char, written: u64, advanced: bool) -> anyhow::Result<bool> {
        let proc = tempfile::tempdir()?;
        let process = proc.path().join("1");
        let thread = process.join("task/2");
        fs::create_dir_all(&thread)?;
        fs::write(thread.join("stat"), format!("2 (a) R) {state} 1 1"))?;
        let io = |written| format!("read_bytes: 0\nwrite_bytes: {written}\n");
        fs::write(process.join("io"), io(0))?;
        let mut activity = Activity::of(proc.path(), Duration::from_millis(20));
        assert!(!activity.has_stopped(advanced));
        fs::write(process.join("io"), io(written))?;
        std::thread::sleep(Duration::from_millis(20));
        Ok(activity.has_stopped(false))
    }

    #[test]
    fn only_programs_that_all_wait_have_stopped() -> anyhow::Result<()> {
        assert!(has_stopped('S', 0, false)?);
        assert!(!has_stopped('R', 0, false)?);
        assert!(!has_stopped('D', 0, false)?);
        assert!(!has_stopped('S', IDLE_BYTES, false)?);
        assert!(!has_stopped('S', 0, true)?);
        Ok(())
    }
}
