//! The drives that keep games beside the console's storage: preparing one, the
//! games on it, and what happens when it goes
//! (`docs/adr/0057-games-on-a-second-drive.md`).

use std::cmp::Reverse;
use std::collections::BTreeMap;

use hearth_library::{GamesDrive, GamesDriveId, Place as GamesPlace};

use super::settings::{Place, SettingsRow};
use super::{Confirm, Direction, Disk, Effect, NoticeKind, Shell, Subject, step_in};
use crate::drives::{GamesDrives, GamesPartition};
use crate::storage::{Command, DriveReport};

/// How long the file system of a drive just prepared may take to be mounted.
const MOUNTED_WITHIN_MS: u64 = 30_000;

/// Where the focus is on the page of a drive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DriveFocus {
    /// "Eject" while the drive is connected, "Forget this drive" while it is not.
    Action,
    Game(usize),
}

/// What the page of a drive offers beside its games.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DriveAction {
    /// For a drive that the player can take away.
    Eject,
    /// For one that is not connected.
    Forget,
}

/// A disk that is being erased for games.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Preparing {
    disk: Disk,
    /// Once it is prepared: until when its file system may be mounted.
    mounted_by_ms: Option<u64>,
}

#[derive(Debug, Clone, Default)]
pub(super) struct Drives {
    /// Those that the console prepared, connected or not.
    known: Vec<GamesDrive>,
    /// What udisks2 finds.
    found: GamesDrives,
    /// Those that the library was asked to connect, with where they are.
    connected: Vec<GamesPartition>,
    /// Those not known that the library was asked to record, if they are new.
    offered: Vec<GamesDriveId>,
    /// Those that the library could not read.
    unreadable: Vec<GamesDriveId>,
    /// Those that the player ejects, until they are unmounted.
    ejecting: Vec<GamesDriveId>,
    /// The disk that a dialog asks to erase.
    asked: Option<Disk>,
    preparing: Option<Preparing>,
    /// Bytes free in each place that is connected.
    free: BTreeMap<GamesPlace, u64>,
}

impl Drives {
    fn known(&self, id: GamesDriveId) -> Option<&GamesDrive> {
        self.known.iter().find(|drive| drive.id == id)
    }

    /// Those whose games are within reach.
    pub(super) fn connected(&self) -> Vec<GamesDriveId> {
        let known = self.known.iter().map(|drive| drive.id);
        known.filter(|&id| self.is_connected(id)).collect()
    }

    /// Whether the games of the drive `id` are within reach.
    fn is_connected(&self, id: GamesDriveId) -> bool {
        self.known(id).is_some_and(|drive| drive.connected)
            && self.connected.iter().any(|partition| partition.id == id)
    }

    /// The partition of the drive: of two with one id, the one connected.
    fn partition(&self, id: GamesDriveId) -> Option<&GamesPartition> {
        let mut partitions = self.connected.iter().chain(&self.found.partitions);
        partitions.find(|partition| partition.id == id)
    }

    fn is_damaged(&self, id: GamesDriveId) -> bool {
        self.unreadable.contains(&id)
            || self
                .partition(id)
                .is_some_and(|partition| partition.is_damaged)
    }

    /// The disk that the partition is on.
    fn disk_of(&self, partition: &GamesPartition) -> Option<&Disk> {
        let mut disks = self.found.disks.iter();
        disks.find(|disk| disk.name == partition.disk)
    }

    pub(super) fn set_free(&mut self, free: Vec<(GamesPlace, u64)>) {
        self.free = free.into_iter().collect();
    }

    /// Bytes free in a place, once known.
    pub(super) fn free(&self, place: GamesPlace) -> Option<u64> {
        self.free.get(&place).copied()
    }

    /// The disk being prepared.
    pub(super) fn preparing(&self) -> Option<&Disk> {
        self.preparing.as_ref().map(|preparing| &preparing.disk)
    }

    pub(super) fn next_deadline_ms(&self) -> Option<u64> {
        self.preparing.as_ref()?.mounted_by_ms
    }
}

