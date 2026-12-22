//! The save container: every memory medium of one game in one file,
//! replaced atomically, in two generations.
//!
//! A commit writes the next generation into the slot (`save.0` or
//! `save.1`) that holds the older one, through a temporary file, `fsync`
//! and `rename`, then syncs the directory. The newer generation is never
//! touched by a commit, so a crash or a power cut at any instant leaves at
//! least one whole generation. Each file carries a checksum; loading takes
//! the newest generation that checks out.
//!
//! A save that exists is never replaced unread. A damaged file is renamed
//! to `<slot>.damaged-<n>` and kept. A file that cannot be read, or that
//! another version of the host wrote, makes [`Store::open`] fail.
//!
//! Layout, little-endian: the magic `HEARTHSV`, a `u32` version (1), a `u64`
//! generation, a `u32` count of media; per medium a `u32` kind and a `u64`
//! length followed by the bytes; then the CRC-32 of everything before it.
//! Every version starts with the magic and its number and ends with that
//! CRC-32, which is how a container of another version is told from a
//! damaged one.

use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use rustix::fs::{CWD, RenameFlags, renameat_with};
use rustix::io::Errno;

use super::watcher::sync_dir;

const MAGIC: &[u8; 8] = b"HEARTHSV";
const VERSION: u32 = 1;
const SLOTS: [&str; 2] = ["save.0", "save.1"];

/// A memory medium of a game.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Medium {
    /// Battery RAM, EEPROM, flash or a memory card the core exposes as
    /// `RETRO_MEMORY_SAVE_RAM`.
    SaveRam,
    /// A cartridge's real-time clock, `RETRO_MEMORY_RTC`.
    Rtc,
}

impl Medium {
    pub const ALL: [Medium; 2] = [Medium::SaveRam, Medium::Rtc];

    fn kind(self) -> u32 {
        match self {
            Medium::SaveRam => 0,
            Medium::Rtc => 1,
        }
    }

    fn from_kind(kind: u32) -> Option<Medium> {
        Medium::ALL.into_iter().find(|m| m.kind() == kind)
    }
}

/// The content of every medium of a game at one instant.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    media: Vec<(Medium, Vec<u8>)>,
}

impl Snapshot {
    pub fn get(&self, medium: Medium) -> Option<&[u8]> {
        self.media
            .iter()
            .find(|(m, _)| *m == medium)
            .map(|(_, data)| data.as_slice())
    }

    /// Sets `medium` to `data`; returns whether that changed anything.
    /// Reuses the existing allocation: this runs every frame.
    pub fn update(&mut self, medium: Medium, data: Option<&[u8]>) -> bool {
        let index = self.media.iter().position(|(m, _)| *m == medium);
        match (index, data) {
            (None, None) => false,
            (Some(index), None) => {
                self.media.remove(index);
                true
            }
            (Some(index), Some(data)) => {
                let stored = &mut self.media[index].1;
                if stored.as_slice() == data {
                    return false;
                }
                stored.clear();
                stored.extend_from_slice(data);
                true
            }
            (None, Some(data)) => {
                self.media.push((medium, data.to_vec()));
                self.media.sort_by_key(|(m, _)| *m);
                true
            }
        }
    }

