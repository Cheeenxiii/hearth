//! Copying games of several files, and keeping what a removed drive or a crash cut short
//! ([ADR 0031](../../../docs/adr/0031-games-of-several-files.md)).
//!
//! The files are copied into `incoming/several/content/`. At each checkpoint the file
//! system is synced, then the files finished are recorded in the table `kept_files` under
//! the key of their copy, so that a file recorded is always whole. There is at most one
//! such copy, and it is dropped as soon as something else needs its space.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use hearth_games::GameId;
use rusqlite::{Row, params};
use sha2::{Digest, Sha256};
use tracing::{error, info, warn};

use crate::files::{At, GameFile};
use crate::import::{self, Copied, CopyFailure, Failure, ImportEnd, Staged};
use crate::interrupt::{Interrupt, Interruption};
use crate::library::{CONTENT_DIR, Library, Result, decoded, lock, remove_tree, sql_size};
use crate::package::{self, Archive};
use crate::places::Root;
use crate::scan::{Candidate, Reason};

/// Bytes copied between two checkpoints, but for a larger file, which ends whole. A sync
/// per file would take most of the time of a game of many small ones.
const CHECKPOINT: u64 = 64 << 20;

impl Library {
    /// Deletes what a crash left of imports and removals, but for a copy that can go on.
    /// Takes seconds after a game of many files, so [`Library::open`] leaves it to a worker
    /// thread; an import or a removal that starts meanwhile waits for it.
    pub fn clear_leftovers(&self) -> Result<()> {
        let _import = lock(&self.import_lock);
        let _commit = lock(&self.commit_lock);
        let root = self.console();
        let kept = several_dir(&root);
        for entry in fs::read_dir(root.incoming_dir())? {
            let entry = entry?;
            let path = entry.path();
            if path == kept {
                continue;
            }
            info!(path = %path.display(), "deleting what a crash left");
            let deleted = if entry.file_type()?.is_dir() {
                remove_tree(&path)
            } else {
                fs::remove_file(&path)
            };
            if let Err(error) = deleted {
                error!(path = %path.display(), %error, "cannot delete what a crash left");
            }
        }
        self.tidy_kept(&root)
    }

    /// Bytes of the copy kept under `root`, which count as free: they are given up when needed. None
    /// while an import runs, which may be going on with that copy.
    pub(crate) fn kept_size(&self, root: &Root) -> Result<u64> {
        if self.importing.load(Ordering::Relaxed) || !several_dir(root).try_exists()? {
            return Ok(0);
        }
        let size: i64 =
            self.db()
                .query_row("SELECT COALESCE(SUM(size), 0) FROM kept_files", [], |row| {
                    row.get(0)
                })?;
        Ok(u64::try_from(size).unwrap_or(0))
    }

    /// Deletes the copy kept, if any.
    pub(crate) fn discard_kept(&self) -> Result<()> {
        for root in self.roots() {
            remove_dir(&several_dir(&root))?;
        }
        self.forget_kept()
    }

    /// Copies a game of several files into its staging directory under `root`, from what an earlier copy
    /// of the same files left. `progress` gets the bytes copied, and how many of them were
    /// there before.
    pub(crate) fn stage_several(
        &self,
        candidate: &Candidate,
        root: &Root,
        interrupt: &Interrupt,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<Staged, Failure> {
        let copy = Copy {
            library: self,
            key: copy_key(&candidate.files),
            root,
            content: several_dir(root).join(CONTENT_DIR),
            finished: Vec::new(),
        };
        copy.run(candidate, interrupt, progress)
    }

    /// Writes only when there is something to forget: deleting from an empty table takes
    /// space, which a full storage lacks.
    pub(crate) fn forget_kept(&self) -> Result<()> {
        let db = self.db();
        if db.prepare("SELECT 1 FROM kept_files")?.exists([])? {
            db.execute("DELETE FROM kept_files", [])?;
        }
        Ok(())
    }

    /// The files kept of the copy `key`, by path.
    fn kept_files(&self, key: &str) -> Result<HashMap<String, Copied>> {
        let db = self.db();
        let mut statement =
            db.prepare("SELECT path, sha256, sha1 FROM kept_files WHERE copy = ?1")?;
        let file = |row: &Row<'_>| {
            let copied = Copied {
                sha256: row.get(1)?,
                sha1: row.get(2)?,
            };
            Ok((row.get(0)?, copied))
        };
        let rows = statement.query_map([key], |row| decoded(file(row)))?;
        Ok(rows
            .filter_map(Result::transpose)
            .collect::<Result<_, _>>()?)
    }

