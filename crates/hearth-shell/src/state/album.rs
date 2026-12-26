//! The album: the pictures that the player takes of a game, their page, the player that shows one
//! and their copy to a USB drive (`docs/design/content.md`, "Album").

use std::collections::HashSet;
use std::sync::Arc;

use hearth_album::Entry;
use hearth_design::sounds::Sound;
use hearth_library::Interruption;

use super::home::step_in_grid;
use super::{
    Accepts, Act, Confirm, Dialog, Direction, Drive, DriveId, Effect, MenuOver, NoticeKind,
    SPINNER_MINIMUM_MS, Screen, Shell, Subject, step_in,
};
use crate::album::{Command, Contents, Report, Shot, TakeError};
use crate::album_copy::{self, Failure, Finished};

/// The capture button held this long asks for something else than a picture.
pub const CAPTURE_HOLD_MS: u64 = 500;
/// The page shows a spinner once its files have been read for this long.
const READING_SPINNER_MS: u64 = 500;
/// How long the player shows the name of a picture and its hints.
pub const CONTROLS_MS: u64 = 4000;

/// A row of the options of the pictures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AlbumOption {
    Copy,
    Delete,
}

impl AlbumOption {
    pub const ALL: [Self; 2] = [Self::Copy, Self::Delete];
}

/// What the page knows of the files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AlbumFiles {
    /// They are being read, for so long that the page shows a spinner or not.
    Reading {
        spinner: bool,
    },
    Unreadable,
    Read(Arc<Contents>),
}

/// The copy that runs, or that ended while its dialog shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AlbumCopy {
    pub drive: DriveId,
    pub pictures: usize,
    /// The bytes copied, of how many; none until the drive is ready.
    pub progress: Option<(u64, u64)>,
    /// The player asked to stop it.
    pub stopping: bool,
    pub end: Option<Finished>,
}

/// The page while it is open, under quick access or not.
#[derive(Debug, Clone)]
struct Page {
    files: AlbumFiles,
    /// When the spinner comes, or may leave.
    spinner_due_ms: Option<u64>,
    /// What was read, while the spinner has not shown long enough.
    read: Option<Option<Contents>>,
    /// The position of the focused picture, which the player shows.
    focus: usize,
    /// The pictures picked, while the player selects some.
    picked: Option<HashSet<Entry>>,
    options: Option<AlbumOption>,
    /// The focused drive of those that the pictures can go to.
    drives: Option<DriveId>,
    player: Option<Player>,
}

/// The player, which shows one picture on the whole screen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Player {
    /// When the name and the hints leave; none once they have.
    controls_until_ms: Option<u64>,
}

#[derive(Debug, Clone, Default)]
pub struct Album {
    /// When the capture button was pressed over a game, until its release.
    pub(super) capture_pressed_ms: Option<u64>,
    page: Option<Page>,
    copy: Option<AlbumCopy>,
    /// The pictures whose files are being deleted.
    deleting: Vec<Entry>,
    /// The grid, as the view lays it out.
    columns: usize,
    rows: usize,
}

/// What the sound of a press on the album depends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct AlbumScene {
    focus: usize,
    /// How many are picked, while the player selects some.
    picked: Option<usize>,
    pub(super) options: Option<AlbumOption>,
    drives: Option<DriveId>,
    player: bool,
    controls: bool,
    entries: usize,
}

/// What A does on the album.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AlbumAccept {
    Open(Entry),
    Pick(Entry),
    Controls,
    /// Reads an album that could not be read again.
    Retry,
    Option(AlbumOption),
    CopyTo(DriveId),
    StopCopy,
}

impl Page {
    fn new(files: AlbumFiles, spinner_due_ms: Option<u64>) -> Self {
        Self {
            files,
            spinner_due_ms,
            read: None,
            focus: 0,
            picked: None,
            options: None,
            drives: None,
            player: None,
        }
    }

    /// The files are read for the first time, or again after a failure.
    fn reading(now_ms: u64) -> Self {
        let files = AlbumFiles::Reading { spinner: false };
        Self::new(files, Some(now_ms + READING_SPINNER_MS))
    }

