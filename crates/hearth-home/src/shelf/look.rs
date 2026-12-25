//! What a look does with each game that it finds.

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use hearth_library::{Candidate, DataFile, Interrupt, Reason};
use hearth_save::{Contents, Digest, Entry};
use tracing::warn;

use super::digests::{Digests, Known};
use super::files::{self, Stamp};
use super::{Game, SETTLED_AFTER, Sources};

/// Why a look does not offer a game.
#[derive(Debug)]
pub(super) enum Unread {
    Interrupted,
    /// The look read for long enough.
    Later,
    /// Its files changed a moment ago.
    Changed,
    /// It cannot be read, or no other device could keep it, which the log says.
    Unusable,
    Digests(rusqlite::Error),
}

impl From<rusqlite::Error> for Unread {
    fn from(error: rusqlite::Error) -> Self {
        Self::Digests(error)
    }
}

/// The files of a game that a look found.
pub(super) struct Seen {
    sources: Arc<Sources>,
    /// Since when they are the same; `None` once the game may be offered.
    since: Option<Instant>,
}

pub(super) struct Looking<'a> {
    pub now: Instant,
    /// What the look before saw, by the first file of each game.
    pub before: &'a HashMap<PathBuf, Seen>,
    pub seen: &'a mut HashMap<PathBuf, Seen>,
    pub reading: Reading<'a>,
}

impl Looking<'_> {
    /// The game that `candidate` is, once its files stay the same.
    pub(super) fn offer(&mut self, candidate: Candidate) -> Result<Game, Unread> {
        let folder = candidate.folder();
        let folder = folder
            .strip_prefix(self.reading.directory)
            .map_err(|_| Unread::Unusable)?
            .to_owned();
        let place = place_of(&candidate).ok_or(Unread::Unusable)?;
        let sources = Arc::new(sources_of(&candidate)?);

        let since = match self.before.get(&place) {
            Some(seen) if seen.sources == sources => seen
                .since
                .filter(|since| self.now.duration_since(*since) < SETTLED_AFTER),
            Some(_) => Some(self.now),
            None if self.reading.knows(&folder, &sources)? => None,
            None => Some(self.now),
        };
        let seen = Seen {
            sources: Arc::clone(&sources),
            since,
        };
        self.seen.insert(place.clone(), seen);
        if since.is_some() {
            return Err(Unread::Changed);
        }

        let contents = self.reading.contents(&folder, &sources)?;
        let id = candidate.id(|data| self.reading.data(data, &folder, &sources))?;
        let added = files::added(&place).map_err(|error| failed(&place, &error))?;
        Ok(Game {
            id,
            version: contents.digest(),
            contents,
            added,
            candidate,
            folder,
            sources,
        })
    }
}

/// The first file of a game, which tells it from the others.
pub(super) fn place_of(candidate: &Candidate) -> Option<PathBuf> {
    candidate.sources().first().map(|path| path.to_path_buf())
}

/// The files of `candidate` as they are now.
fn sources_of(candidate: &Candidate) -> Result<Sources, Unread> {
    let mut sources = BTreeMap::new();
    for source in candidate.sources() {
        let path = source.strip_prefix(candidate.folder()).ok();
        let Some(path) = path.and_then(Path::to_str) else {
            warn!(path = %source.display(), "no other device can keep the name of a file");
            return Err(Unread::Unusable);
        };
        let metadata = fs::symlink_metadata(source).map_err(|error| failed(source, &error))?;
        if !metadata.is_file() {
            return Err(Unread::Changed);
        }
        sources.insert(path.to_owned(), Stamp::of(&metadata));
    }
    Ok(sources)
}

fn failed(path: &Path, error: &io::Error) -> Unread {
    if error.kind() == io::ErrorKind::NotFound {
        return Unread::Changed;
    }
    warn!(path = %path.display(), %error, "cannot read a file of a game");
    Unread::Unusable
}

/// Reads the files of the directory, those that are not known already.
pub(super) struct Reading<'a> {
    pub directory: &'a Path,
    pub digests: &'a mut Digests,
    pub interrupt: &'a Interrupt,
    /// When to start no more files.
    pub until: Instant,
}

