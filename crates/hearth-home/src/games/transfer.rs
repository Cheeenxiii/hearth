//! A game on its way into the store.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Write as _};
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::Ordering;

use hearth_save::{Digest, Entry};
use rustix::fs::OFlags;
use sha2::{Digest as _, Sha256};
use tracing::{debug, warn};

use super::record::{Cover, GameRecord, Offer};
use super::{Claim, Error, Purpose, Result, Stored, lock, now, tree};

/// Bytes received at once.
const PIECE: usize = 1 << 16;

/// A file that a transfer still needs.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Missing {
    pub path: String,
    /// How much of it is there: it goes on from here.
    pub offset: u64,
    pub size: u64,
}

/// What became of a file that was received.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Received {
    Whole,
    /// The sender stopped at this offset.
    Until(u64),
    /// Its bytes were not those announced. It is to be sent again from its start.
    WrongDigest,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Commit {
    /// The game is in the store, and on the disk.
    Stored,
    /// These files are not there, or were found damaged.
    Missing(Vec<Missing>),
}

/// The start of a file that is on the disk. With no byte, there is no file.
#[derive(Debug)]
struct Cut {
    length: u64,
    /// None when a part of it came before this transfer.
    hasher: Option<Sha256>,
}

impl Cut {
    fn nothing() -> Self {
        Self {
            length: 0,
            hasher: Some(Sha256::new()),
        }
    }
}

/// How far a file has come.
#[derive(Debug)]
enum Part {
    Cut(Cut),
    /// A sender is at it, since this offset.
    Receiving(u64),
    /// All its bytes are there, their digest not looked at.
    Whole,
    Checked,
}

type Parts = HashMap<String, Part>;

/// The reception of one version of a game. Several threads may each receive a file of it.
/// Once dropped, what came stays on the disk, for the same offer to go on from, until
/// another game needs its room.
#[derive(Debug)]
pub struct Transfer {
    claim: Claim,
    root: PathBuf,
    /// Opened before anything is written, so that `syncfs` tells of every write that failed.
    directory: File,
    record: GameRecord,
    block: u64,
    /// None once the game has left for the store.
    parts: Mutex<Option<Parts>>,
}

impl Transfer {
    /// Makes ready the directory at `root` to receive `offer`, from what an earlier transfer
    /// left there and from the files of `versions`, others of the same game.
    pub(super) fn prepare(
        claim: Claim,
        root: PathBuf,
        offer: &Offer,
        purpose: Purpose,
        versions: &[Stored],
        block: u64,
    ) -> io::Result<Self> {
        let mut record = GameRecord::new(offer, purpose == Purpose::Passing);
        let earlier = GameRecord::read(&root).ok().and_then(|earlier| {
            if earlier.contents != record.contents
                || !tree::has_directories(&root, &record.contents)
            {
                return None;
            }
            match survey(&root, &record) {
                Ok(parts) => Some((earlier, parts)),
                Err(error) => {
                    warn!(root = %root.display(), %error, "cannot go on with a transfer");
                    None
                }
            }
        });
        let parts = if let Some((earlier, parts)) = earlier {
            record.is_passing &= earlier.is_passing;
            record.cover = earlier.cover;
            parts
        } else {
            tree::remove(&root)?;
            fs::create_dir(&root)?;
            for path in tree::directories(&record.contents) {
                // It is there when the disk ignores the case that tells it from another.
                fs::create_dir_all(root.join(path))?;
            }
            link(&root, &record, versions);
            survey(&root, &record)?
        };
        let directory = File::open(&root)?;
        if record.cover.is_none()
            && let Some(cover) = &offer.cover
        {
            record.cover = Cover::write(&root, cover)?;
        }
        record.write(&root)?;
        let transfer = Self {
            claim,
            root,
            directory,
            record,
            block,
            parts: Mutex::new(None),
        };
        transfer.claim.owed.store(
            tree::files(&transfer.record.contents)
                .map(|(path, _, size)| match parts.get(path) {
                    Some(Part::Cut(cut)) => transfer.room_for(size, cut.length),
                    _ => 0,
                })
                .fold(0, u64::saturating_add),
            Ordering::Relaxed,
        );
        *lock(&transfer.parts) = Some(parts);
        Ok(transfer)
    }

    /// The files still to be sent, in the order of their paths.
    pub fn missing(&self) -> Vec<Missing> {
        match &*lock(&self.parts) {
            Some(parts) => self.missing_of(parts),
            None => Vec::new(),
        }
    }