impl Shell {
    /// The drives that the console prepared for games.
    pub fn games_drives(&self) -> &[GamesDrive] {
        &self.drives.known
    }

    /// Whether the games of the drive are within reach.
    pub fn drive_connected(&self, id: GamesDriveId) -> bool {
        self.drives.is_connected(id)
    }

    /// Whether the drive is there but cannot be read.
    pub fn drive_damaged(&self, id: GamesDriveId) -> bool {
        self.drives.is_damaged(id)
    }

    /// The disks that the player can have erased for games: any but those that
    /// already keep games of this console.
    pub fn preparable_disks(&self) -> Vec<&Disk> {
        let keeps_games = |disk: &Disk| {
            self.drives.found.partitions.iter().any(|partition| {
                partition.disk == disk.name && self.drives.known(partition.id).is_some()
            })
        };
        let disks = self.drives.found.disks.iter();
        disks.filter(|disk| !keeps_games(disk)).collect()
    }

    /// Whether the disk holds games that this console does not know.
    pub fn holds_foreign_games(&self, disk: &Disk) -> bool {
        let mut partitions = self.drives.found.partitions.iter();
        partitions.any(|partition| {
            partition.disk == disk.name
                && self.drives.offered.contains(&partition.id)
                && self.drives.known(partition.id).is_none()
        })
    }

    pub fn preparing_disk(&self) -> Option<&Disk> {
        self.drives.preparing()
    }

    /// The disk that a dialog asks to erase, whether a menu is over it or not.
    pub fn asked_disk(&self) -> Option<&Disk> {
        self.settings_dialog()
            .filter(|&confirm| confirm == Confirm::PrepareDrive)?;
        self.drives.asked.as_ref()
    }

    /// Where the games go that the player adds: the console while the drive chosen
    /// is away.
    pub fn new_games_place(&self) -> GamesPlace {
        self.preferences
            .new_games_drive
            .filter(|&id| self.drives.is_connected(id))
            .map_or(GamesPlace::Console, GamesPlace::Drive)
    }

    /// The places that new games can go to.
    fn places(&self) -> Vec<GamesPlace> {
        let drives = self.drives.known.iter().map(|drive| drive.id);
        let connected = drives.filter(|&id| self.drives.is_connected(id));
        std::iter::once(GamesPlace::Console)
            .chain(connected.map(GamesPlace::Drive))
            .collect()
    }

    /// Whether there is a choice of places for new games.
    pub(super) fn has_places(&self) -> bool {
        self.places().len() > 1
    }

    pub(super) fn change_new_games_place(&mut self, forward: bool) -> Vec<Effect> {
        let mut place = self.new_games_place();
        super::settings::cycle(&mut place, &self.places(), forward);
        self.preferences.new_games_drive = match place {
            GamesPlace::Console => None,
            GamesPlace::Drive(id) => Some(id),
        };
        vec![Effect::StoreSettings]
    }

    /// Bytes that games may still take where the new ones go, once known.
    pub fn free_for_games(&self) -> Option<u64> {
        self.free_in(self.new_games_place())
    }

    /// Bytes that games may still take in `place`, once known.
    pub(super) fn free_in(&self, place: GamesPlace) -> Option<u64> {
        let free = self.drives.free(place)?;
        Some(free.saturating_sub(place.reserve()))
    }

    /// Bytes free on a drive, while it is connected.
    pub fn free_on_drive(&self, id: GamesDriveId) -> Option<u64> {
        self.drives.free(GamesPlace::Drive(id))
    }

    /// The drive to connect to play the game; none while its files are within reach.
    pub fn missing_drive(&self, game: usize) -> Option<&GamesDrive> {
        let game = self.library.get(game)?;
        match game.place {
            GamesPlace::Drive(id) if game.files.is_none() => self.drives.known(id),
            _ => None,
        }
    }

    /// The games kept in `place`, the largest first.
    pub(super) fn games_in(&self, place: GamesPlace) -> Vec<usize> {
        let mut games: Vec<_> = self
            .library
            .rows()
            .iter()
            .copied()
            .filter(|&game| {
                self.library
                    .get(game)
                    .is_some_and(|game| game.place == place)
            })
            .collect();
        games.sort_by_key(|&game| Reverse(self.library.get(game).map(|game| game.size)));
        games
    }

