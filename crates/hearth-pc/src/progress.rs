//! What the programs of an installation do, as `/proc` shows it: how far they
//! have read the installer, and whether they work at all.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::Context as _;
use rustix::param::clock_ticks_per_second;

/// How long an installer may do nothing before it is taken to wait for an
/// answer.
const PATIENCE: Duration = Duration::from_secs(60);

/// What an environment whose programs all wait uses of a processor, at most,
/// and what it reads and writes in [`PATIENCE`].
const IDLE_PROCESSOR_PERCENT: u64 = 5;
const IDLE_BYTES: u64 = 1 << 20;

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
        for process in processes() {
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

/// Whether the programs work.
pub struct Activity {
    since: Instant,
    advanced: bool,
    used: Usage,
}

/// What the running programs have used since each started.
struct Usage {
    ticks: HashMap<PathBuf, u64>,
    bytes: HashMap<PathBuf, u64>,
}

impl Usage {
    fn read() -> Usage {
        let of = |measure: fn(&Path) -> Option<u64>| {
            processes()
                .filter_map(|process| measure(&process).map(|used| (process, used)))
                .collect()
        };
        Usage {
            ticks: of(processor_ticks),
            bytes: of(storage_bytes),
        }
    }
}

/// What was used between two measures. A program that has ended counts for
/// nothing, and a new one for all it has used.
fn used_since(before: &HashMap<PathBuf, u64>, now: &HashMap<PathBuf, u64>) -> u64 {
    now.iter()
        .map(|(process, used)| used.saturating_sub(before.get(process).copied().unwrap_or(0)))
        .sum()
}

impl Activity {
    pub fn new() -> Activity {
        Activity {
            since: Instant::now(),
            advanced: false,
            used: Usage::read(),
        }
    }

    /// Whether the programs did nothing for [`PATIENCE`]. `advanced` says that
    /// the installer has read further since the last call.
    pub fn has_stopped(&mut self, advanced: bool) -> bool {
        self.advanced |= advanced;
        let elapsed = self.since.elapsed();
        if elapsed < PATIENCE {
            return false;
        }
        let before = std::mem::replace(self, Activity::new());
        let ticks = used_since(&before.used.ticks, &self.used.ticks);
        let idle_ticks =
            elapsed.as_secs() * clock_ticks_per_second() * IDLE_PROCESSOR_PERCENT / 100;
        !before.advanced
            && ticks < idle_ticks
            && used_since(&before.used.bytes, &self.used.bytes) < IDLE_BYTES
    }
}

/// The directories in `/proc` of the processes but this one.
fn processes() -> impl Iterator<Item = PathBuf> {
    let own = std::process::id().to_string();
    fs::read_dir("/proc")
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

/// The processor time of a process, in user and kernel mode.
fn processor_ticks(process: &Path) -> Option<u64> {
    const USER_AND_KERNEL: std::ops::Range<usize> = 11..13;
    let stat = fs::read_to_string(process.join("stat")).ok()?;
    // The name before may hold anything.
    let (_, fields) = stat.rsplit_once(')')?;
    let fields: Vec<_> = fields.split_whitespace().collect();
    fields
        .get(USER_AND_KERNEL)?
        .iter()
        .map(|ticks| ticks.parse::<u64>().ok())
        .sum()
}

/// What a process had read from the storage and written to it.
fn storage_bytes(process: &Path) -> Option<u64> {
    let file = process.join("io");
    let read = field(&file, "read_bytes:").ok()?;
    let written = field(&file, "write_bytes:").ok()?;
    Some(read + written)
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
    use std::process::{Command, Stdio};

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
    fn a_program_that_computes_is_seen() -> anyhow::Result<()> {
        let mut program = Command::new("yes").stdout(Stdio::null()).spawn()?;
        let process = PathBuf::from(format!("/proc/{}", program.id()));
        let before = HashMap::from([(process.clone(), 0)]);
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut used = 0;
        while used < 10 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
            used = used_since(&before, &Usage::read().ticks);
        }
        program.kill()?;
        program.wait()?;
        assert!(used >= 10);
        Ok(())
    }
}
