//! Importing games from a USB drive: the drives and what they hold, the
//! steps of the Import screen, and the copy, which goes on while the screen
//! is closed (`docs/design/content.md`, "Import").

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use hearth_games::GameId;
use hearth_library::{
    Candidate, ImportEnd, ImportReport, Interruption, NotImported, Place as GamesPlace, arrange,
};
use hearth_recipe::Recipe;

use super::destination::DestinationPage;
use super::recipe::{RecipePage, RecipeRow};
use super::transfers::{InstallerDrive, Rate};
use super::{
    Accepts, Act, Confirm, Dialog, Direction, Effect, MenuOver, NoticeKind, Screen, Shell, Subject,
    step_in,
};
use crate::drives::{Drive, DriveId};
use crate::importer::{Found, Report};
use crate::installers;
use crate::library::Library;
use crate::recipes::{Find, Subject as Wanted};

/// One scan of a drive: a drive read again has another.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct ScanId(pub u32);

/// Reading a drive.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Scan {
    Running {
        id: ScanId,
        /// Those examined so far.
        files: u64,
        /// What the scan before this one found, while the drive stays.
        before: Option<Arc<Found>>,
    },
    /// The drive cannot be read.
    Unreadable,
    Ended(Arc<Found>),
}

/// A connected drive.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Source {
    drive: Drive,
    scan: Scan,
    /// The result of the scan has yet to be announced.
    announce: bool,
}

impl Scan {
    /// What the last scan that ended found.
    fn last_found(&self) -> Option<&Arc<Found>> {
        match self {
            Self::Running { before, .. } => before.as_ref(),
            Self::Unreadable => None,
            Self::Ended(found) => Some(found),
        }
    }
}

impl Source {
    fn holds_games(&self) -> bool {
        matches!(&self.scan, Scan::Ended(found) if !found.contents.games.is_empty())
    }

    /// How many of its games are not on the console yet.
    fn new_games(&self) -> usize {
        match &self.scan {
            Scan::Ended(found) => found.contents.new_games().count(),
            Scan::Running { .. } | Scan::Unreadable => 0,
        }
    }
}

/// The games chosen on a drive.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Choice {
    /// Positions among the games found.
    included: BTreeSet<usize>,
    /// The focused game, or recipe after the games; none while the button has
    /// the focus.
    focus: Option<usize>,
    /// The game that the player has a find go into, or none for a new one, where they chose.
    pub(super) destinations: BTreeMap<usize, Option<GameId>>,
    /// The list of those it may go into, while it is open.
    pub(super) destination: Option<DestinationPage>,
}

/// An import that copies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copying {
    drive: DriveId,
    label: Option<String>,
    found: Arc<Found>,
    /// Positions among the games found, in the order of the import.
    games: Vec<usize>,
    /// The same games, each for the game of the console that it goes into.
    candidates: Arc<[Candidate]>,
    /// Where the new ones go.
    place: GamesPlace,
    index: usize,
    copied: u64,
    /// Bytes of `copied` that were there when the import started.
    kept: u64,
    total: u64,
    started_ms: u64,
    /// The player stopped it: it is about to end.
    stopping: bool,
    /// The drive that the games go to went.
    place_gone: bool,
    /// How many of its games wait for the player, in the transfers.
    held: usize,
    /// How many went into a game of the console.
    added: usize,
    /// The drive connected last when the one it reads went.
    last_before_removal: Option<DriveId>,
}

impl Copying {
    /// The game being copied: its position among those found.
    pub fn game(&self) -> Option<usize> {
        self.games.get(self.index).copied()
    }

    /// Its position, from 0, among the games of the import.
    pub fn index(&self) -> usize {
        self.index
    }

    /// The games of the import: positions among those found.
    pub fn games(&self) -> &[usize] {
        &self.games
    }

    pub fn candidates(&self) -> &Arc<[Candidate]> {
        &self.candidates
    }

    pub fn drive(&self) -> DriveId {
        self.drive
    }

    /// The label of the drive.
    pub fn label(&self) -> Option<&str> {
        self.label.as_deref()
    }

    /// Where the games go.
    pub fn place(&self) -> GamesPlace {
        self.place
    }

    /// What the scan that the games were chosen from found.
    pub fn found(&self) -> &Arc<Found> {
        &self.found
    }

    /// Bytes copied, and those of the whole import.
    pub fn progress(&self) -> (u64, u64) {
        (self.copied, self.total)
    }

    /// The seconds left at the rate so far; none until it is steady.
    fn remaining_seconds(&self, now_ms: u64) -> Option<u64> {
        let rate = Rate {
            since_ms: self.started_ms,
            from: self.kept,
        };
        rate.remaining_seconds(now_ms, self.copied, self.total)
    }
}

/// How an import ended, for the screen that says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum End {
    /// Every game was handled, or the player stopped.
    Done,
    DriveRemoved,
    /// The drive that the games went to was removed.
    PlaceRemoved,
    StorageFull,
}

/// An import that ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    drive: DriveId,
    /// Where the games went.
    place: GamesPlace,
    end: End,
    /// Those that went into a game of the console included.
    imported: usize,
    /// The games of the console that changed, when nothing else was imported.
    updated: usize,
    already_on_console: usize,
    held: usize,
    /// The games of the import.
    games: usize,
    not_imported: Arc<[NotImported]>,
    /// The first line of the list that shows.
    first_line: usize,
    /// The drive connected last when that of the import went, or when the
    /// import ended.
    last_drive: DriveId,
}