    /// Shows what was read; none when the files could not be.
    fn show_read(&mut self, contents: Option<Contents>) {
        match contents {
            Some(contents) => self.show(contents),
            None => *self = Self::new(AlbumFiles::Unreadable, None),
        }
    }

    /// The spinner comes when the files take long, then stays long enough to be seen.
    fn follow_spinner(&mut self, now_ms: u64) {
        let AlbumFiles::Reading { spinner } = &mut self.files else {
            return;
        };
        if self.spinner_due_ms.take_if(|due| now_ms >= *due).is_some() && !*spinner {
            *spinner = true;
            self.spinner_due_ms = Some(now_ms + SPINNER_MINIMUM_MS);
        }
        if self.spinner_due_ms.is_none()
            && let Some(contents) = self.read.take()
        {
            self.show_read(contents);
        }
    }

    fn entries(&self) -> &[Entry] {
        match &self.files {
            AlbumFiles::Read(contents) => &contents.entries,
            AlbumFiles::Reading { .. } | AlbumFiles::Unreadable => &[],
        }
    }

    fn focused(&self) -> Option<Entry> {
        self.entries().get(self.focus).copied()
    }

    /// What the options act on, the newest first: the pictures picked, or else the focused one.
    fn targets(&self) -> Vec<Entry> {
        match &self.picked {
            Some(picked) => {
                let entries = self.entries().iter().copied();
                entries.filter(|entry| picked.contains(entry)).collect()
            }
            None => self.focused().into_iter().collect(),
        }
    }

    /// Shows `contents`. The focus stays on its picture; when that one is gone, it goes to the
    /// next one that is left, or else to the last.
    fn show(&mut self, contents: Contents) {
        let left = &contents.entries;
        let place = |entry: &Entry| left.iter().position(|kept| kept == entry);
        let (before, after) = self
            .entries()
            .split_at(self.focus.min(self.entries().len()));
        let next = after.iter().find_map(place);
        let focus = next.or_else(|| before.iter().rev().find_map(place));
        if let Some(picked) = &mut self.picked {
            picked.retain(|entry| left.contains(entry));
        }
        self.focus = focus.unwrap_or(0);
        self.spinner_due_ms = None;
        self.files = AlbumFiles::Read(Arc::new(contents));
        if self.focused().is_none() {
            self.picked = None;
            self.options = None;
            self.drives = None;
            self.player = None;
        } else if self.targets().is_empty() {
            self.options = None;
            self.drives = None;
        }
    }
}

impl Album {
    /// What the page knows of the files; none while it is closed.
    pub fn files(&self) -> Option<&AlbumFiles> {
        self.page.as_ref().map(|page| &page.files)
    }

    pub fn entries(&self) -> &[Entry] {
        self.page.as_ref().map_or(&[], Page::entries)
    }

    /// The position of the focused picture.
    pub fn focus(&self) -> usize {
        self.page.as_ref().map_or(0, |page| page.focus)
    }

    /// The pictures picked; none unless the player selects some.
    pub fn picked(&self) -> Option<&HashSet<Entry>> {
        self.page.as_ref()?.picked.as_ref()
    }

    /// The focused row of the options; none while they are closed.
    pub fn options(&self) -> Option<AlbumOption> {
        self.page.as_ref()?.options
    }

    /// The focused drive of the list to choose from; none while it is closed.
    pub fn drive_choice(&self) -> Option<DriveId> {
        self.page.as_ref()?.drives
    }

    /// The pictures that the options act on, the newest first.
    pub fn targets(&self) -> Vec<Entry> {
        self.page.as_ref().map_or_else(Vec::new, Page::targets)
    }

    pub fn player_open(&self) -> bool {
        self.page.as_ref().is_some_and(|page| page.player.is_some())
    }

    /// Whether the player shows the name of the picture and its hints.
    pub fn shows_controls(&self) -> bool {
        self.controls_until_ms().is_some()
    }

    fn controls_until_ms(&self) -> Option<u64> {
        self.page.as_ref()?.player?.controls_until_ms
    }

