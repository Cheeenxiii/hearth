//! `home.db`: the saves, and what the devices of the home share. One connection holds it for
//! as long as the service runs, and the stores that have tables there share that connection.

use std::fs;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use rusqlite::{Connection, OptionalExtension as _};
use tracing::error;

use crate::disk;

/// Version of the schema that this version writes, and the latest that it opens.
const SCHEMA: i64 = 1;

/// In `saves`, `held` counts the sessions still to come during which an earlier save is held.
///
/// `sessions` keeps those of saves that left, so that a session counts once.
///
/// A row of `files` says that the file is in its place, synced. `is_damaged` is set when it
/// was found otherwise since: the next console that offers it sends it again.
///
/// The texts of `looks`, `favourites`, `layouts`, `statements` and `listed` are the values that
/// devices give each other, as JSON.
///
/// `home` has one row: the console that the service was paired with first, the digest of its
/// own list of games and the revision of that list. `small_covers` has the small cover of each
/// of its own games; without one, no cover small enough is known. `sent` has the games that a
/// player sends here, until they are.
const SCHEMA_SQL: &str = "
CREATE TABLE players (
    id INTEGER PRIMARY KEY
) STRICT;
CREATE TABLE profiles (
    id TEXT PRIMARY KEY,
    player INTEGER NOT NULL REFERENCES players (id)
) STRICT;
CREATE INDEX profiles_of_player ON profiles (player);
CREATE TABLE sessions (
    player INTEGER NOT NULL REFERENCES players (id),
    game BLOB NOT NULL,
    session BLOB NOT NULL,
    PRIMARY KEY (player, game, session)
) STRICT, WITHOUT ROWID;
CREATE TABLE saves (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    player INTEGER NOT NULL REFERENCES players (id),
    game BLOB NOT NULL,
    is_current INTEGER NOT NULL,
    held INTEGER,
    record BLOB NOT NULL,
    contents TEXT,
    size INTEGER NOT NULL DEFAULT 0
) STRICT;
CREATE INDEX saves_of_game ON saves (player, game);
CREATE TABLE titles (
    player INTEGER NOT NULL REFERENCES players (id),
    game BLOB NOT NULL,
    title TEXT NOT NULL,
    PRIMARY KEY (player, game)
) STRICT, WITHOUT ROWID;
CREATE TABLE files (
    id INTEGER PRIMARY KEY,
    digest BLOB NOT NULL UNIQUE,
    size INTEGER NOT NULL,
    is_damaged INTEGER NOT NULL DEFAULT 0
) STRICT;
CREATE TABLE save_files (
    save INTEGER NOT NULL REFERENCES saves (id) ON DELETE CASCADE,
    file INTEGER NOT NULL REFERENCES files (id),
    PRIMARY KEY (save, file)
) STRICT, WITHOUT ROWID;
CREATE INDEX saves_of_file ON save_files (file);
CREATE TABLE looks (
    player INTEGER PRIMARY KEY REFERENCES players (id),
    look TEXT NOT NULL
) STRICT;
CREATE TABLE favourites (
    player INTEGER NOT NULL REFERENCES players (id),
    game BLOB NOT NULL,
    favourite TEXT NOT NULL,
    PRIMARY KEY (player, game)
) STRICT, WITHOUT ROWID;
CREATE TABLE plays (
    player INTEGER NOT NULL REFERENCES players (id),
    game BLOB NOT NULL,
    console BLOB NOT NULL,
    seconds INTEGER NOT NULL,
    last_played INTEGER,
    PRIMARY KEY (player, game, console)
) STRICT, WITHOUT ROWID;
CREATE TABLE layouts (
    game BLOB PRIMARY KEY,
    buttons TEXT NOT NULL
) STRICT, WITHOUT ROWID;
CREATE TABLE home (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    anchor BLOB,
    list BLOB,
    revision INTEGER NOT NULL DEFAULT 0
) STRICT;
INSERT INTO home (id) VALUES (1);
CREATE TABLE statements (
    id INTEGER PRIMARY KEY,
    is_removal INTEGER NOT NULL,
    statement TEXT NOT NULL
) STRICT;
CREATE TABLE lists (
    device BLOB PRIMARY KEY,
    revision INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
CREATE TABLE listed (
    id INTEGER PRIMARY KEY,
    device BLOB NOT NULL REFERENCES lists (device) ON DELETE CASCADE,
    game BLOB NOT NULL,
    version BLOB NOT NULL,
    cover BLOB,
    listed TEXT NOT NULL,
    UNIQUE (device, game, version)
) STRICT;
CREATE INDEX listed_game ON listed (game, version);
CREATE TABLE small_covers (
    game BLOB NOT NULL,
    version BLOB NOT NULL,
    cover BLOB,
    PRIMARY KEY (game, version)
) STRICT, WITHOUT ROWID;
CREATE TABLE wanted (
    game BLOB NOT NULL,
    version BLOB NOT NULL,
    console BLOB NOT NULL,
    PRIMARY KEY (game, version, console)
) STRICT, WITHOUT ROWID;
CREATE TABLE sent (
    game BLOB NOT NULL,
    version BLOB NOT NULL,
    PRIMARY KEY (game, version)
) STRICT, WITHOUT ROWID;
";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Sql(#[from] rusqlite::Error),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("a newer version of Hearth wrote home.db")]
    Newer,
    /// Nothing was changed.
    #[error("home.db is damaged ({0}); moved elsewhere, it is replaced by a new one")]
    Damaged(String),
    #[error("a value in home.db: {0}")]
    Value(#[from] serde_json::Error),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// The connection to `home.db`. Clones share it.
///
/// A store with a lock of its own takes it before this one.
#[derive(Clone, Debug)]
pub struct Database(Arc<Mutex<Connection>>);

impl Database {
    /// Opens `home.db` in the directory `data`, creating both if needed. It is this process's
    /// alone until every clone is dropped.
    ///
    /// One of a newer version is left as it is, and so is a damaged one: rows that cannot be
    /// read would make the files of a save look like nobody's.
    pub fn open(data: &Path) -> Result<Self> {
        fs::create_dir_all(data)?;
        let mut db = Connection::open(data.join("home.db"))?;
        db.pragma_update(None, "locking_mode", "EXCLUSIVE")?;
        let version: i64 = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version > SCHEMA {
            return Err(Error::Newer);
        }
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "synchronous", "FULL")?;
        db.pragma_update(None, "foreign_keys", true)?;
        let fault: Option<String> = db
            .query_row(
                "SELECT integrity_check FROM pragma_integrity_check(1) WHERE integrity_check <> 'ok'
                 UNION ALL SELECT 'a reference to nothing' FROM pragma_foreign_key_check
                 LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(fault) = fault {
            return Err(Error::Damaged(fault));
        }
        if version == 0 {
            set_files_aside(data, &data.join("files"))?;
            let transaction = db.transaction()?;
            transaction.execute_batch(SCHEMA_SQL)?;
            transaction.pragma_update(None, "user_version", SCHEMA)?;
            transaction.commit()?;
        }
        disk::sync_dir(data)?;
        Ok(Self(Arc::new(Mutex::new(db))))
    }

    /// The connection, for one caller at a time. A panic elsewhere leaves nothing half done: a
    /// transaction is undone when it is dropped.
    pub(crate) fn lock(&self) -> MutexGuard<'_, Connection> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Moves the files out of the way of a new database, which names none of them: the one that
/// did is lost, and they may be all that is left of it.
fn set_files_aside(data: &Path, files: &Path) -> io::Result<()> {
    if !holds_a_file(files)? {
        return Ok(());
    }
    let mut number = 1u32;
    let aside = loop {
        let aside = data.join(format!("files.lost-{number}"));
        if !aside.try_exists()? {
            break aside;
        }
        number += 1;
    };
    disk::put(files, &aside)?;
    error!(aside = %aside.display(), "home.db was lost: the files of its saves are set aside");
    Ok(())
}

/// Whether there is a file in one of the directories of `files`.
fn holds_a_file(files: &Path) -> io::Result<bool> {
    if !files.try_exists()? {
        return Ok(false);
    }
    for directory in fs::read_dir(files)? {
        let directory = directory?;
        if directory.file_type()?.is_dir() && fs::read_dir(directory.path())?.next().is_some() {
            return Ok(true);
        }
    }
    Ok(false)
}
