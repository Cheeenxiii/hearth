//! The games on the console: their files under the library directory and their record in
//! the library database.
//!
//! ```text
//! <root>/library.sqlite          the library database
//! <root>/library.sqlite.damaged-<n>  a database found damaged, set aside
//! <root>/games/<game id>/game.<extension>
//! <root>/games/<game id>/cover.<png|jpg>
//! <root>/incoming/               imports in progress, emptied when the library opens
//! ```
//!
//! A directory under `games/` is always a whole game. An import writes the game's row,
//! not installed, then moves the synced directory into `games/`, then marks the row
//! installed; a removal moves the directory out to `incoming/` and deletes it before
//! marking the row removed. [`Library::open`] completes either after a crash. Rows are
//! never deleted: a removed game keeps its title, which names its save, and its favourite
//! and play time, which come back if it is imported again, as its save does.

use std::collections::HashSet;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use hearth_games::{GameId, SystemId};
use rusqlite::{Connection, ErrorCode, OptionalExtension, Row, params};
use sha1::{Digest, Sha1};
use tracing::{info, warn};

use crate::catalog::Catalog;
use crate::cover::ArtFormat;
use crate::database;
use crate::format::{self, GameFormat};

const GAME_COLUMNS: &str =
    "id, system, title, extension, cover, size, added, favourite, play_seconds, last_played";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("library database: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("library files: {0}")]
    Io(#[from] io::Error),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// A game on the console.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Game {
    pub id: GameId,
    pub system: SystemId,
    pub title: String,
    /// The game file, as the engine's `{content}`.
    pub content: PathBuf,
    /// The cover image (PNG or JPEG), when the game came with one.
    pub cover: Option<PathBuf>,
    /// Size of the game file, in bytes.
    pub size: u64,
    pub added: SystemTime,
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
    pub cover: Option<ArtFormat>,
    pub size: u64,
}

/// The game library. Methods take `&self` and may be called from several threads: an
/// import runs on its own thread while the shell reads and updates games.
pub struct Library {
    root: PathBuf,
    catalog: PathBuf,
    db: Mutex<Connection>,
    /// Held for the whole of an import, so that imports never run concurrently.
    pub(crate) import_lock: Mutex<()>,
    /// Held while a game directory moves into or out of `games/` with its row, so that an
    /// import and a removal of the same game never interleave.
    pub(crate) commit_lock: Mutex<()>,
}

impl Library {
    /// Opens the library under `root`, creating it if needed; `catalog` is the directory
    /// of catalog files ([ADR 0018](../../../docs/adr/0018-game-library.md)). Clears
    /// imports interrupted by a crash and reconciles the database with the game files.
    /// Needs no free space when the library exists. Only one `Library` at a time can have
    /// a root open. Blocks on file I/O: call it off the UI thread.
    pub fn open(root: &Path, catalog: &Path) -> Result<Self> {
        fs::create_dir_all(root.join("games"))?;
        let incoming = root.join("incoming");
        fs::create_dir_all(&incoming)?;
        empty_dir(&incoming)?;

        let db = database::open(&root.join("library.sqlite"))?;
        let library = Self {
            root: root.to_owned(),
            catalog: catalog.to_owned(),
            db: Mutex::new(db),
            import_lock: Mutex::new(()),
            commit_lock: Mutex::new(()),
        };
        match library.reconcile() {
            Err(error) if is_storage_full(&error) => {
                warn!("storage full: an interrupted change is left to the next opening");
            }
            reconciled => reconciled?,
        }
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

    /// The title of a game the console had, installed or removed; it names the save of a
    /// removed game.
    pub fn last_known_title(&self, id: &GameId) -> Result<Option<String>> {
        Ok(self
            .db()
            .query_row(
                "SELECT title FROM games WHERE id = ?1",
                [id.to_string()],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Marks an installed game as a favourite or not. False when no such game is installed.
    pub fn set_favourite(&self, id: &GameId, favourite: bool) -> Result<bool> {
        let changed = self.db().execute(
            "UPDATE games SET favourite = ?2 WHERE id = ?1 AND installed = 1",
            params![id.to_string(), favourite],
        )?;
        Ok(changed == 1)
    }

    /// Adds a play session that ended at `ended` and lasted `length`. False when no such
    /// game is installed.
    pub fn record_session(&self, id: &GameId, ended: SystemTime, length: Duration) -> Result<bool> {
        let changed = self.db().execute(
            "UPDATE games SET play_seconds = play_seconds + ?2, last_played = ?3
             WHERE id = ?1 AND installed = 1",
            params![
                id.to_string(),
                i64::try_from(length.as_secs()).unwrap_or(i64::MAX),
                unix_seconds(ended)
            ],
        )?;
        Ok(changed == 1)
    }

    /// Removes a game from the console: its files are deleted, its record kept. Its save
    /// is not the library's and stays. False when no such game is installed. The files go
    /// first, so that a full storage has room for the record; a removal that fails after
    /// them is completed by calling this again or by the next opening.
    pub fn remove(&self, id: &GameId) -> Result<bool> {
        let _commit = lock(&self.commit_lock);
        if !self.is_installed(id)? {
            return Ok(false);
        }
        let removed = self.incoming_dir().join("removed");
        if removed.exists() {
            fs::remove_dir_all(&removed)?;
        }
        match fs::rename(self.game_dir(id), &removed) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
            _ => sync_dir(&self.root.join("games"))?,
        }
        match fs::remove_dir_all(&removed) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
        self.db().execute(
            "UPDATE games SET installed = 0 WHERE id = ?1",
            [id.to_string()],
        )?;
        Ok(true)
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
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
        self.db().execute(
            "INSERT OR REPLACE INTO sources (name, size, game) VALUES (?1, ?2, ?3)",
            params![name, sql_size(size), id.to_string()],
        )?;
        Ok(())
    }

    /// Records a game about to be moved into place, not installed yet, keeping the
    /// favourite and play time of an earlier installation.
    pub(crate) fn record_pending(&self, game: &Installed<'_>) -> Result<()> {
        self.record(game, SystemTime::now())
    }

    /// Writes the row of a game, not installed if it is new.
    fn record(&self, game: &Installed<'_>, added: SystemTime) -> Result<()> {
        self.db().execute(
            "INSERT INTO games (id, system, title, extension, cover, size, added, installed)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0)
             ON CONFLICT (id) DO UPDATE SET system = ?2, title = ?3, extension = ?4,
                 cover = ?5, size = ?6, added = ?7",
            params![
                game.id.to_string(),
                game.system.as_str(),
                game.title,
                game.extension,
                game.cover.map(ArtFormat::extension),
                sql_size(game.size),
                unix_seconds(added),
            ],
        )?;
        Ok(())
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
        transaction.execute(
            "INSERT OR REPLACE INTO sources (name, size, game) VALUES (?1, ?2, ?3)",
            params![source.0, sql_size(source.1), id.to_string()],
        )?;
        transaction.commit()?;
        drop(db);
        self.game(id)?
            .ok_or(Error::Database(rusqlite::Error::QueryReturnedNoRows))
    }

    /// Completes what a crash interrupted: a row whose directory is in `games/` is
    /// installed, an installed row whose game file is gone is removed. A directory without
    /// a row (a lost database) gets one when the catalog knows its game. Rows of a system
    /// this version does not know, and other directories, are left as they are.
    fn reconcile(&self) -> Result<()> {
        let mut rows: Vec<(String, String, String, bool)> = {
            let db = self.db();
            let mut statement = db.prepare("SELECT id, system, extension, installed FROM games")?;
            statement
                .query_map([], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                })?
                .collect::<Result<_, _>>()?
        };
        let recorded: HashSet<String> = rows.iter().map(|(id, ..)| id.clone()).collect();
        let mut catalog = Catalog::new(&self.catalog);
        for entry in fs::read_dir(self.root.join("games"))? {
            let entry = entry?;
            let name = entry.file_name();
            if name.to_str().is_some_and(|name| recorded.contains(name)) {
                continue;
            }
            let Some(id) = name.to_str().and_then(|name| name.parse::<GameId>().ok()) else {
                warn!(?name, "not a game directory; left in place");
                continue;
            };
            match Unrecorded::identify(&entry.path(), &mut catalog) {
                Ok(Some(game)) => {
                    let GameFormat { system, extension } = game.format;
                    self.record(
                        &Installed {
                            id,
                            system,
                            title: &game.title,
                            extension,
                            cover: game.cover,
                            size: game.size,
                        },
                        game.added,
                    )?;
                    rows.push((
                        id.to_string(),
                        system.as_str().to_owned(),
                        extension.to_owned(),
                        false,
                    ));
                }
                Ok(None) => warn!(%id, "unknown game without a record; left in place"),
                Err(error) => {
                    warn!(%id, %error, "cannot read a game without a record; left in place");
                }
            }
        }
        for (id, system, extension, installed) in rows {
            if system.parse::<SystemId>().is_err() {
                continue;
            }
            let present = self
                .root
                .join("games")
                .join(&id)
                .join(format!("game.{extension}"))
                .is_file();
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
        Ok(())
    }

    fn db(&self) -> MutexGuard<'_, Connection> {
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
        let cover: Option<String> = row.get("cover")?;
        let size: i64 = row.get("size")?;
        let play_seconds: i64 = row.get("play_seconds")?;
        let last_played: Option<i64> = row.get("last_played")?;
        Ok(Some(Game {
            id,
            system,
            title: row.get("title")?,
            content: dir.join(format!("game.{extension}")),
            cover: cover
                .as_deref()
                .and_then(ArtFormat::of_extension)
                .map(|art| dir.join(format!("cover.{}", art.extension()))),
            size: u64::try_from(size).unwrap_or(0),
            added: from_unix_seconds(row.get("added")?),
            favourite: row.get("favourite")?,
            play_time: Duration::from_secs(u64::try_from(play_seconds).unwrap_or(0)),
            last_played: last_played.map(from_unix_seconds),
        }))
    }
}

/// A game directory without a row, described from its files and the catalog.
struct Unrecorded {
    format: GameFormat,
    title: String,
    cover: Option<ArtFormat>,
    size: u64,
    /// When the game file was written.
    added: SystemTime,
}

impl Unrecorded {
    /// The game in `dir`, or `None` when the catalog does not know it: nothing else on
    /// the console holds its title.
    fn identify(dir: &Path, catalog: &mut Catalog) -> io::Result<Option<Self>> {
        let mut game = None;
        let mut cover = None;
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            match format::stem(name) {
                "game" => game = format::game_format(name).map(|format| (format, entry.path())),
                "cover" => cover = ArtFormat::of_name(name),
                _ => {}
            }
        }
        let Some((format, path)) = game else {
            return Ok(None);
        };
        let mut file = fs::File::open(path)?;
        let metadata = file.metadata()?;
        let Some(title) = catalog.title(format.system, &sha1(&mut file)?) else {
            return Ok(None);
        };
        Ok(Some(Self {
            format,
            title,
            cover,
            size: metadata.len(),
            added: metadata.modified()?,
        }))
    }
}

fn sha1(reader: &mut impl Read) -> io::Result<[u8; 20]> {
    let mut hasher = Sha1::new();
    let mut buffer = vec![0; 1 << 20];
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => return Ok(hasher.finalize().into()),
            Ok(read) => hasher.update(&buffer[..read]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}

/// Panics abort the process, so a lock is never poisoned in practice.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether the database could not grow because the storage is full.
fn is_storage_full(error: &Error) -> bool {
    matches!(error, Error::Database(error)
        if error.sqlite_error_code() == Some(ErrorCode::DiskFull))
}

/// Deletes everything in `dir`, keeping `dir`, whose recreation could need free space.
fn empty_dir(dir: &Path) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            fs::remove_dir_all(entry.path())?;
        } else {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

/// Makes the entries of a directory durable.
pub(crate) fn sync_dir(dir: &Path) -> io::Result<()> {
    fs::File::open(dir)?.sync_all()
}

fn sql_size(size: u64) -> i64 {
    i64::try_from(size).unwrap_or(i64::MAX)
}

fn unix_seconds(time: SystemTime) -> i64 {
    time.duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
        })
}

fn from_unix_seconds(seconds: i64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(u64::try_from(seconds).unwrap_or(0))
}
