//! Adding what the player brings for a Windows game to that game: which one it is for, in
//! which order several go, and whether it goes with it
//! ([ADR 0055](../../../docs/adr/0055-updates-and-add-ons-of-imported-games.md)).

use std::cmp::Reverse;
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::Path;
use std::time::SystemTime;

use hearth_games::{GameId, SystemId};
use serde::Deserialize;
use tracing::{info, warn};

use crate::additions::{Added, State, Unchanged, WindowsGame};
use crate::format;
use crate::import::{Failure, Staged};
use crate::installers::{self, Over};
use crate::library::{Game, Library, Result, SETUP_DIR, remove_tree};
use crate::matching::{self, Name};
use crate::overlay;
use crate::scan::{Candidate, Reason, Source};
use crate::title;
use crate::windows;

/// Where the engine lists the programs that installers registered, beside what they wrote.
const PROGRAMS_FILE: &str = "programs.toml";

/// Most of that list that is read.
const PROGRAMS_LIMIT: u64 = 1 << 20;

/// What the installer wrote over a game, until it is put together with that game.
const WRITTEN_DIR: &str = "written";

/// Folders that programs share.
const SHARED_FOLDERS: &[&str] = &[
    "drive_c",
    "drive_c/program files",
    "drive_c/program files (x86)",
];

/// The game that a candidate goes into.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(crate) struct Destination {
    /// `None` for a new game.
    pub game: Option<GameId>,
    /// Whether the player said so, rather than the names.
    pub is_chosen: bool,
}

impl Candidate {
    /// The game of the console that it goes into, by its name or as the player chose; `None`
    /// for a game of its own.
    pub fn goes_into(&self) -> Option<&GameId> {
        self.destination.game.as_ref()
    }

    /// Has it go into a game that it [may](Self::may_go_into) go into, or be a new one.
    pub fn send_to(&mut self, game: Option<GameId>) {
        self.destination = Destination {
            game,
            is_chosen: true,
        };
    }

    /// Whether the player may say which game it is for.
    pub fn may_go_into_a_game(&self) -> bool {
        matches!(
            self.source,
            Source::Installer { .. } | Source::Folder { .. }
        )
    }

    /// Whether the player may have it go into this game, whose files are there, and which is
    /// of the same kind: an installer changes nothing in a folder of files, whose place its
    /// saves know.
    pub fn may_go_into(&self, game: &Game) -> bool {
        game.system == SystemId::Pc
            && game.files.is_some()
            && match self.source {
                Source::Installer { .. } => game.installed,
                Source::Folder { .. } => !game.installed,
                _ => false,
            }
    }

    /// The names it goes by, the surest first.
    fn names(&self) -> Vec<Name> {
        let product = match &self.source {
            Source::Installer { product, .. } => product.name.as_deref(),
            _ => None,
        };
        let file = self.file_name().file;
        let file = match self.source {
            Source::Installer { .. } => format::stem(&file),
            _ => &file,
        };
        product.into_iter().chain([file]).map(Name::new).collect()
    }

    /// Whether its name says that it adds to a game, and is none.
    pub(crate) fn adds(&self) -> bool {
        self.may_go_into_a_game() && self.names().iter().any(Name::adds)
    }

    pub(crate) fn added(&self, digest: &GameId, added: SystemTime) -> Added {
        let (name, version) = match &self.source {
            Source::Installer { product, .. } => (product.name.clone(), product.version.clone()),
            _ => (None, None),
        };
        let name = name.unwrap_or_else(|| self.title.clone());
        Added::new(name, version, self.source_key(), digest, added)
    }
}

/// Puts `games`, positions in `candidates`, in the order an import takes them: new games
/// first, the oldest version of each before the others, then what goes into a game, by the
/// numbers of its name.
pub fn arrange(candidates: &[Candidate], games: &mut [usize]) {
    let names: HashMap<_, _> = games
        .iter()
        .filter_map(|&game| {
            let candidate = candidates.get(game)?;
            candidate
                .may_go_into_a_game()
                .then(|| (game, candidate.names()))
        })
        .collect();
    let places: HashMap<_, _> = games
        .iter()
        .zip(0..)
        .map(|(&game, at)| (game, at))
        .collect();
    games.sort_by_cached_key(|game| {
        let place = places.get(game);
        let (Some(candidate), Some(own)) = (candidates.get(*game), names.get(game)) else {
            return (false, place, None);
        };
        let order = Some(matching::order_key(&candidate.file_name().file));
        if candidate.goes_into().is_some() || candidate.adds() {
            return (true, None, order);
        }
        let first = names
            .iter()
            .filter(|(_, others)| *others == own)
            .filter_map(|(game, _)| places.get(game))
            .min();
        (false, first, order)
    });
}