impl Outcome {
    /// `last_drive` is the drive connected last.
    fn new(copying: &Copying, report: ImportReport, last_drive: DriveId) -> Self {
        let end = match report.end {
            ImportEnd::Completed | ImportEnd::Interrupted(Interruption::Stopped) => End::Done,
            ImportEnd::Interrupted(Interruption::DriveRemoved) if copying.place_gone => {
                End::PlaceRemoved
            }
            ImportEnd::Interrupted(Interruption::DriveRemoved) => End::DriveRemoved,
            ImportEnd::StorageFull => End::StorageFull,
        };
        let mut not_imported = report.not_imported;
        not_imported.extend(copying.found.contents.refused.iter().cloned());
        Self {
            drive: copying.drive,
            place: copying.place,
            end,
            imported: report.imported.len() + copying.added,
            updated: if report.imported.is_empty() {
                report.updated.len()
            } else {
                0
            },
            already_on_console: report.already_on_console,
            held: copying.held,
            games: copying.games.len(),
            not_imported: not_imported.into(),
            first_line: 0,
            last_drive: copying.last_before_removal.unwrap_or(last_drive),
        }
    }

    /// The drive the games came from.
    #[cfg(test)]
    pub(super) fn drive(&self) -> DriveId {
        self.drive
    }

    /// Whether the drive that the games went to was removed.
    pub fn lost_its_place(&self) -> bool {
        self.end == End::PlaceRemoved
    }

    pub fn imported(&self) -> usize {
        self.imported
    }

    pub fn updated(&self) -> usize {
        self.updated
    }

    pub fn already_on_console(&self) -> usize {
        self.already_on_console
    }

    /// The games that wait for the player, in the transfers.
    pub fn held(&self) -> usize {
        self.held
    }

    pub fn games(&self) -> usize {
        self.games
    }

    /// Whether nothing is to be told but the games that wait for the player.
    fn is_only_held(&self) -> bool {
        self.held > 0 && self.imported == 0 && self.not_imported.is_empty()
    }

    /// What tells of an import that left `not_imported` games out.
    fn finished(&self, not_imported: usize) -> NoticeKind {
        if self.updated > 0 {
            NoticeKind::GamesUpdated {
                updated: self.updated,
                not_imported,
            }
        } else {
            NoticeKind::ImportFinished {
                imported: self.imported,
                not_imported,
            }
        }
    }

    /// The files that were not imported, and why.
    pub fn not_imported(&self) -> &Arc<[NotImported]> {
        &self.not_imported
    }

    pub fn first_line(&self) -> usize {
        self.first_line
    }
}

/// Where the Import screen is; what a drive holds decides what
/// [`Step::Drive`] shows.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Step {
    NoDrive,
    SeveralDrives { focus: DriveId },
    Drive { id: DriveId, choice: Choice },
    Copy,
    Ended(Outcome),
}

/// What the Import screen shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImportStep {
    NoDrive,
    Reading,
    Unreadable,
    NothingFound,
    SeveralDrives,
    Choose,
    Copy,
    Done,
    DriveRemoved,
    StorageFull,
    /// The help on preparing a drive, over the step that opened it.
    Help,
    /// The page of a recipe, and the list of what can be supplied for one of its
    /// files, over Choose.
    Recipe,
    RecipeFile,
    /// The list of the games that a find may go into, over Choose.
    Destination,
}

/// What A does on the Import screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ImportAccept {
    Help,
    /// Reads the drive.
    Drive(DriveId),
    /// Copies the games chosen, or says why it cannot.
    Start,
    /// Includes the game, or leaves it out.
    Toggle(usize),
    /// Opens the page of the recipe at this position.
    Recipe(usize),
    /// An element of that page, or what can be supplied for its file.
    RecipeRow(RecipeRow),
    Supply(usize),
    /// Has the find go into this element of the list of games.
    Destination(usize),
    /// Asks whether to stop the copy.
    Stop,
    /// Closes the screen, whose import has ended.
    Finish,
}

#[derive(Debug, Clone, Default)]
pub struct Import {
    /// In the order they were connected.
    drives: Vec<Source>,
    copying: Option<Copying>,
    /// While the screen is open.
    step: Option<Step>,
    /// Whether the help shows over the step.
    help: bool,
    /// The page of a recipe, while it shows over the step.
    pub(super) recipe: Option<RecipePage>,
    /// The lines of a list that the view shows at once.
    visible_lines: usize,
    /// The last scan asked for.
    last_scan: ScanId,
    /// The games that are leaving the console. The drives wait for them to be
    /// gone, to be read only once.
    removing: HashSet<GameId>,
}

impl Import {
    /// A scan of `drive`, which takes the place of any before, and what asks
    /// for it, unless it waits.
    fn scan(&mut self, drive: &Drive, before: Option<Arc<Found>>) -> (Scan, Option<Effect>) {
        self.last_scan.0 += 1;
        let id = self.last_scan;
        let effect = Effect::ScanDrive {
            drive: drive.id,
            scan: id,
            mounts: drive.mounts.clone(),
        };
        let effect = self.removing.is_empty().then_some(effect);
        let scan = Scan::Running {
            id,
            files: 0,
            before,
        };
        (scan, effect)
    }

    /// Whether this game is leaving the console.
    pub(super) fn removes(&self, id: &GameId) -> bool {
        self.removing.contains(id)
    }

    /// Whether games are leaving the console.
    pub(super) fn removes_games(&self) -> bool {
        !self.removing.is_empty()
    }