    /// Deletes, from the staging directory of a copy kept, what no checkpoint recorded: the
    /// file cut short, and a cover.
    fn tidy_kept(&self, root: &Root) -> Result<()> {
        let recorded: HashSet<PathBuf> = {
            let db = self.db();
            let mut statement = db.prepare("SELECT path FROM kept_files")?;
            let rows = statement.query_map([], |row| decoded(row.get::<_, String>(0)))?;
            rows.filter_map(Result::transpose)
                .map(|path| Ok(Path::new(CONTENT_DIR).join(path?)))
                .collect::<Result<_>>()?
        };
        let staging = several_dir(root);
        if recorded.is_empty() {
            return Ok(remove_dir(&staging)?);
        }
        if !staging.try_exists()? {
            return self.forget_kept();
        }
        let mut pending = vec![PathBuf::new()];
        while let Some(dir) = pending.pop() {
            for entry in fs::read_dir(staging.join(&dir))? {
                let entry = entry?;
                let path = dir.join(entry.file_name());
                if entry.file_type()?.is_dir() {
                    pending.push(path);
                } else if !recorded.contains(&path) {
                    fs::remove_file(entry.path())?;
                }
            }
        }
        Ok(())
    }
}

/// The copy of a game of several files.
struct Copy<'a> {
    library: &'a Library,
    /// Of the place that gets the game.
    root: &'a Root,
    /// Of the copy, as [`copy_key`] gives it.
    key: String,
    content: PathBuf,
    /// Copied since the last checkpoint.
    finished: Vec<(&'a GameFile, Copied)>,
}

impl<'a> Copy<'a> {
    fn run(
        mut self,
        candidate: &'a Candidate,
        interrupt: &Interrupt,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<Staged, Failure> {
        let staged = self.copy(candidate, interrupt, progress);
        let goes_on = matches!(
            staged,
            Err(Failure::Skip(Reason::Unreadable)
                | Failure::End(ImportEnd::Interrupted(Interruption::DriveRemoved), _))
        );
        if goes_on {
            self.checkpoint()
                .map_err(|error| error.at(candidate.path()))?;
            self.library.tidy_kept(self.root)?;
        } else if staged.is_err() {
            self.library.discard_kept()?;
        }
        staged
    }

    fn copy(
        &mut self,
        candidate: &'a Candidate,
        interrupt: &Interrupt,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<Staged, Failure> {
        let mut kept = self.kept(&candidate.files)?;
        let space = import::space(&self.root.path)?;
        let promised = self.library.promised(self.root.place)?;
        let reserved = self.root.place.reserve().saturating_add(promised);
        let needed = candidate
            .files
            .iter()
            .filter(|file| !kept.contains_key(&file.path))
            .map(|file| space.taken_by(file.found.size))
            .fold(reserved, u64::saturating_add);
        if space.free < needed {
            return Err(Failure::Skip(Reason::NotEnoughSpace));
        }
        fs::create_dir_all(&self.content)?;

        let source = candidate.path();
        let fail = |failure: CopyFailure| failure.at(source);
        let mut archive = candidate
            .open_archive()
            .map_err(|error| fail(error.into()))?;
        let there = candidate
            .files
            .iter()
            .filter(|file| kept.contains_key(&file.path))
            .fold(0, |bytes, file| bytes + file.found.size);
        if there > 0 {
            info!(bytes = there, "going on with a copy cut short");
            progress(there, there);
        }
        let mut bytes = there;
        let mut unsynced = 0;
        let mut data = Vec::new();
        let mut first_data = None;
        for file in &candidate.files {
            let copied = match kept.remove(&file.path) {
                Some(copied) => copied,
                None => {
                    let copied = self
                        .copy_file(file, archive.as_mut(), interrupt, &mut |copied| {
                            progress(bytes + copied, there);
                        })
                        .map_err(fail)?;
                    self.finished.push((file, copied));
                    bytes += file.found.size;
                    unsynced += file.found.size;
                    if unsynced >= CHECKPOINT {
                        self.checkpoint().map_err(fail)?;
                        unsynced = 0;
                    }
                    copied
                }
            };
            if file.data {
                data.push(copied.sha256);
                first_data.get_or_insert(copied.sha1);
            }
        }
        let staging = several_dir(self.root);
        let cover = import::install_cover(candidate, archive.as_mut(), &staging).map_err(fail)?;
        self.checkpoint().map_err(fail)?;
        Ok(Staged {
            data,
            sha1: first_data.unwrap_or_default(),
            cover,
            staging: import::Staging::of(staging),
            setup: None,
        })
    }

    /// The files there from an earlier copy of the same ones, in a staging directory that
    /// holds nothing else.
    fn kept(&self, files: &[GameFile]) -> Result<HashMap<String, Copied>, Failure> {
        let mut kept = self.library.kept_files(&self.key)?;
        if kept.is_empty() || !several_dir(self.root).try_exists()? {
            self.library.discard_kept()?;
            kept.clear();
        } else {
            self.library.tidy_kept(self.root)?;
            for file in files {
                let there = fs::metadata(self.content.join(&file.path))
                    .is_ok_and(|metadata| metadata.len() == file.found.size);
                if !there && kept.remove(&file.path).is_some() {
                    warn!(
                        path = file.path,
                        "a file recorded is gone: it is copied again"
                    );
                }
            }
        }
        Ok(kept)
    }

    fn copy_file(
        &self,
        file: &GameFile,
        archive: Option<&mut Archive>,
        interrupt: &Interrupt,
        progress: &mut dyn FnMut(u64),
    ) -> Result<Copied, CopyFailure> {
        let destination = self.content.join(&file.path);
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent).map_err(CopyFailure::Write)?;
        }
        let mut destination = File::create(destination).map_err(CopyFailure::Write)?;
        let size = file.found.size;
        match (&file.found.at, archive) {
            (At::File(path), _) => {
                let mut source = File::open(path).map_err(CopyFailure::Read)?;
                import::copy(&mut source, &mut destination, size, interrupt, progress)
            }
            (At::Entry(index), Some(archive)) => {
                let mut source = archive.by_index(*index).map_err(package::from_zip)?;
                import::copy(&mut source, &mut destination, size, interrupt, progress)
            }
            (At::Entry(_), None) => Err(CopyFailure::Damaged),
            (At::Written(text), _) => import::copy(
                &mut text.as_bytes(),
                &mut destination,
                size,
                interrupt,
                progress,
            ),
        }
    }

