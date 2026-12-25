//! The page of a recipe found on a drive, over Import's list: what its program
//! is, the files that the player supplies, and the button that installs it
//! (`docs/design/content.md`, "The page of a recipe").

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use hearth_games::GameId;
use hearth_library::{FoundRecipe, FromGame, Hold, InstallSizes, Need, Prospect, TransferId};
use hearth_recipe::PlayerFile;

use super::add::vertical;
use super::import::Import;
use super::{Act, Confirm, Dialog, Effect, NoticeKind, Screen, Shell, Subject as NoticeSubject};
use crate::importer::Found;
use crate::recipes::{Command, Find, Look, NotAsked, Report, Subject};

/// An element of the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RecipeRow {
    Install,
    /// A file that the player supplies, by its position in the recipe.
    File(usize),
}

/// What the player can supply for a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Supply {
    pub path: PathBuf,
    /// The name of the file or of the folder on the drive, or the title of the game.
    pub name: String,
    pub from: SupplyFrom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SupplyFrom {
    /// The version of the program that the console has.
    Program,
    Drive,
    /// A game of the library.
    Game,
}

impl Supply {
    fn new(path: &Path, from: SupplyFrom) -> Self {
        Self {
            path: path.to_owned(),
            name: file_name(path),
            from,
        }
    }
}

fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// What `games` hold of a file, each under the title of its game, and also under its own
/// name in one that holds several.
fn from_games(games: &[FromGame]) -> impl Iterator<Item = Supply> {
    games.iter().map(|offered| {
        let title = offered.title.clone();
        let same = games.iter().filter(|other| other.title == title);
        Supply {
            path: offered.path.clone(),
            name: match same.count() {
                1 => title,
                _ => format!("{title} · {}", file_name(&offered.path)),
            },
            from: SupplyFrom::Game,
        }
    })
}

/// Why the program cannot be installed now.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RecipeRefusal {
    /// What the console has for it is being read, or it was just asked for.
    Busy,
    Unreadable,
    /// The drive has no file of this name, which the recipe needs.
    LacksDownload(String),
    /// The player has yet to choose this file, by its label.
    LacksFile(String),
    /// It is in the list of transfers.
    UnderWay,
    /// This version is installed, with these files.
    Installed,
    /// The console has an app of this name and the recipe is of a game, or the other way.
    OtherKind,
    /// The program is open.
    Open,
    NoRoom,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Reading {
    UnderWay,
    Failed,
    Read(Prospect),
}

/// The page while it is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecipePage {
    find: Find,
    /// The number of the last look, the only one whose answer counts.
    look: u64,
    reading: Reading,
    /// What is chosen, by the ids of the recipe.
    files: BTreeMap<String, PathBuf>,
    focus: RecipeRow,
    /// The focus of the list of what can be supplied, while it is open.
    choice: Option<usize>,
    /// The program was asked for: its transfer is awaited.
    asked: bool,
    /// Whether the list of transfers opened the page, to choose other files, rather
    /// than the list of what the drive holds.
    from_transfer: bool,
}

impl RecipePage {
    fn new(find: Find, from_transfer: bool) -> Self {
        Self {
            find,
            look: 0,
            reading: Reading::UnderWay,
            files: BTreeMap::new(),
            focus: RecipeRow::Install,
            choice: None,
            asked: false,
            from_transfer,
        }
    }

    pub fn find(&self) -> &Find {
        &self.find
    }

    pub fn found(&self) -> Option<&FoundRecipe> {
        self.find.recipe()
    }

    /// The focused element; none while a list of files is open.
    pub fn focus(&self) -> Option<RecipeRow> {
        self.choice.is_none().then_some(self.focus)
    }

    /// The file whose list is open, by its position, and the focus there.
    pub fn choosing(&self) -> Option<(usize, usize)> {
        match self.focus {
            RecipeRow::File(file) => Some((file, self.choice?)),
            RecipeRow::Install => None,
        }
    }

    fn prospect(&self) -> Option<&Prospect> {
        match &self.reading {
            Reading::Read(prospect) => Some(prospect),
            Reading::UnderWay | Reading::Failed => None,
        }
    }

    /// Whether it takes the place of a version that is installed.
    pub fn replaces_installed(&self) -> bool {
        self.installed_revision().is_some()
    }