    /// The scan of `drive` under way.
    #[cfg(test)]
    pub(super) fn running_scan(&self, drive: DriveId) -> Option<ScanId> {
        match self.source(drive)?.scan {
            Scan::Running { id, .. } => Some(id),
            Scan::Unreadable | Scan::Ended(_) => None,
        }
    }

    /// The scan of `drive` under way, if it is `scan`: a report of an
    /// earlier one no longer counts.
    fn running(&mut self, drive: DriveId, scan: ScanId) -> Option<&mut Source> {
        self.source_mut(drive)
            .filter(|source| matches!(source.scan, Scan::Running { id, .. } if id == scan))
    }

    fn source(&self, id: DriveId) -> Option<&Source> {
        self.drives.iter().find(|source| source.drive.id == id)
    }

    fn source_mut(&mut self, id: DriveId) -> Option<&mut Source> {
        self.drives.iter_mut().find(|source| source.drive.id == id)
    }

    /// The step that the drives, or the copy under way, lead to.
    fn opening(&self, library: &Library) -> Step {
        if self.copying.is_some() {
            return Step::Copy;
        }
        match self.drives.as_slice() {
            [] => Step::NoDrive,
            [only] => self.reading(only.drive.id, library),
            [first, ..] => Step::SeveralDrives {
                focus: first.drive.id,
            },
        }
    }

    /// The step of a drive; every new game on it that the console runs is chosen at first.
    fn reading(&self, id: DriveId, library: &Library) -> Step {
        let included = match self.source(id).map(|source| &source.scan) {
            Some(Scan::Ended(found)) => found
                .contents
                .games
                .iter()
                .enumerate()
                .filter(|(_, game)| !game.already_on_console() && library.runs(game.system()))
                .map(|(index, _)| index)
                .collect(),
            _ => BTreeSet::new(),
        };
        Step::Drive {
            id,
            choice: Choice {
                included,
                focus: self.first_recipe(id),
                ..Choice::default()
            },
        }
    }

    /// The focus on a drive with nothing but recipes, which has no button.
    fn first_recipe(&self, id: DriveId) -> Option<usize> {
        match &self.source(id)?.scan {
            Scan::Ended(found) => {
                let contents = &found.contents;
                (contents.games.is_empty() && !contents.recipes.is_empty()).then_some(0)
            }
            Scan::Running { .. } | Scan::Unreadable => None,
        }
    }

    /// A recipe that the scan of a connected drive found, with that drive.
    pub(super) fn find_recipe(&self, subject: &Wanted) -> Option<(DriveId, Find)> {
        self.drives.iter().find_map(|source| {
            let Scan::Ended(found) = &source.scan else {
                return None;
            };
            let mut recipes = found.contents.recipes.iter();
            let position = recipes.position(|found| subject.is_in(found))?;
            let found = Arc::clone(found);
            Some((source.drive.id, Find { found, position }))
        })
    }

    /// The installer that `subject` describes, on a connected drive, read again or not.
    pub(super) fn find_installer(
        &self,
        subject: &installers::Subject,
    ) -> Option<(DriveId, &Candidate)> {
        self.drives.iter().find_map(|source| {
            let found = source.scan.last_found()?;
            let mut games = found.contents.games.iter();
            Some((source.drive.id, games.find(|game| subject.is_of(game))?))
        })
    }

    /// What the screen shows; none while it is closed.
    pub fn step(&self) -> Option<ImportStep> {
        if self.help {
            return Some(ImportStep::Help);
        }
        if let Some(page) = &self.recipe {
            return Some(match page.choosing() {
                Some(_) => ImportStep::RecipeFile,
                None => ImportStep::Recipe,
            });
        }
        if self.destination().is_some() {
            return Some(ImportStep::Destination);
        }
        Some(match self.step.as_ref()? {
            Step::NoDrive => ImportStep::NoDrive,
            Step::SeveralDrives { .. } => ImportStep::SeveralDrives,
            Step::Drive { id, .. } => match self.source(*id).map(|source| &source.scan) {
                Some(Scan::Running { .. }) | None => ImportStep::Reading,
                Some(Scan::Unreadable) => ImportStep::Unreadable,
                Some(Scan::Ended(found)) if !found.holds_something() => ImportStep::NothingFound,
                Some(Scan::Ended(_)) => ImportStep::Choose,
            },
            Step::Copy => ImportStep::Copy,
            Step::Ended(outcome) => match outcome.end {
                End::Done | End::PlaceRemoved => ImportStep::Done,
                End::DriveRemoved => ImportStep::DriveRemoved,
                End::StorageFull => ImportStep::StorageFull,
            },
        })
    }

    /// The connected drives, in the order they were connected.
    pub fn drives(&self) -> impl ExactSizeIterator<Item = &Drive> {
        self.drives.iter().map(|source| &source.drive)
    }

    /// The position of the focused drive, of several.
    pub fn focused_drive(&self) -> Option<usize> {
        let Some(Step::SeveralDrives { focus }) = &self.step else {
            return None;
        };
        self.drives().position(|drive| drive.id == *focus)
    }

    /// The drive the screen reads.
    fn read(&self) -> Option<&Source> {
        match &self.step {
            Some(Step::Drive { id, .. }) => self.source(*id),
            _ => None,
        }
    }

    pub fn drive(&self) -> Option<&Drive> {
        self.read().map(|source| &source.drive)
    }

    /// How many games not yet on the console the drives hold.
    pub fn new_games(&self) -> usize {
        self.drives.iter().map(Source::new_games).sum()
    }

