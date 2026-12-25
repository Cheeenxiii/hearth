//! The games on the console: their files under the player's data and their record in the
//! library database, with what each profile did with them.
//!
//! ```text
//! <data>/library/library.sqlite  the library database
//! <data>/library/library.sqlite.damaged-<n>  a database found damaged, set aside
//! <data>/library/library.sqlite.new  its replacement, complete, until it takes its place
//! <data>/library/games/<game id>/game.<extension>
//! <data>/library/games/<game id>/content/  the files of a game of several, or what a
//!                                           recipe installed, instead
//! <data>/library/games/<game id>/content/setup/  what a program prepared of the player's
//!                                                 files
//! <data>/library/games/<game id>/setup/  what the installer of a game wrote, instead
//! <data>/library/games/<game id>/additions.toml, previous/  what was added to a Windows
//!                                 game, as `crate::additions` describes
//! <data>/library/games/<game id>/cover.<png|jpg>
//! <data>/library/games/<game id>/sha1  SHA-1 of a game file the catalog did not know
//! <data>/library/covers/<game id>.<png|jpg>  of a game on a drive
//! <data>/library/incoming/       imports in progress and removals
//! <data>/saves/                  the saves, as `crate::saves` describes
//! ```
//!
//! A directory under `games/` is always a whole game. An import writes the game's row,
//! not installed, then moves the synced directory into `games/`, then marks the row
//! installed; a removal moves the directory out to `incoming/` and deletes it before
//! marking the row removed. [`Library::open`] completes either after a crash. A game
//! completed by a set of discs, a program that a recipe updates, or a Windows game that
//! something is added to, swaps its directory in one step, with its row in the same
//! transaction. Rows are never deleted: a removed game keeps its title, which names its
//! saves, and its favourites and play times, which come back if it is imported again, as
//! its saves do.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, Read};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use hearth_games::{GameId, ProfileId, SystemId};
use hearth_recipe::Kind;
use rusqlite::{Connection, OptionalExtension, Params, Row, params};
use sha1::{Digest, Sha1};
use tracing::{info, warn};

use crate::additions::WindowsGame;
use crate::catalog::{self, Catalog};
use crate::chd::DiscReader;
use crate::cover::{ArtFormat, PARTIAL_COVER};
use crate::database;
use crate::discs;
use crate::files::{self, DriveFolder, Found};
use crate::format::{self, GameFormat};
use crate::installers::InstallerRunner;
use crate::interrupt::Interrupt;
use crate::places::{GamesDriveId, Mounted, Place, Root};
use crate::preparation::Preparer;
use crate::profiles::{MAX_PROFILE_NAME, MAX_PROFILES};
use crate::programs;
use crate::tree::{self, Unreadable};
use crate::unpack::Unpacker;

/// The directory of the files of a game of several, in the game's own.
pub(crate) const CONTENT_DIR: &str = "content";

/// The directory of what the installer of a game wrote, in the game's own.
pub(crate) const SETUP_DIR: &str = "setup";

const GAME_COLUMNS: &str = "id, system, title, extension, entry, cover, size, added,
    EXISTS (SELECT 1 FROM setups WHERE game = id) AS is_setup,
    EXISTS (SELECT 1 FROM slow_games WHERE game = id) AS is_slow,
    installed, (SELECT drive FROM drive_games WHERE game = id) AS drive,
    (SELECT kind FROM programs WHERE game = id) AS program";

/// Whether the game of a row of `games` is on the console or on a drive.
pub(crate) const IN_LIBRARY: &str =
    "(installed = 1 OR EXISTS (SELECT 1 FROM drive_games WHERE game = games.id))";

const PLAY_COLUMNS: &str = "favourite, play_seconds, last_played";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("library database: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("library files: {0}")]
    Io(#[from] io::Error),
    #[error("the game is not in the library")]
    NotInLibrary,
    #[error("the drive of the game is away")]
    DriveAway,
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
    pub place: Place,
    /// None while the drive that has them is away.
    pub files: Option<GameFiles>,
    /// Whether an installer wrote them.
    pub installed: bool,
    /// What a native program is, according to its recipe.
    pub program: Option<Kind>,
    /// The cover image (PNG or JPEG), when the game came with one.
    pub cover: Option<PathBuf>,
    /// Size of the game's files, in bytes.
    pub size: u64,
    pub added: SystemTime,
    /// Whether the console did not keep up with it the last times it was played.
    pub slow: bool,
}

impl Game {
    /// Where its files are, an error while the drive that has them is away.
    pub fn reachable_files(&self) -> Result<&GameFiles> {
        self.files.as_ref().ok_or(Error::DriveAway)
    }

    pub fn is_app(&self) -> bool {
        self.program == Some(Kind::App)
    }
}

/// Where the files of a game are.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct GameFiles {
    /// The file the engine opens, its `{content}`.
    pub content: PathBuf,
    /// The directory of the files of a game of several, `content` among them.
    pub content_dir: Option<PathBuf>,
}