    /// Whether the version of the console is older.
    pub fn is_update(&self) -> bool {
        self.installed_revision()
            .is_some_and(|(installed, found)| found > installed)
    }

    /// Whether the version of the console is newer.
    pub fn is_older(&self) -> bool {
        self.installed_revision()
            .is_some_and(|(installed, found)| found < installed)
    }

    /// The revision installed, and that of the recipe.
    fn installed_revision(&self) -> Option<(u64, u64)> {
        let known = self.prospect()?.known.as_ref()?;
        let found = self.found()?;
        known
            .installed
            .then_some((known.revision, found.recipe.revision))
    }

    pub fn sizes(&self) -> InstallSizes {
        self.prospect()
            .map_or_else(InstallSizes::default, |prospect| prospect.sizes)
    }

    fn rows(&self) -> Vec<RecipeRow> {
        let files = self.found().map_or(0, |found| found.recipe.files.len());
        std::iter::once(RecipeRow::Install)
            .chain((0..files).map(RecipeRow::File))
            .collect()
    }

    fn file(&self, position: usize) -> Option<&PlayerFile> {
        self.found()?.recipe.files.get(position)
    }

    /// What can be supplied for a file: what the program already has first, then
    /// the drive's and the library's, and nothing for a file that can be left out.
    pub fn supplies(&self, position: usize) -> Vec<Option<Supply>> {
        let Some((found, file)) = self.found().zip(self.file(position)) else {
            return Vec::new();
        };
        let prospect = self.prospect();
        let known = prospect
            .and_then(|prospect| prospect.known.as_ref()?.files.get(&file.id))
            .map(|path| Supply::new(path, SupplyFrom::Program));
        let drive = found.parts.offered.get(position).into_iter().flatten();
        let drive = drive.map(|path| Supply::new(path, SupplyFrom::Drive));
        let games = prospect.and_then(|prospect| prospect.offered.get(position));
        let games = games.map_or(&[][..], Vec::as_slice);
        let mut supplies: Vec<_> = known
            .into_iter()
            .chain(drive)
            .chain(from_games(games))
            .map(Some)
            .collect();
        if file.optional && !supplies.is_empty() {
            supplies.push(None);
        }
        supplies
    }

    /// What is chosen for a file.
    pub fn supplied(&self, position: usize) -> Option<Supply> {
        let path = self.files.get(&self.file(position)?.id)?;
        self.supplies(position)
            .into_iter()
            .flatten()
            .find(|supply| supply.path == *path)
    }

    /// The position of what is chosen among [`Self::supplies`].
    pub fn chosen(&self, position: usize) -> Option<usize> {
        let path = self
            .file(position)
            .and_then(|file| self.files.get(&file.id));
        self.supplies(position)
            .iter()
            .position(|supply| supply.as_ref().map(|supply| &supply.path) == path)
    }

    /// Chooses what the program already has, and what is the only choice, where the player
    /// has yet to choose something that is still there.
    fn choose_at_first(&mut self) {
        let files = self.found().map_or(0, |found| found.recipe.files.len());
        for position in 0..files {
            if self.supplied(position).is_some() {
                continue;
            }
            self.supply(position, None);
            let first = match self.supplies(position).as_slice() {
                [Some(known), ..] if known.from == SupplyFrom::Program => known.path.clone(),
                [Some(only)] => only.path.clone(),
                _ => continue,
            };
            self.supply(position, Some(&first));
        }
    }

    fn supply(&mut self, position: usize, path: Option<&Path>) {
        let Some(id) = self.file(position).map(|file| file.id.clone()) else {
            return;
        };
        match path {
            Some(path) => self.files.insert(id, path.to_owned()),
            None => self.files.remove(&id),
        };
    }

    /// What the recipe itself lacks, or the choice of the player.
    fn lacks(&self, language: &str) -> Option<RecipeRefusal> {
        let found = self.found()?;
        let recipe = &found.recipe;
        let download = recipe
            .downloads
            .iter()
            .zip(&found.parts.downloads)
            .find(|(_, found)| found.is_empty());
        if let Some((download, _)) = download {
            let name = download.url.rsplit('/').next().unwrap_or_default();
            return Some(RecipeRefusal::LacksDownload(name.to_owned()));
        }
        let file = recipe
            .files
            .iter()
            .find(|file| !file.optional && !self.files.contains_key(&file.id))?;
        let label = file.label.in_language(language).to_owned();
        Some(RecipeRefusal::LacksFile(label))
    }