    /// The same, once no drive is being read; none when no drive could be read,
    /// nor while an import takes some of them.
    pub fn counted_new_games(&self) -> Option<usize> {
        let scans = || self.drives.iter().map(|source| &source.scan);
        let known = scans().any(|scan| matches!(scan, Scan::Ended(_)))
            && !scans().any(|scan| matches!(scan, Scan::Running { .. }));
        (known && self.copying.is_none()).then(|| self.new_games())
    }

    /// The files examined so far on the drive being read.
    pub fn files_checked(&self) -> u64 {
        match self.read().map(|source| &source.scan) {
            Some(Scan::Running { files, .. }) => *files,
            _ => 0,
        }
    }

    /// What the scan of the drive found.
    pub fn found(&self) -> Option<&Arc<Found>> {
        match &self.read()?.scan {
            Scan::Ended(found) => Some(found),
            Scan::Running { .. } | Scan::Unreadable => None,
        }
    }

    pub(super) fn games(&self) -> &[Candidate] {
        self.found().map_or(&[], |found| &found.contents.games)
    }

    pub(super) fn choice(&self) -> Option<&Choice> {
        match &self.step {
            Some(Step::Drive { choice, .. }) => Some(choice),
            _ => None,
        }
    }

    pub(super) fn choice_mut(&mut self) -> Option<&mut Choice> {
        match &mut self.step {
            Some(Step::Drive { choice, .. }) => Some(choice),
            _ => None,
        }
    }

    pub fn is_included(&self, game: usize) -> bool {
        self.choice()
            .is_some_and(|choice| choice.included.contains(&game))
    }

    /// The focused game of the choice; none while the button has the focus.
    pub fn focused_game(&self) -> Option<usize> {
        let games = self.games().len();
        self.choice()?.focus.filter(|&focus| focus < games)
    }

    /// The focused recipe.
    pub fn focused_recipe(&self) -> Option<usize> {
        self.choice()?.focus?.checked_sub(self.games().len())
    }

    /// How many games are chosen, and their bytes.
    pub fn selection(&self) -> (usize, u64) {
        let games = self.games();
        self.choice().map_or((0, 0), |choice| {
            let sizes = choice.included.iter().filter_map(|&game| games.get(game));
            let bytes = sizes.map(Candidate::size).fold(0, u64::saturating_add);
            (choice.included.len(), bytes)
        })
    }

    /// The drive that the import copies to went.
    pub(super) fn place_goes(&mut self) {
        if let Some(copying) = &mut self.copying {
            copying.place_gone = true;
        }
    }

    /// Whether an import copies new games to `place`.
    pub(super) fn copies_to(&self, place: GamesPlace) -> bool {
        self.copying().is_some_and(|copying| copying.place == place)
    }

    /// The import that copies, whether its screen is open or not.
    pub fn copying(&self) -> Option<&Copying> {
        self.copying.as_ref()
    }

    pub fn outcome(&self) -> Option<&Outcome> {
        match &self.step {
            Some(Step::Ended(outcome)) => Some(outcome),
            _ => None,
        }
    }

    pub(super) fn accepts(&self) -> Option<ImportAccept> {
        Some(match self.step()? {
            ImportStep::NoDrive | ImportStep::Unreadable | ImportStep::NothingFound => {
                ImportAccept::Help
            }
            ImportStep::Reading | ImportStep::Help => return None,
            ImportStep::Recipe => ImportAccept::RecipeRow(self.recipe.as_ref()?.focus()?),
            ImportStep::RecipeFile => ImportAccept::Supply(self.recipe.as_ref()?.choosing()?.1),
            ImportStep::Destination => ImportAccept::Destination(self.destination()?.focus()),
            ImportStep::SeveralDrives => match self.step {
                Some(Step::SeveralDrives { focus }) => ImportAccept::Drive(focus),
                _ => return None,
            },
            ImportStep::Choose => match (self.focused_game(), self.focused_recipe()) {
                (_, Some(recipe)) => ImportAccept::Recipe(recipe),
                (Some(game), None) => ImportAccept::Toggle(game),
                (None, None) => ImportAccept::Start,
            },
            ImportStep::Copy if self.copying.as_ref().is_some_and(|copy| copy.stopping) => {
                return None;
            }
            ImportStep::Copy => ImportAccept::Stop,
            ImportStep::Done | ImportStep::DriveRemoved | ImportStep::StorageFull => {
                ImportAccept::Finish
            }
        })
    }

    /// Moves the focus, or the list; false at an edge.
    fn move_focus(&mut self, direction: Direction) -> bool {
        if self.help || !matches!(direction, Direction::Up | Direction::Down) {
            return false;
        }
        let ids: Vec<_> = self.drives().map(|drive| drive.id).collect();
        let games = self.games().len();
        let recipes = self.found().map_or(0, |found| found.contents.recipes.len());
        let visible = self.visible_lines.max(1);
        match &mut self.step {
            Some(Step::SeveralDrives { focus }) => step_in(&ids, Some(*focus), direction)
                .inspect(|&drive| *focus = drive)
                .is_some(),
            Some(Step::Drive { choice, .. }) => {
                let next = match (choice.focus, direction) {
                    (Some(0) | None, Direction::Up) if games == 0 => None,
                    (Some(row), Direction::Up) => Some(row.checked_sub(1)),
                    (None, Direction::Up) => None,
                    (focus, _) => Some(focus.map_or(0, |row| row + 1))
                        .filter(|&row| row < games + recipes)
                        .map(Some),
                };
                next.inspect(|&focus| choice.focus = focus).is_some()
            }
            Some(Step::Ended(outcome)) if outcome.end == End::Done => {
                let last = outcome.not_imported.len().saturating_sub(visible);
                let next = match direction {
                    Direction::Up => outcome.first_line.checked_sub(1),
                    _ => Some(outcome.first_line + 1).filter(|&line| line <= last),
                };
                next.inspect(|&line| outcome.first_line = line).is_some()
            }
            Some(Step::NoDrive | Step::Copy | Step::Ended(_)) | None => false,
        }
    }