    /// Receives the file at `path` from `reader`, whose first byte is that at `offset` of the
    /// file. Reads no more than what the file lacks. What came before an error is kept.
    pub fn receive(&self, path: &str, offset: u64, reader: &mut impl Read) -> Result<Received> {
        let Some(&Entry::File { digest, size, .. }) = self.record.contents.get(path) else {
            return Err(Error::NoSuchFile);
        };
        let Some(mut cut) = self.take(path, offset)? else {
            return Ok(Received::Whole);
        };
        let appended = self.append(path, size, &mut cut, reader);
        let owed = &self.claim.owed;
        let (part, received) = if appended.is_err() || cut.length < size {
            let length = cut.length;
            (Part::Cut(cut), Received::Until(length))
        } else {
            let hasher = cut.hasher;
            let found = hasher.map(|hasher| Digest::from_bytes(hasher.finalize().into()));
            if found.is_none_or(|found| found == digest) {
                owed.fetch_sub(self.room_for(size, size), Ordering::Relaxed);
                let part = found.map_or(Part::Whole, |_| Part::Checked);
                (part, Received::Whole)
            } else {
                warn!(root = %self.root.display(), path, "a file came with a wrong digest");
                owed.fetch_add(size, Ordering::Relaxed);
                (self.drop_file(path), Received::WrongDigest)
            }
        };
        if let Some(parts) = lock(&self.parts).as_mut() {
            parts.insert(path.to_owned(), part);
        }
        appended.map(|()| received)
    }

    /// Checks that every file is there with its digest, reading those that did not come whole
    /// to this transfer, then puts the game in the store. Once this says that it is stored,
    /// the sender may delete its own copy.
    pub fn commit(&self) -> Result<Commit> {
        let mut held = lock(&self.parts);
        let parts = held.as_mut().ok_or(Error::Ended)?;
        for (path, digest, size) in tree::files(&self.record.contents) {
            if let Some(part @ Part::Whole) = parts.get_mut(path) {
                if tree::has_digest(&self.root, path, digest, size) {
                    *part = Part::Checked;
                } else {
                    *part = self.drop_file(path);
                    let owed = self.room_for(size, 0);
                    self.claim.owed.fetch_add(owed, Ordering::Relaxed);
                }
            }
        }
        let missing = self.missing_of(parts);
        if !missing.is_empty() {
            return Ok(Commit::Missing(missing));
        }
        rustix::fs::syncfs(&self.directory).map_err(io::Error::from)?;
        let record = GameRecord {
            added: now(),
            dates: tree::dates(&self.root, &self.record.contents)?,
            ..self.record.clone()
        };
        record.write(&self.root)?;
        self.claim.games.put_in_place(&self.root, record)?;
        *held = None;
        Ok(Commit::Stored)
    }

    /// Gives the transfer up, and deletes what came.
    pub fn forget(self) -> Result<()> {
        let mut parts = lock(&self.parts);
        if parts.take().is_some() {
            tree::remove(&self.root)?;
        }
        Ok(())
    }

    /// Takes the start of the file at `path` for a sender that goes on from `offset`. None
    /// when the file is whole.
    fn take(&self, path: &str, offset: u64) -> Result<Option<Cut>> {
        let mut parts = lock(&self.parts);
        let part = parts.as_mut().ok_or(Error::Ended)?.get_mut(path);
        let part = part.ok_or(Error::NoSuchFile)?;
        match part {
            Part::Whole | Part::Checked => Ok(None),
            Part::Receiving(_) => Err(Error::Busy),
            Part::Cut(cut) if cut.length != offset => Err(Error::Offset(cut.length)),
            Part::Cut(cut) => {
                let cut = Cut {
                    length: cut.length,
                    hasher: cut.hasher.take(),
                };
                *part = Part::Receiving(offset);
                Ok(Some(cut))
            }
        }
    }

