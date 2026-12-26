//! Where games are kept: the console's own storage, and the drives that Hearth prepared
//! ([ADR 0057](../../../docs/adr/0057-games-on-a-second-drive.md)).
//!
//! ```text
//! <drive>/games/<game id>/   as on the console, but for the cover
//! <drive>/incoming/          copies in progress and removals
//! ```
//!
//! A drive holds games and nothing else: the records, the covers and the saves of its games
//! are on the console, and outlive it.

use std::collections::HashSet;
use std::fmt;
use std::fs::{self, File};
use std::io;
use std::os::fd::AsRawFd as _;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use hearth_games::{GameId, SystemId};
use rusqlite::{OptionalExtension, params};
use tracing::{info, warn};

use crate::import::STORAGE_RESERVE;
use crate::library::{Library, Result, decoded, lock, remove_tree, sql_size, sync_dir};

/// The UUID of the file system of a drive for games: its name in whatever port it is.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct GamesDriveId([u8; 16]);

#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[error("not the UUID of a file system")]
pub struct InvalidDriveId;

impl GamesDriveId {
    pub const fn from_bytes(id: [u8; 16]) -> Self {
        Self(id)
    }
}

impl FromStr for GamesDriveId {
    type Err = InvalidDriveId;

    fn from_str(text: &str) -> Result<Self, InvalidDriveId> {
        let groups: Vec<&str> = text.split('-').collect();
        if groups.iter().map(|group| group.len()).ne([8, 4, 4, 4, 12]) {
            return Err(InvalidDriveId);
        }
        let digits = groups.concat();
        let mut id = [0; 16];
        for (byte, digits) in id.iter_mut().zip(digits.as_bytes().as_chunks::<2>().0) {
            let digit = |digit: u8| (digit as char).to_digit(16).ok_or(InvalidDriveId);
            *byte = (digit(digits[0])? * 16 + digit(digits[1])?) as u8;
        }
        Ok(Self(id))
    }
}

impl fmt::Display for GamesDriveId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (at, byte) in self.0.iter().enumerate() {
            if matches!(at, 4 | 6 | 8 | 10) {
                f.write_str("-")?;
            }
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

/// Where a game is kept.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Default)]
pub enum Place {
    #[default]
    Console,
    Drive(GamesDriveId),
}

impl Place {
    /// Bytes that games leave free there. The room of saves is on the console only.
    pub fn reserve(self) -> u64 {
        match self {
            Self::Console => STORAGE_RESERVE,
            Self::Drive(_) => 0,
        }
    }
}

/// A drive that Hearth prepared for games, connected or not.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct GamesDrive {
    pub id: GamesDriveId,
    pub model: String,
    /// In bytes.
    pub size: u64,
    pub connected: bool,
}

/// The directories of a place that is there.
#[derive(Clone, Debug)]
pub(crate) struct Root {
    pub place: Place,
    pub path: PathBuf,
}

impl Root {
    pub(crate) fn games_dir(&self) -> PathBuf {
        self.path.join("games")
    }

    pub(crate) fn game_dir(&self, id: &GameId) -> PathBuf {
        self.games_dir().join(id.to_string())
    }

    pub(crate) fn incoming_dir(&self) -> PathBuf {
        self.path.join("incoming")
    }
}

/// A drive that is connected.
pub(crate) struct Mounted {
    path: PathBuf,
    /// Its root directory, which keeps its file system from being taken for another.
    root: File,
}

impl Mounted {
    /// Where it is; none once it went, whatever is mounted there since.
    fn path(&self) -> Option<&Path> {
        let there = fs::metadata(&self.path).ok()?;
        let root = self.root.metadata().ok()?;
        ((there.dev(), there.ino()) == (root.dev(), root.ino())).then_some(&self.path)
    }
}

/// The path of a directory that is open: it leads nowhere else, even once another drive is
/// mounted where it was.
fn opened(dir: &File) -> PathBuf {
    format!("/proc/self/fd/{}", dir.as_raw_fd()).into()
}

