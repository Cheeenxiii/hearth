//! The Storage section of Settings: what fills the console's storage, the games
//! to remove, and the saves of the games that are not there any more
//! (`docs/design/content.md`, "Storage").

use hearth_games::GameId;
use hearth_library::{Place as GamesPlace, STORAGE_RESERVE, Save, Usage};

use super::games_drives::DriveFocus;
use super::settings::{Place, Section};
use super::{Confirm, Effect, MenuOver, NoticeKind, Screen, Shell, Subject};
use crate::storage::{Command, Report};

/// Free space under which the storage is almost full.
const ALMOST_FULL: u64 = 2_000_000_000;

/// The room left on the console's storage, from the most to the least.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Room {
    #[default]
    Enough,
    AlmostFull,
    Full,
}

impl Room {
    /// That of a storage with `free` bytes left.
    fn left(free: u64) -> Self {
        if free < STORAGE_RESERVE {
            Self::Full
        } else if free < ALMOST_FULL {
            Self::AlmostFull
        } else {
            Self::Enough
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct Storage {
    usage: Option<Usage>,
    /// The bytes that neither games nor saves took when it was measured.
    other: u64,
    /// How many commands have yet to be answered: only the answer to the last one
    /// counts, since those before it may not know of a save deleted since.
    unanswered: u32,
    /// The least room that the player was told of since there was more.
    told: Room,
}

impl Storage {
    /// The saves of the games that are not on the console, in title order.
    pub(super) fn kept_saves(&self) -> &[Save] {
        self.usage.as_ref().map_or(&[], |usage| {
            let kept = usage.saves.partition_point(|save| !save.installed);
            &usage.saves[..kept]
        })
    }

    /// The sizes are read again as Settings opens.
    pub(super) fn forget(&mut self) {
        self.usage = None;
    }

    fn ask(&mut self, command: Command) -> Vec<Effect> {
        self.unanswered += 1;
        vec![Effect::Storage(command)]
    }
}

impl Shell {
    /// What fills the storage, once measured; the saves of the games that are not
    /// on the console come first.
    pub fn storage_usage(&self) -> Option<&Usage> {
        self.storage.usage.as_ref()
    }

    /// The saves of the games that are not on the console, in title order.
    pub fn kept_saves(&self) -> &[Save] {
        self.storage.kept_saves()
    }

    pub fn storage_room(&self) -> Room {
        let usage = self.storage.usage.as_ref();
        usage.map_or(Room::Enough, |usage| Room::left(usage.free))
    }

    /// Tells the player that the storage fills up, outside of a game and of Import,
    /// which says itself what does not fit.
    pub(super) fn settle_storage_room(&mut self) {
        let Some(free) = self.drives.free(GamesPlace::Console) else {
            return;
        };
        // The room it leaves is read before its end.
        if self.import.copying().is_some() {
            return;
        }
        let room = Room::left(free);
        if room <= self.storage.told {
            self.storage.told = room;
            return;
        }
        let can_tell = match &self.screen {
            Screen::QuickAccess {
                over: MenuOver::FirstBoot | MenuOver::Installer { .. },
                ..
            } => false,
            Screen::Home { .. }
            | Screen::Settings { .. }
            | Screen::Add { .. }
            | Screen::Profiles { .. }
            | Screen::QuickAccess { .. } => {
                self.current_launch().is_none() && !self.import_open() && !self.makes_room()
            }
            Screen::Starting
            | Screen::FirstBoot
            | Screen::Installer { .. }
            | Screen::Import { .. }
            | Screen::Launching(_)
            | Screen::Playing
            | Screen::ShuttingDown => false,
        };
        if !can_tell {
            return;
        }
        self.storage.told = room;
        let kind = if room == Room::Full {
            NoticeKind::StorageFilled
        } else {
            NoticeKind::StorageAlmostFull(free)
        };
        self.notify(kind, Subject::Storage);
    }

    /// The bytes taken by neither games nor saves, once measured. What goes or comes
    /// since changes the sums of those at once, and the free space only later.
    pub fn storage_other(&self) -> u64 {
        self.storage.other
    }

    /// The games on the console, the largest first.
    pub fn storage_games(&self) -> Vec<usize> {
        self.games_in(GamesPlace::Console)
    }

    /// The save that a dialog asks to delete, whether a menu is over it or not.
    pub fn save_asked(&self) -> Option<&Save> {
        self.settings_dialog()
            .filter(|&confirm| confirm == Confirm::DeleteSave)?;
        self.focused_save()
    }

    fn focused_save(&self) -> Option<&Save> {
        match self.settings_screen.place() {
            Place::KeptSaves(row) => self.kept_saves().get(row),
            _ => None,
        }
    }

    /// Whether its section shows.
    pub(super) fn storage_shown(&self) -> bool {
        self.settings_open() && self.settings_screen.section() == Section::Storage
    }

    /// Measures the storage anew as its section comes to show.
    pub(super) fn follow_storage(&mut self, was_shown: bool) -> Vec<Effect> {
        if was_shown {
            Vec::new()
        } else {
            self.measure_storage()
        }
    }

    /// `game` came to the console: its saves are no longer without a game.
    pub(super) fn storage_game_added(&mut self, game: GameId) -> Vec<Effect> {
        if let Some(mut usage) = self.storage.usage.clone() {
            for save in usage.saves.iter_mut().filter(|save| save.game == game) {
                save.installed = true;
            }
            self.storage_measured(usage);
        }
        self.measure_storage()
    }

    /// Measures the storage while it shows.
    pub(super) fn measure_storage(&mut self) -> Vec<Effect> {
        if self.storage_shown() {
            self.storage.ask(Command::Measure)
        } else {
            Vec::new()
        }
    }

    pub(super) fn storage_reported(&mut self, report: Report) -> Vec<Effect> {
        match report {
            Report::SaveNotDeleted => {
                self.notify(NoticeKind::SaveNotDeleted, Subject::Console);
                Vec::new()
            }
            Report::Measured(usage) => {
                self.storage.unanswered = self.storage.unanswered.saturating_sub(1);
                // A game that leaves may still be on the disk: its end measures again.
                if self.storage.unanswered == 0
                    && !self.import.removes_games()
                    && let Some(usage) = usage
                {
                    let games = self.storage_games().into_iter();
                    let games = games.filter_map(|game| self.library.get(game));
                    let saves = usage.saves.iter().map(|save| save.size);
                    self.storage.other = games
                        .map(|game| game.size)
                        .chain(saves)
                        .fold(usage.total.saturating_sub(usage.free), u64::saturating_sub);
                    self.storage_measured(usage);
                }
                Vec::new()
            }
            Report::Drive(report) => self.drive_reported(report),
        }
    }

    fn storage_measured(&mut self, mut usage: Usage) {
        let profiles: Vec<_> = self.profiles.listed().map(|profile| profile.id).collect();
        // A profile that is being removed takes its own away.
        usage.saves.retain(|save| profiles.contains(&save.profile));
        usage.saves.sort_by_cached_key(|save| {
            (
                save.installed,
                save.title.is_none(),
                save.title.as_ref().map(|title| title.to_lowercase()),
                save.game,
                profiles.iter().position(|profile| *profile == save.profile),
            )
        });
        let asked = self.save_asked().is_some();
        let focused = self.focused_save().map(|save| (save.profile, save.game));
        self.storage.usage = Some(usage);
        if let (Place::KeptSaves(row), Some(focused)) = (self.settings_screen.place(), focused) {
            let still_there = self
                .kept_saves()
                .iter()
                .position(|save| (save.profile, save.game) == focused);
            if asked && still_there.is_none() {
                self.show_settings_dialog(None);
            }
            self.focus_save(still_there.unwrap_or(row));
        }
    }

    /// The save at `row`, or the last one, takes the focus; without any, the page
    /// closes.
    fn focus_save(&mut self, row: usize) {
        self.settings_screen.place = match self.kept_saves().len().checked_sub(1) {
            Some(last) => Place::KeptSaves(row.min(last)),
            None => Place::Rows,
        };
    }

    /// A on a game of the list.
    pub(super) fn act_storage_game(&mut self, game: usize) {
        match self.blocked_by() {
            Some((open, closing)) if open == game => {
                let kind = if closing {
                    NoticeKind::GameClosing
                } else {
                    NoticeKind::CloseFirst
                };
                self.notify(kind, Subject::Game(game));
            }
            _ if self.is_removable(game) => {
                self.show_settings_dialog(Some(Confirm::RemoveGame { game }));
            }
            _ => {}
        }
    }

    /// The game that a page of Settings lists the games beside, and its place among
    /// them.
    pub(super) fn listed_game(&self, game: usize) -> Option<usize> {
        let games = match self.settings_screen.place() {
            Place::StorageGames(_) => self.storage_games(),
            Place::GamesDrive { id, .. } => self.games_on_drive(id),
            _ => return None,
        };
        games.iter().position(|&at| at == game)
    }

    /// The game that a page of Settings listed at `row` left the library: the next one
    /// takes the focus, or else the one before; without any, the page closes.
    pub(super) fn listed_game_removed(&mut self, row: usize) {
        let next = |games: Vec<usize>| games.get(row).or(games.last()).copied();
        match self.settings_screen.place() {
            Place::GamesDrive { id, .. } => match next(self.games_on_drive(id)) {
                Some(game) => {
                    let focus = DriveFocus::Game(game);
                    self.settings_screen.place = Place::GamesDrive { id, focus };
                }
                None => self.settle_drive_page(),
            },
            _ => {
                self.settings_screen.place =
                    next(self.storage_games()).map_or(Place::Rows, Place::StorageGames);
            }
        }
    }

    /// The player confirmed that the focused save goes: its row does at once.
    pub(super) fn delete_save(&mut self) -> Vec<Effect> {
        self.dismiss_dialog();
        let row = match self.settings_screen.place() {
            Place::KeptSaves(row) if row < self.kept_saves().len() => row,
            _ => return Vec::new(),
        };
        let Some(usage) = &mut self.storage.usage else {
            return Vec::new();
        };
        let Save { profile, game, .. } = usage.saves.remove(row);
        self.focus_save(row);
        self.storage.ask(Command::DeleteSave { profile, game })
    }
}
