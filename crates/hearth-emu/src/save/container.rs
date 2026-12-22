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
//! Layout, little-endian: the magic `HEARTHSV`, a `u32` version (1), a `u64`
//! generation, a `u32` count of media; per medium a `u32` kind and a `u64`
//! length followed by the bytes; then the CRC-32 of everything before it.

use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, bail, ensure};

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

    /// Whether the medium changes without the game: a clock moves with the
    /// time.
    pub fn changes_by_itself(self) -> bool {
        self == Medium::Rtc
    }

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
    fn decode(bytes: &[u8]) -> anyhow::Result<(u64, Snapshot)> {
        let (body, checksum) = bytes
            .split_at_checked(bytes.len().saturating_sub(4))
            .context("truncated")?;
        ensure!(checksum.len() == 4, "truncated");
        ensure!(
            crc32fast::hash(body).to_le_bytes() == checksum,
            "checksum mismatch"
        );
        let mut reader = Reader(body);
        ensure!(reader.take(8)? == MAGIC, "not a save container");
        let version = reader.u32()?;
        ensure!(version == VERSION, "unknown version {version}");
        let generation = reader.u64()?;
        let mut snapshot = Snapshot::default();
        for _ in 0..reader.u32()? {
            let kind = reader.u32()?;
            let len = usize::try_from(reader.u64()?)?;
            let data = reader.take(len)?;
            match Medium::from_kind(kind) {
                Some(medium) => {
                    snapshot.update(medium, Some(data));
                }
                None => bail!("unknown medium {kind}"),
            }
        }
        ensure!(reader.0.is_empty(), "trailing bytes");
        Ok((generation, snapshot))
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> anyhow::Result<&'a [u8]> {
        let (head, tail) = self.0.split_at_checked(len).context("truncated")?;
        self.0 = tail;
        Ok(head)
    }

    fn u32(&mut self) -> anyhow::Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into()?))
    }

    fn u64(&mut self) -> anyhow::Result<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into()?))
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
    pub fn open(dir: &Path) -> anyhow::Result<Store> {
        let mut current: Option<(u64, Snapshot)> = None;
        for slot in SLOTS {
            let path = dir.join(slot);
            let bytes = match fs::read(&path) {
                Ok(bytes) => bytes,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                // The other slot may hold a good generation.
                Err(error) => {
                    tracing::warn!(path = %path.display(), %error, "ignoring an unreadable save");
                    continue;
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
                // The other slot holds the previous generation.
                Err(error) => {
                    tracing::warn!(path = %path.display(), "ignoring a damaged save: {error:#}")
                }
            }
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
        File::open(&self.dir)
            .and_then(|dir| dir.sync_all())
            .context("cannot sync the save directory")?;
        self.current = Some((generation, snapshot.clone()));
        Ok(())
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
}
