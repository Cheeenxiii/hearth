//! What was added to a Windows game since it was imported, and its previous version
//! ([ADR 0055](../../../docs/adr/0055-updates-and-add-ons-of-imported-games.md#one-state-and-the-previous-one)).
//!
//! ```text
//! games/<game id>/additions.toml  what the files of the game are
//! games/<game id>/previous/       the files before the last import that changed them, and
//!                                  their own additions.toml
//! ```
//!
//! The files that both versions have are links to the same ones, which nothing ever writes.
//! A step makes a whole directory for the game, which changes places with the one there.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Write as _};
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use hearth_games::{GameId, SystemId, is_storable};
use rusqlite::{Connection, OptionalExtension as _};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::cover::ArtFormat;
use crate::import::Staging;
use crate::library::{
    CONTENT_DIR, Error, Game, GameFiles, Installed, Library, Result, SETUP_DIR, decoded,
    from_unix_seconds, lock, remove_tree, sync_dir, unix_seconds,
};
use crate::overlay;
use crate::places::Root;
use crate::windows;

const FILE: &str = "additions.toml";
const FORMAT: u32 = 1;

/// The directory of the previous version, in the game's own.
const PREVIOUS_DIR: &str = "previous";

/// The staging directories of going back.
const STAGING: &str = "previous";

/// The previous version, until it is deleted.
const DELETED: &str = "deleted";

/// What was added to a game, for its details.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub struct Additions {
    /// The version that the game gives itself, if it does.
    pub version: Option<String>,
    /// The oldest first.
    pub added: Vec<Addition>,
    pub previous: Option<PreviousVersion>,
}

/// A patch, an extension or a newer version added to a game.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Addition {
    pub name: String,
    pub version: Option<String>,
    pub added: SystemTime,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PreviousVersion {
    pub version: Option<String>,
    /// Bytes that deleting it frees.
    pub size: u64,
}

/// Why a game was left as it was.
#[derive(Debug, thiserror::Error)]
pub enum Unchanged {
    #[error("the game is open")]
    Open,
    #[error("the game has no previous version")]
    NoPrevious,
    #[error("a newer version of Hearth changed the game")]
    NeedsNewerHearth,
    #[error(transparent)]
    Library(#[from] Error),
}

impl From<io::Error> for Unchanged {
    fn from(error: io::Error) -> Self {
        Self::Library(error.into())
    }
}

/// What the files of a game are.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub(crate) struct State {
    format: u32,
    /// The digest of what was imported first, or since took the place of all of it, when it
    /// is not the id of the game.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// As registered for Windows' list of programs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The game's own folder, below all that its installer wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// The program that starts it.
    pub program: String,
    pub size: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub additions: Vec<Added>,
}

/// An addition, as a [`State`] has it.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub(crate) struct Added {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// In seconds since 1970.
    pub added: i64,
    /// The name and size that its file had on the drive.
    pub file: String,
    pub size: u64,
    pub digest: String,
}

impl State {
    /// That of a game just imported.
    pub(crate) fn new(program: String, size: u64) -> Self {
        Self {
            format: FORMAT,
            origin: None,
            name: None,
            version: None,
            folder: None,
            program,
            size,
            additions: Vec::new(),
        }
    }

    /// Whether these files are those of `digest`, or were changed by them.
    pub(crate) fn holds(&self, game: &GameId, digest: &GameId) -> bool {
        let digest = digest.to_string();
        let origin = self.origin.clone().unwrap_or_else(|| game.to_string());
        origin == digest || self.additions.iter().any(|added| added.digest == digest)
    }

    /// The state in the directory `dir`, or `None` for files that nothing changed.
    fn read(dir: &Path) -> Result<Option<Self>, Unchanged> {
        #[derive(Deserialize)]
        struct Format {
            format: u32,
        }
        let text = match fs::read_to_string(dir.join(FILE)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            text => text?,
        };
        let damaged = |error| io::Error::new(io::ErrorKind::InvalidData, error);
        let Format { format } = toml::from_str(&text).map_err(damaged)?;
        if format != FORMAT {
            return Err(Unchanged::NeedsNewerHearth);
        }
        let state: Self = toml::from_str(&text).map_err(damaged)?;
        if !is_storable(&state.program) {
            return Err(io::Error::from(io::ErrorKind::InvalidData).into());
        }
        Ok(Some(state))
    }

