//! What a program apart from the console may write while a recipe is installed.

use std::cell::Cell;
use std::path::Path;

use crate::import::{self, Failure, ImportEnd, STORAGE_RESERVE};
use crate::interrupt::{Interrupt, Interruption};
use crate::scan::Reason;
use crate::tree::{self, Contents, Unreadable};

/// Most files, directories and links that the archives of a program hold, or that its
/// preparation writes.
pub(crate) const ENTRIES_LIMIT: u64 = 65_535;

/// Files that can always still be created on the console's storage.
pub(crate) const FILES_RESERVE: u64 = 65_536;

/// The limits of one program that runs.
pub(crate) struct Limits<'a> {
    root: &'a Path,
    /// The directories of `root` it writes in.
    directories: &'a [&'a str],
    bytes: u64,
    entries: u64,
    unreadable: Unreadable,
    interrupt: &'a Interrupt,
    /// The console had no space left but its reserve.
    is_full: Cell<bool>,
}

impl<'a> Limits<'a> {
    pub(crate) fn new(
        root: &'a Path,
        directories: &'a [&'a str],
        bytes: u64,
        entries: u64,
        unreadable: Unreadable,
        interrupt: &'a Interrupt,
    ) -> Self {
        Self {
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
    /// than it may, into the reserve of the console, or what cannot be measured.
    pub(crate) fn are_passed(&self) -> bool {
        self.is_full
            .set(import::space(self.root).is_ok_and(|space| {
                space.free < STORAGE_RESERVE
                    || space.files.is_some_and(|files| files < FILES_RESERVE)
            }));
        self.is_full.get() || self.interrupt.is_stopped() || !self.hold()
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
        if self.is_full.get() {
            return Err(Failure::Skip(Reason::NotEnoughSpace));
        }
        Ok(())
    }
}