    /// Whether the step on screen already shows what a drive brings.
    fn shows(&self, id: DriveId) -> bool {
        match &self.step {
            Some(Step::NoDrive | Step::SeveralDrives { .. }) => true,
            Some(Step::Drive { id: shown, .. }) => *shown == id,
            Some(Step::Copy | Step::Ended(_)) | None => false,
        }
    }

    pub(super) fn set_visible_lines(&mut self, lines: usize) {
        self.visible_lines = lines;
        if let Some(Step::Ended(outcome)) = &mut self.step {
            let last = outcome.not_imported.len().saturating_sub(lines.max(1));
            outcome.first_line = outcome.first_line.min(last);
        }
    }

    pub(super) fn close(&mut self) {
        self.step = None;
        self.help = false;
        self.recipe = None;
    }
}

impl Shell {
    pub fn import(&self) -> &Import {
        &self.import
    }

    /// Whether the Import screen shows, under quick access or not.
    pub fn import_open(&self) -> bool {
        matches!(
            self.screen,
            Screen::Import { .. }
                | Screen::QuickAccess {
                    over: MenuOver::Import { .. },
                    ..
                }
        )
    }

    /// Whether the import that copies has something for `place`.
    pub(super) fn import_writes_to(&self, place: GamesPlace) -> bool {
        self.import.copying().is_some_and(|copying| {
            let mut candidates = copying.candidates.iter();
            copying.place == place
                || candidates.any(|candidate| self.place_of(candidate.goes_into()) == Some(place))
        })
    }

    /// Where a game of the console is.
    fn place_of(&self, game: Option<&GameId>) -> Option<GamesPlace> {
        let game = self.library.position(game?)?;
        Some(self.library.get(game)?.place)
    }

    /// Bytes that the games chosen take where they go, and those free there once known: at
    /// the first place that they do not fit, or else where new games go.
    pub fn selection_room(&self) -> (u64, Option<u64>) {
        let new_games = self.new_games_place();
        let mut needed = BTreeMap::from([(new_games, 0u64)]);
        let included = self.import.choice().map(|choice| &choice.included);
        for &game in included.into_iter().flatten() {
            let into = self.import.goes_into(game);
            let place = self.place_of(into.as_ref()).unwrap_or(new_games);
            let size = self.import.games().get(game).map_or(0, Candidate::size);
            let needed = needed.entry(place).or_default();
            *needed = needed.saturating_add(size);
        }
        let needed_by_new = needed.get(&new_games).copied().unwrap_or_default();
        let mut places = needed
            .iter()
            .map(|(&place, &bytes)| (bytes, self.free_in(place)));
        places
            .find(|(bytes, free)| free.is_some_and(|free| *bytes > free))
            .unwrap_or_else(|| (needed_by_new, self.free_in(new_games)))
    }

    /// Whether the games chosen fit where they go; the import itself has the last word.
    pub fn selection_fits(&self) -> bool {
        let (needed, free) = self.selection_room();
        free.is_none_or(|free| needed <= free)
    }

    /// Why the games chosen cannot be imported.
    fn import_refusal(&self) -> Option<NoticeKind> {
        if self.import.selection().0 == 0 {
            Some(NoticeKind::NothingSelected)
        } else if !self.selection_fits() {
            Some(NoticeKind::NotEnoughSpace)
        } else {
            None
        }
    }

    /// The seconds the copy still takes; none until its rate is steady.
    pub fn import_remaining(&self) -> Option<u64> {
        self.import.copying()?.remaining_seconds(self.now_ms)
    }

    pub(super) fn open_import(&mut self) -> Vec<Effect> {
        self.import.step = Some(self.import.opening(&self.library));
        self.screen = Screen::Import { dialog: None };
        vec![Effect::ReadFreeSpace]
    }

    /// The Import screen gives way to the one that opened it, the page "Add"
    /// or home, under quick access if it is open.
    pub(super) fn leave_import(&mut self) {
        let (screen, under_menu) = if self.add.is_some() {
            (Screen::Add { dialog: None }, MenuOver::Add { dialog: None })
        } else {
            (Screen::HOME, MenuOver::HOME)
        };
        match &mut self.screen {
            Screen::QuickAccess { over, .. } => *over = under_menu,
            current => *current = screen,
        }
        self.import.close();
    }

    /// Opens the screen on what a drive holds.
    pub(super) fn show_drive(&mut self, id: DriveId) {
        self.screen = Screen::Import { dialog: None };
        self.import.step = Some(self.import.reading(id, &self.library));
    }

    pub(super) fn act_import(&mut self, action: Act, repeat: bool) -> Vec<Effect> {
        if self.import.recipe.is_some() {
            return self.act_recipe(action, repeat);
        }
        if self.import.destination().is_some() {
            return self.act_destination(action, repeat);
        }
        match action {
            Act::Back => {
                if !std::mem::take(&mut self.import.help) {
                    self.leave_import();
                }
                Vec::new()
            }
            Act::Accept => match self.import.accepts() {
                Some(accept) => self.accept_import(accept),
                None => Vec::new(),
            },
            Act::Move(direction) => {
                if self.import.move_focus(direction) {
                    Vec::new()
                } else {
                    self.boundary(Some(direction), repeat)
                }
            }
        }
    }