impl Library {
    /// The drives prepared for games, in the order of their ids.
    pub fn drives(&self) -> Result<Vec<GamesDrive>> {
        let connected: HashSet<_> = lock(&self.drives).keys().copied().collect();
        let db = self.db();
        let mut statement = db.prepare("SELECT id, model, size FROM drives ORDER BY id")?;
        let rows = statement.query_map([], |row| {
            decoded((|| {
                let id: String = row.get("id")?;
                let size: i64 = row.get("size")?;
                Ok((id, row.get("model")?, size))
            })())
        })?;
        let mut drives = Vec::new();
        for row in rows {
            let Some((id, model, size)) = row? else {
                continue;
            };
            let Ok(id) = id.parse() else {
                warn!(id, "a drive whose id does not decode");
                continue;
            };
            drives.push(GamesDrive {
                id,
                model,
                size: u64::try_from(size).unwrap_or(0),
                connected: connected.contains(&id),
            });
        }
        Ok(drives)
    }

    /// Records the drive prepared for games whose root directory is `root`, if it has yet to
    /// keep any; false when it holds some already.
    pub fn add_drive(
        &self,
        id: &GamesDriveId,
        root: &File,
        model: &str,
        size: u64,
    ) -> Result<bool> {
        if opened(root).join("games").try_exists()? {
            return Ok(false);
        }
        self.db().execute(
            "INSERT OR IGNORE INTO drives (id, model, size) VALUES (?1, ?2, ?3)",
            params![id.to_string(), model, sql_size(size)],
        )?;
        Ok(true)
    }

    /// The drive `id`, whose root directory is `root`, is mounted at `path`: its games can be
    /// played once what was cut short there is completed. False when the console did not
    /// prepare it, or has another connected with the same id.
    pub fn connect_drive(&self, id: &GamesDriveId, path: &Path, root: File) -> Result<bool> {
        let _commit = lock(&self.commit_lock);
        let known = self
            .db()
            .query_row(
                "SELECT 1 FROM drives WHERE id = ?1",
                [id.to_string()],
                |_| Ok(()),
            )
            .optional()?
            .is_some();
        if !known || lock(&self.drives).contains_key(id) {
            return Ok(false);
        }
        let dirs = Root {
            place: Place::Drive(*id),
            path: opened(&root),
        };
        for dir in [dirs.incoming_dir(), dirs.games_dir()] {
            fs::create_dir_all(&dir)?;
            // A link could lead to the console's own files, which would be deleted as leftovers.
            if !fs::symlink_metadata(&dir)?.is_dir() {
                return Err(io::Error::from(io::ErrorKind::NotADirectory).into());
            }
        }
        for entry in fs::read_dir(dirs.incoming_dir())? {
            remove_tree(&entry?.path())?;
        }
        self.reconcile_drive(id, &dirs)?;
        let path = path.to_owned();
        lock(&self.drives).insert(*id, Mounted { path, root });
        Ok(true)
    }

    /// The drive `id` went: its games stay in the library, out of reach.
    pub fn disconnect_drive(&self, id: &GamesDriveId) {
        lock(&self.drives).remove(id);
    }

    /// Forgets a drive that is not connected. Its games leave the library as
    /// [`Library::remove`] makes them, with their records, histories and saves kept. False
    /// when it is connected, or not known.
    pub fn forget_drive(&self, id: &GamesDriveId) -> Result<bool> {
        let _commit = lock(&self.commit_lock);
        if lock(&self.drives).contains_key(id) {
            return Ok(false);
        }
        let games = self.games_of_drive(id)?;
        {
            let mut db = self.db();
            let transaction = db.transaction()?;
            transaction.execute("DELETE FROM drive_games WHERE drive = ?1", [id.to_string()])?;
            let forgotten =
                transaction.execute("DELETE FROM drives WHERE id = ?1", [id.to_string()])?;
            transaction.commit()?;
            if forgotten == 0 {
                return Ok(false);
            }
        }
        for game in games {
            self.delete_cover(&game);
        }
        Ok(true)
    }

