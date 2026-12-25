//! A game on its way into the store.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Seek as _, SeekFrom};
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::Ordering;
use std::time::SystemTime;

use hearth_save::Digest;
use rustix::fs::OFlags;
use tracing::{debug, warn};

use super::record::{GameRecord, Offer};
use super::{Claim, Error, Purpose, Result, Stored, lock, now, tree};

/// A file that a transfer still needs, once for all its places in the game.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Missing {
    pub digest: Digest,
    pub size: u64,
    /// How much of it is there: it goes on from here.
    pub offset: u64,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Commit {
    /// The game is in the store, and on the disk.
    Stored,
    /// These files are not there, or were found damaged.
    Missing(Vec<Missing>),
}

/// A file of the game.
#[derive(Debug)]
struct Awaited {
    size: u64,
    /// Where it comes.
    path: String,
    /// Where the game has it too.
    copies: Vec<String>,
}

type Files = BTreeMap<Digest, Awaited>;

#[derive(Debug)]
struct Progress {
    claim: Claim,
    /// The files that this transfer began: another one of the same name is not its own.
    begun: HashSet<Digest>,
    /// Those found right, and in all their places.
    checked: HashSet<Digest>,
}

/// The reception of one version of a game. Several threads may each receive a file of it.
/// Once dropped, what came stays on the disk, for the same offer to go on from, until
/// another game needs its room.
#[derive(Debug)]
pub struct Transfer {
    root: PathBuf,
    /// Of the file system to sync once every file came. Before Linux 5.8, that does not tell of
    /// a write that failed: each file is synced for itself too.
    directory: File,
    record: GameRecord,
    files: Files,
    /// None once the game has left for the store, which others may then change.
    progress: Mutex<Option<Progress>>,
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
    ) -> io::Result<Self> {
        let mut record = GameRecord::new(offer, purpose == Purpose::Passing);
        let files = files_of(&record);
        let earlier = GameRecord::read(&root).ok().filter(|earlier| {
            earlier.contents == record.contents && tree::has_directories(&root, &record.contents)
        });
        let earlier = earlier.and_then(|earlier| match survey(&root, &files) {
            Ok(()) => Some(earlier),
            Err(error) => {
                warn!(root = %root.display(), %error, "cannot go on with a transfer");
                None
            }
        });
        if let Some(earlier) = earlier {
            record.is_passing &= earlier.is_passing;
        } else {
            tree::remove(&root)?;
            fs::create_dir(&root)?;
            for path in tree::directories(&record.contents) {
                // It is there when the disk ignores the case that tells it from another.
                fs::create_dir_all(root.join(path))?;
            }
            link(&root, &files, versions);
            survey(&root, &files)?;
        }
        let directory = File::open(&root)?;
        record.write(&root)?;
        let awaited = files.values().filter(|file| file.size > 0);
        claim.shared.owed.expect_files(awaited.flat_map(|file| {
            let paths = std::iter::once(&file.path).chain(&file.copies);
            paths.map(|path| (root.join(path), file.size))
        }));
        Ok(Self {
            root,
            directory,
            record,
            files,
            progress: Mutex::new(Some(Progress {
                claim,
                begun: HashSet::new(),
                checked: HashSet::new(),
            })),
        })
    }

    /// The files still to be sent.
    pub fn missing(&self) -> Vec<Missing> {
        let checked = match &*lock(&self.progress) {
            Some(progress) => progress.checked.clone(),
            None => return Vec::new(),
        };
        self.files
            .iter()
            .filter(|(digest, _)| !checked.contains(*digest))
            .map(|(digest, file)| self.missing_file(*digest, file))
            .filter(|missing| missing.offset < missing.size)
            .collect()
    }

    /// A missing file, to write its bytes from `offset` on, no further than those that came.
    /// Its size is not enforced here: one that is too long does not pass
    /// [`Transfer::received`].
    pub fn sink(&self, digest: &Digest, offset: u64) -> Result<File> {
        let awaited = self.files.get(digest).ok_or(Error::NoSuchFile)?;
        let was_begun = {
            let mut progress = lock(&self.progress);
            let progress = progress.as_mut().ok_or(Error::Ended)?;
            if progress.checked.contains(digest) {
                return Err(Error::Offset(awaited.size));
            }
            !progress.begun.insert(*digest)
        };
        let path = &awaited.path;
        if offset == 0 {
            if was_begun {
                tree::remove_file(&self.root.join(path))?;
            }
            // Two names that are one on this disk do not overwrite each other: the second fails.
            let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL;
            return Ok(tree::open(&self.root, path, flags)?);
        }
        let mut file = tree::open(&self.root, path, OFlags::WRONLY)?;
        let there = file.metadata()?;
        // One with another name is a file of the store, never written.
        if there.nlink() != 1 || offset > there.len() {
            return Err(Error::Offset(there.len()));
        }
        file.seek(SeekFrom::Start(offset))?;
        Ok(file)
    }

    /// Reads a file that came whole, syncs it, and puts it in its other places. One with other bytes
    /// than announced is deleted, to be sent again from its start.
    pub fn received(&self, digest: &Digest) -> Result<()> {
        let awaited = self.files.get(digest).ok_or(Error::NoSuchFile)?;
        let is_checked = lock(&self.progress)
            .as_ref()
            .ok_or(Error::Ended)?
            .checked
            .contains(digest);
        if is_checked {
            return Ok(());
        }
        let missing = self.missing_file(*digest, awaited);
        if missing.offset < missing.size {
            return Err(Error::Offset(missing.offset));
        }
        if !tree::has_digest(&self.root, &awaited.path, *digest, awaited.size) {
            self.drop_file(digest, awaited)?;
            return Err(Error::WrongDigest);
        }
        let synced =
            tree::open(&self.root, &awaited.path, OFlags::RDONLY).and_then(|file| file.sync_all());
        if let Err(error) = synced {
            // Linux tells of a failed write once, then takes the file for written.
            self.drop_file(digest, awaited)?;
            return Err(error.into());
        }
        let path = self.root.join(&awaited.path);
        for copy in &awaited.copies {
            copy_to(&path, &self.root.join(copy))?;
        }
        if let Some(progress) = lock(&self.progress).as_mut() {
            progress.checked.insert(*digest);
            let paths = std::iter::once(&awaited.path).chain(&awaited.copies);
            let paths = paths.map(|path| self.root.join(path));
            progress.claim.shared.owed.forget(paths);
        }
        Ok(())
    }

    /// Deletes a file that came, to be sent again from its start.
    fn drop_file(&self, digest: &Digest, awaited: &Awaited) -> io::Result<()> {
        tree::remove_file(&self.root.join(&awaited.path))?;
        if let Some(progress) = lock(&self.progress).as_mut() {
            progress.begun.remove(digest);
        }
        Ok(())
    }

    /// Checks that every file is there with its digest, reading those that did not come whole
    /// to this transfer, then puts the game in the store. Once this says that it is stored,
    /// the sender may delete its own copy.
    pub fn commit(&self) -> Result<Commit> {
        let mut missing = Vec::new();
        for (digest, awaited) in &self.files {
            match self.received(digest) {
                Ok(()) => {}
                Err(Error::Offset(_) | Error::WrongDigest) => {
                    missing.push(self.missing_file(*digest, awaited));
                }
                Err(error) => return Err(error),
            }
        }
        if !missing.is_empty() {
            return Ok(Commit::Missing(missing));
        }
        let progress = lock(&self.progress).take().ok_or(Error::Ended)?;
        let claim = &progress.claim;
        if let Err(error) = self.store(claim) {
            *lock(&self.progress) = Some(progress);
            return Err(error);
        }
        let (games, key, shared) = (claim.games.clone(), claim.key, claim.shared.clone());
        // Whoever sends it from now on finds it in the store.
        drop(progress);
        if shared.is_kept.load(Ordering::Relaxed) {
            games.keep(&key)?;
        }
        Ok(Commit::Stored)
    }

    /// When a file still awaited was last written.
    pub fn written(&self) -> Option<SystemTime> {
        let checked = lock(&self.progress).as_ref()?.checked.clone();
        self.files
            .iter()
            .filter(|(digest, _)| !checked.contains(*digest))
            .filter_map(|(_, file)| fs::symlink_metadata(self.root.join(&file.path)).ok())
            .filter_map(|there| there.modified().ok())
            .max()
    }

    /// Gives the transfer up, and deletes what came.
    pub(super) fn forget(self) -> Result<()> {
        Ok(tree::remove(&self.root)?)
    }

    fn store(&self, claim: &Claim) -> Result<()> {
        rustix::fs::syncfs(&self.directory).map_err(io::Error::from)?;
        let record = GameRecord {
            added: now(),
            dates: tree::dates(&self.root, &self.record.contents)?,
            ..self.record.clone()
        };
        record.write(&self.root)?;
        claim.games.put_in_place(&self.root, record)
    }

    fn missing_file(&self, digest: Digest, awaited: &Awaited) -> Missing {
        let there = fs::symlink_metadata(self.root.join(&awaited.path));
        Missing {
            digest,
            size: awaited.size,
            offset: there.map_or(0, |there| there.len()),
        }
    }
}