    pub fn copy(&self) -> Option<&AlbumCopy> {
        self.copy.as_ref()
    }

    /// The copy under way.
    pub(super) fn copying(&self) -> Option<&AlbumCopy> {
        self.copy.as_ref().filter(|copy| copy.end.is_none())
    }

    pub(super) fn next_deadline_ms(&self) -> Option<u64> {
        let spinner = self.page.as_ref().and_then(|page| page.spinner_due_ms);
        spinner.or_else(|| self.controls_until_ms())
    }

    pub(super) fn tick(&mut self, now_ms: u64) {
        if let Some(player) = self.player_mut() {
            player.controls_until_ms.take_if(|until| now_ms >= *until);
        }
        if let Some(page) = &mut self.page {
            page.follow_spinner(now_ms);
        }
    }

    pub(super) fn set_layout(&mut self, columns: usize, rows: usize) {
        self.columns = columns.max(1);
        self.rows = rows.max(1);
    }

    pub(super) fn close(&mut self) {
        self.page = None;
    }

    /// The options and the list of drives close, as before a sleep.
    pub(super) fn close_layers(&mut self) {
        if let Some(page) = &mut self.page {
            page.options = None;
            page.drives = None;
        }
    }

    pub(super) fn scene(&self) -> Option<AlbumScene> {
        let page = self.page.as_ref()?;
        Some(AlbumScene {
            focus: page.focus,
            picked: page.picked.as_ref().map(HashSet::len),
            options: page.options,
            drives: page.drives,
            player: page.player.is_some(),
            controls: self.shows_controls(),
            entries: page.entries().len(),
        })
    }

    fn player_mut(&mut self) -> Option<&mut Player> {
        self.page.as_mut()?.player.as_mut()
    }
}

impl Shell {
    pub fn album(&self) -> &Album {
        &self.album
    }

    /// Whether the page or its player shows, under quick access or not.
    pub fn album_open(&self) -> bool {
        matches!(
            self.screen,
            Screen::Album { .. }
                | Screen::QuickAccess {
                    over: MenuOver::Album { .. },
                    ..
                }
        )
    }

    /// Whether the page has the presses: no dialog nor layer of the system is over it.
    pub(super) fn album_in_front(&self) -> bool {
        self.screen == Screen::ALBUM && !self.system_layer_open()
    }

    /// Asks for a picture of the game in front, if there is one.
    pub(super) fn take_picture(&self) -> Vec<Effect> {
        let game = self.session_game().filter(|_| self.game_in_front());
        let Some(game) = game.and_then(|game| self.library.get(game)) else {
            return Vec::new();
        };
        vec![Effect::TakePicture(Shot {
            game: game.id,
            title: game.title.clone(),
        })]
    }

    /// The capture button takes a picture when it is released, since only then is it not held.
    pub(super) fn capture_released(&mut self) -> Vec<Effect> {
        match self.album.capture_pressed_ms.take() {
            Some(at) if self.now_ms < at + CAPTURE_HOLD_MS => self.take_picture(),
            _ => Vec::new(),
        }
    }

    /// Opens the page, read anew.
    pub(super) fn open_album(&mut self) -> Vec<Effect> {
        self.album.page = Some(Page::reading(self.now_ms));
        self.screen = Screen::ALBUM;
        vec![Effect::Album(Command::Read)]
    }

    /// The page or its player without the layers over it.
    pub(super) fn show_album(&mut self) {
        self.album.close_layers();
        self.screen = Screen::ALBUM;
    }

    /// The dialog that shows how far the copy is, over the page.
    fn show_copy(&mut self) {
        self.screen = Screen::Album {
            dialog: Some(Dialog::new(Confirm::CopyPictures)),
        };
    }