impl GameFiles {
    /// The numbers of the discs of a game of several, in the order its engine has them:
    /// those of their names, or 1, 2 and so on when their names give none. None for any
    /// other game.
    pub fn disc_numbers(&self) -> io::Result<Vec<u32>> {
        discs::numbers(&self.content)
    }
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
    /// Whether an installer wrote its files.
    pub is_setup: bool,
    pub cover: Option<ArtFormat>,
    pub size: u64,
    pub added: SystemTime,
    /// For a game on discs, the digests of its data files.
    pub disc_files: &'a [[u8; 32]],
    /// For what a recipe installed.
    pub program: Option<ProgramRecord>,
}

/// What the library keeps of a recipe that it installed.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct ProgramRecord {
    pub kind: Kind,
    /// Where the recipe came from.
    pub origin: String,
    pub revision: u64,
}

/// The game library. Methods take `&self` and may be called from several threads: an
/// import runs on its own thread while the shell reads and updates games.
pub struct Library {
    root: PathBuf,
    saves: PathBuf,
    catalog: PathBuf,
    /// The program that reads CHD files.
    pub(crate) disc_reader: PathBuf,
    pub(crate) installers: Option<Box<dyn InstallerRunner>>,
    pub(crate) unpacker: Option<Box<dyn Unpacker>>,
    pub(crate) preparer: Option<Box<dyn Preparer>>,
    db: Mutex<Connection>,
    /// Where each drive for games is mounted, of those that are connected.
    pub(crate) drives: Mutex<HashMap<GamesDriveId, Mounted>>,
    /// How many installers the player answered since the library was opened.
    pub(crate) answered: AtomicU64,
    /// The games whose files must stay, when they are known.
    pub(crate) open_games: Mutex<Option<HashSet<GameId>>>,
    /// Held for the whole of an import, so that imports never run concurrently.
    pub(crate) import_lock: Mutex<()>,
    /// An import runs.
    pub(crate) importing: AtomicBool,
    /// Bytes that it has still to copy.
    pub(crate) import_left: Mutex<(Place, u64)>,
    /// Held while a game directory moves into or out of `games/` with its row, so that an
    /// import and a removal of the same game, or of a save of it, never interleave.
    pub(crate) commit_lock: Mutex<()>,
    /// Held while save directories are created, measured or deleted, so that none is
    /// created for a profile being removed.
    pub(crate) saves_lock: Mutex<()>,
}

impl Library {
    /// Opens the library of the player's data directory `data`, creating it if needed;
    /// `catalog` is the directory of catalog files
    /// ([ADR 0018](../../../docs/adr/0018-game-library.md)), and `disc_reader` the program
    /// that runs [`read_disc`](crate::read_disc). Reconciles the database with
    /// the game files, completes the removal of profiles and saves, and recovers the
    /// profiles of saves without a record. What a crash left of an import or a removal
    /// waits for [`Library::clear_leftovers`]. Needs no free space when the library exists.
    /// Only one `Library` at a time can have a data directory open. Blocks on file I/O:
    /// call it off the UI thread.
    pub fn open(data: &Path, catalog: &Path, disc_reader: &Path) -> Result<Self> {
        let root = data.join("library");
        let saves = data.join("saves");
        fs::create_dir_all(root.join("games"))?;
        fs::create_dir_all(root.join("covers"))?;
        fs::create_dir_all(&saves)?;
        sync_dir(data)?;
        fs::create_dir_all(root.join("incoming"))?;

        let db = database::open(&root.join("library.sqlite"))?;
        let library = Self {
            root,
            saves,
            catalog: catalog.to_owned(),
            disc_reader: disc_reader.to_owned(),
            installers: None,
            unpacker: None,
            preparer: None,
            db: Mutex::new(db),
            drives: Mutex::default(),
            open_games: Mutex::new(Some(HashSet::new())),
            import_lock: Mutex::new(()),
            importing: AtomicBool::new(false),
            import_left: Mutex::default(),
            commit_lock: Mutex::new(()),
            answered: AtomicU64::new(0),
            saves_lock: Mutex::new(()),
        };
        library.reconcile()?;
        library.empty_removed_saves()?;
        library.complete_profile_removals()?;
        library.recover_profiles()?;
        library.report_unknown_saves()?;
        Ok(library)
    }

