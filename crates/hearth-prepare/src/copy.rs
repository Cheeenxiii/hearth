//! Reading the files of a game where they are, and copying them with their digests.

use std::fs::File;
use std::io::{self, Read, Write};

use hearth_game_files::files::{At, GameFile};
use hearth_game_files::interrupt::Interrupt;
use hearth_game_files::package::{Archive, from_zip};
use sha1::Sha1;
use sha2::{Digest as _, Sha256};

use crate::pack::PackError;

/// How much is copied at once.
const BLOCK: usize = 256 * 1024;

/// The digests of a file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Digests {
    pub sha256: [u8; 32],
    pub sha1: [u8; 20],
}

/// Reads the whole of `file`, an entry of `archive` if it is in one.
pub(crate) fn read<T>(
    file: &GameFile,
    archive: Option<&mut Archive>,
    read: impl FnOnce(&mut dyn Read) -> Result<T, PackError>,
) -> Result<T, PackError> {
    match (&file.found.at, archive) {
        (At::File(path), _) => read(&mut File::open(path).map_err(PackError::Game)?),
        (At::Written(text), _) => read(&mut text.as_bytes()),
        (At::Entry(index), Some(archive)) => {
            let mut entry = archive.by_index(*index).map_err(from_zip)?;
            read(&mut entry)
        }
        (At::Entry(_), None) => Err(PackError::Changed),
    }
}

/// Copies what `source` gives to `destination`, which has to be `size` bytes. `progress` gets
/// the size of each part copied.
pub(crate) fn copy(
    source: &mut dyn Read,
    destination: &mut dyn Write,
    size: u64,
    interrupt: &Interrupt,
    progress: &mut dyn FnMut(u64),
) -> Result<Digests, PackError> {
    let mut sha256 = Sha256::new();
    let mut sha1 = Sha1::new();
    let mut block = vec![0; BLOCK];
    let mut copied = 0;
    loop {
        if interrupt.get().is_some() {
            return Err(PackError::Stopped);
        }
        let read = match source.read(&mut block) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(PackError::Game(error)),
        };
        let bytes = &block[..read];
        sha256.update(bytes);
        sha1.update(bytes);
        destination.write_all(bytes).map_err(PackError::Output)?;
        copied += read as u64;
        progress(read as u64);
    }
    if copied != size {
        return Err(PackError::Changed);
    }
    Ok(Digests {
        sha256: sha256.finalize().into(),
        sha1: sha1.finalize().into(),
    })
}