    fn accept_import(&mut self, accept: ImportAccept) -> Vec<Effect> {
        match accept {
            ImportAccept::Help => self.import.help = true,
            ImportAccept::Drive(id) => {
                self.import.step = Some(self.import.reading(id, &self.library))
            }
            ImportAccept::Start => return self.start_import(),
            ImportAccept::Toggle(game) => {
                if let Some(Step::Drive { choice, .. }) = &mut self.import.step
                    && !choice.included.remove(&game)
                {
                    choice.included.insert(game);
                }
            }
            ImportAccept::Stop => {
                self.screen = Screen::Import {
                    dialog: Some(Dialog::new(Confirm::StopImport)),
                };
            }
            ImportAccept::Finish => self.leave_import(),
            ImportAccept::Recipe(position) => {
                if let Some(found) = self.import.found().cloned() {
                    return self.open_recipe(Find { found, position }, false);
                }
            }
            // The page of a recipe acts on its own.
            ImportAccept::RecipeRow(_) | ImportAccept::Supply(_) => {}
            // So does the list of games.
            ImportAccept::Destination(_) => {}
        }
        Vec::new()
    }

    fn start_import(&mut self) -> Vec<Effect> {
        let (_, total) = self.import.selection();
        if let Some(kind) = self.import_refusal() {
            self.notify(kind, Subject::Import);
            return Vec::new();
        }
        let (Some(Step::Drive { id, choice }), Some(found)) =
            (&self.import.step, self.import.found())
        else {
            return Vec::new();
        };
        let included: Vec<_> = choice.included.iter().copied().collect();
        let candidates: Vec<_> = included
            .iter()
            .filter_map(|&game| self.import.destined(game))
            .collect();
        let mut order: Vec<_> = (0..candidates.len()).collect();
        arrange(&candidates, &mut order);
        self.import.copying = Some(Copying {
            drive: *id,
            label: self.import.drive().and_then(|drive| drive.label.clone()),
            found: Arc::clone(found),
            games: order.iter().map(|&at| included[at]).collect(),
            candidates: order.iter().map(|&at| candidates[at].clone()).collect(),
            place: self.new_games_place(),
            index: 0,
            copied: 0,
            kept: 0,
            total,
            started_ms: self.now_ms,
            stopping: false,
            place_gone: false,
            held: 0,
            added: 0,
            last_before_removal: None,
        });
        self.import.step = Some(Step::Copy);
        vec![Effect::StartImport]
    }

    /// The player confirmed that the copy stops; the importer reports its
    /// end.
    pub(super) fn stop_import(&mut self) -> Vec<Effect> {
        self.dismiss_dialog();
        match &mut self.import.copying {
            Some(copying) => {
                copying.stopping = true;
                vec![Effect::StopImport]
            }
            None => Vec::new(),
        }
    }

    /// The drives are now `drives`: new ones are scanned, and the screen
    /// follows those it reads.
    pub(super) fn drives_changed(&mut self, drives: Vec<Drive>) -> Vec<Effect> {
        let mut effects = Vec::new();
        let mut before = std::mem::take(&mut self.import.drives);
        let last_before = before.iter().map(|source| source.drive.id).max();
        let focus = self.import.step.as_ref().and_then(|step| match step {
            Step::SeveralDrives { focus } => {
                before.iter().position(|source| source.drive.id == *focus)
            }
            _ => None,
        });
        let mut unreadable = Vec::new();
        for drive in drives {
            let known = before
                .iter()
                .position(|source| source.drive.id == drive.id)
                .map(|index| before.remove(index));
            let source = match known {
                Some(known) if known.drive.mounts == drive.mounts => Source { drive, ..known },
                _ => {
                    let scan = if drive.mounts.is_empty() {
                        unreadable.push(drive.id);
                        Scan::Unreadable
                    } else {
                        let (scan, effect) = self.import.scan(&drive, None);
                        effects.extend(effect);
                        scan
                    };
                    Source {
                        announce: drive.plugged_in,
                        drive,
                        scan,
                    }
                }
            };
            self.import.drives.push(source);
        }
        for gone in before {
            let id = gone.drive.id;
            if let Some(copying) = &mut self.import.copying
                && copying.drive == id
            {
                copying.last_before_removal = last_before;
            }
            if let Some(Step::Ended(outcome)) = &mut self.import.step
                && outcome.drive == id
                && let Some(last) = last_before
            {
                outcome.last_drive = last;
            }
            effects.push(Effect::ForgetDrive(id));
            effects.extend(self.installer_drive_gone(InstallerDrive::From(id)));
            self.notices.remove(Subject::Drive(id));
        }
        self.follow_drives(focus.unwrap_or(0));
        for id in unreadable {
            self.scanned(id);
        }
        effects
    }

    /// The step reads a drive that went, or waited for one that came. The
    /// focused drive of several was at `focus`.
    fn follow_drives(&mut self, focus: usize) {
        let ids: Vec<_> = self.import.drives().map(|drive| drive.id).collect();
        let connected = |id| ids.contains(&id);
        match &mut self.import.step {
            Some(Step::Drive { id, .. }) if !connected(*id) => {
                let id = *id;
                self.leave_import();
                self.notify(NoticeKind::DriveRemoved, Subject::Drive(id));
            }
            Some(Step::NoDrive) if !ids.is_empty() => {
                self.import.help = false;
                self.import.step = Some(self.import.opening(&self.library));
            }
            Some(Step::SeveralDrives { focus: id }) => {
                if ids.len() < 2 {
                    self.import.step = Some(self.import.opening(&self.library));
                } else if !connected(*id) {
                    *id = ids[focus.min(ids.len() - 1)];
                }
            }
            Some(Step::Ended(outcome))
                if outcome.end == End::StorageFull && !connected(outcome.drive) =>
            {
                outcome.end = End::DriveRemoved;
            }
            _ => {}
        }
    }