    /// The library with a way to run the installers of Windows games. Without one it offers
    /// none.
    pub fn with_installers(self, installers: impl InstallerRunner + 'static) -> Self {
        Self {
            installers: Some(Box::new(installers)),
            ..self
        }
    }

    /// The library with a way to unpack what recipes download. Without one it installs no
    /// recipe whose program is in an archive.
    pub fn with_unpacker(self, unpacker: impl Unpacker + 'static) -> Self {
        Self {
            unpacker: Some(Box::new(unpacker)),
            ..self
        }
    }

    /// The library with a way to prepare the player's files. Without one it installs no
    /// recipe that has a preparation.
    pub fn with_preparer(self, preparer: impl Preparer + 'static) -> Self {
        Self {
            preparer: Some(Box::new(preparer)),
            ..self
        }
    }

    /// The games of the library, those of a drive that is away included, in no particular
    /// order.
    pub fn games(&self) -> Result<Vec<Game>> {
        let db = self.db();
        let mut statement = db.prepare(&format!(
            "SELECT {GAME_COLUMNS} FROM games WHERE {IN_LIBRARY}"
        ))?;
        let rows = statement.query_map([], |row| decoded(self.game_of_row(row)))?;
        let mut games = Vec::new();
        for row in rows {
            games.extend(row?.flatten());
        }
        Ok(games)
    }