    pub fn games_on_drive(&self, id: GamesDriveId) -> Vec<usize> {
        self.games_in(GamesPlace::Drive(id))
    }

    /// What the page of the drive offers beside its games. One inside the console is
    /// always connected.
    pub fn drive_action(&self, id: GamesDriveId) -> Option<DriveAction> {
        if !self.drives.is_connected(id) {
            return Some(DriveAction::Forget);
        }
        self.drives
            .partition(id)
            .is_some_and(|partition| partition.is_removable)
            .then_some(DriveAction::Eject)
    }

    /// What takes the focus on the page of a drive, in order.
    pub fn drive_page(&self, id: GamesDriveId) -> Vec<DriveFocus> {
        let action = self.drive_action(id).map(|_| DriveFocus::Action);
        let games = self.games_on_drive(id).into_iter().map(DriveFocus::Game);
        action.into_iter().chain(games).collect()
    }

    /// Opens the page of the drive at `row`; one with nothing on it that takes the
    /// focus stays closed.
    pub(super) fn open_drive_page(&mut self, row: usize) {
        let Some(id) = self.drives.known.get(row).map(|drive| drive.id) else {
            return;
        };
        if let Some(&focus) = self.drive_page(id).first() {
            self.settings_screen.place = Place::GamesDrive { id, focus };
            self.stop_repeat();
        }
    }

    /// False at an edge.
    pub(super) fn move_on_drive_page(
        &mut self,
        id: GamesDriveId,
        focus: DriveFocus,
        direction: Direction,
    ) -> bool {
        step_in(&self.drive_page(id), Some(focus), direction)
            .inspect(|&focus| self.settings_screen.place = Place::GamesDrive { id, focus })
            .is_some()
    }

    /// A on the page of a drive.
    pub(super) fn act_drive_page(&mut self, id: GamesDriveId, focus: DriveFocus) -> Vec<Effect> {
        match (focus, self.drive_action(id)) {
            (DriveFocus::Game(game), _) => {
                self.act_storage_game(game);
                Vec::new()
            }
            (DriveFocus::Action, Some(DriveAction::Forget)) => {
                self.show_settings_dialog(Some(Confirm::ForgetDrive { id }));
                Vec::new()
            }
            (DriveFocus::Action, Some(DriveAction::Eject)) => self.eject(id),
            (DriveFocus::Action, None) => Vec::new(),
        }
    }

    /// The drive can be taken away once nothing uses it.
    fn eject(&mut self, id: GamesDriveId) -> Vec<Effect> {
        let place = GamesPlace::Drive(id);
        if let Some((game, closing)) = self.blocked_by()
            && self
                .library
                .get(game)
                .is_some_and(|game| game.place == place)
        {
            let kind = if closing {
                NoticeKind::GameClosing
            } else {
                NoticeKind::CloseFirst
            };
            self.notify(kind, Subject::Game(game));
            return Vec::new();
        }
        if self.import.copies_to(place) || self.transfers.write_to(place) {
            return self.ask_to_wait();
        }
        let partition = self.drives.partition(id);
        let disk = partition.and_then(|partition| self.drives.disk_of(partition));
        let Some(disk) = disk.cloned() else {
            return Vec::new();
        };
        let mut effects = vec![Effect::Storage(Command::Eject { id, disk })];
        self.drives.ejecting.push(id);
        self.drives.connected.retain(|partition| partition.id != id);
        effects.extend(self.drive_out_of_reach(id));
        effects
    }

    pub(super) fn forget_drive(&mut self, id: GamesDriveId) -> Vec<Effect> {
        self.dismiss_dialog();
        let place = GamesPlace::Drive(id);
        let mut effects = self.change_transfers(|transfers| transfers.remove_to(place));
        effects.push(Effect::Storage(Command::Forget(id)));
        effects
    }

