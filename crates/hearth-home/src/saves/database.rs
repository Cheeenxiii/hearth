//! The rows of `home.db`: players, their saves, and the files that these name.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;

use hearth_id::{GameId, ProfileId};
use hearth_save::{Contents, Digest, Record, SessionId};
use rusqlite::{Connection, OptionalExtension as _, Row, params};
use tracing::error;

use super::history::{History, Save};
use super::{Error, Kept, KeptGame, Result, SaveId};

/// Version of the schema that this version writes, and the latest that it opens.
const SCHEMA: i64 = 1;

/// `held` counts the sessions still to come during which an earlier save is held.
///
/// `sessions` keeps those of saves that left, so that a session counts once.
///
/// A row of `files` says that the file is in its place, synced. `is_damaged` is set when it
/// was found otherwise since: the next console that offers it sends it again.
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
    contents TEXT
) STRICT;
CREATE INDEX saves_of_game ON saves (player, game);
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
";

/// Whether a save has a file that was found damaged.
const IS_DAMAGED: &str = "EXISTS (SELECT 1 FROM save_files JOIN files ON files.id = file
     WHERE save = saves.id AND is_damaged)";

/// Whether a file, `files.id`, is one that a current save names.
const IS_OF_CURRENT: &str = "EXISTS (SELECT 1 FROM save_files JOIN saves ON saves.id = save
     WHERE file = files.id AND is_current)";