    pub(super) fn album_reported(&mut self, report: Report) -> Vec<Effect> {
        match report {
            Report::Taken(result) => {
                let kind = match result {
                    Ok(()) => NoticeKind::PictureSaved,
                    Err(TakeError::NoRoom) => NoticeKind::PictureNotSavedStorageFull,
                    Err(TakeError::Failed) => NoticeKind::PictureNotSaved,
                };
                self.notify(kind, Subject::Album);
                if result.is_ok() && self.album.page.is_some() {
                    return vec![Effect::Album(Command::Read)];
                }
            }
            Report::Read(contents) => {
                let deleting = &self.album.deleting;
                let contents = contents.map(|mut contents| {
                    contents.entries.retain(|entry| !deleting.contains(entry));
                    contents
                });
                if let Some(page) = &mut self.album.page {
                    if page.files == (AlbumFiles::Reading { spinner: true })
                        && page.spinner_due_ms.is_some()
                    {
                        page.read = Some(contents);
                    } else {
                        page.show_read(contents);
                    }
                }
                self.dismiss_empty_question();
            }
            Report::Deleted { entries, whole } => {
                self.album.deleting.retain(|entry| !entries.contains(entry));
                if !whole {
                    self.notify(NoticeKind::PicturesNotDeleted, Subject::Album);
                }
            }
        }
        Vec::new()
    }

    /// The question whether to delete pictures closes with the last of them.
    fn dismiss_empty_question(&mut self) {
        let empty = self.album.targets().is_empty();
        if let Some(dialog) = self.album_dialog_mut()
            && empty
        {
            dialog.take_if(|dialog| dialog.confirm == Confirm::DeletePictures);
        }
    }

    fn album_dialog_mut(&mut self) -> Option<&mut Option<Dialog>> {
        match &mut self.screen {
            Screen::Album { dialog }
            | Screen::QuickAccess {
                over: MenuOver::Album { dialog },
                ..
            } => Some(dialog),
            _ => None,
        }
    }

    pub(super) fn album_copy_reported(&mut self, report: album_copy::Report) -> Vec<Effect> {
        match report {
            album_copy::Report::Progress { copied, total } => {
                if let Some(copy) = &mut self.album.copy {
                    copy.progress = Some((copied, total));
                }
                Vec::new()
            }
            album_copy::Report::Finished(finished) => {
                if self.album.copying().is_none() {
                    return Vec::new();
                }
                let shown = self
                    .album_dialog_mut()
                    .is_some_and(|dialog| dialog.is_some());
                match &mut self.album.copy {
                    Some(copy) if shown => copy.end = Some(finished),
                    _ => {
                        let copied = self.album.copy.take();
                        let pictures = copied.map_or(0, |copy| copy.pictures);
                        self.tell_copy_ended(pictures, finished);
                    }
                }
                self.release_drive().into_iter().collect()
            }
        }
    }

    /// The end of a copy whose dialog is closed. The player who stopped it knows.
    fn tell_copy_ended(&mut self, pictures: usize, finished: Finished) {
        let kind = match (finished.result, finished.can_be_removed) {
            (Ok(_), true) => NoticeKind::PicturesCopied(pictures),
            (Ok(_), false) => NoticeKind::PicturesCopiedDriveInUse(pictures),
            (Err(Failure::Interrupted(Interruption::Stopped)), true) => return,
            (Err(Failure::Interrupted(Interruption::DriveRemoved)), _) => {
                NoticeKind::DriveRemovedDuringCopy
            }
            (Err(_), false) => NoticeKind::PicturesNotCopiedDriveInUse,
            (Err(Failure::NoRoom), true) => NoticeKind::NoRoomToCopy,
            (Err(Failure::ReadOnly), true) => NoticeKind::DriveReadOnly,
            (Err(Failure::Busy), true) => NoticeKind::DriveBusy,
            (Err(Failure::Failed), true) => NoticeKind::PicturesNotCopied,
        };
        self.notify(kind, Subject::Album);
    }

    /// The USB drives that pictures can go to.
    pub fn copy_drives(&self) -> impl Iterator<Item = &Drive> {
        let drives = self.import.drives();
        drives.filter(|drive| !drive.mounts.is_empty())
    }