    /// The result of the scan of a drive is known: the screen that waits for
    /// it shows it, or a notice announces it.
    fn scanned(&mut self, id: DriveId) {
        let waits = match &self.import.step {
            Some(Step::Drive { id: read, .. }) => *read == id,
            // The rest of the games, once the drive is plugged back in: a
            // drive connected since the removal.
            Some(Step::Ended(outcome)) => {
                outcome.end == End::DriveRemoved
                    && id > outcome.last_drive
                    && self.import.source(id).is_some_and(Source::holds_games)
            }
            _ => false,
        };
        if waits {
            self.import.step = Some(self.import.reading(id, &self.library));
            let found = self.import.found().cloned();
            self.import.follow_recipe(found.as_ref());
            if self.import.recipe.is_none() {
                self.dismiss_import_dialog();
            }
        }
        self.announce_scan(id);
    }

    /// Whether the games of the import that shows go to a drive, or went to one.
    pub fn imports_to_drive(&self) -> bool {
        let place = match &self.import.step {
            Some(Step::Ended(outcome)) => outcome.place,
            Some(Step::Copy) => self
                .import
                .copying
                .as_ref()
                .map_or(GamesPlace::Console, Copying::place),
            _ => self.new_games_place(),
        };
        place != GamesPlace::Console
    }

    /// Tells what the scan of a drive that was plugged in found, unless the
    /// screen does. A drive without games may be one that holds an update.
    pub(super) fn announce_scan(&mut self, id: DriveId) {
        // The last step of the first boot shows a button for the games.
        let offered = self.focused_games_button().is_some()
            && self
                .import
                .source(id)
                .is_some_and(|source| source.new_games() > 0);
        let shown = self.import.shows(id) || offered;
        let holds_update = self.update.holds_one(id);
        let language = self.language().code();
        let programs = self.programs_to_install(id);
        let programs: Vec<_> = programs
            .map(|recipe| recipe.title.in_language(language).to_owned())
            .collect();
        let Some(source) = self.import.source_mut(id) else {
            return;
        };
        let kind = match &source.scan {
            Scan::Running { .. } => return,
            Scan::Unreadable => Some(NoticeKind::DriveUnreadable),
            Scan::Ended(found)
                if !programs.is_empty() && found.contents.new_games().count() == 0 =>
            {
                Some(match programs.as_slice() {
                    [only] => NoticeKind::ProgramFound(only.clone()),
                    several => NoticeKind::ProgramsToInstall(several.len()),
                })
            }
            Scan::Ended(found) if !found.holds_something() => match holds_update {
                None if !shown => return,
                Some(false) => Some(NoticeKind::NoGamesFound),
                _ => None,
            },
            Scan::Ended(found) => {
                let new = found.contents.new_games().count();
                Some(NoticeKind::GamesToImport(new))
            }
        };
        if std::mem::take(&mut source.announce)
            && !shown
            && let Some(kind) = kind
        {
            self.notify(kind, Subject::Drive(id));
        }
    }

    /// The recipes of the programs that a drive brings and the console lacks.
    fn programs_to_install(&self, id: DriveId) -> impl Iterator<Item = &Recipe> {
        let found = match self.import.source(id).map(|source| &source.scan) {
            Some(Scan::Ended(found)) => found.contents.recipes.as_slice(),
            _ => &[],
        };
        let recipes = found.iter().map(|found| &found.recipe);
        recipes.filter(|recipe| !self.has_program(recipe))
    }

    /// Whether the console has a version of the program of a recipe.
    pub fn has_program(&self, recipe: &Recipe) -> bool {
        let id = GameId::of_recipe(&recipe.id);
        self.library.position(&id).is_some()
    }

    /// How many programs the USB drives bring that the console lacks.
    pub fn programs_on_drives(&self) -> usize {
        let drives = self.import.drives().map(|drive| drive.id);
        let recipes = drives.flat_map(|id| self.programs_to_install(id));
        // Two drives may bring the same one.
        recipes
            .map(|recipe| &recipe.id)
            .collect::<BTreeSet<_>>()
            .len()
    }