    fn encode(&self, generation: u64) -> anyhow::Result<Vec<u8>> {
        let size = self
            .media
            .iter()
            .map(|(_, data)| 12 + data.len())
            .sum::<usize>();
        let mut out = Vec::with_capacity(24 + size + 4);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&VERSION.to_le_bytes());
        out.extend_from_slice(&generation.to_le_bytes());
        out.extend_from_slice(&u32::try_from(self.media.len())?.to_le_bytes());
        for (medium, data) in &self.media {
            out.extend_from_slice(&medium.kind().to_le_bytes());
            out.extend_from_slice(&u64::try_from(data.len())?.to_le_bytes());
            out.extend_from_slice(data);
        }
        out.extend_from_slice(&crc32fast::hash(&out).to_le_bytes());
        Ok(out)
    }

    /// Reads a file; returns its generation and media.
    fn decode(bytes: &[u8]) -> Result<(u64, Snapshot), DecodeError> {
        let (body, checksum) = bytes.split_last_chunk().ok_or(DecodeError::TRUNCATED)?;
        if crc32fast::hash(body).to_le_bytes() != *checksum {
            return Err(DecodeError::Damaged("checksum mismatch"));
        }
        let mut reader = Reader(body);
        if reader.take(MAGIC.len())? != MAGIC {
            return Err(DecodeError::Damaged("not a save container"));
        }
        let version = reader.u32()?;
        if version != VERSION {
            return Err(DecodeError::UnknownVersion(version));
        }
        let generation = reader.u64()?;
        let mut snapshot = Snapshot::default();
        for _ in 0..reader.u32()? {
            let kind = reader.u32()?;
            let len = reader.u64()?;
            let data = reader.take(usize::try_from(len).map_err(|_| DecodeError::TRUNCATED)?)?;
            let medium = Medium::from_kind(kind).ok_or(DecodeError::UnknownMedium(kind))?;
            snapshot.update(medium, Some(data));
        }
        if !reader.0.is_empty() {
            return Err(DecodeError::Damaged("trailing bytes"));
        }
        Ok((generation, snapshot))
    }
}

/// Why a file gives no save.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
enum DecodeError {
    /// The bytes are not the ones a host wrote.
    #[error("{0}")]
    Damaged(&'static str),
    /// The file is whole, and another version of the host reads it.
    #[error("unknown version {0}")]
    UnknownVersion(u32),
    /// As [`DecodeError::UnknownVersion`].
    #[error("unknown medium {0}")]
    UnknownMedium(u32),
}

impl DecodeError {
    const TRUNCATED: DecodeError = DecodeError::Damaged("truncated");
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8], DecodeError> {
        let (head, tail) = self.0.split_at_checked(len).ok_or(DecodeError::TRUNCATED)?;
        self.0 = tail;
        Ok(head)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], DecodeError> {
        let (head, tail) = self.0.split_first_chunk().ok_or(DecodeError::TRUNCATED)?;
        self.0 = tail;
        Ok(*head)
    }

    fn u32(&mut self) -> Result<u32, DecodeError> {
        self.array().map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Result<u64, DecodeError> {
        self.array().map(u64::from_le_bytes)
    }
}

/// The container of one game, owned by the writer thread.
#[derive(Debug)]
pub struct Store {
    dir: PathBuf,
    /// The newest whole generation and its media.
    current: Option<(u64, Snapshot)>,
}

impl Store {
    /// Reads both slots and keeps the newest generation that checks out.
    /// Fails, with both slots as they are, when one holds a save that
    /// cannot be read now or by this version: a commit would replace it.
    pub fn open(dir: &Path) -> anyhow::Result<Store> {
        let mut current: Option<(u64, Snapshot)> = None;
        let mut damaged = Vec::new();
        for slot in SLOTS {
            let path = dir.join(slot);
            let bytes = match fs::read(&path) {
                Ok(bytes) => bytes,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                // It holds no save, and a commit fails on it instead of
                // replacing it.
                Err(error) if error.kind() == io::ErrorKind::IsADirectory => {
                    tracing::warn!(path = %path.display(), "a directory is in the save's place");
                    continue;
                }
                Err(error) => {
                    return Err(error).with_context(|| format!("cannot read {}", path.display()));
                }
            };
            match Snapshot::decode(&bytes) {
                Ok((generation, snapshot)) => {
                    if current
                        .as_ref()
                        .is_none_or(|(newest, _)| generation > *newest)
                    {
                        current = Some((generation, snapshot));
                    }
                }
                Err(DecodeError::Damaged(reason)) => damaged.push((slot, reason)),
                Err(error) => {
                    return Err(error).with_context(|| format!("cannot load {}", path.display()));
                }
            }
        }
        for (slot, reason) in damaged {
            let kept = set_aside(dir, slot)?;
            tracing::error!(slot, reason, kept = %kept.display(), "the save is damaged");
        }
        if let Some((generation, _)) = &current {
            tracing::info!(generation, "save loaded");
        }
        Ok(Store {
            dir: dir.to_path_buf(),
            current,
        })
    }

