//! The small covers of the games of every device, as files named by their digests. Losing one
//! costs nothing but asking for it again.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use hearth_save::Digest;
use tracing::warn;

use crate::disk;

/// Bytes of a small cover at most.
pub(super) const SMALL: usize = 128 << 10;

/// Bytes of all of them at most.
const LIMIT: u64 = 256 << 20;

pub(super) struct Covers {
    directory: PathBuf,
    /// Numbers the files being written.
    writes: AtomicU64,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// The size of each cover in its place.
    held: HashMap<Digest, u64>,
    /// Those that came and were no small covers, not to be asked for again.
    refused: HashSet<Digest>,
}

impl Covers {
    /// Opens the directory of the covers, and deletes what a stop left half written.
    pub fn open(data: &Path) -> io::Result<Self> {
        let directory = data.join("covers");
        fs::create_dir_all(&directory)?;
        disk::sync_dir(data)?;
        let mut held = HashMap::new();
        for entry in fs::read_dir(&directory)? {
            let entry = entry?;
            match entry
                .file_name()
                .to_str()
                .and_then(|name| name.parse().ok())
            {
                Some(digest) => {
                    held.insert(digest, entry.metadata()?.len());
                }
                None => fs::remove_file(entry.path())?,
            }
        }
        Ok(Self {
            directory,
            writes: AtomicU64::new(0),
            state: Mutex::new(State {
                held,
                refused: HashSet::new(),
            }),
        })
    }

    pub fn has(&self, digest: &Digest) -> bool {
        self.state().held.contains_key(digest)
    }

    /// Whether the cover is worth asking for.
    pub fn lacks(&self, digest: &Digest) -> bool {
        let state = self.state();
        !state.held.contains_key(digest) && !state.refused.contains(digest) && state.has_room()
    }

    pub fn refuse(&self, digest: Digest) {
        self.state().refused.insert(digest);
    }

    /// Puts a cover on the disk; false when there are too many.
    pub fn keep(&self, digest: Digest, image: &[u8]) -> io::Result<bool> {
        if self.has(&digest) {
            return Ok(true);
        }
        if !self.state().has_room() {
            return Ok(false);
        }
        let number = self.writes.fetch_add(1, Ordering::Relaxed);
        let new = self.directory.join(format!("{number}.new"));
        let mut file = File::create(&new)?;
        file.write_all(image)?;
        file.sync_all()?;
        disk::put(&new, &self.path(&digest))?;
        self.state().held.insert(digest, image.len() as u64);
        Ok(true)
    }

    /// The bytes of a cover. One that is gone or damaged is forgotten.
    pub fn read(&self, digest: &Digest) -> io::Result<Option<Vec<u8>>> {
        if !self.has(digest) {
            return Ok(None);
        }
        let path = self.path(digest);
        match fs::read(&path) {
            Ok(image) if Digest::of(&image) == *digest => return Ok(Some(image)),
            Ok(_) => fs::remove_file(&path)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        warn!(%digest, "a small cover is gone or damaged");
        self.state().held.remove(digest);
        Ok(None)
    }

    /// Deletes the covers that are not in `named`.
    pub fn retain(&self, named: &HashSet<Digest>) {
        let left: Vec<Digest> = {
            let mut state = self.state();
            state.refused.retain(|digest| named.contains(digest));
            let left = state.held.extract_if(|digest, _| !named.contains(digest));
            left.map(|(digest, _)| digest).collect()
        };
        for digest in left {
            if let Err(error) = fs::remove_file(self.path(&digest)) {
                warn!(%digest, %error, "cannot delete a small cover");
            }
        }
    }

    fn path(&self, digest: &Digest) -> PathBuf {
        self.directory.join(digest.to_string())
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl State {
    fn has_room(&self) -> bool {
        self.held.values().sum::<u64>() < LIMIT
    }
}