    /// Why no picture can be copied now. The copy that runs is no reason: it can be shown.
    pub fn copy_refusal(&self) -> Option<(NoticeKind, Subject)> {
        if self.album.copying().is_some() {
            return None;
        }
        self.write_under_way().or_else(|| {
            let none = self.copy_drives().next().is_none();
            none.then_some((NoticeKind::ConnectUsbDrive, Subject::Album))
        })
    }

    /// The drive that the list has focused went: its neighbour takes the focus, and the list
    /// closes with the last one. `before` are the drives there were.
    pub(super) fn follow_copy_drives(&mut self, before: &[DriveId]) {
        let ids: Vec<_> = self.copy_drives().map(|drive| drive.id).collect();
        if let Some(page) = &mut self.album.page
            && let Some(focus) = page.drives
            && !ids.contains(&focus)
        {
            let place = before.iter().position(|&id| id == focus).unwrap_or(0);
            page.drives = ids.get(place).or(ids.last()).copied();
        }
    }

    /// ≡ opens the options of the focused picture, or of those picked, and closes them.
    pub(super) fn toggle_album_options(&mut self) {
        if let Some(page) = &mut self.album.page
            && page.drives.is_none()
        {
            page.options = match page.options {
                Some(_) => None,
                None if page.targets().is_empty() => None,
                None => Some(AlbumOption::Copy),
            };
        }
    }

    /// Y starts a selection on the grid, and leaves it; whether it did.
    pub(super) fn toggle_selection(&mut self) -> bool {
        let in_front = self.album_in_front();
        let Some(page) = self.album.page.as_mut().filter(|_| in_front) else {
            return false;
        };
        if page.options.is_some() || page.player.is_some() || page.entries().is_empty() {
            return false;
        }
        page.picked = match page.picked {
            Some(_) => None,
            None => Some(HashSet::new()),
        };
        true
    }

    /// L2 and R2 on the grid go up or down by as many rows as it shows.
    pub(super) fn page_album(&mut self, direction: Direction, repeat: bool) -> Vec<Effect> {
        let in_front = self.album_in_front();
        let (columns, rows) = (self.album.columns.max(1), self.album.rows.max(1));
        let Some(page) = self.album.page.as_mut().filter(|_| in_front) else {
            return Vec::new();
        };
        if page.options.is_some() || page.player.is_some() {
            return Vec::new();
        }
        let Some(last) = page.entries().len().checked_sub(1) else {
            return Vec::new();
        };
        let (row, column) = (page.focus / columns, page.focus % columns);
        let row = match direction {
            Direction::Up | Direction::Left => row.saturating_sub(rows),
            Direction::Down | Direction::Right => (row + rows).min(last / columns),
        };
        let focus = (row * columns + column).min(last);
        if focus == page.focus {
            if !repeat {
                self.sound = Some(Sound::Boundary);
            }
            return self.boundary(Some(direction), repeat);
        }
        page.focus = focus;
        self.sound = self.move_sound(repeat);
        Vec::new()
    }

    fn album_accept(&self) -> Option<AlbumAccept> {
        let page = self.album.page.as_ref()?;
        if let Some(drive) = page.drives {
            return Some(AlbumAccept::CopyTo(drive));
        }
        if let Some(option) = page.options {
            let refused = option == AlbumOption::Copy && self.copy_refusal().is_some();
            return (!refused).then_some(AlbumAccept::Option(option));
        }
        if page.files == AlbumFiles::Unreadable {
            return Some(AlbumAccept::Retry);
        }
        let entry = page.focused()?;
        Some(if page.player.is_some() {
            AlbumAccept::Controls
        } else if page.picked.is_some() {
            AlbumAccept::Pick(entry)
        } else {
            AlbumAccept::Open(entry)
        })
    }

    pub(super) fn album_accepts(&self) -> Accepts {
        self.album_accept().map_or(Accepts::Nothing, Accepts::Album)
    }

    /// What the button of the dialog of the copy does: it stops the copy, or closes the dialog
    /// once it has ended.
    pub(super) fn copy_dialog_accepts(&self, dialog: Dialog) -> Accepts {
        match self.album.copying() {
            Some(copy) if copy.stopping => Accepts::Nothing,
            Some(_) => Accepts::Album(AlbumAccept::StopCopy),
            None => Accepts::Button(dialog),
        }
    }

