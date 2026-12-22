//! The games on the console: their files under the player's data and their record in the
//! library database, with what each profile did with them.
//!
//! ```text
//! <data>/library/library.sqlite  the library database
//! <data>/library/games/<game id>/game.<extension>
//! <data>/library/games/<game id>/content/  the files of a game of several, instead
//! <data>/library/games/<game id>/cover.<png|jpg>
//! <data>/library/incoming/       imports in progress and removals
//! <data>/saves/                  the saves, as `crate::saves` describes
//! ```
//!
//! A directory under `games/` is always a whole game. An import writes the game's row,
//! not installed, then moves the synced directory into `games/`, then marks the row
//! installed; a removal moves the directory out to `incoming/` before marking the row
//! removed. [`Library::open`] completes either after a crash. A game completed by a set of
//! discs swaps its directory in one step, with its row in the same transaction.
//! Rows are never deleted: a removed game keeps its title, which names its saves, and its
//! favourites and play times, which come back if it is imported again, as its saves do.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use hearth_games::{GameId, ProfileId, SystemId};
use rusqlite::{Connection, OptionalExtension, Params, Row, params};
use tracing::{info, warn};

use crate::cover::ArtFormat;
use crate::profiles::{MAX_PROFILE_NAME, MAX_PROFILES};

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
    entry TEXT,
    cover TEXT,
    size INTEGER NOT NULL,
    added INTEGER NOT NULL,
    installed INTEGER NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS sources (
    name TEXT NOT NULL,
    size INTEGER NOT NULL,
    game TEXT NOT NULL REFERENCES games (id),
    PRIMARY KEY (name, size)
) STRICT;
CREATE TABLE IF NOT EXISTS disc_files (
    game TEXT NOT NULL REFERENCES games (id),
    sha256 BLOB NOT NULL,
    PRIMARY KEY (game, sha256)
) STRICT;
CREATE TABLE IF NOT EXISTS kept_files (
    copy TEXT NOT NULL,
    path TEXT NOT NULL,
    size INTEGER NOT NULL,
    sha256 BLOB NOT NULL,
    sha1 BLOB NOT NULL,
    PRIMARY KEY (copy, path)
) STRICT;
CREATE TABLE IF NOT EXISTS profiles (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    avatar TEXT NOT NULL,
    created INTEGER NOT NULL,
    current INTEGER NOT NULL DEFAULT 0,
    removed INTEGER NOT NULL DEFAULT 0
) STRICT;
CREATE UNIQUE INDEX IF NOT EXISTS one_current_profile ON profiles (current) WHERE current = 1;
CREATE TABLE IF NOT EXISTS plays (
    profile TEXT NOT NULL REFERENCES profiles (id),
    game TEXT NOT NULL REFERENCES games (id),
    favourite INTEGER NOT NULL DEFAULT 0,
    play_seconds INTEGER NOT NULL DEFAULT 0,
    last_played INTEGER,
    PRIMARY KEY (profile, game)
) STRICT;
";

/// The directory of the files of a game of several, in the game's own.
pub(crate) const CONTENT_DIR: &str = "content";

const GAME_COLUMNS: &str = "id, system, title, extension, entry, cover, size, added";

const PLAY_COLUMNS: &str = "favourite, play_seconds, last_played";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("library database: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("library files: {0}")]
    Io(#[from] io::Error),
    #[error("a profile name has 1 to {MAX_PROFILE_NAME} characters, no control or formatting ones")]
    InvalidProfileName,
    #[error("the console already has {MAX_PROFILES} profiles")]
    TooManyProfiles,
    #[error("the console's last profile cannot be removed")]
    LastProfile,
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// A game on the console.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Game {
    pub id: GameId,
    pub system: SystemId,
    pub title: String,
    /// The file the engine opens, its `{content}`.
    pub content: PathBuf,
    /// The directory of the files of a game of several, `content` among them.
    pub content_dir: Option<PathBuf>,
    /// The cover image (PNG or JPEG), when the game came with one.
    pub cover: Option<PathBuf>,
    /// Size of the game's files, in bytes.
    pub size: u64,
    pub added: SystemTime,
}

/// The history a profile has of a game; the default is that of a game never played.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Play {
    pub favourite: bool,
    pub play_time: Duration,
    pub last_played: Option<SystemTime>,
}