    /// A on a disk that can be prepared.
    pub(super) fn act_disk(&mut self, row: usize) -> Vec<Effect> {
        if self.writing() {
            return self.ask_to_wait();
        }
        self.drives.asked = self.preparable_disks().get(row).copied().cloned();
        if self.drives.asked.is_some() {
            self.show_settings_dialog(Some(Confirm::PrepareDrive));
        }
        Vec::new()
    }

    /// The player confirmed that a disk is erased.
    pub(super) fn prepare_drive(&mut self) -> Vec<Effect> {
        self.dismiss_dialog();
        let Some(disk) = self.drives.asked.take() else {
            return Vec::new();
        };
        if self.writing() {
            return self.ask_to_wait();
        }
        self.drives.preparing = Some(Preparing {
            disk: disk.clone(),
            mounted_by_ms: None,
        });
        vec![Effect::Storage(Command::Prepare(disk))]
    }

    /// udisks2 finds other drives.
    pub(super) fn games_drives_changed(&mut self, found: GamesDrives) -> Vec<Effect> {
        let focused = self.focused_drive_row();
        let damaged = |drives: &Drives| {
            let known = drives.known.iter().map(|drive| drive.id);
            known.filter(|&id| drives.is_damaged(id)).count()
        };
        let damaged_before = damaged(&self.drives);
        self.drives.found = found;
        let partitions = &self.drives.found.partitions;
        let found = |id: &GamesDriveId| partitions.iter().any(|partition| partition.id == *id);
        self.drives.offered.retain(found);
        self.drives.unreadable.retain(found);
        if damaged(&self.drives) > damaged_before {
            self.notify(NoticeKind::GamesDriveUnreadable, Subject::GamesDrives);
        }
        let partitions = &self.drives.found.partitions;
        self.drives.ejecting.retain(|&id| {
            let mut mounted = partitions.iter().filter(|partition| partition.at.is_some());
            mounted.any(|partition| partition.id == id)
        });
        let asked = self.drives.asked.as_ref();
        if asked.is_some_and(|asked| !self.drives.found.disks.contains(asked)) {
            self.drives.asked = None;
            if self.settings_dialog() == Some(Confirm::PrepareDrive) {
                self.show_settings_dialog(None);
            }
        }
        let mut effects = self.connect_drives();
        effects.extend(self.offer_new_drives());
        self.drives_listed(focused);
        effects
    }

    /// The library connects each drive that is mounted, and lets go of each one that
    /// is not any more.
    fn connect_drives(&mut self) -> Vec<Effect> {
        let mut effects = Vec::new();
        let found = &self.drives.found.partitions;
        let (kept, gone) = std::mem::take(&mut self.drives.connected)
            .into_iter()
            .partition::<Vec<_>, _>(|partition| found.contains(partition));
        self.drives.connected = kept;
        for GamesPartition { id, .. } in gone {
            effects.push(Effect::Storage(Command::Disconnect(id)));
            effects.extend(self.drive_out_of_reach(id));
        }
        for partition in &self.drives.found.partitions {
            let connected = self.drives.connected.iter();
            if let Some(at) = &partition.at
                && self.drives.known(partition.id).is_some()
                && !self.drives.ejecting.contains(&partition.id)
                && !connected
                    .map(|partition| partition.id)
                    .any(|id| id == partition.id)
            {
                let id = partition.id;
                let at = at.clone();
                effects.push(Effect::Storage(Command::Connect { id, at }));
                self.drives.connected.push(partition.clone());
            }
        }
        effects
    }

    /// The drive went: its games stay, but the one that runs from it ends, and so does
    /// an import that copies to it.
    fn drive_out_of_reach(&mut self, id: GamesDriveId) -> Vec<Effect> {
        let place = GamesPlace::Drive(id);
        let playing = self
            .session_game()
            .and_then(|game| self.library.get(game))
            .is_some_and(|game| game.place == place);
        self.library.put_out_of_reach(place);
        self.drives.free.remove(&place);
        for game in self.games_in(place) {
            self.close_questions(game);
        }
        self.settle_drive_page();
        let mut effects = Vec::new();
        if playing {
            effects.extend(self.bring_home());
            effects.extend(self.game_failed(NoticeKind::DriveRemovedInGame));
        }
        if self.import.copies_to(place) {
            self.import.place_goes();
            effects.push(Effect::ImportPlaceGone);
        }
        effects.extend(self.look_again());
        effects
    }