/// What an import has changed of the games there: a game takes one step in all, and nothing
/// more once a part of it failed.
#[derive(Default)]
pub(crate) struct Steps(HashMap<GameId, Step>);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Changed,
    Failed,
}

impl Steps {
    pub(crate) fn has_failed(&self, game: &GameId) -> bool {
        self.0.get(game) == Some(&Step::Failed)
    }

    pub(crate) fn note(&mut self, game: GameId, is_changed: bool) {
        let step = if is_changed {
            Step::Changed
        } else {
            Step::Failed
        };
        self.0.insert(game, step);
    }

    fn goes_on(&self, game: &GameId) -> bool {
        self.0.get(game) == Some(&Step::Changed)
    }
}

/// A program that an installer registered.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
struct Registered {
    name: String,
    version: Option<String>,
    /// Below what the installer wrote.
    folder: Option<String>,
}

/// Takes the list of registered programs from the directory an installer filled.
fn take_registered(staging: &Path) -> io::Result<Vec<Registered>> {
    #[derive(Deserialize)]
    struct List {
        programs: Vec<Registered>,
    }
    let path = staging.join(PROGRAMS_FILE);
    let size = match fs::metadata(&path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        file => file?.len(),
    };
    let text = (size <= PROGRAMS_LIMIT)
        .then(|| fs::read_to_string(&path))
        .transpose()?;
    fs::remove_file(path)?;
    let list = text.and_then(|text| {
        toml::from_str::<List>(&text)
            .inspect_err(|error| warn!(%error, "cannot read what an installer registered"))
            .ok()
    });
    let programs = list.map_or_else(Vec::new, |list| list.programs).into_iter();
    // Shown to the player.
    let shown = |text: String| Some(title::sanitize(&text)).filter(|text| !text.is_empty());
    Ok(programs
        .filter_map(|program| {
            Some(Registered {
                name: shown(program.name)?,
                version: program.version.and_then(shown),
                folder: program.folder,
            })
        })
        .collect())
}

/// The game's own folder, that of its `program` or one above it that was registered, without
/// the folders in which a game keeps its programs.
fn own_folder(program: &str, registered: &[Registered]) -> String {
    let of_program = program.rsplit_once('/').map_or("", |(folder, _)| folder);
    let is_above = |folder: &&str| {
        Path::new(of_program).starts_with(folder)
            && !SHARED_FOLDERS.contains(&folder.to_lowercase().as_str())
    };
    let folders = registered.iter().filter_map(|it| it.folder.as_deref());
    let folder = folders
        .filter(is_above)
        .max_by_key(|folder| folder.len())
        .unwrap_or(of_program);
    windows::above_programs(folder).to_owned()
}

impl State {
    /// Takes the name and the version that the game registers now, if it does. The game has
    /// `title` until it registers a name.
    fn follow(&mut self, title: &str, registered: &[Registered]) {
        let own_name = Name::new(self.name.as_deref().unwrap_or(title));
        let of_game = registered.iter().filter(|program| {
            let folder = program.folder.as_deref().map(windows::above_programs);
            folder.is_some() && folder == self.folder.as_deref()
        });
        // What an extension registers is in the folder of the game too.
        let program = of_game.min_by_key(|program| own_name != Name::new(&program.name));
        if let Some(program) = program {
            self.name = Some(program.name.clone());
            self.version.clone_from(&program.version);
        }
    }
}

impl From<Unchanged> for Failure {
    fn from(unchanged: Unchanged) -> Self {
        match unchanged {
            Unchanged::Open => Self::Skip(Reason::GameOpen),
            Unchanged::NeedsNewerHearth => Self::Skip(Reason::NeedsNewerHearth),
            Unchanged::NoPrevious => Self::Skip(Reason::DoesNotGoWith),
            Unchanged::Library(error) => Self::Library(error),
        }
    }
}

impl Library {
    /// Whether the console has a game that the candidate may go into.
    pub(crate) fn has_game_for(&self, candidate: &Candidate) -> Result<bool> {
        let games = self.games()?;
        Ok(games.iter().any(|game| candidate.may_go_into(game)))
    }

