//! The file of the library database: its schema and how it is opened.

use std::path::Path;

use rusqlite::Connection;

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

/// Opens the library database at `path`, creating it if needed.
///
/// The connection is the only one to the database for as long as it lives. SQLite then
/// keeps the index of the write-ahead log in memory rather than in a `-shm` file, which
/// could not be created on a full storage.
pub(crate) fn open(path: &Path) -> rusqlite::Result<Connection> {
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
    Ok(db)
}