/// What an import records for a game it moves into place.
pub(crate) struct Installed<'a> {
    pub id: GameId,
    pub system: SystemId,
    pub title: &'a str,
    pub extension: &'a str,
    /// For a game of several files, the path of the one the engine opens.
    pub entry: Option<&'a str>,
    pub cover: Option<ArtFormat>,
    pub size: u64,
    /// For a game on discs, the digests of its data files.
    pub disc_files: &'a [[u8; 32]],
}

/// The game library. Methods take `&self` and may be called from several threads: an
/// import runs on its own thread while the shell reads and updates games.
pub struct Library {
    root: PathBuf,
    saves: PathBuf,
    catalog: PathBuf,
    db: Mutex<Connection>,
    /// Held for the whole of an import, so that imports never run concurrently.
    pub(crate) import_lock: Mutex<()>,
    /// An import runs.
    pub(crate) importing: AtomicBool,
    /// Held while a game directory moves into or out of `games/` with its row, so that an
    /// import and a removal of the same game never interleave.
    pub(crate) commit_lock: Mutex<()>,
    /// Held while save directories are created, measured or deleted, so that none is
    /// created for a profile being removed.
    pub(crate) saves_lock: Mutex<()>,
}

impl Library {
    /// Opens the library of the player's data directory `data`, creating it if needed;
    /// `catalog` is the directory of catalog files
    /// ([ADR 0018](../../../docs/adr/0018-game-library.md)). Reconciles the database with
    /// the game files, completes the removal of profiles and saves, and recovers the
    /// profiles of saves without a record. What a crash left of an import or a removal
    /// waits for [`Library::clear_leftovers`]. Blocks on file I/O: call it off the UI
    /// thread.
    pub fn open(data: &Path, catalog: &Path) -> Result<Self> {
        let root = data.join("library");
        let saves = data.join("saves");
        fs::create_dir_all(root.join("games"))?;
        fs::create_dir_all(&saves)?;
        sync_dir(data)?;
        fs::create_dir_all(root.join("incoming"))?;

        let db = Connection::open(root.join("library.sqlite"))?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "synchronous", "FULL")?;
        db.pragma_update(None, "foreign_keys", true)?;
        let version: i64 = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
        db.execute_batch(SCHEMA_SQL)?;
        if version < SCHEMA {
            db.pragma_update(None, "user_version", SCHEMA)?;
        }