    pub(super) fn act_album(&mut self, action: Act, repeat: bool) -> Vec<Effect> {
        let Some(page) = &self.album.page else {
            return Vec::new();
        };
        if let Some(focus) = page.drives {
            self.act_copy_drives(focus, action, repeat)
        } else if let Some(focus) = page.options {
            self.act_album_options(focus, action, repeat)
        } else if page.player.is_some() {
            self.act_player(action, repeat)
        } else {
            self.act_grid(action, repeat)
        }
    }

    fn act_grid(&mut self, action: Act, repeat: bool) -> Vec<Effect> {
        let columns = self.album.columns.max(1);
        let now_ms = self.now_ms;
        let Some(page) = &mut self.album.page else {
            return Vec::new();
        };
        match action {
            Act::Move(direction) => {
                let next = step_in_grid(page.focus, page.entries().len(), columns, direction);
                match next {
                    Some(focus) => page.focus = focus,
                    None => return self.boundary(Some(direction), repeat),
                }
            }
            Act::Back if page.picked.is_some() => page.picked = None,
            Act::Back => self.screen = Screen::HOME,
            Act::Accept if page.files == AlbumFiles::Unreadable => {
                *page = Page::reading(now_ms);
                return vec![Effect::Album(Command::Read)];
            }
            Act::Accept => {
                let focused = page.focused();
                match (focused, &mut page.picked) {
                    (Some(entry), Some(picked)) => {
                        if !picked.remove(&entry) {
                            picked.insert(entry);
                        }
                    }
                    (Some(_), None) => {
                        page.player = Some(Player {
                            controls_until_ms: Some(now_ms + CONTROLS_MS),
                        });
                    }
                    (None, _) => {}
                }
            }
        }
        Vec::new()
    }

    /// Left and right show the picture before and the next one; up, down and A bring the name and
    /// the hints, which A sends away too.
    fn act_player(&mut self, action: Act, repeat: bool) -> Vec<Effect> {
        let shows_until = Some(self.now_ms + CONTROLS_MS);
        let Some(page) = &mut self.album.page else {
            return Vec::new();
        };
        let pictures = page.entries().len();
        let Some(player) = &mut page.player else {
            return Vec::new();
        };
        match action {
            Act::Move(direction @ (Direction::Left | Direction::Right)) => {
                let next = match direction {
                    Direction::Left => page.focus.checked_sub(1),
                    _ => Some(page.focus + 1).filter(|&next| next < pictures),
                };
                let Some(next) = next else {
                    return self.boundary(Some(direction), repeat);
                };
                page.focus = next;
                if player.controls_until_ms.is_some() {
                    player.controls_until_ms = shows_until;
                }
            }
            Act::Move(_) => player.controls_until_ms = shows_until,
            Act::Accept => {
                player.controls_until_ms = match player.controls_until_ms {
                    Some(_) => None,
                    None => shows_until,
                };
            }
            Act::Back => page.player = None,
        }
        Vec::new()
    }

    fn act_album_options(&mut self, focus: AlbumOption, action: Act, repeat: bool) -> Vec<Effect> {
        let next = match action {
            Act::Back => None,
            Act::Move(direction @ (Direction::Up | Direction::Down)) => {
                match step_in(&AlbumOption::ALL, Some(focus), direction) {
                    Some(next) => Some(next),
                    None => return self.boundary(Some(direction), repeat),
                }
            }
            Act::Move(direction) => return self.boundary(Some(direction), repeat),
            Act::Accept => {
                return match focus {
                    AlbumOption::Copy => self.choose_copy(),
                    AlbumOption::Delete => {
                        self.screen = Screen::Album {
                            dialog: Some(Dialog::new(Confirm::DeletePictures)),
                        };
                        Vec::new()
                    }
                };
            }
        };
        if let Some(page) = &mut self.album.page {
            page.options = next;
        }
        Vec::new()
    }

