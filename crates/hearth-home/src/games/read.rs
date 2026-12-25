//! Reading a file of a game to send it.

use std::fs::File;
use std::io::{self, Read, Seek as _, SeekFrom};

use hearth_save::{Digest, Entry};
use rustix::fs::OFlags;
use sha2::{Digest as _, Sha256};

use super::{Error, GameKey, Games, Result, Stored, tree};

/// A file of a game, from an offset to its end.
///
/// Read from its start, it is hashed on the way, and one that lost its digest ends with an
/// error in place of its last bytes, so it never arrives whole. From an offset only the
/// receiver, which has the start, can tell: it then asks for the file from its start.
#[derive(Debug)]
pub struct GameFile {
    games: Games,
    stored: Stored,
    file: File,
    digest: Digest,
    left: u64,
    /// None when the start was not read.
    hasher: Option<Sha256>,
}

impl GameFile {
    /// Bytes still to be read.
    pub fn left(&self) -> u64 {
        self.left
    }

    fn damaged(&self) -> io::Error {
        self.games.withdraw(&self.stored, true);
        io::Error::new(
            io::ErrorKind::InvalidData,
            "the file no longer has its digest",
        )
    }
}

impl Read for GameFile {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let wanted = usize::try_from(self.left).map_or(buffer.len(), |left| left.min(buffer.len()));
        if wanted == 0 {
            return Ok(0);
        }
        let read = self.file.read(&mut buffer[..wanted])?;
        if read == 0 {
            return Err(self.damaged());
        }
        let left = self.left - read as u64;
        if let Some(hasher) = &mut self.hasher {
            hasher.update(&buffer[..read]);
            if left == 0 && Digest::from_bytes(hasher.clone().finalize().into()) != self.digest {
                return Err(self.damaged());
            }
        }
        self.left = left;
        Ok(read)
    }
}

impl Games {
    /// Opens a file of a game by its digest. Who reads it checks the digest.
    pub fn open_file(&self, key: &GameKey, digest: &Digest) -> Result<File> {
        let stored = self.stored(key)?;
        let path = tree::files(&stored.record.contents)
            .find(|(_, found, _)| found == digest)
            .map(|(path, ..)| path)
            .ok_or(Error::NoSuchFile)?;
        self.open_as_recorded(&stored, path)
    }

    /// Opens the file of a game at `path`, from `offset`. A file whose size or date changed
    /// is not opened, and its game is no longer offered.
    pub fn read(&self, key: &GameKey, path: &str, offset: u64) -> Result<GameFile> {
        let stored = self.stored(key)?;
        let Some(&Entry::File { digest, size, .. }) = stored.record.contents.get(path) else {
            return Err(Error::NoSuchFile);
        };
        if offset > size {
            return Err(Error::Offset(size));
        }
        let mut file = self.open_as_recorded(&stored, path)?;
        file.seek(SeekFrom::Start(offset))?;
        Ok(GameFile {
            games: self.clone(),
            stored,
            file,
            digest,
            left: size - offset,
            hasher: (offset == 0).then(Sha256::new),
        })
    }

    /// Opens a file whose size and date are those recorded. The game is no longer offered if
    /// they are not.
    fn open_as_recorded(&self, stored: &Stored, path: &str) -> Result<File> {
        let Some(&Entry::File { size, .. }) = stored.record.contents.get(path) else {
            return Err(Error::NoSuchFile);
        };
        let file = match tree::open(&stored.root, path, OFlags::RDONLY) {
            Ok(file) => file,
            Err(error) => {
                if !stored.record.is_unchanged(&stored.root) {
                    self.withdraw(stored, false);
                }
                return Err(error.into());
            }
        };
        let metadata = file.metadata()?;
        if metadata.len() != size || stored.record.dates.get(path) != Some(&tree::date(&metadata)) {
            self.withdraw(stored, false);
            return Err(Error::Changed);
        }
        Ok(file)
    }
}