    /// The directories of `place`; none while its drive is away.
    pub(crate) fn root_of(&self, place: Place) -> Option<Root> {
        match place {
            Place::Console => Some(self.console()),
            Place::Drive(id) => {
                let path = lock(&self.drives).get(&id)?.path()?.to_owned();
                Some(Root { place, path })
            }
        }
    }

    pub(crate) fn console(&self) -> Root {
        Root {
            place: Place::Console,
            path: self.root().to_owned(),
        }
    }

    /// The directories of the console and of every drive that is connected.
    pub(crate) fn roots(&self) -> Vec<Root> {
        let drives: Vec<_> = lock(&self.drives)
            .iter()
            .filter_map(|(id, mounted)| {
                Some(Root {
                    place: Place::Drive(*id),
                    path: mounted.path()?.to_owned(),
                })
            })
            .collect();
        std::iter::once(self.console()).chain(drives).collect()
    }

    fn games_of_drive(&self, id: &GamesDriveId) -> Result<HashSet<GameId>> {
        let db = self.db();
        let mut statement = db.prepare("SELECT game FROM drive_games WHERE drive = ?1")?;
        let rows = statement.query_map([id.to_string()], |row| decoded(row.get::<_, String>(0)))?;
        let mut games = HashSet::new();
        for row in rows {
            games.extend(row?.and_then(|game| game.parse::<GameId>().ok()));
        }
        Ok(games)
    }

    /// Completes what was cut short on a drive: a game recorded there whose files are gone
    /// leaves the library, one whose files are there without a place gets it, and the
    /// directory of one that is elsewhere now is deleted. A directory without a record is
    /// left as it is.
    fn reconcile_drive(&self, id: &GamesDriveId, root: &Root) -> Result<()> {
        for game in self.games_of_drive(id)? {
            if !self.is_whole(&game, root)? {
                info!(%game, drive = %id, "the files of a game are gone from its drive");
                self.set_place(&game, None)?;
                self.delete_cover(&game);
                continue;
            }
            let program = self.game(&game)?;
            let program = program.filter(|game| game.system == SystemId::Native);
            if let Some(program) = program
                && let Err(error) = self.record_version(&program, root)
            {
                warn!(%game, %error, "cannot complete an interrupted update");
            }
        }
        for entry in fs::read_dir(root.games_dir())? {
            let name = entry?.file_name();
            let Some(game) = name.to_str().and_then(|name| name.parse::<GameId>().ok()) else {
                warn!(?name, drive = %id, "not a game directory; left in place");
                continue;
            };
            match self.place_of(&game)? {
                Some(place) if place == root.place => {}
                Some(_) => {
                    info!(%game, drive = %id, "deleting a game that is elsewhere now");
                    self.delete_game_dir(&game, root)?;
                }
                None if self.is_whole(&game, root)? => {
                    info!(%game, drive = %id, "completing an interrupted change");
                    self.set_place(&game, Some(root.place))?;
                }
                None => warn!(%game, drive = %id, "game without a record; left in place"),
            }
        }
        Ok(())
    }

    /// Moves the directory of a game out of the games of `root`, then deletes it. The caller
    /// holds `commit_lock`. Fails when the games of `root` are out of reach.
    pub(crate) fn delete_game_dir(&self, id: &GameId, root: &Root) -> io::Result<()> {
        fs::metadata(root.games_dir())?;
        let removed = root.incoming_dir().join("removed");
        remove_if_there(&removed)?;
        match fs::rename(root.game_dir(id), &removed) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
            Ok(()) => {
                sync_dir(&root.games_dir())?;
                remove_if_there(&removed)
            }
        }
    }
}

fn remove_if_there(path: &Path) -> io::Result<()> {
    match remove_tree(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}
