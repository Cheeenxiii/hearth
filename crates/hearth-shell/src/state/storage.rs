//! What takes the space of the console's storage, and what the player
//! deletes to make room: Settings > Storage and its two pages
//! (`docs/design/content.md`, "Storage").

use std::cmp::Reverse;
use std::collections::BTreeSet;

use hearth_games::{GameId, ProfileId};
use hearth_library::{ProfileName, STORAGE_RESERVE, Save};

use super::{
    Accepts, Act, Confirm, Dialog, Direction, Effect, MenuOver, NoticeKind, Page, Place, Screen,
    Shell, Subject,
};
use crate::storage::{Measures, Report};

/// Below this many bytes free, the storage is almost full; below
/// [`STORAGE_RESERVE`], it is full.
const ALMOST_FULL: u64 = 2_000_000_000;

/// The save of a profile's game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SaveId {
    pub profile: ProfileId,
    pub game: GameId,
}

impl From<&Save> for SaveId {
    fn from(save: &Save) -> Self {
        Self {
            profile: save.profile,
            game: save.game,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fullness {
    Roomy,
    AlmostFull,
    Full,
}

/// Why a game cannot be removed for now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InUse {
    Open,
    Closing,
}

/// The focus of a list: it follows its item, and passes to the next one, or
/// else to the one before, when that goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Focus<T> {
    item: T,
    position: usize,
}

impl<T: Copy + PartialEq> Focus<T> {
    fn first(list: &[T]) -> Option<Self> {
        Self::at(list, 0)
    }

    fn at(list: &[T], position: usize) -> Option<Self> {
        let position = position.min(list.len().checked_sub(1)?);
        Some(Self {
            item: list[position],
            position,
        })
    }

    /// The focus once the list became `list`; none in an empty one.
    fn follow(self, list: &[T]) -> Option<Self> {
        let moved = list.iter().position(|item| *item == self.item);
        Self::at(list, moved.unwrap_or(self.position))
    }

    /// Up or down; none at an end.
    fn step(self, list: &[T], direction: Direction) -> Option<Self> {
        let next = match direction {
            Direction::Up => self.position.checked_sub(1)?,
            Direction::Down => Some(self.position + 1).filter(|&next| next < list.len())?,
            Direction::Left | Direction::Right => return None,
        };
        Self::at(list, next)
    }
}

/// The measures of the storage, and what is being deleted from it.
#[derive(Debug, Clone, Default)]
pub struct Storage {
    /// The last measures, the saves in the order they are listed.
    measures: Option<Measures>,
    /// Games and saves being deleted: they are not listed any more, and come
    /// back if it fails.
    removing: BTreeSet<usize>,
    deleting: BTreeSet<SaveId>,
    game: Option<Focus<usize>>,
    save: Option<Focus<SaveId>>,
}

impl Storage {
    /// None until measured.
    pub fn measures(&self) -> Option<&Measures> {
        self.measures.as_ref()
    }

    /// The saves on the console.
    fn saves(&self) -> impl Iterator<Item = &Save> {
        let saves = self.measures.iter().flat_map(|measures| &measures.saves);
        saves.filter(|save| !self.deleting.contains(&SaveId::from(*save)))
    }

    /// The bytes of every save; none until measured.
    pub fn saves_size(&self) -> Option<u64> {
        self.measures()?;
        Some(self.saves().map(|save| save.size).sum())
    }

    pub fn fullness(&self) -> Fullness {
        match self.measures().map(|measures| measures.space.free) {
            Some(free) if free < STORAGE_RESERVE => Fullness::Full,
            Some(free) if free < ALMOST_FULL => Fullness::AlmostFull,
            _ => Fullness::Roomy,
        }
    }

    /// The name of the profile that `save` belongs to, where the console has
    /// several.
    pub fn owner(&self, save: &SaveId) -> Option<&ProfileName> {
        let profiles = &self.measures()?.profiles;
        profiles
            .iter()
            .find(|profile| profiles.len() > 1 && profile.id == save.profile)
            .map(|profile| &profile.name)
    }