/// Bytes of the disk that a transfer still needs, to be counted when another one asks for
/// room.
#[derive(Default, Debug)]
pub(super) struct Owed(Mutex<HashMap<PathBuf, u64>>);

impl Owed {
    /// The bytes that the files to come still take, on a disk that gives its room by `block`.
    pub fn bytes(&self, block: u64) -> u64 {
        lock(&self.0)
            .iter()
            .map(|(path, size)| {
                let there = fs::symlink_metadata(path).map_or(0, |there| there.len());
                if there >= *size {
                    return 0;
                }
                size.checked_next_multiple_of(block)
                    .unwrap_or(u64::MAX)
                    .saturating_sub(there)
            })
            .fold(0, u64::saturating_add)
    }

    fn expect_files(&self, files: impl Iterator<Item = (PathBuf, u64)>) {
        lock(&self.0).extend(files);
    }

    fn forget(&self, files: impl Iterator<Item = PathBuf>) {
        let mut owed = lock(&self.0);
        for file in files {
            owed.remove(&file);
        }
    }
}

/// The files of a game, each once.
fn files_of(record: &GameRecord) -> Files {
    let mut files = Files::new();
    for (path, digest, size) in tree::files(&record.contents) {
        files
            .entry(digest)
            .and_modify(|file| file.copies.push(path.to_owned()))
            .or_insert_with(|| Awaited {
                size,
                path: path.to_owned(),
                copies: Vec::new(),
            });
    }
    files
}

