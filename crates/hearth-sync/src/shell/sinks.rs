//! The files that the program is given to write.
//!
//! The store checks a file once it is whole, and the program must not change it afterwards.
//! So it is checked only when nobody can write it any more, and is not given again.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::os::fd::AsFd as _;
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use hearth_peer::{Item, MissingFile, StoreError, StoreResult};
use hearth_save::Digest;

use crate::lease::{has_writers, reader};
use crate::link::lock;

/// Files that the program may write at once.
const AT_ONCE: usize = 64;

/// How long the program takes at most to close a file that it says is whole.
const CLOSING: Duration = Duration::from_secs(2);
const LOOK_AGAIN: Duration = Duration::from_millis(20);

/// Kept from one program to the next, since one that was taken over may outlive its link.
#[derive(Default)]
pub(super) struct Sinks(Mutex<State>);

#[derive(Default)]
struct State {
    open: Vec<Sink>,
    /// The files that were found whole, or are being checked.
    whole: HashMap<Item, HashSet<Digest>>,
    /// The items that are being put in place.
    committing: HashSet<Item>,
}

struct Sink {
    item: Item,
    digest: Digest,
    /// The same file, open for reading alone.
    file: File,
}

impl Sinks {
    /// The file that `open` opens for the program to write.
    pub(super) fn give(
        &self,
        item: &Item,
        digest: &Digest,
        open: impl FnOnce() -> StoreResult<File>,
    ) -> StoreResult<File> {
        let mut state = lock(&self.0);
        let is_whole = state
            .whole
            .get(item)
            .is_some_and(|whole| whole.contains(digest));
        if is_whole || state.committing.contains(item) {
            return Err(other("the file is already whole"));
        }
        if state.open.len() >= AT_ONCE {
            // Transfers that were cut leave theirs behind.
            state
                .open
                .retain(|sink| has_writers(&sink.file).unwrap_or(true));
        }
        if state.open.len() >= AT_ONCE {
            return Err(other("too many files are being written"));
        }
        // Under the lock, so that no file is opened while its item is put in place.
        let file = open()?;
        state.open.push(Sink {
            item: item.clone(),
            digest: *digest,
            file: reader(file.as_fd())?,
        });
        Ok(file)
    }

    /// The store lacks these files, whatever it had of them before.
    pub(super) fn miss(&self, item: &Item, files: &[MissingFile]) {
        if let Some(whole) = lock(&self.0).whole.get_mut(item) {
            for file in files {
                whole.remove(&file.digest);
            }
        }
    }

    /// Has `check` look at a file that the program says is whole.
    pub(super) fn check(
        &self,
        item: &Item,
        digest: &Digest,
        check: impl FnOnce() -> StoreResult<()>,
    ) -> StoreResult<()> {
        self.once_closed(
            |sink| sink.item == *item && sink.digest == *digest,
            |state| {
                state.whole.entry(item.clone()).or_default().insert(*digest);
            },
        )?;
        let checked = check();
        if checked.is_err()
            && let Some(whole) = lock(&self.0).whole.get_mut(item)
        {
            whole.remove(digest);
        }
        checked
    }

    /// Has `commit` put an item in place, or drop it.
    pub(super) fn finish(
        &self,
        item: &Item,
        commit: impl FnOnce() -> StoreResult<()>,
    ) -> StoreResult<()> {
        self.once_closed(
            |sink| sink.item == *item,
            |state| {
                state.committing.insert(item.clone());
            },
        )?;
        let finished = commit();
        let mut state = lock(&self.0);
        state.committing.remove(item);
        if finished.is_ok() {
            state.whole.remove(item);
        }
        finished
    }

    /// Waits until the program has closed the files that `is_meant` tells, then does `then`
    /// before it can be given another.
    fn once_closed(
        &self,
        is_meant: impl Fn(&Sink) -> bool,
        then: impl FnOnce(&mut State),
    ) -> StoreResult<()> {
        let mut waited = Duration::ZERO;
        loop {
            {
                let mut state = lock(&self.0);
                let mut is_written = false;
                for sink in state.open.iter().filter(|sink| is_meant(sink)) {
                    is_written |= has_writers(&sink.file)?;
                }
                if !is_written {
                    state.open.retain(|sink| !is_meant(sink));
                    then(&mut state);
                    return Ok(());
                }
            }
            if waited >= CLOSING {
                return Err(other("a file is still being written"));
            }
            thread::sleep(LOOK_AGAIN);
            waited += LOOK_AGAIN;
        }
    }
}

fn other(text: &str) -> StoreError {
    StoreError::Other(text.to_owned())
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use hearth_id::GameId;
    use hearth_peer::GameKey;

    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn item() -> Result<Item, Box<dyn std::error::Error>> {
        let game: GameId = "a".repeat(64).parse()?;
        Ok(Item::Game(GameKey {
            game,
            version: Digest::of(b"version"),
        }))
    }

    fn open() -> StoreResult<File> {
        Ok(tempfile::tempfile()?)
    }

    #[test]
    fn a_file_is_checked_and_put_in_place_only_once_nobody_writes_it() -> TestResult {
        let (sinks, item, digest) = (Sinks::default(), item()?, Digest::of(b"file"));
        let mut file = sinks.give(&item, &digest, open)?;
        file.write_all(b"file")?;
        assert!(sinks.check(&item, &digest, || Ok(())).is_err());
        assert!(sinks.finish(&item, || Ok(())).is_err());
        drop(file);
        sinks.check(&item, &digest, || Ok(()))?;
        assert!(
            sinks.give(&item, &digest, open).is_err(),
            "a file that was checked is not written again"
        );
        sinks.finish(&item, || {
            assert!(sinks.give(&item, &Digest::of(b"other"), open).is_err());
            Ok(())
        })?;
        sinks.give(&item, &digest, open)?;
        Ok(())
    }

    #[test]
    fn a_file_that_is_damaged_or_gone_is_written_again() -> TestResult {
        let (sinks, item, digest) = (Sinks::default(), item()?, Digest::of(b"file"));
        drop(sinks.give(&item, &digest, open)?);
        let damaged = sinks.check(&item, &digest, || Err(StoreError::Damaged));
        assert!(matches!(damaged, Err(StoreError::Damaged)));
        drop(sinks.give(&item, &digest, open)?);
        sinks.check(&item, &digest, || Ok(()))?;
        sinks.miss(
            &item,
            &[MissingFile {
                digest,
                size: 4,
                held: 0,
            }],
        );
        sinks.give(&item, &digest, open)?;
        Ok(())
    }

    #[test]
    fn files_left_by_transfers_that_were_cut_make_room() -> TestResult {
        let (sinks, item) = (Sinks::default(), item()?);
        for number in 0..AT_ONCE {
            drop(sinks.give(&item, &Digest::of(&number.to_be_bytes()), open)?);
        }
        let held = (0..AT_ONCE)
            .map(|number| sinks.give(&item, &Digest::of(&number.to_be_bytes()), open))
            .collect::<StoreResult<Vec<_>>>()?;
        assert!(sinks.give(&item, &Digest::of(b"more"), open).is_err());
        drop(held);
        sinks.give(&item, &Digest::of(b"more"), open)?;
        Ok(())
    }
}
