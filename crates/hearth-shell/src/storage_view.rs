//! The part of the view that shows what fills the console's storage
//! (`docs/design/content.md`, "Storage").

use cxx_qt_lib::{QList, QString, QVariant};
use hearth_library::Save;

use crate::bridge::controller::ffi;
use crate::controller::{ProfileView, QVariantMap, ShellController, bytes, index, list, map, maps};
use crate::state::{Room, Shell};

#[derive(Clone, PartialEq)]
pub struct StorageView {
    /// What the games take, in bytes, as for the other sizes.
    games_size: u64,
    /// The largest first.
    games: Vec<i32>,
    /// None until the storage is measured.
    usage: Option<UsageView>,
    room: ffi::StorageRoom,
    /// The saves of the games that are not on the console.
    kept_saves: Vec<SaveView>,
    /// The one that a dialog asks to delete.
    asked: Option<SaveView>,
}

#[derive(Clone, Copy, PartialEq)]
struct UsageView {
    saves: u64,
    other: u64,
    free: u64,
    total: u64,
}

#[derive(Clone, PartialEq)]
struct SaveView {
    /// Empty when the title of the game is lost.
    title: String,
    size: u64,
    /// The player who made it.
    profile: Option<ProfileView>,
}

impl StorageView {
    pub fn of(shell: &Shell) -> Self {
        let games = shell.storage_games();
        let games_size = games
            .iter()
            .filter_map(|&game| shell.library().get(game))
            .map(|game| game.size)
            .sum();
        Self {
            games_size,
            games: games.into_iter().map(index).collect(),
            usage: shell.storage_usage().map(|usage| {
                let saves = usage.saves.iter().map(|save| save.size).sum();
                UsageView {
                    saves,
                    other: shell.storage_other(),
                    free: usage.free,
                    total: usage.total,
                }
            }),
            room: match shell.storage_room() {
                Room::Enough => ffi::StorageRoom::EnoughRoom,
                Room::AlmostFull => ffi::StorageRoom::AlmostFull,
                Room::Full => ffi::StorageRoom::FullStorage,
            },
            kept_saves: shell
                .kept_saves()
                .iter()
                .map(|save| SaveView::of(save, shell))
                .collect(),
            asked: shell.save_asked().map(|save| SaveView::of(save, shell)),
        }
    }

    /// As it follows `before`: the dialog about a save keeps what it says while
    /// it fades out.
    pub fn after(mut self, before: &Self) -> Self {
        if self.asked.is_none() {
            self.asked.clone_from(&before.asked);
        }
        self
    }

    fn size(&self, part: impl Fn(&UsageView) -> u64) -> f64 {
        self.usage.as_ref().map_or(-1.0, |usage| bytes(part(usage)))
    }
}

impl SaveView {
    fn of(save: &Save, shell: &Shell) -> Self {
        Self {
            title: save.title.clone().unwrap_or_default(),
            size: save.size,
            profile: shell
                .profiles()
                .listed()
                .find(|profile| profile.id == save.profile)
                .map(ProfileView::of),
        }
    }

    fn entries(&self) -> [(&'static str, QVariant); 3] {
        let profile = self.profile.as_ref().map(ProfileView::to_map);
        [
            ("title", QVariant::from(&QString::from(self.title.as_str()))),
            ("size", QVariant::from(&bytes(self.size))),
            ("profile", QVariant::from(&profile.unwrap_or_default())),
        ]
    }
}

impl ShellController {
    pub(crate) fn storage_games_size(&self) -> f64 {
        bytes(self.storage_view().games_size)
    }

    pub(crate) fn storage_games(&self) -> QList<i32> {
        list(self.storage_view().games.iter().copied())
    }

    pub(crate) fn storage_saves(&self) -> f64 {
        self.storage_view().size(|usage| usage.saves)
    }

    pub(crate) fn storage_other(&self) -> f64 {
        self.storage_view().size(|usage| usage.other)
    }

    pub(crate) fn storage_free(&self) -> f64 {
        self.storage_view().size(|usage| usage.free)
    }

    pub(crate) fn storage_total(&self) -> f64 {
        self.storage_view().size(|usage| usage.total)
    }

    pub(crate) fn storage_room(&self) -> ffi::StorageRoom {
        self.storage_view().room
    }

    pub(crate) fn kept_saves(&self) -> QList<QVariant> {
        maps(self.storage_view().kept_saves.iter().map(SaveView::entries))
    }

    pub(crate) fn asked_save(&self) -> QVariantMap {
        let asked = self.storage_view().asked.as_ref();
        asked.map(|save| map(save.entries())).unwrap_or_default()
    }
}