    /// Whether it would make an app of a game, or a game of an app.
    fn is_of_other_kind(&self) -> bool {
        let known = self.prospect().and_then(|prospect| prospect.known.as_ref());
        known
            .zip(self.found())
            .is_some_and(|(known, found)| known.kind != found.recipe.kind)
    }

    /// Whether the console has this version, with the files chosen.
    fn is_installed(&self) -> bool {
        let known = self.prospect().and_then(|prospect| prospect.known.as_ref());
        known.zip(self.found()).is_some_and(|(known, found)| {
            known.installed && known.revision == found.recipe.revision && known.files == self.files
        })
    }
}

impl Import {
    /// The page of a recipe, while it is open.
    pub fn recipe(&self) -> Option<&RecipePage> {
        self.recipe.as_ref()
    }

    /// The scan that the page was opened from gave way to another, or its drive
    /// went: the page stays on the same recipe, if it is there.
    pub(super) fn follow_recipe(&mut self, found: Option<&Arc<Found>>) {
        let Some(page) = &mut self.recipe else {
            return;
        };
        let position = found.zip(page.found()).and_then(|(found, shown)| {
            let mut recipes = found.contents.recipes.iter();
            recipes.position(|found| found == shown)
        });
        match found.zip(position) {
            Some((found, position)) => {
                page.find = Find {
                    found: found.clone(),
                    position,
                }
            }
            None => self.recipe = None,
        }
    }
}

impl Shell {
    pub(super) fn open_recipe(&mut self, find: Find, from_transfer: bool) -> Vec<Effect> {
        self.import.recipe = Some(RecipePage::new(find, from_transfer));
        let look = self.look_again();
        look.into_iter().chain([Effect::ReadFreeSpace]).collect()
    }

    /// Reads what the console has for the recipe of the page, also again when where its
    /// program goes, or its files come from, is out of reach.
    pub(super) fn look_again(&mut self) -> Option<Effect> {
        let place = self.new_games_place();
        let page = self.import.recipe.as_mut()?;
        self.import.looks += 1;
        page.look = self.import.looks;
        page.reading = Reading::UnderWay;
        Some(Effect::Recipe(Command::Look(Look {
            find: page.find.clone(),
            place,
            number: page.look,
        })))
    }

    /// Why the program of the page cannot be installed; none when it can.
    pub fn recipe_refusal(&self) -> Option<RecipeRefusal> {
        let page = self.import.recipe()?;
        let recipe = &page.found()?.recipe;
        let id = GameId::of_recipe(&recipe.id);
        if page.asked || page.reading == Reading::UnderWay {
            return Some(RecipeRefusal::Busy);
        }
        if page.reading == Reading::Failed {
            return Some(RecipeRefusal::Unreadable);
        }
        if self.is_to_be_installed(&id) {
            return Some(RecipeRefusal::UnderWay);
        }
        if page.is_of_other_kind() {
            return Some(RecipeRefusal::OtherKind);
        }
        if let Some(lacks) = page.lacks(self.language().code()) {
            return Some(lacks);
        }
        if page.is_installed() {
            return Some(RecipeRefusal::Installed);
        }
        if self.is_open(&id) {
            return Some(RecipeRefusal::Open);
        }
        let place = page.prospect()?.place;
        // The transfers that it takes the place of leave it their room.
        let given_back = self
            .transfers
            .entries()
            .iter()
            .filter(|entry| entry.program == Some(id) && entry.transfer.hold.is_some())
            .filter(|entry| entry.transfer.place == place)
            .map(|entry| entry.transfer.progress.to_write)
            .fold(0, u64::saturating_add);
        let free = self.free_in(place)?.saturating_add(given_back);
        (page.sizes().room > free).then_some(RecipeRefusal::NoRoom)
    }