/// Deletes what cannot be the start of a file in the directory of a transfer, and makes the
/// empty files.
fn survey(root: &Path, files: &Files) -> io::Result<()> {
    for file in files.values() {
        let at = root.join(&file.path);
        let is_start = match fs::symlink_metadata(&at) {
            // One with another name is a file of the store, never written.
            Ok(found) => {
                found.is_file()
                    && (found.len() == file.size
                        || ((1..file.size).contains(&found.len()) && found.nlink() == 1))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => return Err(error),
        };
        if !is_start {
            tree::remove_file(&at)?;
            if file.size == 0 {
                File::create_new(&at)?;
            }
        }
    }
    Ok(())
}

/// Links into a new transfer the files that other versions of the game have already. Their
/// digests are checked with the rest before the game is stored.
fn link(root: &Path, files: &Files, versions: &[Stored]) {
    let there: HashMap<(Digest, u64), PathBuf> = versions
        .iter()
        .flat_map(|version| {
            tree::files(&version.record.contents)
                .map(|(path, digest, size)| ((digest, size), version.root.join(path)))
        })
        .collect();
    for (digest, file) in files {
        if file.size > 0
            && let Some(from) = there.get(&(*digest, file.size))
            && let Err(error) = fs::hard_link(from, root.join(&file.path))
        {
            debug!(path = file.path, %error, "a file of another version cannot be linked: it is received");
        }
    }
}

/// Gives the file at `from` the name `to` too, or copies it where the disk has no links.
fn copy_to(from: &Path, to: &Path) -> io::Result<()> {
    if let Ok(there) = fs::symlink_metadata(to) {
        let from = fs::symlink_metadata(from)?;
        if (there.dev(), there.ino()) == (from.dev(), from.ino()) {
            return Ok(());
        }
        tree::remove_file(to)?;
    }
    if fs::hard_link(from, to).is_err() {
        let mut copy = File::create_new(to)?;
        io::copy(&mut File::open(from)?, &mut copy)?;
        copy.sync_all()?;
    }
    Ok(())
}
