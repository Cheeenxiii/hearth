//! What a device that keeps games without importing them has to know of a candidate: the id
//! that an import would give it, and the files of the drive to send to a console, whose own
//! import then finds the same game.

use std::collections::HashSet;
use std::io;
use std::path::Path;

use hearth_games::GameId;

use crate::files::At;
use crate::import::{self, CopyFailure};
use crate::interrupt::Interrupt;
use crate::package;
use crate::scan::{Candidate, Reason, Source};

/// A file that the id of a game is made of.
#[derive(Clone, Debug)]
pub struct DataFile<'a> {
    /// The path of the candidate, which is the archive for an entry.
    source: &'a Path,
    at: At,
    size: u64,
}

impl DataFile<'_> {
    /// The file of the drive that holds it: itself, or the archive it is in.
    pub fn path(&self) -> &Path {
        match &self.at {
            At::File(path) => path,
            At::Entry(_) | At::Written(_) => self.source,
        }
    }

    /// Which entry of the archive it is, if it is in one.
    pub fn entry(&self) -> Option<usize> {
        match self.at {
            At::Entry(index) => Some(index),
            At::File(_) | At::Written(_) => None,
        }
    }

    /// Its SHA-256, as an import computes it. One that `interrupt` stops has not been read.
    pub fn digest(&self, interrupt: &Interrupt) -> Result<[u8; 32], Reason> {
        let mut archive = match self.at {
            At::Entry(_) => Some(package::open(self.source)?),
            At::File(_) | At::Written(_) => None,
        };
        let read = import::copy_from(
            &self.at,
            self.size,
            archive.as_mut(),
            &mut io::sink(),
            interrupt,
            &mut |_| {},
        );
        match read {
            Ok(copied) => Ok(copied.sha256),
            Err(CopyFailure::Damaged) => Err(Reason::Damaged),
            Err(CopyFailure::Package(error)) => Err(error.into()),
            Err(CopyFailure::Read(error)) => Err(package::from_io(error).into()),
            Err(CopyFailure::Interrupted(_) | CopyFailure::Write(_) | CopyFailure::Library(_)) => {
                Err(Reason::Unreadable)
            }
        }
    }
}

impl Candidate {
    /// The id that an import gives the game, from what `digest` says each of its data files
    /// is. A set of discs that completes a game of a console takes the id of that game there.
    pub fn id<E>(
        &self,
        mut digest: impl FnMut(&DataFile<'_>) -> Result<[u8; 32], E>,
    ) -> Result<GameId, E> {
        let source = self.path();
        let data = if self.files.is_empty() {
            let (at, size) = self.content();
            vec![DataFile { source, at, size }]
        } else {
            let data = self.files.iter().filter(|file| file.data);
            data.map(|file| DataFile {
                source,
                at: file.found.at.clone(),
                size: file.found.size,
            })
            .collect()
        };
        let digests: Result<_, _> = data.iter().map(&mut digest).collect();
        Ok(GameId::of_files(digests?))
    }

    /// The files of the drive from which an import elsewhere finds the same game, when they
    /// keep their places below [`Candidate::folder`]: an archive as it is, a list with its
    /// discs, a sheet with its tracks, all that the folder of a Windows game holds, and the
    /// image beside any of them. The one that says what the game is comes first.
    pub fn sources(&self) -> Vec<&Path> {
        let itself = match &self.source {
            Source::Folder { .. } => None,
            _ => Some(self.path()),
        };
        let files = self.files.iter().map(|file| &file.found.at);
        let cover = self.cover.as_ref().map(|cover| &cover.at);
        let mut sources: Vec<_> = itself
            .into_iter()
            .chain(files.chain(cover).filter_map(on_drive))
            .collect();
        let mut seen = HashSet::new();
        sources.retain(|path| seen.insert(*path));
        sources
    }

    /// The folder that all its sources are below. That of a Windows game is the one its own
    /// folder is in, since the name of that folder is the title.
    pub fn folder(&self) -> &Path {
        self.path().parent().unwrap_or(self.path())
    }

    /// The source that [`Candidate::read_cover`] reads.
    pub fn cover_source(&self) -> Option<&Path> {
        let cover = self.cover.as_ref()?;
        Some(on_drive(&cover.at).unwrap_or(self.path()))
    }
}

fn on_drive(at: &At) -> Option<&Path> {
    match at {
        At::File(path) => Some(path),
        At::Entry(_) | At::Written(_) => None,
    }
}