    /// Copies to the only drive, or has the player choose one. While a copy runs, shows it.
    fn choose_copy(&mut self) -> Vec<Effect> {
        if self.album.copying().is_some() {
            self.album.close_layers();
            self.show_copy();
            return Vec::new();
        }
        if let Some((kind, subject)) = self.copy_refusal() {
            self.notify(kind, subject);
            return Vec::new();
        }
        let ids: Vec<_> = self.copy_drives().map(|drive| drive.id).collect();
        match ids.as_slice() {
            [] => Vec::new(),
            [only] => self.start_copy(*only),
            [first, ..] => {
                if let Some(page) = &mut self.album.page {
                    page.drives = Some(*first);
                }
                Vec::new()
            }
        }
    }

    fn act_copy_drives(&mut self, focus: DriveId, action: Act, repeat: bool) -> Vec<Effect> {
        let next = match action {
            Act::Back => None,
            Act::Move(direction @ (Direction::Up | Direction::Down)) => {
                let ids: Vec<_> = self.copy_drives().map(|drive| drive.id).collect();
                match step_in(&ids, Some(focus), direction) {
                    Some(next) => Some(next),
                    None => return self.boundary(Some(direction), repeat),
                }
            }
            Act::Move(direction) => return self.boundary(Some(direction), repeat),
            Act::Accept => return self.start_copy(focus),
        };
        if let Some(page) = &mut self.album.page {
            page.drives = next;
        }
        Vec::new()
    }

    /// The pictures go to `drive`, which nothing else reads until the end. A write that started
    /// since the list opened comes first.
    fn start_copy(&mut self, drive: DriveId) -> Vec<Effect> {
        if let Some((kind, subject)) = self.copy_refusal() {
            self.notify(kind, subject);
            return Vec::new();
        }
        let entries = self.album.targets();
        self.leave_selection();
        self.album.copy = Some(AlbumCopy {
            drive,
            pictures: entries.len(),
            progress: None,
            stopping: false,
            end: None,
        });
        self.import.hold(drive);
        self.show_copy();
        vec![Effect::AlbumCopy(album_copy::Command::Copy {
            drive,
            entries,
            zone: self.time_zone().to_owned(),
        })]
    }

    /// What the options did is done: they close, with the selection they were for.
    fn leave_selection(&mut self) {
        self.album.close_layers();
        if let Some(page) = &mut self.album.page {
            page.picked = None;
        }
    }

    /// A on the dialog of the copy stops it, and the dialog stays to show its end. Once it has
    /// ended, closes the dialog.
    pub(super) fn accept_copy_dialog(&mut self) -> Vec<Effect> {
        match &mut self.album.copy {
            Some(copy) if copy.end.is_none() => {
                if std::mem::replace(&mut copy.stopping, true) {
                    Vec::new()
                } else {
                    vec![Effect::AlbumCopy(album_copy::Command::Stop)]
                }
            }
            _ => {
                self.dismiss_dialog();
                Vec::new()
            }
        }
    }

    /// The end that no dialog shows any more is forgotten.
    pub(super) fn settle_copy(&mut self) {
        let shown = matches!(
            self.screen,
            Screen::Album { dialog: Some(_) }
                | Screen::QuickAccess {
                    over: MenuOver::Album { dialog: Some(_) },
                    ..
                }
        );
        if !shown {
            self.album.copy.take_if(|copy| copy.end.is_some());
        }
    }

    /// The pictures leave the page at once; their files follow.
    pub(super) fn delete_pictures(&mut self) -> Vec<Effect> {
        self.dismiss_dialog();
        let gone = self.album.targets();
        self.leave_selection();
        if let Some(page) = &mut self.album.page
            && let AlbumFiles::Read(contents) = &page.files
        {
            let entries = contents.entries.iter().copied();
            let contents = Contents {
                entries: entries.filter(|entry| !gone.contains(entry)).collect(),
                ..Contents::clone(contents)
            };
            page.show(contents);
        }
        self.album.deleting.extend(&gone);
        vec![Effect::Album(Command::Delete(gone))]
    }
}