    /// What the program said when it refused the files of the player before.
    pub fn recipe_said(&self) -> Option<&str> {
        let recipe = &self.import.recipe()?.found()?.recipe;
        let transfer = self.held_for_files(&GameId::of_recipe(&recipe.id))?;
        self.refused_files.get(&transfer).map(String::as_str)
    }

    fn held_for_files(&self, program: &GameId) -> Option<TransferId> {
        let mut entries = self.transfers.entries().iter();
        let entry = entries.find(|entry| {
            entry.transfer.hold == Some(Hold::Needs(Need::OtherFiles))
                && entry.program == Some(*program)
        })?;
        Some(entry.transfer.id)
    }

    fn is_open(&self, program: &GameId) -> bool {
        self.transfers
            .open()
            .is_some_and(|open| open.contains(program))
    }

    /// Tells the transfers which programs are open or start: their files stay.
    pub(super) fn follow_open_programs(&mut self) -> Vec<Effect> {
        let known = !self.recovering && self.recovered.is_none();
        let open = known.then(|| {
            let launch = self.current_launch().map(|launch| launch.game);
            let games = self.session_game().into_iter().chain(launch);
            games
                .filter_map(|game| self.library.get(game).map(|game| game.id))
                .collect::<Vec<_>>()
        });
        if self.transfers.open() == open.as_deref() {
            return Vec::new();
        }
        self.change_transfers(|transfers| transfers.set_open(open))
    }

    /// Whether a transfer replaces the files of `program` now, which cannot start
    /// meanwhile.
    pub(super) fn is_being_installed(&self, program: &GameId) -> bool {
        let mut entries = self.transfers.entries().iter();
        entries.any(|entry| entry.program == Some(*program) && entry.phase.has_turn())
    }

    /// Whether a transfer that nothing holds back installs `program`, now or later.
    pub fn is_to_be_installed(&self, program: &GameId) -> bool {
        let mut entries = self.transfers.entries().iter();
        entries.any(|entry| entry.program == Some(*program) && entry.transfer.hold.is_none())
    }

    pub(super) fn act_recipe(&mut self, action: Act, repeat: bool) -> Vec<Effect> {
        let Some(page) = &mut self.import.recipe else {
            return Vec::new();
        };
        match (page.choosing(), action) {
            (Some(_), Act::Back) => page.choice = None,
            (None, Act::Back) => self.leave_recipe(),
            (Some((file, focus)), Act::Accept) => {
                if let Some(supply) = page.supplies(file).get(focus) {
                    page.supply(file, supply.as_ref().map(|supply| supply.path.as_path()));
                    page.choice = None;
                }
            }
            (None, Act::Accept) => match page.focus {
                RecipeRow::Install => return self.install_recipe(),
                RecipeRow::File(file) if page.supplies(file).is_empty() => {
                    let kind = NoticeKind::NothingToSupply;
                    self.notify(kind, NoticeSubject::Import);
                }
                RecipeRow::File(file) => page.choice = Some(page.chosen(file).unwrap_or(0)),
            },
            (Some((file, focus)), Act::Move(direction)) => {
                let all: Vec<_> = (0..page.supplies(file).len()).collect();
                match vertical(&all, focus, direction) {
                    Some(next) => page.choice = Some(next),
                    None => return self.boundary(Some(direction), repeat),
                }
            }
            (None, Act::Move(direction)) => match vertical(&page.rows(), page.focus, direction) {
                Some(next) => page.focus = next,
                None => return self.boundary(Some(direction), repeat),
            },
        }
        Vec::new()
    }

    /// The page gives way to what opened it.
    fn leave_recipe(&mut self) {
        let page = self.import.recipe.take();
        if page.is_some_and(|page| page.from_transfer) {
            self.leave_import();
        }
    }

    /// Installs the program of the page. One that takes the place of another, or
    /// of its saves, asks first.
    fn install_recipe(&mut self) -> Vec<Effect> {
        match self.recipe_refusal() {
            Some(refusal) => {
                self.notify(NoticeKind::CannotInstall(refusal), NoticeSubject::Import);
                Vec::new()
            }
            None if self.replaces() => {
                self.screen = Screen::Import {
                    dialog: Some(Dialog::new(Confirm::ReplaceProgram)),
                };
                Vec::new()
            }
            None => self.ask_for_program(),
        }
    }

