//! A file that is being received, by one console or by several at once.

use std::fs::{self, File};
use std::io::{self, Seek as _, SeekFrom};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use hearth_save::Digest;
use tracing::warn;

use super::{Error, Result, lock, remove_if_exists};

/// A file on its way from `incoming/` to `files/`. All the offers that wait for it share
/// this. Those that receive it write to the partial file through handles of their own; only
/// the holder of `stage` deletes it or gives it its name.
pub(super) struct Incoming {
    digest: Digest,
    pub size: u64,
    from: PathBuf,
    pub to: PathBuf,
    /// Whether the stage is past [`Stage::Partial`], read without it so that an offer never
    /// waits for a disk.
    is_whole: AtomicBool,
    is_placed: AtomicBool,
    stage: Mutex<Stage>,
}

enum Stage {
    Partial,
    /// Its digest checked, and synced.
    Whole,
    /// Under its name in `files/`, which is not synced yet.
    Placed,
}

impl Incoming {
    /// The file that `from` holds the beginning of, if it is there.
    pub fn new(digest: Digest, size: u64, from: PathBuf, to: PathBuf) -> Self {
        Self {
            digest,
            size,
            from,
            to,
            is_whole: AtomicBool::new(false),
            is_placed: AtomicBool::new(false),
            stage: Mutex::new(Stage::Partial),
        }
    }

    /// Bytes here, from the first one on. A file longer than was said starts again.
    pub fn received(&self) -> u64 {
        if self.is_whole.load(Ordering::Acquire) {
            return self.size;
        }
        match fs::symlink_metadata(&self.from) {
            Ok(there) if there.len() <= self.size => there.len(),
            _ => 0,
        }
    }

    pub fn is_placed(&self) -> bool {
        self.is_placed.load(Ordering::Acquire)
    }

    /// Bytes still to come.
    pub fn awaited(&self) -> u64 {
        self.size.saturating_sub(self.received())
    }

    /// When the partial file was last written; `None` without one.
    pub fn written(&self) -> Option<SystemTime> {
        fs::symlink_metadata(&self.from).ok()?.modified().ok()
    }

    /// The partial file, to write its bytes from `offset` on. Two consoles can send the same
    /// file at once: what each writes where the other did is the same, or the digest tells.
    pub fn sink(&self, offset: u64) -> Result<File> {
        let stage = lock(&self.stage);
        if !matches!(*stage, Stage::Partial) {
            let unneeded = self.from.with_extension("unneeded");
            let mut file = File::create(&unneeded)?;
            fs::remove_file(&unneeded)?;
            file.seek(SeekFrom::Start(offset))?;
            return Ok(file);
        }
        let mut file = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&self.from)?;
        let mut received = file.metadata()?.len();
        if received > self.size {
            file.set_len(0)?;
            received = 0;
        }
        if offset > received {
            return Err(Error::Gap {
                digest: self.digest,
                received,
            });
        }
        file.seek(SeekFrom::Start(offset))?;
        Ok(file)
    }

    /// Whether all of it is here, checked and synced.
    pub fn finish(&self) -> Result<bool> {
        let mut stage = lock(&self.stage);
        if !matches!(*stage, Stage::Partial) {
            return Ok(true);
        }
        match self.check() {
            Ok(false) => Ok(false),
            Ok(true) => {
                *stage = Stage::Whole;
                self.is_whole.store(true, Ordering::Release);
                Ok(true)
            }
            // After a sync that failed, another one can succeed without the bytes: only
            // receiving them again is safe.
            Err(error) => {
                warn!(digest = %self.digest, %error, "a file received is not good: it starts again");
                remove_if_exists(&self.from)?;
                Err(error)
            }
        }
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

    /// Deletes what came of the file, unless it is whole.
    pub fn abandon(&self) -> io::Result<()> {
        match *lock(&self.stage) {
            Stage::Partial => remove_if_exists(&self.from),
            Stage::Whole | Stage::Placed => Ok(()),
        }
    }

    /// Reads the partial file for its digest, and syncs it; false when it is not whole.
    fn check(&self) -> Result<bool> {
        let file = File::options()
            .read(true)
            .write(true)
            .create(self.size == 0)
            .truncate(false)
            .open(&self.from);
        let file = match file {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
            opened => opened?,
        };
        let received = file.metadata()?.len();
        if received > self.size {
            return Err(Error::TooLong(self.digest));
        }
        if received < self.size {
            return Ok(false);
        }
        // No more than the size, should another console still be adding to it.
        let (digest, _) = Digest::of_reader(io::Read::take(&file, self.size))?;
        if digest != self.digest {
            return Err(Error::NotItsDigest(self.digest));
        }
        file.sync_all()?;
        Ok(true)
    }
}