/// Connects to the database at `path`, which is this process's alone from then on, and
/// checks it. One of a newer version is left as it is, and so is a damaged one: rows that
/// cannot be read would make the files of a save look like nobody's.
pub(super) fn open(path: &Path) -> Result<Connection> {
    let db = Connection::open(path)?;
    db.pragma_update(None, "locking_mode", "EXCLUSIVE")?;
    if version(&db)? > SCHEMA {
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
    match fault {
        Some(fault) => Err(Error::DamagedDatabase(fault)),
        None => Ok(db),
    }
}

/// Whether nothing was ever written in the database.
pub(super) fn is_new(db: &Connection) -> Result<bool> {
    Ok(version(db)? == 0)
}

pub(super) fn create_tables(db: &mut Connection) -> Result<()> {
    let transaction = db.transaction()?;
    transaction.execute_batch(SCHEMA_SQL)?;
    transaction.pragma_update(None, "user_version", SCHEMA)?;
    Ok(transaction.commit()?)
}

fn version(db: &Connection) -> rusqlite::Result<i64> {
    db.pragma_query_value(None, "user_version", |row| row.get(0))
}

pub(super) fn player(db: &Connection, profile: &ProfileId) -> Result<Option<i64>> {
    Ok(db
        .prepare_cached("SELECT player FROM profiles WHERE id = ?1")?
        .query_row([profile.to_string()], |row| row.get(0))
        .optional()?)
}

/// The one player that `profiles` are. Those known apart until now become one, and what
/// they saved of a game is settled.
pub(super) fn unite(db: &Connection, profiles: &BTreeSet<ProfileId>) -> Result<i64> {
    let mut players = BTreeSet::new();
    for profile in profiles {
        players.extend(player(db, profile)?);
    }
    let mut players = players.into_iter();
    let united = match players.next() {
        Some(player) => player,
        None => {
            db.execute("INSERT INTO players DEFAULT VALUES", [])?;
            db.last_insert_rowid()
        }
    };
    let mut games = BTreeSet::new();
    for other in players {
        games.extend(games_of(db, other)?);
        for sql in [
            "UPDATE profiles SET player = ?1 WHERE player = ?2",
            "UPDATE saves SET player = ?1 WHERE player = ?2",
            "INSERT OR IGNORE INTO sessions SELECT ?1, game, session FROM sessions
             WHERE player = ?2",
        ] {
            db.execute(sql, [united, other])?;
        }
        db.execute("DELETE FROM sessions WHERE player = ?1", [other])?;
        db.execute("DELETE FROM players WHERE id = ?1", [other])?;
    }
    for profile in profiles {
        db.prepare_cached("INSERT OR IGNORE INTO profiles (id, player) VALUES (?1, ?2)")?
            .execute(params![profile.to_string(), united])?;
    }
    for game in games {
        let mut history = history(db, united, &game)?;
        history.unite()?;
        write_history(db, &history)?;
    }
    Ok(united)
}

fn games_of(db: &Connection, player: i64) -> Result<Vec<GameId>> {
    let mut statement = db.prepare("SELECT DISTINCT game FROM saves WHERE player = ?1")?;
    let games = statement.query_map([player], |row| row.get(0).map(GameId::from_digest))?;
    Ok(games.collect::<rusqlite::Result<_>>()?)
}

/// Notes a session of the game, and tells whether it is a new one.
pub(super) fn add_session(
    db: &Connection,
    player: i64,
    game: &GameId,
    session: &SessionId,
) -> Result<bool> {
    let added = db.execute(
        "INSERT OR IGNORE INTO sessions (player, game, session) VALUES (?1, ?2, ?3)",
        params![player, game.as_bytes(), session.as_bytes()],
    )?;
    Ok(added > 0)
}

pub(super) fn history(db: &Connection, player: i64, game: &GameId) -> Result<History> {
    let mut statement = db.prepare_cached(&format!(
        "SELECT id, record, is_current, held, {IS_DAMAGED} FROM saves
         WHERE player = ?1 AND game = ?2 ORDER BY id"
    ))?;
    let mut rows = statement.query(params![player, game.as_bytes()])?;
    let mut history = History::default();
    while let Some(row) = rows.next()? {
        history.saves.push(Save {
            id: row.get(0)?,
            record: Record::from_bytes(row.get_ref(1)?.as_blob().map_err(from_sql)?)?,
            is_current: row.get(2)?,
            held: row.get(3)?,
            is_damaged: row.get(4)?,
            is_changed: false,
            new_record: None,
        });
    }
    Ok(history)
}

/// Writes what changed in `history` since it was read.
pub(super) fn write_history(db: &Connection, history: &History) -> Result<()> {
    for id in &history.gone {
        remove_save(db, *id)?;
    }
    for save in history.saves.iter().filter(|save| save.is_changed) {
        db.execute(
            "UPDATE saves SET is_current = ?2, held = ?3, record = COALESCE(?4, record)
             WHERE id = ?1",
            params![save.id, save.is_current, save.held, save.new_record],
        )?;
    }
    Ok(())
}

/// Adds a save among the current ones. Its files have their rows already.
pub(super) fn add_save(
    db: &Connection,
    player: i64,
    game: &GameId,
    record: &[u8],
    contents: Option<&Contents>,
) -> Result<()> {
    db.execute(
        "INSERT INTO saves (player, game, is_current, record) VALUES (?1, ?2, 1, ?3)",
        params![player, game.as_bytes(), record],
    )?;
    set_contents(db, db.last_insert_rowid(), contents)
}

pub(super) fn set_contents(db: &Connection, save: i64, contents: Option<&Contents>) -> Result<()> {
    let text = contents.map(serde_json::to_string).transpose();
    db.execute(
        "UPDATE saves SET contents = ?2 WHERE id = ?1",
        params![save, text.map_err(std::io::Error::from)?],
    )?;
    db.execute("DELETE FROM save_files WHERE save = ?1", [save])?;
    let mut name = db.prepare_cached(
        "INSERT INTO save_files (save, file) SELECT ?1, id FROM files WHERE digest = ?2",
    )?;
    for (digest, _) in contents.map(Contents::files).unwrap_or_default() {
        name.execute(params![save, digest.as_bytes()])?;
    }
    Ok(())
}

fn remove_save(db: &Connection, save: i64) -> Result<()> {
    db.execute("DELETE FROM saves WHERE id = ?1", [save])?;
    Ok(())
}

/// The current saves of a player's game, or the earlier ones, in the order in which they
/// came.
pub(super) fn saves(
    db: &Connection,
    player: i64,
    game: &GameId,
    is_current: bool,
) -> Result<Vec<Kept>> {
    let mut statement = db.prepare_cached(&format!(
        "SELECT id, record, {IS_DAMAGED} FROM saves
         WHERE player = ?1 AND game = ?2 AND is_current = ?3 ORDER BY id"
    ))?;
    let mut rows = statement.query(params![player, game.as_bytes(), is_current])?;
    let mut saves = Vec::new();
    while let Some(row) = rows.next()? {
        saves.push(kept(row)?);
    }
    Ok(saves)
}

/// The current saves of every player and game. One whose record cannot be read is logged and
/// left out.
pub(super) fn all_current(db: &Connection) -> Result<Vec<KeptGame>> {
    let mut profiles: BTreeMap<i64, BTreeSet<ProfileId>> = BTreeMap::new();
    let mut statement = db.prepare("SELECT player, id FROM profiles")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let id: String = row.get(1)?;
        match id.parse() {
            Ok(id) => {
                profiles.entry(row.get(0)?).or_default().insert(id);
            }
            Err(error) => error!(%error, "a profile that cannot be read"),
        }
    }
    let mut games: BTreeMap<(i64, GameId), Vec<Kept>> = BTreeMap::new();
    let mut statement = db.prepare(&format!(
        "SELECT id, record, {IS_DAMAGED}, player, game FROM saves WHERE is_current ORDER BY id"
    ))?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let game = GameId::from_digest(row.get(4)?);
        match kept(row) {
            Ok(save) => games.entry((row.get(3)?, game)).or_default().push(save),
            Err(error) => error!(%game, %error, "a save whose record cannot be read"),
        }
    }
    Ok(games
        .into_iter()
        .map(|((player, game), saves)| KeptGame {
            profiles: profiles.get(&player).cloned().unwrap_or_default(),
            game,
            saves,
        })
        .collect())
}

fn kept(row: &Row<'_>) -> Result<Kept> {
    let bytes: Vec<u8> = row.get(1)?;
    Ok(Kept {
        id: SaveId(row.get(0)?),
        record: Record::from_bytes(&bytes)?,
        bytes,
        is_damaged: row.get(2)?,
    })
}

