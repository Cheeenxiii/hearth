//! A file that is being received, by one console or by several at once.

use std::fs::{self, File};
use std::io::{self, Seek as _};
use std::os::unix::fs::FileExt as _;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use hearth_save::Digest;
use tracing::warn;

use super::{Error, Result, lock, remove_if_exists};

/// A file on its way from `incoming/` to `files/`. All the offers that wait for it share
/// this, and only the holder of `stage` touches the file.
pub(super) struct Incoming {
    digest: Digest,
    pub size: u64,
    from: PathBuf,
    pub to: PathBuf,
    /// Bytes here, from the first one on. Changed under `stage`, and read without it so that
    /// an offer never waits for a disk.
    received: AtomicU64,
    is_placed: AtomicBool,
    stage: Mutex<Stage>,
}

enum Stage {
    /// Opened by the first write.
    Partial(Option<File>),
    /// Its digest checked, and synced.
    Whole,
    /// Under its name in `files/`, which is not synced yet.
    Placed,
}

impl Incoming {
    /// The file that `from` holds the beginning of, if it is there.
    pub fn new(digest: Digest, size: u64, from: PathBuf, to: PathBuf) -> io::Result<Self> {
        let there = match fs::symlink_metadata(&from) {
            Ok(metadata) => metadata.len(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => 0,
            Err(error) => return Err(error),
        };
        Ok(Self {
            digest,
            size,
            from,
            to,
            received: AtomicU64::new(if there > size { 0 } else { there }),
            is_placed: AtomicBool::new(false),
            stage: Mutex::new(Stage::Partial(None)),
        })
    }

    pub fn received(&self) -> u64 {
        self.received.load(Ordering::Acquire)
    }

    pub fn is_placed(&self) -> bool {
        self.is_placed.load(Ordering::Acquire)
    }

    /// Bytes still to come.
    pub fn awaited(&self) -> u64 {
        self.size.saturating_sub(self.received())
    }

    /// Adds `bytes`, which start at `offset` in the file, and gives the count of those here.
    /// What is here already is skipped, so two consoles can send the same file at once.
    pub fn write(&self, offset: u64, bytes: &[u8]) -> Result<u64> {
        let mut stage = lock(&self.stage);
        let end = offset.checked_add(bytes.len() as u64);
        if end.is_none_or(|end| end > self.size) {
            return Err(Error::TooLong(self.digest));
        }
        let Stage::Partial(file) = &mut *stage else {
            return Ok(self.size);
        };
        let received = self.received();
        let Some(there) = received.checked_sub(offset) else {
            return Err(Error::Gap {
                digest: self.digest,
                received,
            });
        };
        let new = usize::try_from(there)
            .ok()
            .and_then(|there| bytes.get(there..))
            .unwrap_or_default();
        if !new.is_empty() {
            self.opened(file)?.write_all_at(new, received)?;
            self.received
                .store(received + new.len() as u64, Ordering::Release);
        }
        self.check(&mut stage)?;
        Ok(self.received())
    }

    /// Whether all of it is here, checked and synced.
    pub fn finish(&self) -> Result<bool> {
        self.check(&mut lock(&self.stage))
    }

    /// Gives the whole file its name in `files/`. Syncing the directory is left to the
    /// caller, which has many files to place.
    pub fn place(&self) -> io::Result<()> {
        let mut stage = lock(&self.stage);
        if matches!(*stage, Stage::Whole) {
            fs::rename(&self.from, &self.to)?;
            *stage = Stage::Placed;
            self.is_placed.store(true, Ordering::Release);
        }
        Ok(())
    }

    fn check(&self, stage: &mut Stage) -> Result<bool> {
        let Stage::Partial(file) = stage else {
            return Ok(true);
        };
        if self.received() != self.size {
            return Ok(false);
        }
        let checked = self.opened(file).map_err(Error::from).and_then(|file| {
            file.rewind()?;
            let (digest, _) = Digest::of_reader(&*file)?;
            if digest != self.digest {
                return Err(Error::NotItsDigest(self.digest));
            }
            Ok(file.sync_all()?)
        });
        match checked {
            Ok(()) => {
                *stage = Stage::Whole;
                Ok(true)
            }
            // After a sync that failed, another one can succeed without the bytes: only
            // receiving them again is safe.
            Err(error) => {
                warn!(digest = %self.digest, %error, "a file received is not good: it starts again");
                *stage = Stage::Partial(None);
                self.received.store(0, Ordering::Release);
                remove_if_exists(&self.from)?;
                Err(error)
            }
        }
    }

    /// The partial file, without what may follow the bytes counted.
    fn opened<'a>(&self, file: &'a mut Option<File>) -> io::Result<&'a mut File> {
        let opened = match file.take() {
            Some(opened) => opened,
            None => {
                let opened = File::options()
                    .read(true)
                    .write(true)
                    .create(true)
                    .truncate(false)
                    .open(&self.from)?;
                opened.set_len(self.received())?;
                opened
            }
        };
        Ok(file.insert(opened))
    }
}