    /// The library records each drive that it does not know, if it has yet to keep games:
    /// one prepared here, by this shell or by one that ended meanwhile.
    fn offer_new_drives(&mut self) -> Vec<Effect> {
        let mut effects = Vec::new();
        let drives = &mut self.drives;
        for partition in &drives.found.partitions {
            let id = partition.id;
            let erasing = drives.preparing.as_ref().is_some_and(|preparing| {
                preparing.mounted_by_ms.is_none() && preparing.disk.name == partition.disk
            });
            if let Some(at) = &partition.at
                && let Some(disk) = drives.disk_of(partition)
                && drives.known(id).is_none()
                && !drives.offered.contains(&id)
                && !erasing
            {
                effects.push(Effect::Storage(Command::Add {
                    id,
                    at: at.clone(),
                    model: disk.model.clone().unwrap_or_default(),
                    size: disk.size,
                }));
                drives.offered.push(id);
            }
        }
        effects
    }

    /// The file system of the disk prepared never came.
    pub(super) fn tick_drives(&mut self) {
        let now_ms = self.now_ms;
        let late = |preparing: &mut Preparing| {
            preparing.mounted_by_ms.is_some_and(|until| now_ms >= until)
        };
        if self.drives.preparing.take_if(late).is_some() {
            self.notify(NoticeKind::DriveNotPrepared, Subject::GamesDrives);
        }
    }

    pub(super) fn drive_reported(&mut self, report: DriveReport) -> Vec<Effect> {
        match report {
            DriveReport::Known(drives) => {
                let focused = self.focused_drive_row();
                self.drives.known = drives;
                let forgotten: Vec<_> = self
                    .library
                    .rows()
                    .iter()
                    .copied()
                    .filter(
                        |&game| match self.library.get(game).map(|game| game.place) {
                            Some(GamesPlace::Drive(id)) => self.drives.known(id).is_none(),
                            Some(GamesPlace::Console) | None => false,
                        },
                    )
                    .collect();
                for game in forgotten {
                    self.unlist(game);
                }
                let effects = self.connect_drives();
                self.drives_listed(focused);
                effects
            }
            DriveReport::Connected { id, games } => self.drive_connected_with(id, games),
            DriveReport::Prepared => {
                if let Some(preparing) = &mut self.drives.preparing {
                    preparing.mounted_by_ms = Some(self.now_ms + MOUNTED_WITHIN_MS);
                }
                self.offer_new_drives()
            }
            DriveReport::NotPrepared => {
                self.drives.preparing = None;
                self.notify(NoticeKind::DriveNotPrepared, Subject::GamesDrives);
                Vec::new()
            }
            DriveReport::Ejected => {
                self.notify(NoticeKind::DriveEjected, Subject::GamesDrives);
                Vec::new()
            }
            DriveReport::NotEjected(id) => {
                self.drives.ejecting.retain(|&ejecting| ejecting != id);
                self.notify(NoticeKind::DriveNotEjected, Subject::GamesDrives);
                self.connect_drives()
            }
            DriveReport::NotForgotten => {
                self.notify(NoticeKind::DriveNotForgotten, Subject::GamesDrives);
                Vec::new()
            }
            // One that went meanwhile, or that is another connection, is not damaged.
            DriveReport::Unreadable(id) => {
                if !self.drives.connected.iter().any(|drive| drive.id == id) {
                    return Vec::new();
                }
                self.drives.unreadable.push(id);
                self.notify(NoticeKind::GamesDriveUnreadable, Subject::GamesDrives);
                Vec::new()
            }
        }
    }