impl Reading<'_> {
    /// Whether an earlier look read all of `sources` as they are, which it did only once they
    /// stayed the same.
    fn knows(&self, folder: &Path, sources: &Sources) -> rusqlite::Result<bool> {
        for (path, stamp) in sources {
            if self.digests.get(&folder.join(path), None, stamp)?.is_none() {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The tree of `sources`. Whether a file is executable is left out: it depends on how a
    /// share is mounted, and nothing here is a program of the console.
    fn contents(&mut self, folder: &Path, sources: &Sources) -> Result<Contents, Unread> {
        let mut entries = BTreeMap::new();
        for (path, stamp) in sources {
            let digest = self.digest(&folder.join(path), stamp, None)?;
            for (end, _) in path.match_indices('/') {
                let parent = Entry::Directory { is_opaque: false };
                entries.insert(path[..end].to_owned(), parent);
            }
            let entry = Entry::File {
                digest,
                size: stamp.size,
                is_executable: false,
                meaning: None,
            };
            entries.insert(path.clone(), entry);
        }
        Contents::try_from(entries).map_err(|error| {
            warn!(folder = %folder.display(), %error, "no other device can keep a game");
            Unread::Unusable
        })
    }

    /// The digest of `data`, which the id of a game is made of, one of its `sources` or in it.
    fn data(
        &mut self,
        data: &DataFile<'_>,
        folder: &Path,
        sources: &Sources,
    ) -> Result<[u8; 32], Unread> {
        let path = data.path().strip_prefix(self.directory);
        let path = path.map_err(|_| Unread::Unusable)?;
        let stamp = path.strip_prefix(folder).ok().and_then(Path::to_str);
        let stamp = stamp
            .and_then(|path| sources.get(path))
            .ok_or(Unread::Unusable)?;
        let entry = data.entry().map(|index| (index, data));
        Ok(*self.digest(path, stamp, entry)?.as_bytes())
    }

    /// The digest of the file at `path` of the directory, or of an `entry` of it, if the file
    /// is as `stamp` says once it has been read.
    fn digest(
        &mut self,
        path: &Path,
        stamp: &Stamp,
        entry: Option<(usize, &DataFile<'_>)>,
    ) -> Result<Digest, Unread> {
        let index = entry.map(|(index, _)| index);
        let known = match self.digests.get(path, index, stamp)? {
            Some(known) => known,
            None => {
                if self.interrupt.get().is_some() {
                    return Err(Unread::Interrupted);
                }
                if Instant::now() >= self.until {
                    return Err(Unread::Later);
                }
                let known = match entry {
                    Some((_, entry)) => self.read_entry(entry)?,
                    None => self.read(path)?,
                };
                let after = files::open(self.directory, path)
                    .and_then(|file| file.metadata())
                    .map_err(|error| failed(path, &error))?;
                if Stamp::of(&after) != *stamp {
                    return Err(Unread::Changed);
                }
                self.digests.put(path, index, stamp, known)?;
                known
            }
        };
        match known {
            Known::Digest(digest) => Ok(digest),
            Known::Damaged => Err(Unread::Unusable),
        }
    }

    fn read(&self, path: &Path) -> Result<Known, Unread> {
        files::open(self.directory, path)
            .and_then(|file| {
                Digest::of_reader(Stoppable {
                    file,
                    interrupt: self.interrupt,
                })
            })
            .map(|(digest, _)| Known::Digest(digest))
            .map_err(|error| match self.interrupt.get() {
                Some(_) => Unread::Interrupted,
                None => failed(path, &error),
            })
    }

    fn read_entry(&self, entry: &DataFile<'_>) -> Result<Known, Unread> {
        let path = entry.path().display();
        match entry.digest(self.interrupt) {
            Ok(digest) => Ok(Known::Digest(Digest::from_bytes(digest))),
            Err(_) if self.interrupt.get().is_some() => Err(Unread::Interrupted),
            Err(Reason::Unreadable) => {
                warn!(%path, "cannot read a game in an archive");
                Err(Unread::Unusable)
            }
            Err(reason) => {
                warn!(%path, ?reason, "a game in an archive is damaged");
                Ok(Known::Damaged)
            }
        }
    }
}

/// A file whose reading ends once `interrupt` is set.
struct Stoppable<'a> {
    file: File,
    interrupt: &'a Interrupt,
}

impl Read for Stoppable<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.interrupt.get().is_some() {
            return Err(io::Error::other("the look was stopped"));
        }
        self.file.read(buffer)
    }
}