    /// A game of the library.
    pub fn game(&self, id: &GameId) -> Result<Option<Game>> {
        Ok(self
            .db()
            .query_row(
                &format!("SELECT {GAME_COLUMNS} FROM games WHERE id = ?1 AND {IN_LIBRARY}"),
                [id.to_string()],
                |row| decoded(self.game_of_row(row)),
            )
            .optional()?
            .flatten()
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
            Ok((decoded(row.get::<_, String>("game"))?, play_of_row(row)?))
        })?;
        let mut history = HashMap::new();
        for row in rows {
            let (Some(game), play) = row? else {
                continue;
            };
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
            &format!(
                "INSERT INTO plays (profile, game, favourite)
                 SELECT profiles.id, games.id, ?3 FROM profiles, games
                 WHERE profiles.id = ?1 AND removed = 0 AND games.id = ?2 AND {IN_LIBRARY}
                 ON CONFLICT (profile, game) DO UPDATE SET favourite = excluded.favourite"
            ),
            params![profile.to_string(), id.to_string(), favourite],
        )
    }

    /// Adds a play session of `profile` that ended at `ended` and lasted `length`, and
    /// returns the profile's new history of the game. `None` when no such game is installed
    /// or the console has no such profile. An app has the date and no play time.
    pub fn record_session(
        &self,
        profile: &ProfileId,
        id: &GameId,
        ended: SystemTime,
        length: Duration,
    ) -> Result<Option<Play>> {
        self.write_play(
            &format!(
                "INSERT INTO plays (profile, game, play_seconds, last_played)
                 SELECT profiles.id, games.id,
                     CASE (SELECT kind FROM programs WHERE game = games.id)
                         WHEN 'app' THEN 0 ELSE ?3 END,
                     ?4
                 FROM profiles, games
                 WHERE profiles.id = ?1 AND removed = 0 AND games.id = ?2 AND {IN_LIBRARY}
                 ON CONFLICT (profile, game) DO UPDATE SET
                     play_seconds = play_seconds + excluded.play_seconds,
                     last_played = excluded.last_played"
            ),
            params![
                profile.to_string(),
                id.to_string(),
                i64::try_from(length.as_secs()).unwrap_or(i64::MAX),
                unix_seconds(ended)
            ],
        )
    }

    /// Records whether the console does not keep up with a game.
    pub fn set_slow(&self, id: &GameId, slow: bool) -> Result<()> {
        let change = if slow {
            "INSERT INTO slow_games (game) SELECT id FROM games WHERE id = ?1
             ON CONFLICT DO NOTHING"
        } else {
            "DELETE FROM slow_games WHERE game = ?1"
        };
        self.db().execute(change, [id.to_string()])?;
        Ok(())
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

    /// Removes a game from the library: its files are deleted. Its record and every
    /// profile's save and history of it are kept. False when there is no such game, and an
    /// error when its drive is away. The files go first, so that a full storage has room for the record; a removal that fails
    /// after them is completed by calling this again or by the next opening.
    ///
    /// `on_end` gets the result before an import can bring the game back: its reports and
    /// those of [`Library::import`] come in the order of what they report.
    pub fn remove(&self, id: &GameId, on_end: impl FnOnce(&Result<bool>)) -> Result<bool> {
        let _commit = lock(&self.commit_lock);
        let removed = self.uninstall(id);
        on_end(&removed);
        removed
    }

    fn uninstall(&self, id: &GameId) -> Result<bool> {
        if !self.is_in_library(id)? {
            return Ok(false);
        }
        let place = self.place_of(id)?.unwrap_or_default();
        let root = self.root_of(place).ok_or(Error::DriveAway)?;
        self.delete_game_dir(id, &root)?;
        self.set_place(id, None)?;
        self.delete_cover(id);
        Ok(true)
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

    /// Whether a file of this name and size was imported before as a game whose files are
    /// there, or is in one of `windows_games`. One that something newer replaced for good is
    /// not.
    pub(crate) fn has_source(
        &self,
        name: &str,
        size: u64,
        windows_games: &[WindowsGame],
    ) -> Result<bool> {
        if windows_games.iter().any(|game| game.has_file(name, size)) {
            return Ok(true);
        }
        let game = self
            .db()
            .query_row(
                "SELECT game FROM sources WHERE name = ?1 AND size = ?2",
                params![name, sql_size(size)],
                |row| decoded(row.get::<_, String>(0)),
            )
            .optional()?
            .flatten();
        match game.and_then(|id| id.parse().ok()) {
            Some(id) => {
                let changed = windows_games.iter().find(|game| game.game.id == id);
                Ok(self.has_files(&id)? && changed.is_none_or(|game| game.has(&id)))
            }
            None => Ok(false),
        }
    }

    /// Whether a game is in the library. One whose row does not decode is not: importing it
    /// again writes its row anew.
    pub(crate) fn is_in_library(&self, id: &GameId) -> Result<bool> {
        Ok(self.game(id)?.is_some())
    }

    /// Whether a game is in the library, and its files can be reached.
    pub(crate) fn has_files(&self, id: &GameId) -> Result<bool> {
        Ok(self.game(id)?.is_some_and(|game| game.files.is_some()))
    }

    /// Where the files of a game are recorded to be.
    pub(crate) fn place_of(&self, id: &GameId) -> Result<Option<Place>> {
        Ok(self
            .db()
            .query_row(
                &format!("SELECT {GAME_COLUMNS} FROM games WHERE id = ?1"),
                [id.to_string()],
                |row| decoded(place_of_row(row)),
            )
            .optional()?
            .flatten()
            .flatten())
    }

    /// What the recipe of a program was, whether it is still installed or not.
    pub(crate) fn program_record(&self, id: &GameId) -> Result<Option<ProgramRecord>> {
        let record = |row: &Row<'_>| {
            Ok(ProgramRecord {
                kind: kind_of(&row.get::<_, String>("kind")?),
                origin: row.get("origin")?,
                revision: row.get::<_, i64>("revision")?.cast_unsigned(),
            })
        };
        Ok(self
            .db()
            .query_row(
                "SELECT kind, origin, revision FROM programs WHERE game = ?1",
                [id.to_string()],
                |row| decoded(record(row)),
            )
            .optional()?
            .flatten())
    }

    /// Makes the record of a program under `root` that of the version in its directory: an
    /// update cut short may have put it there, and a damaged database may have lost it.
    pub(crate) fn record_version(&self, game: &Game, root: &Root) -> Result<()> {
        let Some((recipe, cover)) = self.program_in(game.id, root) else {
            return Ok(());
        };
        let known = self.program_record(&game.id)?;
        let installed = programs::of_recipe(game.id, &recipe, cover, game.added);
        let known_cover = game.cover.as_deref().and_then(ArtFormat::of_path);
        let is_whole = known.as_ref().is_some_and(|known| {
            (known.kind, known.revision) == (recipe.kind, recipe.revision)
                && game.title == installed.title
                && known_cover == cover
        });
        if is_whole {
            return Ok(());
        }
        info!(game = %game.id, revision = recipe.revision, "recording a program again");
        let program = installed.program.map(|program| ProgramRecord {
            origin: known.map_or(program.origin, |known| known.origin),
            ..program
        });
        let content = root.game_dir(&game.id).join(CONTENT_DIR);
        self.record(&Installed {
            size: tree::measure(&content, Unreadable::Fail)?.bytes,
            program,
            ..programs::of_recipe(game.id, &recipe, cover, game.added)
        })
    }

    pub(crate) fn set_place(&self, id: &GameId, place: Option<Place>) -> Result<()> {
        let mut db = self.db();
        let transaction = db.transaction()?;
        write_place(&transaction, id, place)?;
        transaction.commit()?;
        Ok(())
    }

    /// Where the files of a game are recorded to be, if they are under `root`.
    pub(crate) fn files_under(&self, id: &GameId, root: &Root) -> Result<Option<GameFiles>> {
        Ok(self
            .db()
            .query_row(
                &format!("SELECT {GAME_COLUMNS} FROM games WHERE id = ?1"),
                [id.to_string()],
                |row| decoded(files_of_row(row, &root.game_dir(id))),
            )
            .optional()?
            .flatten())
    }

    /// Whether the files of a game are under `root`, by the one that its engine opens.
    pub(crate) fn is_whole(&self, id: &GameId, root: &Root) -> Result<bool> {
        let Some(files) = self.files_under(id, root)? else {
            return Ok(false);
        };
        match fs::metadata(files.content) {
            Ok(content) => Ok(content.is_file()),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                Ok(false)
            }
            Err(error) => Err(error.into()),
        }
    }

    /// Where the cover of a game on a drive is.
    pub(crate) fn cover_path(&self, id: &GameId, art: ArtFormat) -> PathBuf {
        self.root
            .join("covers")
            .join(format!("{id}.{}", art.extension()))
    }

    /// Deletes the cover of a game that left its drive, and what a power cut left of a
    /// copy of it. One that stays is deleted when the library next opens.
    pub(crate) fn delete_cover(&self, id: &GameId) {
        self.delete_other_covers(id, None);
    }

    /// As [`Library::delete_cover`], but leaves the cover in the format `kept`.
    pub(crate) fn delete_other_covers(&self, id: &GameId, kept: Option<ArtFormat>) {
        let formats = [ArtFormat::Png, ArtFormat::Jpeg].into_iter();
        let covers = formats
            .filter(|art| Some(*art) != kept)
            .map(|art| self.cover_path(id, art));
        let partial = self
            .cover_path(id, ArtFormat::Png)
            .with_extension(PARTIAL_COVER);
        for path in covers.chain([partial]) {
            match fs::remove_file(&path) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => {
                    warn!(path = %path.display(), %error, "cannot delete a cover");
                }
                _ => {}
            }
        }
    }

    /// Records the source of a game already installed.
    pub(crate) fn add_source(&self, id: &GameId, name: &str, size: u64) -> Result<()> {
        write_source(&self.db(), id, (name, size))
    }

    /// The digests of the data files of every game on discs that was ever on the console,
    /// but for the games whose record of them is lost or damaged. A game of one disc needs
    /// none when it has one data file, whose digest is its id.
    pub(crate) fn disc_games(&self) -> Result<Vec<(GameId, HashSet<[u8; 32]>)>> {
        let db = self.db();
        let mut statement = db.prepare(
            "SELECT id, digests FROM games LEFT JOIN disc_files ON game = id
             WHERE system = ?1 AND (digests IS NOT NULL OR extension <> ?2)",
        )?;
        let rows =
            statement.query_map([discs::SYSTEM.as_str(), GameFormat::SET.extension], |row| {
                decoded(row.get::<_, String>(0).and_then(|id| {
                    let digests: Option<Vec<u8>> = row.get(1)?;
                    Ok((id, digests))
                }))
            })?;
        let mut games = Vec::new();
        for row in rows {
            let Some((id, digests)) = row? else {
                continue;
            };
            let Ok(id) = id.parse::<GameId>() else {
                warn!(id, "disc game this version cannot represent");
                continue;
            };
            let files = match digests.as_deref().map(<[u8]>::as_chunks) {
                None => HashSet::from([*id.as_bytes()]),
                Some((digests @ [_, ..], [])) => digests.iter().copied().collect(),
                Some(_) => {
                    warn!(%id, "damaged record of the files of a disc game");
                    continue;
                }
            };
            games.push((id, files));
        }
        Ok(games)
    }

    /// Writes the row of a game, not installed if it is new.
    pub(crate) fn record(&self, game: &Installed<'_>) -> Result<()> {
        let mut db = self.db();
        let transaction = db.transaction()?;
        write_game(&transaction, game)?;
        transaction.commit()?;
        Ok(())
    }

    /// Records the new content of an installed game, and with `note` where it comes from,
    /// once `exchange` has put it in the place of the old. When either fails, `exchange`
    /// runs again to bring the old content back, and the record stays.
    pub(crate) fn replace(
        &self,
        game: &Installed<'_>,
        note: impl FnOnce(&Connection) -> Result<()>,
        root: &Root,
        exchange: impl Fn() -> io::Result<()>,
    ) -> Result<Game> {
        let mut db = self.db();
        let transaction = db.transaction()?;
        write_game(&transaction, game)?;
        note(&transaction)?;
        exchange()?;
        if let Err(error) = sync_dir(&root.games_dir())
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

    /// Records a game whose directory was moved to its place, and the file it came from.
    pub(crate) fn install_at(
        &self,
        game: &Installed<'_>,
        place: Place,
        source: Option<(&str, u64)>,
    ) -> Result<Game> {
        let mut db = self.db();
        let transaction = db.transaction()?;
        write_game(&transaction, game)?;
        write_place(&transaction, &game.id, Some(place))?;
        if let Some(source) = source {
            write_source(&transaction, &game.id, source)?;
        }
        transaction.commit()?;
        drop(db);
        self.game(&game.id)?
            .ok_or(Error::Database(rusqlite::Error::QueryReturnedNoRows))
    }

    /// Completes what a crash interrupted: a row whose directory is in `games/` is
    /// installed, unless the game is on a drive, whose copy here then goes; an installed
    /// row whose game file is gone is removed. A directory without
    /// a row that decodes (a lost or damaged database) gets one when the catalog knows its
    /// game. Rows of a system this version does not know, and other directories, are left
    /// as they are. A change that cannot be written, as on a full storage, is logged and
    /// left to the next opening, and does not hold back the others.
    fn reconcile(&self) -> Result<()> {
        // A version that knows no drive imported them again: their drive has a leftover.
        self.db().execute(
            "DELETE FROM drive_games WHERE game IN (SELECT id FROM games WHERE installed = 1)",
            [],
        )?;
        let console = self.console();
        for game in self.games()? {
            if game.place == Place::Console
                && let Err(error) = self.record_state(&game, &console)
            {
                warn!(game = %game.id, %error, "cannot complete an interrupted change");
            }
        }
        let mut recorded: HashSet<String> = HashSet::new();
        let mut interrupted = Vec::new();
        let mut programs = Vec::new();
        let mut moved = Vec::new();
        {
            let db = self.db();
            let mut statement = db.prepare(&format!("SELECT {GAME_COLUMNS} FROM games"))?;
            let mut rows = statement.query([])?;
            while let Some(row) = rows.next()? {
                let Some(game) = decoded(self.game_of_row(row))? else {
                    continue;
                };
                recorded.insert(row.get("id")?);
                let Some(game) = game else {
                    continue;
                };
                let dir = console.game_dir(&game.id);
                if let Place::Drive(_) = game.place {
                    if dir.exists() {
                        moved.push(game.id);
                    }
                    continue;
                }
                let present = files_of_row(row, &dir)?.content.is_file();
                if present && game.system == SystemId::Native {
                    programs.push(game.clone());
                }
                if decoded(row.get("installed"))? != Some(present) {
                    interrupted.push((game.id, present));
                }
            }
        }
        for (id, present) in interrupted {
            info!(game = %id, installed = present, "completing an interrupted change");
            if let Err(error) = self.set_place(&id, present.then_some(Place::Console)) {
                warn!(game = %id, %error, "cannot complete an interrupted change");
            }
        }
        for program in programs {
            if let Err(error) = self.record_version(&program, &console) {
                warn!(game = %program.id, %error, "cannot complete an interrupted update");
            }
        }
        for id in moved {
            info!(game = %id, "deleting what is left of a game that is on a drive");
            if let Err(error) = self.delete_game_dir(&id, &console) {
                warn!(game = %id, %error, "cannot delete what is left of a game");
            }
        }
        self.delete_stray_covers()?;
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
            match self.record_again(id, &entry.path(), &mut catalog) {
                Ok(true) => info!(%id, "game without a record recorded again"),
                Ok(false) => warn!(%id, "unknown game without a record; left in place"),
                Err(error) => {
                    warn!(%id, %error, "cannot record a game without a record; left in place");
                }
            }
        }
        Ok(())
    }

    /// Records as installed the game in `dir`, which has no row. False when neither a recipe
    /// nor the catalog tells what it is.
    fn record_again(&self, id: GameId, dir: &Path, catalog: &mut Catalog) -> Result<bool> {
        if let Some((recipe, cover)) = self.program_in(id, &self.console()) {
            self.record(&Installed {
                size: tree::measure(&dir.join(CONTENT_DIR), Unreadable::Fail)?.bytes,
                ..programs::of_recipe(id, &recipe, cover, fs::metadata(dir)?.modified()?)
            })?;
            self.set_place(&id, Some(Place::Console))?;
            return Ok(true);
        }
        let Some(game) = Unrecorded::identify(dir, catalog, &self.disc_reader)? else {
            return Ok(false);
        };
        self.record(&Installed {
            id,
            system: game.format.system,
            title: &game.title,
            extension: game.format.extension,
            entry: None,
            is_setup: false,
            cover: game.cover,
            size: game.size,
            added: game.added,
            disc_files: &[],
            program: None,
        })?;
        self.set_place(&id, Some(Place::Console))?;
        Ok(true)
    }

    /// Deletes the covers of games that are on no drive.
    fn delete_stray_covers(&self) -> Result<()> {
        for entry in fs::read_dir(self.root.join("covers"))? {
            let name = entry?.file_name();
            let id = name.to_str().map(format::stem).map(str::parse::<GameId>);
            let Some(Ok(id)) = id else {
                warn!(?name, "not a cover; left in place");
                continue;
            };
            if !matches!(self.place_of(&id)?, Some(Place::Drive(_))) {
                self.delete_cover(&id);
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
        let place = place_of_row(row)?.unwrap_or_default();
        let dir = self.root_of(place).map(|root| root.game_dir(&id));
        let cover: Option<String> = row.get("cover")?;
        let cover = cover.as_deref().and_then(ArtFormat::of_extension);
        let size: i64 = row.get("size")?;
        Ok(Some(Game {
            id,
            system,
            title: row.get("title")?,
            place,
            files: match &dir {
                Some(dir) => Some(files_of_row(row, dir)?),
                None => None,
            },
            installed: row.get("is_setup")?,
            program: row
                .get::<_, Option<String>>("program")?
                .as_deref()
                .map(kind_of),
            cover: cover.and_then(|art| match place {
                Place::Console => Some(dir?.join(art.file_name())),
                Place::Drive(_) => Some(self.cover_path(&id, art)),
            }),
            size: u64::try_from(size).unwrap_or(0),
            added: from_unix_seconds(row.get("added")?),
            slow: row.get("is_slow")?,
        }))
    }
}

/// The kind of a program by its name in the table `programs`.
fn kind_of(name: &str) -> Kind {
    match name {
        "app" => Kind::App,
        _ => Kind::Game,
    }
}

/// The files of a game from a row of [`GAME_COLUMNS`], its directory being `dir`.
fn files_of_row(row: &Row<'_>, dir: &Path) -> rusqlite::Result<GameFiles> {
    let extension: String = row.get("extension")?;
    let entry: Option<String> = row.get("entry")?;
    let files = dir.join(if row.get("is_setup")? {
        SETUP_DIR
    } else {
        CONTENT_DIR
    });
    Ok(match entry {
        Some(entry) => GameFiles {
            content: files.join(entry),
            content_dir: Some(files),
        },
        None => GameFiles {
            content: dir.join(format!("game.{extension}")),
            content_dir: None,
        },
    })
}

/// Where the game of a row of [`GAME_COLUMNS`] is. The console's own copy counts when a
/// drive has one too.
fn place_of_row(row: &Row<'_>) -> rusqlite::Result<Option<Place>> {
    if row.get("installed")? {
        return Ok(Some(Place::Console));
    }
    let drive: Option<String> = row.get("drive")?;
    Ok(drive.and_then(|id| id.parse().ok()).map(Place::Drive))
}

/// Writes where a game is: in one place, or in none.
fn write_place(db: &Connection, id: &GameId, place: Option<Place>) -> Result<()> {
    let id = id.to_string();
    db.execute("DELETE FROM drive_games WHERE game = ?1", [&id])?;
    db.execute(
        "UPDATE games SET installed = ?2 WHERE id = ?1",
        params![id, place == Some(Place::Console)],
    )?;
    if let Some(Place::Drive(drive)) = place {
        db.execute(
            "INSERT INTO drive_games (game, drive) VALUES (?1, ?2)",
            params![id, drive.to_string()],
        )?;
    }
    Ok(())
}

/// Writes the row of a game, installed if it was, whether an installer wrote its files, and
/// the digests of its disc files.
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
            unix_seconds(game.added),
            game.entry,
        ],
    )?;
    db.execute("DELETE FROM setups WHERE game = ?1", [&id])?;
    if game.is_setup {
        db.execute("INSERT INTO setups (game) VALUES (?1)", [&id])?;
    }
    db.execute("DELETE FROM programs WHERE game = ?1", [&id])?;
    if let Some(program) = &game.program {
        db.execute(
            "INSERT INTO programs (game, kind, origin, revision) VALUES (?1, ?2, ?3, ?4)",
            params![
                id,
                program.kind.as_str(),
                program.origin,
                program.revision.cast_signed()
            ],
        )?;
    }
    db.execute("DELETE FROM disc_files WHERE game = ?1", [&id])?;
    if !game.disc_files.is_empty() {
        db.execute(
            "INSERT INTO disc_files (game, digests) VALUES (?1, ?2)",
            params![id, game.disc_files.as_flattened()],
        )?;
    }
    Ok(())
}