        let library = Self {
            root,
            saves,
            catalog: catalog.to_owned(),
            db: Mutex::new(db),
            import_lock: Mutex::new(()),
            importing: AtomicBool::new(false),
            commit_lock: Mutex::new(()),
            saves_lock: Mutex::new(()),
        };
        library.reconcile()?;
        library.empty_removed_saves()?;
        library.complete_profile_removals()?;
        library.reconcile_saves()?;
        Ok(library)
    }

    /// The installed games, in no particular order.
    pub fn games(&self) -> Result<Vec<Game>> {
        let db = self.db();
        let mut statement = db.prepare(&format!(
            "SELECT {GAME_COLUMNS} FROM games WHERE installed = 1"
        ))?;
        let rows = statement.query_map([], |row| self.game_of_row(row))?;
        let mut games = Vec::new();
        for row in rows {
            games.extend(row?);
        }
        Ok(games)
    }

    /// An installed game.
    pub fn game(&self, id: &GameId) -> Result<Option<Game>> {
        Ok(self
            .db()
            .query_row(
                &format!("SELECT {GAME_COLUMNS} FROM games WHERE id = ?1 AND installed = 1"),
                [id.to_string()],
                |row| self.game_of_row(row),
            )
            .optional()?
            .flatten())
    }

    /// The history `profile` has of each game it played or marked as a favourite, games
    /// removed from the console included.
    pub fn history(&self, profile: &ProfileId) -> Result<HashMap<GameId, Play>> {
        let db = self.db();
        let mut statement = db.prepare(&format!(
            "SELECT game, {PLAY_COLUMNS} FROM plays WHERE profile = ?1"
        ))?;
        let rows = statement.query_map([profile.to_string()], |row| {
            Ok((row.get::<_, String>("game")?, play_of_row(row)?))
        })?;
        let mut history = HashMap::new();
        for row in rows {
            let (game, play) = row?;
            match game.parse() {
                Ok(id) => {
                    history.insert(id, play);
                }
                Err(error) => warn!(%error, "history this version cannot represent"),
            }
        }
        Ok(history)
    }

    /// Marks an installed game as a favourite of `profile` or not, and returns the
    /// profile's new history of it. `None` when no such game is installed or the console
    /// has no such profile.
    pub fn set_favourite(
        &self,
        profile: &ProfileId,
        id: &GameId,
        favourite: bool,
    ) -> Result<Option<Play>> {
        self.write_play(
            "INSERT INTO plays (profile, game, favourite)
             SELECT profiles.id, games.id, ?3 FROM profiles, games
             WHERE profiles.id = ?1 AND removed = 0 AND games.id = ?2 AND installed = 1
             ON CONFLICT (profile, game) DO UPDATE SET favourite = excluded.favourite",
            params![profile.to_string(), id.to_string(), favourite],
        )
    }

    /// Adds a play session of `profile` that ended at `ended` and lasted `length`, and
    /// returns the profile's new history of the game. `None` when no such game is installed
    /// or the console has no such profile.
    pub fn record_session(
        &self,
        profile: &ProfileId,
        id: &GameId,
        ended: SystemTime,
        length: Duration,
    ) -> Result<Option<Play>> {
        self.write_play(
            "INSERT INTO plays (profile, game, play_seconds, last_played)
             SELECT profiles.id, games.id, ?3, ?4 FROM profiles, games
             WHERE profiles.id = ?1 AND removed = 0 AND games.id = ?2 AND installed = 1
             ON CONFLICT (profile, game) DO UPDATE SET
                 play_seconds = play_seconds + excluded.play_seconds,
                 last_played = excluded.last_played",
            params![
                profile.to_string(),
                id.to_string(),
                i64::try_from(length.as_secs()).unwrap_or(i64::MAX),
                unix_seconds(ended)
            ],
        )
    }

    /// Runs `upsert`, which writes at most one row of `plays`, and returns that row.
    ///
    /// The commit is explicit because the one SQLite makes once a `RETURNING` statement
    /// ends would fail unseen: only its row is read.
    fn write_play(&self, upsert: &str, params: impl Params) -> Result<Option<Play>> {
        let mut db = self.db();
        let transaction = db.transaction()?;
        let play = transaction
            .query_row(
                &format!("{upsert} RETURNING {PLAY_COLUMNS}"),
                params,
                play_of_row,
            )
            .optional()?;
        transaction.commit()?;
        Ok(play)
    }

    /// Removes a game from the console: its files are deleted. Its record and every
    /// profile's save and history of it are kept. False when no such game is installed.
    pub fn remove(&self, id: &GameId) -> Result<bool> {
        let _commit = lock(&self.commit_lock);
        if !self.is_installed(id)? {
            return Ok(false);
        }
        let removed = self.incoming_dir().join("removed");
        if removed.exists() {
            fs::remove_dir_all(&removed)?;
        }
        let moved = match fs::rename(self.game_dir(id), &removed) {
            Ok(()) => true,
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => return Err(error.into()),
        };
        let marked = sync_dir(&self.root.join("games"))
            .map_err(Error::from)
            .and_then(|()| {
                self.db()
                    .execute(
                        "UPDATE games SET installed = 0 WHERE id = ?1",
                        [id.to_string()],
                    )
                    .map_err(Error::from)
            });
        if let Err(error) = marked {
            if moved {
                fs::rename(&removed, self.game_dir(id))?;
            }
            return Err(error);
        }
        match fs::remove_dir_all(&removed) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(true),
        }
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn saves_dir(&self) -> &Path {
        &self.saves
    }

    pub(crate) fn catalog_dir(&self) -> &Path {
        &self.catalog
    }

    pub(crate) fn incoming_dir(&self) -> PathBuf {
        self.root.join("incoming")
    }

    pub(crate) fn game_dir(&self, id: &GameId) -> PathBuf {
        self.root.join("games").join(id.to_string())
    }

    /// Whether a file of this name and size was imported before as a game still
    /// installed.
    pub(crate) fn has_source(&self, name: &str, size: u64) -> Result<bool> {
        Ok(self
            .db()
            .query_row(
                "SELECT 1 FROM sources JOIN games ON games.id = sources.game
                 WHERE sources.name = ?1 AND sources.size = ?2 AND games.installed = 1",
                params![name, sql_size(size)],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    /// Whether a game is installed.
    pub(crate) fn is_installed(&self, id: &GameId) -> Result<bool> {
        Ok(self
            .db()
            .query_row(
                "SELECT 1 FROM games WHERE id = ?1 AND installed = 1",
                [id.to_string()],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    /// Records the source of a game already installed.
    pub(crate) fn add_source(&self, id: &GameId, name: &str, size: u64) -> Result<()> {
        write_source(&self.db(), id, (name, size))
    }

    /// The digests of the data files of every game on discs of `system` that was ever on
    /// the console.
    pub(crate) fn disc_games(
        &self,
        system: SystemId,
    ) -> Result<HashMap<GameId, HashSet<[u8; 32]>>> {
        let db = self.db();
        let mut statement = db.prepare(
            "SELECT game, sha256 FROM disc_files JOIN games ON games.id = disc_files.game
             WHERE games.system = ?1",
        )?;
        let rows = statement.query_map([system.as_str()], |row| {
            Ok((row.get::<_, String>(0)?, row.get(1)?))
        })?;
        let mut games: HashMap<GameId, HashSet<_>> = HashMap::new();
        for row in rows {
            let (game, digest) = row?;
            match game.parse() {
                Ok(id) => {
                    games.entry(id).or_default().insert(digest);
                }
                Err(error) => warn!(%error, "disc files of a game this version cannot represent"),
            }
        }
        Ok(games)
    }

    /// Records a game about to be moved into place, not installed yet.
    pub(crate) fn record_pending(&self, game: &Installed<'_>) -> Result<()> {
        let mut db = self.db();
        let transaction = db.transaction()?;
        write_game(&transaction, game)?;
        transaction.commit()?;
        Ok(())
    }

    /// Records the new content of an installed game and the file it came from, once
    /// `exchange` has put it in the place of the old. When either fails, `exchange` runs
    /// again to bring the old content back, and the record stays.
    pub(crate) fn replace(
        &self,
        game: &Installed<'_>,
        source: (&str, u64),
        exchange: impl Fn() -> io::Result<()>,
    ) -> Result<Game> {
        let mut db = self.db();
        let transaction = db.transaction()?;
        write_game(&transaction, game)?;
        write_source(&transaction, &game.id, source)?;
        exchange()?;
        if let Err(error) = sync_dir(&self.root.join("games"))
            .map_err(Error::from)
            .and_then(|()| Ok(transaction.commit()?))
        {
            exchange()?;
            return Err(error);
        }
        drop(db);
        self.game(&game.id)?
            .ok_or(Error::Database(rusqlite::Error::QueryReturnedNoRows))
    }

    /// Marks installed a game whose directory was moved into place, and records the file
    /// it came from.
    pub(crate) fn mark_installed(&self, id: &GameId, source: (&str, u64)) -> Result<Game> {
        let mut db = self.db();
        let transaction = db.transaction()?;
        transaction.execute(
            "UPDATE games SET installed = 1 WHERE id = ?1",
            [id.to_string()],
        )?;
        write_source(&transaction, id, source)?;
        transaction.commit()?;
        drop(db);
        self.game(id)?
            .ok_or(Error::Database(rusqlite::Error::QueryReturnedNoRows))
    }

    /// Completes what a crash interrupted: a row whose directory is in `games/` is
    /// installed, an installed row whose game file is gone is removed. Rows of a system
    /// this version does not know, and directories without a row (a lost database), are
    /// left as they are.
    fn reconcile(&self) -> Result<()> {
        let rows: Vec<(String, String, PathBuf, bool)> = {
            let db = self.db();
            let mut statement =
                db.prepare("SELECT id, system, extension, entry, installed FROM games")?;
            statement
                .query_map([], |row| {
                    let content = content_path(&row.get::<_, String>(2)?, row.get(3)?);
                    Ok((row.get(0)?, row.get(1)?, content, row.get(4)?))
                })?
                .collect::<Result<_, _>>()?
        };
        let mut recorded = HashSet::new();
        for (id, system, content, installed) in rows {
            recorded.insert(id.clone());
            if system.parse::<SystemId>().is_err() {
                continue;
            }
            let present = self.root.join("games").join(&id).join(content).is_file();
            if present != installed {
                info!(
                    game = id,
                    installed = present,
                    "completing an interrupted change"
                );
                self.db().execute(
                    "UPDATE games SET installed = ?2 WHERE id = ?1",
                    params![id, present],
                )?;
            }
        }
        for entry in fs::read_dir(self.root.join("games"))? {
            let name = entry?.file_name();
            if !name.to_str().is_some_and(|name| recorded.contains(name)) {
                warn!(?name, "game directory without a record; left in place");
            }
        }
        Ok(())
    }

    pub(crate) fn db(&self) -> MutexGuard<'_, Connection> {
        lock(&self.db)
    }

    /// A game from a row of [`GAME_COLUMNS`], or `None`, logged, for a row this version
    /// cannot represent (a system added by a newer version).
    fn game_of_row(&self, row: &Row<'_>) -> rusqlite::Result<Option<Game>> {
        let id: String = row.get("id")?;
        let system: String = row.get("system")?;
        let (Ok(id), Ok(system)) = (id.parse::<GameId>(), system.parse::<SystemId>()) else {
            warn!(game = id, system, "game row this version cannot represent");
            return Ok(None);
        };
        let dir = self.game_dir(&id);
        let extension: String = row.get("extension")?;
        let entry: Option<String> = row.get("entry")?;
        let cover: Option<String> = row.get("cover")?;
        let size: i64 = row.get("size")?;
        Ok(Some(Game {
            id,
            system,
            title: row.get("title")?,
            content_dir: entry.is_some().then(|| dir.join(CONTENT_DIR)),
            content: dir.join(content_path(&extension, entry)),
            cover: cover
                .as_deref()
                .and_then(ArtFormat::of_extension)
                .map(|art| dir.join(format!("cover.{}", art.extension()))),
            size: u64::try_from(size).unwrap_or(0),
            added: from_unix_seconds(row.get("added")?),
        }))
    }
}

/// Writes the row of a game, installed if it was, and the digests of its disc files.
fn write_game(db: &Connection, game: &Installed<'_>) -> Result<()> {
    let id = game.id.to_string();
    db.execute(
        "INSERT INTO games
             (id, system, title, extension, cover, size, added, entry, installed)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0)
         ON CONFLICT (id) DO UPDATE SET system = ?2, title = ?3, extension = ?4,
             cover = ?5, size = ?6, added = ?7, entry = ?8",
        params![
            id,
            game.system.as_str(),
            game.title,
            game.extension,
            game.cover.map(ArtFormat::extension),
            sql_size(game.size),
            unix_seconds(SystemTime::now()),
            game.entry,
        ],
    )?;
    db.execute("DELETE FROM disc_files WHERE game = ?1", [&id])?;
    for digest in game.disc_files {
        db.execute(
            "INSERT OR IGNORE INTO disc_files (game, sha256) VALUES (?1, ?2)",
            params![id, digest],
        )?;
    }
    Ok(())
}

/// Writes the name and size of a file that a game was imported from.
fn write_source(db: &Connection, id: &GameId, (name, size): (&str, u64)) -> Result<()> {
    db.execute(
        "INSERT OR REPLACE INTO sources (name, size, game) VALUES (?1, ?2, ?3)",
        params![name, sql_size(size), id.to_string()],
    )?;
    Ok(())
}

/// The path of the file the engine opens in its game's directory: `entry` below the
/// directory of a game of several files, the one file of any other.
fn content_path(extension: &str, entry: Option<String>) -> PathBuf {
    match entry {
        Some(entry) => Path::new(CONTENT_DIR).join(entry),
        None => format!("game.{extension}").into(),
    }
}

/// A history from a row of [`PLAY_COLUMNS`].
fn play_of_row(row: &Row<'_>) -> rusqlite::Result<Play> {
    let play_seconds: i64 = row.get("play_seconds")?;
    let last_played: Option<i64> = row.get("last_played")?;
    Ok(Play {
        favourite: row.get("favourite")?,
        play_time: Duration::from_secs(u64::try_from(play_seconds).unwrap_or(0)),
        last_played: last_played.map(from_unix_seconds),
    })
}

/// Panics abort the process, so a lock is never poisoned in practice.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Makes the entries of a directory durable.
pub(crate) fn sync_dir(dir: &Path) -> io::Result<()> {
    fs::File::open(dir)?.sync_all()
}

pub(crate) fn sql_size(size: u64) -> i64 {
    i64::try_from(size).unwrap_or(i64::MAX)
}

pub(crate) fn unix_seconds(time: SystemTime) -> i64 {
    time.duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
        })
}

pub(crate) fn from_unix_seconds(seconds: i64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(u64::try_from(seconds).unwrap_or(0))
}