    fn replaces(&self) -> bool {
        let prospect = self.import.recipe().and_then(RecipePage::prospect);
        prospect.is_some_and(|prospect| prospect.known.is_some())
    }

    /// The player confirmed that the program takes the place of the other.
    pub(super) fn replace_program(&mut self) -> Vec<Effect> {
        self.dismiss_dialog();
        if self.recipe_refusal().is_some() {
            return self.install_recipe();
        }
        self.ask_for_program()
    }

    fn ask_for_program(&mut self) -> Vec<Effect> {
        let language = self.language().code();
        let drive = self
            .import
            .drive()
            .and_then(|drive| drive.label.clone())
            .unwrap_or_default();
        let place = self.new_games_place();
        let Some(page) = &mut self.import.recipe else {
            return Vec::new();
        };
        let Some(title) = (page.found()).map(|found| found.recipe.title.in_language(language))
        else {
            return Vec::new();
        };
        let ask = Command::Ask {
            title: title.to_owned(),
            find: page.find.clone(),
            files: page.files.clone(),
            drive,
            place,
        };
        page.asked = true;
        vec![Effect::Recipe(ask)]
    }

    /// A transfer that installs the program of the page was added: it takes the
    /// place of those that were held back, and the page closes.
    pub(super) fn program_asked(&mut self, id: TransferId) -> Vec<Effect> {
        let Some(program) = self.transfers.get(id).and_then(|entry| entry.program) else {
            return Vec::new();
        };
        let entries = self.transfers.entries().iter();
        let before: Vec<_> = entries
            .filter(|entry| entry.transfer.id != id && entry.program == Some(program))
            .map(|entry| entry.transfer.id)
            .collect();
        let mut effects = Vec::new();
        for id in before {
            effects.extend(self.change_transfers(|transfers| transfers.remove(id)));
        }
        let page = self.import.recipe().filter(|page| page.asked);
        let shown = page.and_then(RecipePage::found);
        if shown.is_some_and(|found| GameId::of_recipe(&found.recipe.id) == program) {
            self.focus_transfer(id);
            self.leave_recipe();
        }
        effects
    }

    /// Opens the page of the recipe whose files a transfer needs again, if a
    /// connected drive has it.
    pub(super) fn choose_other_files(&mut self, id: TransferId) -> Option<Vec<Effect>> {
        let entry = self.transfers.get(id)?;
        if entry.transfer.hold != Some(Hold::Needs(Need::OtherFiles)) {
            return None;
        }
        let subject = Subject::of(&entry.transfer)?;
        let (drive, find) = self.import.find_recipe(&subject)?;
        self.show_drive(drive);
        Some(self.open_recipe(find, true))
    }

    /// The transfers that wait for the recipes of a drive that was read go on.
    pub(super) fn recipes_found(&mut self, found: &Found) -> Vec<Effect> {
        let entries = self.transfers.entries().iter();
        let back: Vec<_> = entries
            .filter(|entry| {
                Subject::of(&entry.transfer).is_some_and(|subject| {
                    let mut recipes = found.contents.recipes.iter();
                    recipes.any(|found| subject.is_in(found))
                })
            })
            .map(|entry| entry.transfer.id)
            .collect();
        let mut effects = Vec::new();
        for id in back {
            effects.extend(self.transfer_origin_back(id));
        }
        effects
    }

    pub(super) fn recipe_reported(&mut self, report: Report) -> Vec<Effect> {
        match report {
            Report::Prospect(look, prospect) => {
                if let Some(page) = &mut self.import.recipe
                    && page.look == look.number
                {
                    page.reading = prospect.map_or(Reading::Failed, Reading::Read);
                    page.choose_at_first();
                }
            }
            Report::NotAsked(find, why) => {
                if let Some(page) = &mut self.import.recipe
                    && page.found() == find.recipe()
                {
                    page.asked = false;
                }
                let refusal = match why {
                    NotAsked::NoRoom => RecipeRefusal::NoRoom,
                    NotAsked::Unreadable => RecipeRefusal::Unreadable,
                };
                self.notify(NoticeKind::CannotInstall(refusal), NoticeSubject::Import);
            }
            Report::Refused(id, said) => {
                self.refused_files.insert(id, said);
            }
        }
        Vec::new()
    }
}