/// Writes the name and size of a file that a game was imported from.
pub(crate) fn write_source(db: &Connection, id: &GameId, (name, size): (&str, u64)) -> Result<()> {
    db.execute(
        "INSERT OR REPLACE INTO sources (name, size, game) VALUES (?1, ?2, ?3)",
        params![name, sql_size(size), id.to_string()],
    )?;
    Ok(())
}

/// A history from a row of [`PLAY_COLUMNS`]. A value that does not decode counts as none.
fn play_of_row(row: &Row<'_>) -> rusqlite::Result<Play> {
    let play_seconds: i64 = decoded(row.get("play_seconds"))?.unwrap_or_default();
    let last_played: Option<i64> = decoded(row.get("last_played"))?.flatten();
    Ok(Play {
        favourite: decoded(row.get("favourite"))?.unwrap_or_default(),
        play_time: Duration::from_secs(u64::try_from(play_seconds).unwrap_or(0)),
        last_played: last_played.map(from_unix_seconds),
    })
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
    /// the console holds its title. Its SHA-1 is then kept beside it, so that later
    /// openings look it up in the catalog, which an update may have changed, without
    /// reading the whole file again.
    fn identify(dir: &Path, catalog: &mut Catalog, disc_reader: &Path) -> io::Result<Option<Self>> {
        let mut game = None;
        let mut cover = None;
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            match format::stem(name) {
                "game" => game = format::file_type(name).map(|kind| (kind, name.to_owned())),
                "cover" => cover = ArtFormat::of_name(name),
                _ => {}
            }
        }
        let Some((kind, name)) = game else {
            return Ok(None);
        };
        let path = dir.join(&name);
        let found = Found::on_drive(path.clone(), &fs::metadata(&path)?);
        let interrupt = Interrupt::new();
        let mut folder = DriveFolder::new(
            dir.to_owned(),
            DiscReader {
                program: disc_reader,
                interrupt: &interrupt,
            },
        );
        let format = match files::of_game(kind, &name, &found, &mut folder) {
            Ok((format, _)) => format,
            Err(error) => {
                warn!(path = %dir.display(), %error, "cannot tell the system of a game");
                return Ok(None);
            }
        };
        let mut file = fs::File::open(path)?;
        let metadata = file.metadata()?;
        let kept = dir.join("sha1");
        let known = fs::read(&kept).ok().and_then(|sha1| sha1.try_into().ok());
        let sha1 = match known {
            Some(sha1) => sha1,
            None => sha1(&mut file)?,
        };
        let Some(title) = catalog.title(format.system, &sha1) else {
            if known.is_none()
                && let Err(error) = fs::write(&kept, sha1)
            {
                warn!(%error, "cannot keep the SHA-1 of an unknown game");
            }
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

fn sha1(reader: &mut impl Read) -> io::Result<catalog::Sha1> {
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

/// A value read from a row, or `None`, logged, when it does not decode: SQLite does not
/// notice damage to the content of a row.
pub(crate) fn decoded<T>(value: rusqlite::Result<T>) -> rusqlite::Result<Option<T>> {
    match value {
        Err(
            error @ (rusqlite::Error::FromSqlConversionFailure(..)
            | rusqlite::Error::InvalidColumnType(..)
            | rusqlite::Error::IntegralValueOutOfRange(..)
            | rusqlite::Error::Utf8Error(..)),
        ) => {
            warn!(%error, "damaged value in the library database");
            Ok(None)
        }
        value => value.map(Some),
    }
}

/// Deletes a directory with everything it holds, even folders that nobody may open, such as
/// those an installation leaves when it is ended, and folders too deep to be walked.
pub(crate) fn remove_tree(dir: &Path) -> io::Result<()> {
    match fs::remove_dir_all(dir) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            flatten(dir)?;
            fs::remove_dir_all(dir)
        }
        removed => removed,
    }
}

/// Moves every folder of a tree to its root, and gives its owner access to it.
fn flatten(root: &Path) -> io::Result<()> {
    let mut places = (0u64..).map(|number| root.join(number.to_string()));
    let mut folders = open_folders(root)?;
    while let Some(folder) = folders.pop() {
        for inner in open_folders(&folder)? {
            let is_free = |place: &PathBuf| fs::symlink_metadata(place).is_err();
            let place = places.find(is_free).ok_or(io::ErrorKind::StorageFull)?;
            fs::rename(inner, &place)?;
            folders.push(place);
        }
    }
    Ok(())
}

/// The folders in `dir`, to all of which their owner gets access.
fn open_folders(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let open = |dir: &Path| fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    open(dir)?;
    let mut folders = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            open(&entry.path())?;
            folders.push(entry.path());
        }
    }
    Ok(folders)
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