    /// The game that a candidate goes into: as the player chose, or else by its names, among
    /// those `there`.
    pub(crate) fn destination(candidate: &Candidate, there: &[WindowsGame]) -> Option<GameId> {
        if candidate.destination.is_chosen {
            return candidate.destination.game;
        }
        let has_program = |game: &WindowsGame| {
            game.game.installed
                || candidate
                    .files
                    .iter()
                    .any(|file| file.path.eq_ignore_ascii_case(&game.state.program))
        };
        let games: Vec<_> = there
            .iter()
            .filter(|game| candidate.may_go_into(&game.game) && has_program(game))
            .collect();
        candidate.names().iter().find_map(|name| {
            let sureness = |game: &WindowsGame| {
                let registered = game.state.name.as_deref();
                let names = [game.game.title.as_str()].into_iter().chain(registered);
                names.filter_map(|of| name.is_for(&Name::new(of))).max()
            };
            games
                .iter()
                .filter_map(|game| Some((sureness(game)?, game)))
                .min_by_key(|(sureness, game)| (Reverse(*sureness), Reverse(game.game.added)))
                .map(|(_, game)| game.game.id)
        })
    }

    /// The game `id`, to add something to it.
    pub(crate) fn to_change(&self, id: &GameId) -> Result<WindowsGame, Failure> {
        if let Some(game) = self.game(id)? {
            game.reachable_files()?;
        }
        self.windows_game(id)?
            .ok_or(Failure::Skip(Reason::DoesNotGoWith))
    }

    /// What the files of a new game in `staging` are, which an installer left if `is_setup`.
    pub(crate) fn state_of_import(
        staging: &Path,
        title: &str,
        program: String,
        size: u64,
        is_setup: bool,
    ) -> io::Result<State> {
        let mut state = State::new(program, size);
        if is_setup {
            let registered = take_registered(staging)?;
            state.folder = Some(own_folder(&state.program, &registered));
            state.follow(title, &registered);
        }
        Ok(state)
    }

    /// Adds what is in a staging directory to the game `before`: the game, or `None` when it
    /// has it already. The caller holds `commit_lock`.
    pub(crate) fn add_to(
        &self,
        before: &WindowsGame,
        candidate: &Candidate,
        added: SystemTime,
        staged: &Staged,
        steps: &Steps,
    ) -> Result<Option<Game>, Failure> {
        let id = before.game.id;
        let digest = GameId::of_files(staged.data.clone());
        if before.has(&digest) {
            return Ok(None);
        }
        // It may have gone, or gone back to its previous version, since the installer started.
        let now = self.windows_game(&id)?;
        if now.is_none_or(|now| now.state != before.state) {
            return Err(Failure::Skip(Reason::DoesNotGoWith));
        }
        let addition = candidate.added(&digest, added);
        let state = if before.game.installed {
            let mut state = put_together(before, staged)?;
            state.additions.push(addition);
            state
        } else {
            let entry = candidate.files.first().map(|file| file.path.as_str());
            let program = candidate
                .files
                .iter()
                .map(|file| file.path.as_str())
                .find(|path| *path == before.state.program)
                .or(entry)
                .ok_or(Failure::Skip(Reason::DoesNotGoWith))?;
            let mut state = State::new(program.to_owned(), candidate.size());
            state.origin = Some(digest.to_string());
            state.additions.push(addition);
            state
        };
        let cover = match before.game.cover.as_deref() {
            Some(kept) => staged.staging.keep_cover(kept, staged.cover)?,
            None => staged.cover,
        };
        info!(game = %id, version = state.version, "a game changes");
        let goes_on = steps.goes_on(&id);
        Ok(Some(self.step(
            before,
            &state,
            cover,
            &staged.staging,
            goes_on,
        )?))
    }
}

/// Puts what an installer wrote together with the game below it, and says what they are, if
/// they go together.
fn put_together(before: &WindowsGame, staged: &Staged) -> Result<State, Failure> {
    let staging = staged.staging.path();
    let Some(below) = &before.files.content_dir else {
        return Err(Failure::Skip(Reason::DoesNotGoWith));
    };
    let registered = take_registered(staging)?;
    let (setup, written) = (staging.join(SETUP_DIR), staging.join(WRITTEN_DIR));
    fs::rename(&setup, &written)?;
    overlay::stack(below, &written, &setup).map_err(|error| match error.kind() {
        // An installer can make a path that is too long to be reached from here.
        io::ErrorKind::InvalidFilename => Failure::Skip(Reason::DoesNotGoWith),
        _ => error.into(),
    })?;
    let mut state = before.state.clone();
    let folder = state
        .folder
        .get_or_insert_with(|| own_folder(&before.state.program, &registered))
        .clone();
    let over = Over {
        written: &written,
        folder: &folder,
        program: &before.state.program,
    };
    let Some((program, size)) = installers::game_with(&setup, &over)? else {
        warn!(game = %before.game.id, "an installer does not go with a game");
        return Err(Failure::Skip(Reason::DoesNotGoWith));
    };
    remove_tree(&written)?;
    (state.program, state.size) = (program, size);
    state.follow(&before.game.title, &registered);
    Ok(state)
}