    /// Writes it in the directory `dir`, durably.
    pub(crate) fn write(&self, dir: &Path) -> io::Result<()> {
        let text = toml::to_string(self).map_err(io::Error::other)?;
        let mut file = File::create_new(dir.join(FILE))?;
        file.write_all(text.as_bytes())?;
        file.sync_all()
    }

    /// The record of the game with these files.
    fn record<'a>(&'a self, game: &'a Game, cover: Option<ArtFormat>) -> Installed<'a> {
        Installed {
            id: game.id,
            system: game.system,
            title: &game.title,
            extension: windows::FORMAT.extension,
            entry: Some(&self.program),
            is_setup: game.installed,
            cover,
            size: self.size,
            added: game.added,
            disc_files: &[],
            program: None,
        }
    }
}

/// A Windows game of the console, with what its files are.
pub(crate) struct WindowsGame {
    pub game: Game,
    pub files: GameFiles,
    /// Of the place where they are.
    pub root: Root,
    pub state: State,
    pub previous: Option<State>,
}

impl WindowsGame {
    /// Whether the console has what is in the file `name` of this size: in the game, or in
    /// its previous version, which something newer replaced.
    pub(crate) fn has_file(&self, name: &str, size: u64) -> bool {
        let mut added = self.states().flat_map(|state| &state.additions);
        added.any(|added| added.file == name && added.size == size)
    }

    /// The same for what `digest` is that of.
    pub(crate) fn has(&self, digest: &GameId) -> bool {
        self.states()
            .any(|state| state.holds(&self.game.id, digest))
    }

    fn dir(&self) -> PathBuf {
        self.root.game_dir(&self.game.id)
    }

    fn previous_dir(&self) -> PathBuf {
        previous_dir(&self.root, &self.game.id)
    }

    fn states(&self) -> impl Iterator<Item = &State> {
        [Some(&self.state), self.previous.as_ref()]
            .into_iter()
            .flatten()
    }
}

fn previous_dir(root: &Root, id: &GameId) -> PathBuf {
    root.game_dir(id).join(PREVIOUS_DIR)
}

/// The directory of the files of a game, in its own.
fn files_dir(game: &Game) -> &'static str {
    if game.installed {
        SETUP_DIR
    } else {
        CONTENT_DIR
    }
}

fn cover_of(game: &Game) -> Option<ArtFormat> {
    ArtFormat::of_path(game.cover.as_deref()?)
}

/// Bytes of the files in `dir` that are nowhere else.
fn size_alone(dir: &Path) -> io::Result<u64> {
    let mut size = 0;
    let mut pending = vec![dir.to_owned()];
    while let Some(dir) = pending.pop() {
        let entries = match fs::read_dir(&dir) {
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => continue,
            entries => entries?,
        };
        for entry in entries {
            let entry = entry?;
            let metadata = entry.metadata()?;
            if metadata.is_dir() {
                pending.push(entry.path());
            } else if metadata.is_file() && metadata.nlink() == 1 {
                size += metadata.len();
            }
        }
    }
    Ok(size)
}

impl Library {
    /// What was added to an installed game; nothing for one that is not for Windows. Reads
    /// all the files of its previous version: call it off the UI thread.
    pub fn additions(&self, id: &GameId) -> Result<Additions, Unchanged> {
        let Some(game) = self.windows_game(id)? else {
            return Ok(Additions::default());
        };
        let previous_files = game.previous_dir().join(files_dir(&game.game));
        let WindowsGame {
            state, previous, ..
        } = game;
        let previous = previous
            .map(|state| {
                Ok::<_, io::Error>(PreviousVersion {
                    version: state.version,
                    size: size_alone(&previous_files)?,
                })
            })
            .transpose()?;
        Ok(Additions {
            version: state.version,
            added: state
                .additions
                .into_iter()
                .map(|added| Addition {
                    name: added.name,
                    version: added.version,
                    added: from_unix_seconds(added.added),
                })
                .collect(),
            previous,
        })
    }