    /// Makes the files finished durable, then records them.
    fn checkpoint(&mut self) -> Result<(), CopyFailure> {
        File::open(&self.content)
            .and_then(|content| Ok(rustix::fs::syncfs(content)?))
            .map_err(CopyFailure::Write)?;
        self.record().map_err(CopyFailure::Library)?;
        self.finished.clear();
        Ok(())
    }

    fn record(&self) -> Result<()> {
        let mut db = self.library.db();
        let transaction = db.transaction()?;
        for (file, copied) in &self.finished {
            transaction.execute(
                "INSERT OR REPLACE INTO kept_files (copy, path, size, sha256, sha1)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    self.key,
                    file.path,
                    sql_size(file.found.size),
                    copied.sha256,
                    copied.sha1
                ],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }
}

/// The staging directory of a game of several files.
fn several_dir(root: &Root) -> PathBuf {
    root.incoming_dir().join("several")
}

/// What tells the copy of a game from that of another: the paths, sizes and versions of its
/// files. Files changed since have another key, and are copied from the start.
fn copy_key(files: &[GameFile]) -> String {
    let mut key = Sha256::new();
    for file in files {
        key.update(file.path.as_bytes());
        key.update([0]);
        key.update(file.found.size.to_le_bytes());
        key.update(file.found.version.to_le_bytes());
    }
    GameId::from_digest(key.finalize().into()).to_string()
}

pub(crate) fn remove_dir(path: &Path) -> io::Result<()> {
    match fs::remove_dir_all(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use hearth_games::SystemId;

    use super::*;
    use crate::places::Place;

    #[test]
    fn a_kept_copy_counts_as_free_but_while_an_import_runs()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let drive = dir.path().join("drive");
        fs::create_dir(&drive)?;
        fs::write(drive.join("a.gba"), b"a")?;
        let library = Library::open(
            &dir.path().join("data"),
            &dir.path().join("catalog"),
            Path::new(crate::DISC_READER),
        )?;
        library.db().execute(
            "INSERT INTO kept_files VALUES ('copy', 'a.bin', 1000, x'', x'')",
            [],
        )?;
        let root = library.console();
        fs::create_dir(several_dir(&root))?;
        assert_eq!(library.kept_size(&root)?, 1000);

        let interrupt = Interrupt::new();
        let found = library
            .scan(&[drive], &[SystemId::Gba], &interrupt, |_| {})?
            .ok_or("interrupted")?;
        let mut during = Vec::new();
        library.import(&found.games, Place::Console, &interrupt, |_| {
            during.push(library.kept_size(&root).ok());
        });
        assert!(!during.is_empty() && during.iter().all(|size| *size == Some(0)));
        assert_eq!(library.kept_size(&root)?, 1000);
        Ok(())
    }
}