/// What the save holds: `None` once it left, and nothing in a deletion.
pub(super) fn contents(db: &Connection, save: SaveId) -> Result<Option<Contents>> {
    let text: Option<Option<String>> = db
        .query_row(
            "SELECT contents FROM saves WHERE id = ?1",
            [save.0],
            |row| row.get(0),
        )
        .optional()?;
    text.map(|text| match text {
        Some(text) => Ok(serde_json::from_str(&text).map_err(std::io::Error::from)?),
        None => Ok(Contents::default()),
    })
    .transpose()
}

/// A file in its place.
pub(super) struct FileRow {
    pub size: u64,
    pub is_damaged: bool,
}

pub(super) fn file(db: &Connection, digest: &Digest) -> Result<Option<FileRow>> {
    Ok(db
        .prepare_cached("SELECT size, is_damaged FROM files WHERE digest = ?1")?
        .query_row([digest.as_bytes()], |row| {
            Ok(FileRow {
                size: bytes(row, 0)?,
                is_damaged: row.get(1)?,
            })
        })
        .optional()?)
}

/// Says that the file is in its place, synced.
pub(super) fn add_file(db: &Connection, digest: &Digest, size: u64) -> Result<()> {
    db.prepare_cached(
        "INSERT INTO files (digest, size) VALUES (?1, ?2)
         ON CONFLICT (digest) DO UPDATE SET is_damaged = 0",
    )?
    .execute(params![
        digest.as_bytes(),
        i64::try_from(size).unwrap_or(i64::MAX)
    ])?;
    Ok(())
}

/// Notes that the file is damaged; false when no save has it any more.
pub(super) fn set_damaged(db: &Connection, digest: &Digest) -> Result<bool> {
    let changed = db.execute(
        "UPDATE files SET is_damaged = 1 WHERE digest = ?1",
        [digest.as_bytes()],
    )?;
    Ok(changed > 0)
}

pub(super) fn all_files(db: &Connection) -> Result<HashSet<Digest>> {
    let mut statement = db.prepare("SELECT digest FROM files")?;
    let digests = statement.query_map([], |row| row.get(0).map(Digest::from_bytes))?;
    Ok(digests.collect::<rusqlite::Result<_>>()?)
}

/// Drops the oldest earlier saves, those held last, until the files that only earlier ones
/// name take at most `limit` bytes. One whose files are all in a current save costs nothing,
/// and stays.
pub(super) fn apply_limit(db: &Connection, limit: u64) -> Result<()> {
    let mut total: u64 = db.query_row(
        &format!(
            "SELECT COALESCE(SUM(size), 0) FROM files
             WHERE EXISTS (SELECT 1 FROM save_files WHERE file = files.id)
                 AND NOT {IS_OF_CURRENT}"
        ),
        [],
        |row| bytes(row, 0),
    )?;
    while total > limit {
        let oldest: Option<i64> = db
            .prepare_cached(&format!(
                "SELECT id FROM saves AS earlier WHERE NOT is_current AND EXISTS (
                     SELECT 1 FROM save_files JOIN files ON files.id = file
                     WHERE save = earlier.id AND NOT {IS_OF_CURRENT})
                 ORDER BY held IS NOT NULL, id LIMIT 1"
            ))?
            .query_row([], |row| row.get(0))
            .optional()?;
        let Some(oldest) = oldest else {
            break;
        };
        let freed: u64 = db
            .prepare_cached(
                "SELECT COALESCE(SUM(size), 0) FROM save_files AS named
                 JOIN files ON files.id = named.file
                 WHERE named.save = ?1 AND NOT EXISTS (
                     SELECT 1 FROM save_files WHERE file = named.file AND save <> ?1)",
            )?
            .query_row([oldest], |row| bytes(row, 0))?;
        remove_save(db, oldest)?;
        total = total.saturating_sub(freed);
    }
    Ok(())
}

/// Forgets the files that no save names, but for those that `is_claimed` tells of, and gives
/// the ones forgotten.
pub(super) fn forget_unnamed(
    db: &Connection,
    is_claimed: impl Fn(&Digest) -> bool,
) -> Result<Vec<Digest>> {
    let mut statement = db.prepare_cached(
        "SELECT digest FROM files
         WHERE NOT EXISTS (SELECT 1 FROM save_files WHERE file = files.id)",
    )?;
    let unnamed = statement
        .query_map([], |row| row.get(0).map(Digest::from_bytes))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let forgotten: Vec<Digest> = unnamed
        .into_iter()
        .filter(|file| !is_claimed(file))
        .collect();
    for digest in &forgotten {
        db.prepare_cached("DELETE FROM files WHERE digest = ?1")?
            .execute([digest.as_bytes()])?;
    }
    Ok(forgotten)
}

/// A count of bytes, which SQLite keeps signed.
fn bytes(row: &Row<'_>, column: usize) -> rusqlite::Result<u64> {
    let count: i64 = row.get(column)?;
    u64::try_from(count).map_err(|_| rusqlite::Error::IntegralValueOutOfRange(column, count))
}

fn from_sql(error: rusqlite::types::FromSqlError) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Blob, Box::new(error))
}