    /// Gives a game the files of its previous version, which is then its only one. What the
    /// players saved stays as it is. Links every file: call it off the UI thread.
    pub fn go_back(&self, id: &GameId) -> Result<Game, Unchanged> {
        let _commit = lock(&self.commit_lock);
        let undone = self.windows_game(id)?.ok_or(Unchanged::NoPrevious)?;
        let state = undone.previous.as_ref().ok_or(Unchanged::NoPrevious)?;
        let staging = Staging::create(&undone.root.incoming_dir(), &format!("{STAGING}-{id}"))?;
        let files = files_dir(&undone.game);
        overlay::link(
            &undone.previous_dir().join(files),
            &staging.path().join(files),
        )?;
        let cover = match &undone.game.cover {
            Some(kept) => staging.keep_cover(kept, None)?,
            None => None,
        };
        info!(game = %id, "a game goes back to its previous version");
        let forget_undone = |db: &Connection| {
            let undone = undone.state.additions.iter().map(|added| &added.digest);
            let kept = |digest: &&String| state.additions.iter().any(|it| it.digest == **digest);
            for digest in undone.filter(|digest| !kept(digest)) {
                db.execute(
                    "DELETE FROM additions WHERE digest = ?1 AND game = ?2",
                    [digest, &id.to_string()],
                )?;
            }
            Ok(())
        };
        self.change(&undone, state, cover, &staging, forget_undone)
    }

