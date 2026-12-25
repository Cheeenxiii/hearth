//! What a program apart from the console may write while a recipe is installed.

use std::cell::Cell;
use std::path::Path;

use crate::import::{self, Failure, ImportEnd};
use crate::interrupt::{Interrupt, Interruption};
use crate::places::Place;
use crate::scan::Reason;
use crate::tree::{self, Contents, Unreadable};

/// Most files, directories and links that the archives of a program hold, or that its
/// preparation writes.
pub(crate) const ENTRIES_LIMIT: u64 = 65_535;

/// Files that can always still be created on the console's storage.
const FILES_RESERVE: u64 = 65_536;

/// The limits of one program that runs.
pub(crate) struct Limits<'a> {
    place: Place,
    root: &'a Path,
    /// The directories of `root` it writes in.
    directories: &'a [&'a str],
    bytes: u64,
    entries: u64,
    unreadable: Unreadable,
    interrupt: &'a Interrupt,
    /// Its place had no space left but what is reserved there.
    is_full: Cell<bool>,
}

impl<'a> Limits<'a> {
    pub(crate) fn new(
        place: Place,
        root: &'a Path,
        directories: &'a [&'a str],
        bytes: u64,
        entries: u64,
        unreadable: Unreadable,
        interrupt: &'a Interrupt,
    ) -> Self {
        Self {
            place,
            root,
            directories,
            bytes,
            entries,
            unreadable,
            interrupt,
            is_full: Cell::new(false),
        }
    }

    /// Whether the program must end: the player stopped the installation, or it wrote more
    /// than it may, into the reserve of its place, or what cannot be measured.
    pub(crate) fn are_passed(&self) -> bool {
        self.is_full.set(self.reach_the_reserve());
        self.is_full.get() || self.interrupt.is_stopped() || !self.hold()
    }

    fn reach_the_reserve(&self) -> bool {
        import::space(self.root)
            .is_ok_and(|space| is_only_the_reserve(self.place, space.free, space.files))
    }

    /// Whether what was written can be measured and is not too much.
    pub(crate) fn hold(&self) -> bool {
        let mut all = Contents::default();
        for directory in self.directories {
            let Ok(contents) = tree::measure(&self.root.join(directory), self.unreadable) else {
                return false;
            };
            all.bytes = all.bytes.saturating_add(contents.bytes);
            all.entries += contents.entries;
        }
        self.allow(all)
    }

    pub(crate) fn allow(&self, contents: Contents) -> bool {
        contents.bytes <= self.bytes && contents.entries <= self.entries
    }

    /// Why the program was ended, unless it wrote too much.
    pub(crate) fn check_end(&self) -> Result<(), Failure> {
        if self.interrupt.is_stopped() {
            let stopped = ImportEnd::Interrupted(Interruption::Stopped);
            return Err(Failure::End(stopped, None));
        }
        // A full drive may have ended it before the next look at the space.
        if self.is_full.get() || self.reach_the_reserve() {
            return Err(Failure::Skip(Reason::NotEnoughSpace));
        }
        Ok(())
    }
}

/// Whether `free` bytes, and the room of `files`, are no more than what is reserved in
/// `place`.
fn is_only_the_reserve(place: Place, free: u64, files: Option<u64>) -> bool {
    let files_reserve = match place {
        Place::Console => FILES_RESERVE,
        Place::Drive(_) => 0,
    };
    free <= place.reserve() || files.is_some_and(|files| files <= files_reserve)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::STORAGE_RESERVE;
    use crate::places::GamesDriveId;

    #[test]
    fn a_drive_for_games_is_filled_to_its_end() {
        let drive = Place::Drive(GamesDriveId::from_bytes([7; 16]));
        let (free, files) = (STORAGE_RESERVE, Some(FILES_RESERVE));
        assert!(is_only_the_reserve(Place::Console, free, None));
        assert!(is_only_the_reserve(Place::Console, free + 1, files));
        assert!(!is_only_the_reserve(drive, free, files));
        assert!(is_only_the_reserve(drive, 0, None));
        assert!(is_only_the_reserve(drive, 1, Some(0)));
    }
}