    pub fn current(&self) -> Option<&Snapshot> {
        self.current.as_ref().map(|(_, snapshot)| snapshot)
    }

    /// Writes `snapshot` as the next generation.
    pub fn commit(&mut self, snapshot: &Snapshot) -> anyhow::Result<()> {
        let generation = match &self.current {
            Some((generation, _)) => generation
                .checked_add(1)
                .context("save generations exhausted")?,
            None => 0,
        };
        let slot = SLOTS[usize::from(generation % 2 == 1)];
        let path = self.dir.join(slot);
        let temporary = self.dir.join(format!("{slot}.new"));
        let bytes = snapshot.encode(generation)?;
        let replaced = write_durably(&temporary, &bytes).and_then(|()| {
            fs::rename(&temporary, &path)
                .with_context(|| format!("cannot replace {}", path.display()))
        });
        if let Err(error) = replaced {
            // Partial data must not linger next to the save.
            let _ = fs::remove_file(&temporary);
            return Err(error);
        }
        sync_dir(&self.dir)?;
        self.current = Some((generation, snapshot.clone()));
        Ok(())
    }
}

/// Renames `slot`, durably, to the first name in `dir` that keeps every file
/// set aside before it.
fn set_aside(dir: &Path, slot: &str) -> anyhow::Result<PathBuf> {
    let path = dir.join(slot);
    let mut number = 0u32;
    loop {
        let kept = dir.join(format!("{slot}.damaged-{number}"));
        match renameat_with(CWD, &path, CWD, &kept, RenameFlags::NOREPLACE) {
            Ok(()) => {
                sync_dir(dir)?;
                return Ok(kept);
            }
            Err(Errno::EXIST) => number += 1,
            Err(error) => {
                return Err(io::Error::from(error))
                    .with_context(|| format!("cannot set {} aside", path.display()));
            }
        }
    }
}

fn write_durably(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let mut file =
        File::create(path).with_context(|| format!("cannot create {}", path.display()))?;
    file.write_all(bytes).context("cannot write the save")?;
    file.sync_all().context("cannot sync the save")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(save_ram: &[u8], rtc: Option<&[u8]>) -> Snapshot {
        let mut snapshot = Snapshot::default();
        snapshot.update(Medium::SaveRam, Some(save_ram));
        snapshot.update(Medium::Rtc, rtc);
        snapshot
    }

    #[test]
    fn a_container_round_trips() -> anyhow::Result<()> {
        let original = snapshot(&[1, 2, 3], Some(&[9; 16]));
        let (generation, decoded) = Snapshot::decode(&original.encode(7)?)?;
        assert_eq!((generation, decoded), (7, original));
        Ok(())
    }

    #[test]
    fn any_damage_is_detected() -> anyhow::Result<()> {
        let bytes = snapshot(&[1, 2, 3, 4], None).encode(1)?;
        for i in 0..bytes.len() {
            let mut damaged = bytes.clone();
            damaged[i] ^= 0x10;
            assert!(Snapshot::decode(&damaged).is_err(), "byte {i}");
        }
        for len in 0..bytes.len() {
            assert!(Snapshot::decode(&bytes[..len]).is_err(), "length {len}");
        }
        Ok(())
    }

    #[test]
    fn commits_alternate_slots_and_the_newest_wins() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut store = Store::open(dir.path())?;
        assert!(store.current().is_none());
        for value in 1..=3u8 {
            store.commit(&snapshot(&[value; 8], None))?;
        }
        assert!(dir.path().join("save.0").exists() && dir.path().join("save.1").exists());
        assert_eq!(
            Store::open(dir.path())?.current(),
            Some(&snapshot(&[3; 8], None))
        );
        Ok(())
    }