    pub(super) fn import_reported(&mut self, report: Report) -> Vec<Effect> {
        match report {
            Report::Checked { drive, scan, files } => {
                if let Some(Source {
                    scan: Scan::Running { files: checked, .. },
                    ..
                }) = self.import.running(drive, scan)
                {
                    *checked = files;
                }
            }
            Report::Scanned { drive, scan, found } => {
                if let Some(source) = self.import.running(drive, scan) {
                    source.scan = found.clone().map_or(Scan::Unreadable, Scan::Ended);
                    self.scanned(drive);
                    return found.map_or_else(Vec::new, |found| self.recipes_found(&found));
                }
            }
            Report::FreeSpace(free) => self.drives.set_free(free),
            Report::Copying { index } => {
                if let Some(copying) = &mut self.import.copying {
                    copying.index = index;
                }
            }
            Report::Progress {
                copied,
                kept,
                total,
            } => {
                if let Some(copying) = &mut self.import.copying {
                    copying.copied = copied;
                    copying.kept = kept;
                    copying.total = total;
                }
            }
            // Its removal has yet to come: it goes again.
            Report::Imported(game) if self.import.removing.contains(&game.id) => {}
            Report::Imported(mut game) => {
                let id = game.id;
                if let GamesPlace::Drive(drive) = game.place
                    && !self.drive_connected(drive)
                {
                    game.files = None;
                }
                let mut effects = self.add_game(game);
                effects.extend(self.storage_game_added(id));
                return effects;
            }
            Report::Updating(game) => {
                self.changing.insert(game);
            }
            Report::Left(game) => {
                self.changing.remove(&game);
            }
            Report::Updated(game) => {
                if let Some(copying) = &mut self.import.copying {
                    copying.added += 1;
                }
                return self.game_changed(game);
            }
            Report::Additions { id, additions } => self.additions_read(id, additions),
            Report::WentBack { id, game } => return self.went_back(id, game),
            Report::PreviousDeleted { id, deleted } => return self.previous_deleted(id, deleted),
            Report::Held(transfer) => {
                if let Some(copying) = &mut self.import.copying {
                    copying.held += 1;
                }
                return self.transfer_held(transfer);
            }
            Report::Removed { id, kept } => return self.game_removed(id, kept),
            Report::Finished(report) => return self.import_ended(report),
        }
        Vec::new()
    }

    /// The end shows in place of the copy, and leads to the games imported, or
    /// in a notice when its screen is closed. The drives are read again: what
    /// they hold may be on the console now.
    fn import_ended(&mut self, report: ImportReport) -> Vec<Effect> {
        let listed = self.listed();
        let Some(copying) = self.import.copying.take() else {
            return Vec::new();
        };
        self.follow_list(&listed);
        let refused = copying.found.contents.refused.len();
        let last_drive = self.import.drives().map(|drive| drive.id).max();
        let imported = report.imported.clone();
        let mut outcome = Outcome::new(&copying, report, last_drive.unwrap_or(copying.drive));
        if outcome.end == End::StorageFull && self.import.source(outcome.drive).is_none() {
            outcome.end = End::DriveRemoved;
        }
        if outcome.end == End::DriveRemoved && self.import.source(copying.drive).is_none() {
            self.forget_update_drive(copying.drive);
        }
        if self.import_open() {
            self.dismiss_import_dialog();
            self.import.step = Some(Step::Ended(outcome));
            self.focus_imported(&imported);
        } else if outcome.end != End::Done || !outcome.is_only_held() {
            let kind = match outcome.end {
                End::DriveRemoved => NoticeKind::RemovedDuringImport {
                    imported: outcome.imported,
                    games: outcome.games,
                },
                End::StorageFull | End::PlaceRemoved => outcome.finished(
                    refused
                        + outcome.games.saturating_sub(
                            outcome.imported + outcome.already_on_console + outcome.held,
                        ),
                ),
                End::Done => outcome.finished(outcome.not_imported.len()),
            };
            self.notify(kind, Subject::Import);
        }
        let mut effects = self.measure_storage();
        effects.extend(self.scan_drives_again());
        effects
    }

    /// A game starts to leave the console: what the drives hold is known again
    /// once it is gone.
    pub(super) fn import_removes(&mut self, id: GameId) {
        self.import.removing.insert(id);
        if self.import.copying.is_none() {
            self.scan_drives_again();
        }
    }

    /// The removal of a game ended; one that could not go shows again.
    fn game_removed(&mut self, id: GameId, kept: Option<hearth_library::Game>) -> Vec<Effect> {
        self.import.removing.remove(&id);
        if let Some(game) = kept {
            self.add_game(game);
            if let Some(game) = self.library.position(&id) {
                self.notify(NoticeKind::NotRemoved, Subject::Game(game));
            }
        }
        let mut effects = self.measure_storage();
        // The end of an import has the drives read again.
        if self.import.copying.is_none() {
            effects.extend(self.scan_drives_again());
        }
        effects
    }

    pub(super) fn scan_drives_again(&mut self) -> Vec<Effect> {
        let mut effects = Vec::new();
        let mut drives = std::mem::take(&mut self.import.drives);
        for source in &mut drives {
            if !source.drive.mounts.is_empty() {
                let before = source.scan.last_found().cloned();
                let (scan, effect) = self.import.scan(&source.drive, before);
                source.scan = scan;
                effects.extend(effect);
            }
        }
        self.import.drives = drives;
        effects
    }

    /// Home will show with the focus on the first of the games `imported`.
    fn focus_imported(&mut self, imported: &[GameId]) {
        let first = self.recent().games().iter().position(|&game| {
            self.library
                .get(game)
                .is_some_and(|game| imported.contains(&game.id))
        });
        if let Some(slot) = first {
            self.home.show_recent(slot);
        }
    }

    /// Closes the dialog of the Import screen, under quick access or not.
    fn dismiss_import_dialog(&mut self) {
        if let Screen::Import { dialog }
        | Screen::QuickAccess {
            over: MenuOver::Import { dialog },
            ..
        } = &mut self.screen
        {
            *dialog = None;
        }
    }

    pub(super) fn import_accepts(&self) -> Accepts {
        self.import
            .accepts()
            .filter(|&accept| match accept {
                ImportAccept::Start => self.import_refusal().is_none(),
                ImportAccept::RecipeRow(RecipeRow::Install) => self.recipe_refusal().is_none(),
                _ => true,
            })
            .map_or(Accepts::Nothing, Accepts::Import)
    }
}