    /// Deletes the previous version of a game. False when it has none.
    pub fn delete_previous(&self, id: &GameId) -> Result<bool> {
        let place = self.place_of(id)?.unwrap_or_default();
        let root = self.root_of(place).ok_or(Error::DriveAway)?;
        let deleted = root.incoming_dir().join(format!("{DELETED}-{id}"));
        {
            let _commit = lock(&self.commit_lock);
            if deleted.exists() {
                remove_tree(&deleted)?;
            }
            match fs::rename(previous_dir(&root, id), &deleted) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
                renamed => renamed?,
            }
            sync_dir(&root.game_dir(id))?;
        }
        remove_tree(&deleted)?;
        Ok(true)
    }

    /// Tells the library which games are open, whose files must stay; `None` while that is
    /// not known, as after a restart of the shell.
    pub fn set_open_games(&self, open: Option<HashSet<GameId>>) {
        *lock(&self.open_games) = open;
    }

    pub(crate) fn is_open(&self, id: &GameId) -> bool {
        lock(&self.open_games)
            .as_ref()
            .is_none_or(|open| open.contains(id))
    }

    /// The Windows games whose files can be reached, but for those that a newer version of Hearth changed
    /// or whose state cannot be read: nothing is added to them.
    pub(crate) fn windows_games(&self) -> Result<Vec<WindowsGame>> {
        let mut found = Vec::new();
        for game in self.games()? {
            let id = game.id;
            match self.with_state(game) {
                Ok(game) => found.extend(game),
                Err(error) => warn!(game = %id, %error, "cannot tell what a game is made of"),
            }
        }
        Ok(found)
    }

    pub(crate) fn windows_game(&self, id: &GameId) -> Result<Option<WindowsGame>, Unchanged> {
        match self.game(id)? {
            Some(game) => self.with_state(game),
            None => Ok(None),
        }
    }

    fn with_state(&self, game: Game) -> Result<Option<WindowsGame>, Unchanged> {
        if game.system != SystemId::Pc {
            return Ok(None);
        }
        let (Some(files), Some(root)) = (game.files.clone(), self.root_of(game.place)) else {
            return Ok(None);
        };
        let Some(content_dir) = &files.content_dir else {
            return Ok(None);
        };
        let state = match State::read(&root.game_dir(&game.id))? {
            Some(state) => state,
            None => {
                let program = files.content.strip_prefix(content_dir);
                let program = program.ok().and_then(Path::to_str).unwrap_or_default();
                State::new(program.to_owned(), game.size)
            }
        };
        Ok(Some(WindowsGame {
            previous: State::read(&previous_dir(&root, &game.id))?,
            state,
            game,
            files,
            root,
        }))
    }

    /// Puts the files in `staging`, new ones of an installed game, in the place of its own,
    /// which become its previous version. With `goes_on`, they add to a change of the same
    /// import: what the game was before it stays the previous version. The caller holds
    /// `commit_lock`.
    pub(crate) fn step(
        &self,
        before: &WindowsGame,
        state: &State,
        cover: Option<ArtFormat>,
        staging: &Staging,
        goes_on: bool,
    ) -> Result<Game, Unchanged> {
        let game = &before.game;
        let (there, previous) = (before.previous_dir(), staging.path().join(PREVIOUS_DIR));
        if goes_on && there.try_exists()? {
            overlay::link(&there, &previous)?;
        } else {
            let files = files_dir(game);
            fs::create_dir(&previous)?;
            overlay::link(&before.dir().join(files), &previous.join(files))?;
            before.state.write(&previous)?;
        }
        // Alone, and once the game is gone, what changed it is the same game.
        let remember = |db: &Connection| {
            for added in &state.additions {
                db.execute(
                    "INSERT OR REPLACE INTO additions (digest, game) VALUES (?1, ?2)",
                    [&added.digest, &game.id.to_string()],
                )?;
            }
            Ok(())
        };
        self.change(before, state, cover, staging, remember)
    }

    /// Puts the directory `staging` in the place of that of a game, in one move, and makes
    /// `note` with its record.
    fn change(
        &self,
        before: &WindowsGame,
        state: &State,
        cover: Option<ArtFormat>,
        staging: &Staging,
        note: impl FnOnce(&Connection) -> Result<()>,
    ) -> Result<Game, Unchanged> {
        state.write(staging.path())?;
        staging.sync_all()?;
        let game = &before.game;
        if self.is_open(&game.id) {
            return Err(Unchanged::Open);
        }
        self.place_cover(&game.id, cover, &before.root, staging)?;
        let dir = before.dir();
        Ok(
            self.replace(&state.record(game, cover), note, &before.root, || {
                staging.exchange(&dir)
            })?,
        )
    }

    /// Makes the record of a Windows game that of the files in its directory under `root`: a
    /// change cut short may have put them there.
    pub(crate) fn record_state(&self, game: &Game, root: &Root) -> Result<(), Unchanged> {
        if game.system != SystemId::Pc {
            return Ok(());
        }
        let dir = root.game_dir(&game.id);
        let Some(state) = State::read(&dir)? else {
            return Ok(());
        };
        let content = dir.join(files_dir(game)).join(&state.program);
        let recorded = self.files_under(&game.id, root)?;
        if recorded.is_none_or(|files| files.content != content) || game.size != state.size {
            info!(game = %game.id, "recording a game again after a change");
            self.record(&state.record(game, cover_of(game)))?;
        }
        Ok(())
    }

    /// The game, no longer on the console, that what `digest` is that of once changed, unless
    /// that was a game of its own.
    pub(crate) fn once_added_to(&self, digest: &GameId) -> Result<Option<GameId>> {
        let game: Option<String> = self
            .db()
            .query_row(
                "SELECT game FROM additions
                 WHERE digest = ?1 AND NOT EXISTS (SELECT 1 FROM games WHERE id = ?1)",
                [digest.to_string()],
                |row| decoded(row.get(0)),
            )
            .optional()?
            .flatten();
        let Some(id) = game.and_then(|id| id.parse().ok()) else {
            return Ok(None);
        };
        Ok((!self.has_files(&id)?).then_some(id))
    }
}

impl Added {
    /// The addition, at `added`, of what `digest` is that of.
    pub(crate) fn new(
        name: String,
        version: Option<String>,
        (file, size): (String, u64),
        digest: &GameId,
        added: SystemTime,
    ) -> Self {
        Self {
            name,
            version,
            added: unix_seconds(added),
            file,
            size,
            digest: digest.to_string(),
        }
    }
}