    #[test]
    fn a_damaged_newest_generation_falls_back_to_the_previous() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut store = Store::open(dir.path())?;
        store.commit(&snapshot(&[1; 8], None))?;
        store.commit(&snapshot(&[2; 8], None))?;
        // Generation 1 is in save.1; cut it short as a failing disk might.
        let newest = dir.path().join("save.1");
        let bytes = fs::read(&newest)?;
        fs::write(&newest, &bytes[..bytes.len() / 2])?;
        let reopened = Store::open(dir.path())?;
        assert_eq!(reopened.current(), Some(&snapshot(&[1; 8], None)));
        Ok(())
    }

    #[test]
    fn a_commit_after_a_fallback_never_overwrites_the_good_generation() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut store = Store::open(dir.path())?;
        store.commit(&snapshot(&[1; 8], None))?;
        store.commit(&snapshot(&[2; 8], None))?;
        fs::write(dir.path().join("save.1"), b"garbage")?;
        let mut reopened = Store::open(dir.path())?;
        reopened.commit(&snapshot(&[3; 8], None))?;
        // Generation 1 again, into save.1: save.0 (generation 0) survives.
        assert_eq!(
            Snapshot::decode(&fs::read(dir.path().join("save.0"))?)?.1,
            snapshot(&[1; 8], None)
        );
        assert_eq!(
            Store::open(dir.path())?.current(),
            Some(&snapshot(&[3; 8], None))
        );
        Ok(())
    }

    /// `container` as another version of the host would write it.
    fn patched(mut container: Vec<u8>, at: usize, value: u32) -> Vec<u8> {
        container.truncate(container.len() - 4);
        container[at..at + 4].copy_from_slice(&value.to_le_bytes());
        let checksum = crc32fast::hash(&container);
        container.extend_from_slice(&checksum.to_le_bytes());
        container
    }

    #[test]
    fn a_whole_container_of_another_version_is_not_taken_for_a_damaged_one() -> anyhow::Result<()> {
        let bytes = snapshot(&[1; 8], None).encode(0)?;
        assert_eq!(
            Snapshot::decode(&patched(bytes.clone(), 8, 2)),
            Err(DecodeError::UnknownVersion(2))
        );
        assert_eq!(
            Snapshot::decode(&patched(bytes, 24, 9)),
            Err(DecodeError::UnknownMedium(9))
        );
        Ok(())
    }

    #[test]
    fn a_save_of_another_version_stops_the_launch_and_stays() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        Store::open(dir.path())?.commit(&snapshot(&[1; 8], None))?;
        let newer = patched(snapshot(&[2; 8], None).encode(1)?, 8, 2);
        fs::write(dir.path().join("save.1"), &newer)?;
        assert!(Store::open(dir.path()).is_err());
        assert_eq!(fs::read(dir.path().join("save.1"))?, newer);
        Ok(())
    }

    #[test]
    fn a_save_that_cannot_be_read_stops_the_launch_and_leaves_both_slots() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join("save.0"), b"garbage")?;
        // Reading a link to itself fails with ELOOP, for root too.
        std::os::unix::fs::symlink("save.1", dir.path().join("save.1"))?;
        assert!(Store::open(dir.path()).is_err());
        assert_eq!(fs::read(dir.path().join("save.0"))?, b"garbage");
        assert!(dir.path().join("save.1").is_symlink());
        Ok(())
    }

    #[test]
    fn damaged_saves_are_kept_whatever_is_committed_after_them() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        for round in ["first", "second"] {
            for slot in SLOTS {
                fs::write(dir.path().join(slot), format!("{round} {slot}"))?;
            }
            let mut store = Store::open(dir.path())?;
            assert!(store.current().is_none());
            store.commit(&snapshot(&[1; 8], None))?;
            store.commit(&snapshot(&[2; 8], None))?;
        }
        for (number, round) in ["first", "second"].iter().enumerate() {
            for slot in SLOTS {
                let kept = dir.path().join(format!("{slot}.damaged-{number}"));
                assert_eq!(fs::read_to_string(kept)?, format!("{round} {slot}"));
            }
        }
        assert_eq!(
            Store::open(dir.path())?.current(),
            Some(&snapshot(&[2; 8], None))
        );
        Ok(())
    }
}