    /// Adds to a file what `reader` gives, up to `size`. The disk has the bytes of `cut` then,
    /// and no other.
    fn append(&self, path: &str, size: u64, cut: &mut Cut, reader: &mut impl Read) -> Result<()> {
        // Two names that are one on this disk do not overwrite each other: the second fails.
        let flags = match cut.length {
            0 => OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL,
            _ => OFlags::WRONLY | OFlags::APPEND,
        };
        let mut file = tree::open(&self.root, path, flags)?;
        let copied = self.copy(&mut file, size, cut, reader);
        // A write that failed may have left a part of its bytes.
        let kept = match cut.length {
            0 if size > 0 => tree::remove_file(&self.root.join(path)),
            length if copied.is_err() => file.set_len(length),
            _ => Ok(()),
        };
        if let Err(error) = kept {
            warn!(root = %self.root.display(), path, %error, "cannot keep the start of a file");
            self.remove(path);
            self.claim.owed.fetch_add(cut.length, Ordering::Relaxed);
            *cut = Cut::nothing();
        }
        copied
    }

    fn copy(
        &self,
        file: &mut File,
        size: u64,
        cut: &mut Cut,
        reader: &mut impl Read,
    ) -> Result<()> {
        let mut piece = vec![0; PIECE];
        while cut.length < size {
            let wanted = usize::try_from(size - cut.length).map_or(PIECE, |left| left.min(PIECE));
            let read = match reader.read(&mut piece[..wanted]) {
                Ok(0) => break,
                Ok(read) => read,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(Error::Sender(error)),
            };
            file.write_all(&piece[..read])?;
            if let Some(hasher) = &mut cut.hasher {
                hasher.update(&piece[..read]);
            }
            cut.length += read as u64;
            self.claim.owed.fetch_sub(read as u64, Ordering::Relaxed);
        }
        Ok(())
    }

    fn drop_file(&self, path: &str) -> Part {
        self.remove(path);
        Part::Cut(Cut::nothing())
    }

    /// Deletes a file. If it cannot be, the next to send it gets an error: a file is never
    /// written over.
    fn remove(&self, path: &str) {
        if let Err(error) = tree::remove_file(&self.root.join(path)) {
            warn!(root = %self.root.display(), path, %error, "cannot delete a file");
        }
    }

    /// Bytes that the disk still has to give to a file of which `length` came.
    fn room_for(&self, size: u64, length: u64) -> u64 {
        room_for(size, length, self.block)
    }

    fn missing_of(&self, parts: &Parts) -> Vec<Missing> {
        tree::files(&self.record.contents)
            .filter_map(|(path, _, size)| {
                let offset = match parts.get(path)? {
                    Part::Cut(cut) => cut.length,
                    Part::Receiving(offset) => *offset,
                    Part::Whole | Part::Checked => return None,
                };
                Some(Missing {
                    path: path.to_owned(),
                    offset,
                    size,
                })
            })
            .collect()
    }
}

fn room_for(size: u64, length: u64, block: u64) -> u64 {
    size.checked_next_multiple_of(block)
        .unwrap_or(u64::MAX)
        .saturating_sub(length)
}

/// What is in the directory of a transfer of each file of the game. What cannot be the start
/// of one is deleted, and the empty files are made.
fn survey(root: &Path, record: &GameRecord) -> io::Result<Parts> {
    tree::files(&record.contents)
        .map(|(path, _, size)| {
            let at = root.join(path);
            let found = match fs::symlink_metadata(&at) {
                Ok(found) => Some(found),
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                Err(error) => return Err(error),
            };
            let part = match found {
                Some(found) if found.is_file() && found.len() == size => Part::Whole,
                // One with another name is a file of the store, never written.
                Some(found)
                    if found.is_file()
                        && (1..size).contains(&found.len())
                        && found.nlink() == 1 =>
                {
                    Part::Cut(Cut {
                        length: found.len(),
                        hasher: None,
                    })
                }
                _ => {
                    tree::remove_file(&at)?;
                    if size == 0 {
                        File::create_new(&at)?;
                        Part::Whole
                    } else {
                        Part::Cut(Cut::nothing())
                    }
                }
            };
            Ok((path.to_owned(), part))
        })
        .collect()
}

/// Links into a new transfer the files that other versions of the game have already. Their
/// digests are checked with the rest before the game is stored.
fn link(root: &Path, record: &GameRecord, versions: &[Stored]) {
    let there: HashMap<(Digest, u64), PathBuf> = versions
        .iter()
        .flat_map(|version| {
            tree::files(&version.record.contents)
                .map(|(path, digest, size)| ((digest, size), version.root.join(path)))
        })
        .collect();
    for (path, digest, size) in tree::files(&record.contents) {
        if size > 0
            && let Some(from) = there.get(&(digest, size))
            && let Err(error) = fs::hard_link(from, root.join(path))
        {
            debug!(path, %error, "a file of another version cannot be linked: it is received");
        }
    }
}
