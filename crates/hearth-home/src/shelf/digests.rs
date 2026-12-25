//! The digests of files read before, so that they are not read again.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};

use hearth_save::Digest;
use rusqlite::{Connection, OptionalExtension as _, params};
use tracing::warn;

use super::files::Stamp;

/// The version of the table. A file with another one is replaced.
const VERSION: i64 = 1;

/// What is known of the content of a file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Known {
    Digest(Digest),
    /// It was read, and is damaged.
    Damaged,
}

/// The digests of the files of the directory and of entries of its archives, by path. Those of
/// files that are gone stay: a share that is not mounted looks like an empty directory, and
/// reading it all again takes hours.
pub(super) struct Digests {
    db: Connection,
    /// Those that the file did not take, as when the disk is full, until the program ends.
    unsaved: HashMap<(PathBuf, Option<usize>), (Stamp, Known)>,
}

impl Digests {
    /// Opens the file at `path`, or makes a new one if it is missing or damaged.
    pub(super) fn open(path: &Path) -> rusqlite::Result<Self> {
        match Self::open_whole(path) {
            Ok(digests) => Ok(digests),
            Err(error) => {
                warn!(path = %path.display(), %error, "the digests of games are read again");
                for suffix in ["", "-wal", "-shm"] {
                    let mut file = OsString::from(path);
                    file.push(suffix);
                    if let Err(error) = fs::remove_file(&file)
                        && error.kind() != io::ErrorKind::NotFound
                    {
                        warn!(path = %path.display(), %error, "cannot delete digests of games");
                    }
                }
                Self::open_whole(path)
            }
        }
    }

    fn open_whole(path: &Path) -> rusqlite::Result<Self> {
        let db = Connection::open(path)?;
        // A digest lost in a power cut is computed again; the file itself stays sound.
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "synchronous", "NORMAL")?;
        let version: i64 = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
        let state: String = db.pragma_query_value(None, "quick_check", |row| row.get(0))?;
        if state != "ok" || ![0, VERSION].contains(&version) {
            return Err(rusqlite::Error::InvalidQuery);
        }
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS digests (
                 path BLOB NOT NULL,
                 entry INTEGER NOT NULL, -- of the archive at the path; -1 for the file itself
                 size INTEGER NOT NULL,
                 modified INTEGER NOT NULL,
                 changed INTEGER NOT NULL,
                 sha256 BLOB, -- NULL for a damaged file
                 PRIMARY KEY (path, entry)
             ) WITHOUT ROWID",
        )?;
        db.pragma_update(None, "user_version", VERSION)?;
        Ok(Self {
            db,
            unsaved: HashMap::new(),
        })
    }

    /// What is known of the file at `path`, or of an `entry` of it, as long as the file is as
    /// `stamp` says.
    pub(super) fn get(
        &self,
        path: &Path,
        entry: Option<usize>,
        stamp: &Stamp,
    ) -> rusqlite::Result<Option<Known>> {
        if let Some((of, known)) = self.unsaved.get(&(path.to_owned(), entry))
            && of == stamp
        {
            return Ok(Some(*known));
        }
        let mut statement = self.db.prepare_cached(
            "SELECT sha256 FROM digests
             WHERE path = ?1 AND entry = ?2 AND size = ?3 AND modified = ?4 AND changed = ?5",
        )?;
        let of = params![
            path.as_os_str().as_bytes(),
            number(entry),
            stamp.size.cast_signed(),
            stamp.modified,
            stamp.changed
        ];
        statement
            .query_row(of, |row| {
                let sha256: Option<[u8; 32]> = row.get(0)?;
                Ok(sha256.map_or(Known::Damaged, |sha256| {
                    Known::Digest(Digest::from_bytes(sha256))
                }))
            })
            .optional()
    }

    /// Remembers what a file holds, over a restart too unless the disk is full.
    pub(super) fn put(&mut self, path: &Path, entry: Option<usize>, stamp: &Stamp, known: Known) {
        let place = (path.to_owned(), entry);
        match self.save(path, entry, stamp, known) {
            Ok(()) => {
                self.unsaved.remove(&place);
            }
            Err(error) => {
                if self.unsaved.is_empty() {
                    warn!(%error, "digests of games cannot be saved: a restart reads them again");
                }
                self.unsaved.insert(place, (*stamp, known));
            }
        }
    }

    fn save(
        &self,
        path: &Path,
        entry: Option<usize>,
        stamp: &Stamp,
        known: Known,
    ) -> rusqlite::Result<()> {
        let sha256 = match &known {
            Known::Digest(digest) => Some(digest.as_bytes()),
            Known::Damaged => None,
        };
        let mut statement = self
            .db
            .prepare_cached("INSERT OR REPLACE INTO digests VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?;
        statement.execute(params![
            path.as_os_str().as_bytes(),
            number(entry),
            stamp.size.cast_signed(),
            stamp.modified,
            stamp.changed,
            sha256
        ])?;
        Ok(())
    }
}

fn number(entry: Option<usize>) -> i64 {
    entry
        .and_then(|entry| i64::try_from(entry).ok())
        .unwrap_or(-1)
}