    /// The games of the drive are within reach: `games` are those it holds.
    fn drive_connected_with(
        &mut self,
        id: GamesDriveId,
        games: Vec<hearth_library::Game>,
    ) -> Vec<Effect> {
        if !self.drives.is_connected(id) {
            return Vec::new();
        }
        self.drives
            .unreadable
            .retain(|&unreadable| unreadable != id);
        let gone: Vec<_> = self
            .games_on_drive(id)
            .into_iter()
            .filter(|&game| {
                let listed = self.library.get(game).map(|game| game.id);
                !games.iter().any(|game| Some(game.id) == listed)
            })
            .collect();
        for game in gone {
            self.unlist(game);
        }
        let mut effects = Vec::new();
        for game in games {
            effects.extend(self.add_game(game));
        }
        self.settle_forget_dialog();
        self.settle_drive_page();
        let prepared = self.drives.preparing.as_ref().is_some_and(|preparing| {
            preparing.mounted_by_ms.is_some()
                && self.drives.partition(id).map(|partition| &partition.disk)
                    == Some(&preparing.disk.name)
        });
        if prepared {
            self.drives.preparing = None;
            self.preferences.new_games_drive = Some(id);
            self.notify(NoticeKind::DriveReady, Subject::GamesDrives);
            effects.push(Effect::StoreSettings);
        }
        effects.push(Effect::ReadFreeSpace);
        effects.extend(self.change_transfers(|transfers| transfers.drive_back(id)));
        effects.extend(self.look_again());
        effects
    }

    /// What the focused row of a drive or of a disk stands for.
    fn focused_drive_row(&self) -> Option<Listed> {
        match self.settings_screen.focused_in_storage()? {
            SettingsRow::GamesDrive(row) => {
                self.drives.known.get(row).map(|it| Listed::Drive(it.id))
            }
            SettingsRow::Disk(row) => {
                let disks = self.preparable_disks();
                disks.get(row).map(|disk| Listed::Disk(disk.name.clone()))
            }
            _ => None,
        }
    }

    /// The drives and the disks are listed anew: what `focused` stands for keeps the
    /// focus, a disk that became a drive included.
    fn drives_listed(&mut self, focused: Option<Listed>) {
        let drive = |id| self.drives.known.iter().position(|drive| drive.id == id);
        let row = match &focused {
            Some(Listed::Drive(id)) => drive(*id).map(SettingsRow::GamesDrive),
            Some(Listed::Disk(name)) => {
                let disks = self.preparable_disks();
                let disk = disks.iter().position(|disk| disk.name == *name);
                disk.map(SettingsRow::Disk).or_else(|| {
                    let mut partitions = self.drives.found.partitions.iter();
                    let partition = partitions.find(|partition| partition.disk == *name)?;
                    drive(partition.id).map(SettingsRow::GamesDrive)
                })
            }
            None => None,
        };
        match row {
            Some(row) => self.settings_screen.storage_listed(row),
            // A was for what went.
            None if focused.is_some() && self.storage_shown() => self.swallow_settings_accept(),
            None => {}
        }
        self.settle_forget_dialog();
        self.settle_drive_page();
    }

    /// The page of a drive that is not known any more closes, and what the focus was on
    /// there may have gone.
    pub(super) fn settle_drive_page(&mut self) {
        let Place::GamesDrive { id, focus } = self.settings_screen.place() else {
            return;
        };
        let page = self.drive_page(id);
        if self.drives.known(id).is_some() && page.contains(&focus) {
            return;
        }
        self.swallow_settings_accept();
        self.settings_screen.place = match page.first() {
            Some(&focus) if self.drives.known(id).is_some() => Place::GamesDrive { id, focus },
            _ => Place::Rows,
        };
    }

    /// A dialog that asks to forget a drive closes once it is connected again.
    fn settle_forget_dialog(&mut self) {
        if let Some(Confirm::ForgetDrive { id }) = self.settings_dialog()
            && (self.drives.known(id).is_none() || self.drives.is_connected(id))
        {
            self.show_settings_dialog(None);
        }
    }
}

/// What a row of the Storage section stands for, wherever it is listed.
enum Listed {
    Drive(GamesDriveId),
    /// By its name.
    Disk(String),
}