    /// The end of a removal; false when it is known already.
    pub(super) fn removed(&mut self, game: usize) -> bool {
        self.removing.remove(&game)
    }
}

impl Shell {
    pub fn storage(&self) -> &Storage {
        &self.storage
    }

    /// The games of Settings > Storage, largest first; those of one size in
    /// title order.
    pub fn stored_games(&self) -> Vec<usize> {
        let mut games = self.library.rows().to_vec();
        games.retain(|&game| !self.storage.removing.contains(&game));
        games.sort_by_key(|&game| Reverse(self.library.get(game).map(|game| game.size)));
        games
    }

    /// Whether the game or its save is being deleted.
    pub(super) fn being_deleted(&self, game: usize) -> bool {
        let save = self.library.get(game).map(|listed| SaveId {
            profile: self.library.profile(),
            game: listed.id,
        });
        self.storage.removing.contains(&game)
            || save.is_some_and(|save| self.storage.deleting.contains(&save))
    }

    /// The saves whose game is not on the console, in title order.
    pub fn orphan_saves(&self) -> Vec<&Save> {
        self.storage
            .saves()
            .filter(|save| !save.installed && self.library.position(&save.game).is_none())
            .collect()
    }

    fn orphan_ids(&self) -> Vec<SaveId> {
        self.orphan_saves().into_iter().map(SaveId::from).collect()
    }

    /// The position of the focus on the page shown.
    pub fn storage_focus(&self) -> Option<usize> {
        match self.settings_screen.place() {
            Place::Page(Page::Games) => self.storage.game.map(|focus| focus.position),
            Place::Page(Page::OrphanSaves) => self.storage.save.map(|focus| focus.position),
            _ => None,
        }
    }

    /// The game that cannot be removed for now: the one the console runs.
    pub fn game_in_use(&self) -> Option<(usize, InUse)> {
        let session = self.session.as_ref()?;
        let state = if session.stopping.is_some() || session.stop_at.is_some() {
            InUse::Closing
        } else {
            InUse::Open
        };
        Some((session.game, state))
    }

    /// Opens a page of Settings, its first row focused.
    pub(super) fn open_page(&mut self, page: Page) {
        self.settings_screen.place = Place::Page(page);
        self.storage.game = Focus::first(&self.stored_games());
        self.storage.save = Focus::first(&self.orphan_ids());
    }

    pub(super) fn page_accepts(&self, page: Page) -> Accepts {
        match page {
            Page::About => None,
            Page::Games => self.storage.game.map(|focus| Accepts::Stored(focus.item)),
            Page::OrphanSaves => self.storage.save.map(|focus| Accepts::Save(focus.item)),
        }
        .unwrap_or(Accepts::Nothing)
    }

    /// Up or down the list of a page; false at an edge.
    fn move_on_page(&mut self, page: Page, direction: Direction) -> bool {
        match page {
            Page::About => false,
            Page::Games => {
                let next = self
                    .storage
                    .game
                    .and_then(|focus| focus.step(&self.stored_games(), direction));
                next.inspect(|&focus| self.storage.game = Some(focus))
                    .is_some()
            }
            Page::OrphanSaves => {
                let next = self
                    .storage
                    .save
                    .and_then(|focus| focus.step(&self.orphan_ids(), direction));
                next.inspect(|&focus| self.storage.save = Some(focus))
                    .is_some()
            }
        }
    }

    /// A on a row of a page: a dialog asks before anything is deleted. A
    /// game the console runs is closed first, and none is removed while one a
    /// previous shell left running may still be adopted.
    fn accept_on_page(&mut self, page: Page) {
        let confirm = match self.page_accepts(page) {
            Accepts::Stored(_) if self.recovering => return,
            Accepts::Stored(game) => match self.game_in_use().filter(|&(used, _)| used == game) {
                Some((_, state)) => {
                    let kind = match state {
                        InUse::Open => NoticeKind::CloseFirst,
                        InUse::Closing => NoticeKind::StillClosing,
                    };
                    self.notices.push(kind, Subject::Game(game), self.now_ms);
                    return;
                }
                None => Confirm::RemoveGame(game),
            },
            Accepts::Save(save) => Confirm::DeleteSave(save),
            _ => return,
        };
        self.screen = Screen::Settings {
            dialog: Some(Dialog::new(confirm)),
        };
    }

