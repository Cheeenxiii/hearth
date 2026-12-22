//! The file of the library database: its schema, how it is opened, and what happens to a
//! damaged one.

use std::io;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, ErrorCode};
use tracing::error;

use crate::library::Result;

/// Version of the database schema this version writes. Schema changes are additive (new
/// tables, new columns with defaults), so that a version rolled back to reads and writes
/// a database a newer version created.
const SCHEMA: i64 = 1;

const SCHEMA_SQL: &str = "
CREATE TABLE IF NOT EXISTS games (
    id TEXT PRIMARY KEY,
    system TEXT NOT NULL,
    title TEXT NOT NULL,
    extension TEXT NOT NULL,
    cover TEXT,
    size INTEGER NOT NULL,
    added INTEGER NOT NULL,
    installed INTEGER NOT NULL,
    favourite INTEGER NOT NULL DEFAULT 0,
    play_seconds INTEGER NOT NULL DEFAULT 0,
    last_played INTEGER
) STRICT;
CREATE TABLE IF NOT EXISTS sources (
    name TEXT NOT NULL,
    size INTEGER NOT NULL,
    game TEXT NOT NULL REFERENCES games (id),
    PRIMARY KEY (name, size)
) STRICT;
";

/// Queries that read both tables and their indexes whole.
const READ_ALL: &[&str] = &[
    "SELECT * FROM games NOT INDEXED",
    "SELECT id FROM games INDEXED BY sqlite_autoindex_games_1 ORDER BY id",
    "SELECT * FROM sources NOT INDEXED",
    "SELECT name, size FROM sources INDEXED BY sqlite_autoindex_sources_1 ORDER BY name, size",
];

/// Opens the library database at `path`, creating it if needed. A damaged database is
/// set aside, never deleted, and a new one created. Any other failure, such as an I/O
/// error, says nothing about the database: it is returned and the file left alone.
pub(crate) fn open(path: &Path) -> Result<Connection> {
    match connect(path) {
        Err(error) if is_damage(&error) => {
            let aside = set_aside(path)?;
            error!(%error, aside = %aside.display(), "damaged library database set aside");
            Ok(connect(path)?)
        }
        opened => Ok(opened?),
    }
}

/// Opens and reads the whole database, so that damage anywhere in it is found here.
///
/// The connection is the only one to the database for as long as it lives. SQLite then
/// keeps the index of the write-ahead log in memory rather than in a `-shm` file, which
/// could not be created on a full storage.
fn connect(path: &Path) -> rusqlite::Result<Connection> {
    let db = Connection::open(path)?;
    db.pragma_update(None, "locking_mode", "EXCLUSIVE")?;
    db.pragma_update(None, "journal_mode", "WAL")?;
    db.pragma_update(None, "synchronous", "FULL")?;
    db.pragma_update(None, "foreign_keys", true)?;
    let version: i64 = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
    db.execute_batch(SCHEMA_SQL)?;
    if version < SCHEMA {
        db.pragma_update(None, "user_version", SCHEMA)?;
    }
    // Not `PRAGMA quick_check`, which reports a page it could not read as damage.
    for query in READ_ALL {
        let mut statement = db.prepare(query)?;
        let mut rows = statement.query([])?;
        while rows.next()?.is_some() {}
    }
    Ok(db)
}

fn is_damage(error: &rusqlite::Error) -> bool {
    matches!(
        error.sqlite_error_code(),
        Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
    )
}

/// Renames the closed database at `path`, with its write-ahead log if it has one, to the
/// first `<name>.damaged-<n>` not taken. The database goes first: SQLite discards a log
/// left without one.
fn set_aside(path: &Path) -> io::Result<PathBuf> {
    let mut number = 1u32;
    let aside = loop {
        let aside = with_suffix(path, &format!(".damaged-{number}"));
        if !aside.try_exists()? {
            break aside;
        }
        number += 1;
    };
    std::fs::rename(path, &aside)?;
    match std::fs::rename(with_suffix(path, "-wal"), with_suffix(&aside, "-wal")) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(aside),
    }
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}