    /// The list goes on without the game at once.
    pub(super) fn remove_game(&mut self, game: usize) -> Vec<Effect> {
        self.dismiss_dialog();
        self.storage.removing.insert(game);
        vec![Effect::RemoveGame { game }]
    }

    pub(super) fn delete_save(&mut self, save: SaveId) -> Vec<Effect> {
        self.dismiss_dialog();
        self.storage.deleting.insert(save);
        vec![Effect::DeleteSave(save)]
    }

    pub(super) fn storage_reported(&mut self, report: Report) -> Vec<Effect> {
        match report {
            Report::Measured(mut measures) => {
                let title = |save: &Save| save.title.as_deref().map(str::to_lowercase);
                measures
                    .saves
                    .sort_by_cached_key(|save| (title(save).is_none(), title(save), save.game));
                self.storage.measures = Some(measures);
                Vec::new()
            }
            Report::GameRemoved { game, removed } => {
                let pending = self.storage.removed(game);
                if !removed {
                    self.notices
                        .push(NoticeKind::RemoveFailed, Subject::Game(game), self.now_ms);
                    return vec![Effect::MeasureStorage];
                }
                if pending {
                    self.unlist_game(game);
                }
                let mut effects = self.rescan_drives();
                effects.push(Effect::MeasureStorage);
                effects
            }
            Report::SaveDeleted { save, deleted } => {
                self.storage.deleting.remove(&save);
                let saves = self.storage.measures.as_mut().map(|all| &mut all.saves);
                if deleted {
                    if let Some(saves) = saves {
                        saves.retain(|other| SaveId::from(other) != save);
                    }
                    return vec![Effect::MeasureStorage];
                }
                let title = saves
                    .and_then(|saves| saves.iter().find(|other| SaveId::from(*other) == save))
                    .and_then(|save| save.title.clone());
                self.notices.push(
                    NoticeKind::DeleteSaveFailed(title),
                    Subject::Storage,
                    self.now_ms,
                );
                Vec::new()
            }
        }
    }

    /// The pages of the storage follow their lists, and the focus leaves a
    /// section none of whose rows takes it any more.
    pub(super) fn settle_places(&mut self) {
        if let Place::Page(page) = self.settings_screen.place() {
            self.settle_page(page);
        }
        if self.settings_screen.place() == Place::Rows && self.settings_row().is_none() {
            self.settings_screen.place = Place::Sections;
        }
    }

    /// A page whose list is empty closes, and so does a dialog about what is
    /// not listed any more.
    fn settle_page(&mut self, page: Page) {
        let games = self.stored_games();
        let saves = self.orphan_ids();
        self.storage.game = self.storage.game.and_then(|focus| focus.follow(&games));
        self.storage.save = self.storage.save.and_then(|focus| focus.follow(&saves));
        let closes = match page {
            Page::About => false,
            Page::Games => games.is_empty(),
            Page::OrphanSaves => saves.is_empty(),
        };
        if closes {
            self.settings_screen.place = Place::Rows;
        }
        if let Screen::Settings { dialog }
        | Screen::HomeMenu {
            over: MenuOver::Settings { dialog },
            ..
        } = &mut self.screen
        {
            dialog.take_if(|dialog| match dialog.confirm {
                Confirm::RemoveGame(game) => !games.contains(&game),
                Confirm::DeleteSave(save) => !saves.contains(&save),
                Confirm::Switch { .. } | Confirm::Close | Confirm::StopImport => false,
            });
        }
    }

    /// On a page of Settings: B goes back to the row that opened it.
    pub(super) fn act_page(&mut self, page: Page, action: Act, repeat: bool) -> Vec<Effect> {
        match action {
            Act::Back => self.settings_screen.place = Place::Rows,
            Act::Accept => self.accept_on_page(page),
            Act::Move(direction) => {
                if !self.move_on_page(page, direction) {
                    return self.boundary(Some(direction), repeat);
                }
            }
            Act::Home => return self.open_menu(),
        }
        Vec::new()
    }
}
