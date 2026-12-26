//! The part of the view that shows the album (`docs/design/content.md`, "Album").

use std::pin::Pin;
use std::sync::Arc;

use cxx_qt_lib::{QList, QString, QUrl, QVariant};
use hearth_album::Entry;
use hearth_library::Interruption;

use crate::album::Contents;
use crate::album_copy::Failure;
use crate::bridge::controller::ffi;
use crate::controller::{
    ShellController, bytes, index, maps, notice_kind, optional_index, unix_ms,
};
use crate::state::{AlbumCopy, AlbumFiles, AlbumOption, Input, Shell};

#[derive(Clone, PartialEq)]
pub struct AlbumView {
    open: bool,
    state: ffi::AlbumState,
    contents: Arc<Contents>,
    /// Another number each time the contents change.
    revision: i32,
    focus: i32,
    selecting: bool,
    /// For each picture, while the player selects some.
    picked: Vec<bool>,
    /// How many pictures the options act on.
    targets: i32,
    /// The focused row of the options; -1 while they are closed.
    option_focus: i32,
    /// Why nothing can be copied, as the notice that says it; -1 when it can.
    copy_refusal: i32,
    /// The label and the size of each USB drive.
    drives: Vec<(String, u64)>,
    /// The focused one of the list; -1 while it is closed.
    drive_focus: i32,
    picture_open: bool,
    controls: bool,
    copy: Option<AlbumCopy>,
}

impl AlbumView {
    pub fn of(shell: &Shell) -> Self {
        let album = shell.album();
        let files = album.files();
        let drives: Vec<_> = shell.copy_drives().collect();
        let picked = album.picked();
        Self {
            open: shell.album_open(),
            state: match files {
                None | Some(AlbumFiles::Reading { spinner: false }) => {
                    ffi::AlbumState::AlbumReading
                }
                Some(AlbumFiles::Reading { spinner: true }) => ffi::AlbumState::AlbumReadingSlowly,
                Some(AlbumFiles::Unreadable) => ffi::AlbumState::AlbumUnreadable,
                Some(AlbumFiles::Read(_)) => ffi::AlbumState::AlbumRead,
            },
            contents: match files {
                Some(AlbumFiles::Read(contents)) => Arc::clone(contents),
                _ => Arc::default(),
            },
            revision: 0,
            focus: index(album.focus()),
            selecting: picked.is_some(),
            picked: picked.map_or_else(Vec::new, |picked| {
                let entries = album.entries().iter();
                entries.map(|entry| picked.contains(entry)).collect()
            }),
            targets: index(album.targets().len()),
            option_focus: optional_index(
                album
                    .options()
                    .and_then(|focus| AlbumOption::ALL.iter().position(|&option| option == focus)),
            ),
            copy_refusal: shell
                .copy_refusal()
                .map_or(-1, |(refusal, _)| notice_kind(&refusal).repr),
            drive_focus: optional_index(
                album
                    .drive_choice()
                    .and_then(|focus| drives.iter().position(|drive| drive.id == focus)),
            ),
            drives: drives
                .into_iter()
                .map(|drive| (drive.label.clone().unwrap_or_default(), drive.size))
                .collect(),
            picture_open: album.player_open(),
            controls: album.shows_controls(),
            copy: album.copy().copied(),
        }
    }

    /// As it follows `before`: the page keeps what it shows while it fades out.
    pub fn after(mut self, before: &Self) -> Self {
        if !self.open {
            return Self {
                open: false,
                option_focus: -1,
                drive_focus: -1,
                ..before.clone()
            };
        }
        let same = Arc::ptr_eq(&self.contents, &before.contents);
        self.revision = before.revision.wrapping_add(i32::from(!same));
        self
    }

    fn entry(&self, picture: i32) -> Option<&Entry> {
        self.contents.entries.get(usize::try_from(picture).ok()?)
    }
}

/// How far the copy is, or how it ended.
fn copy_state(copy: Option<&AlbumCopy>) -> ffi::AlbumCopyState {
    let Some(copy) = copy else {
        return ffi::AlbumCopyState::NoAlbumCopy;
    };
    match copy.end.map(|end| end.result) {
        None if copy.stopping => ffi::AlbumCopyState::CopyStopping,
        None => ffi::AlbumCopyState::CopyRunning,
        Some(Ok(_)) => ffi::AlbumCopyState::CopyDone,
        Some(Err(failure)) => match failure {
            Failure::Busy => ffi::AlbumCopyState::CopyDriveBusy,
            Failure::ReadOnly => ffi::AlbumCopyState::CopyDriveReadOnly,
            Failure::NoRoom => ffi::AlbumCopyState::CopyDriveFull,
            Failure::Interrupted(Interruption::Stopped) => ffi::AlbumCopyState::CopyStopped,
            Failure::Interrupted(Interruption::DriveRemoved) => {
                ffi::AlbumCopyState::CopyDriveRemoved
            }
            Failure::Failed => ffi::AlbumCopyState::CopyFailed,
        },
    }
}

impl ShellController {
    pub(crate) fn album_open(&self) -> bool {
        self.album_view().open
    }

    pub(crate) fn album_state(&self) -> ffi::AlbumState {
        self.album_view().state
    }

    pub(crate) fn album_pictures(&self) -> i32 {
        index(self.album_view().contents.entries.len())
    }

    pub(crate) fn album_bytes(&self) -> f64 {
        bytes(self.album_view().contents.size)
    }

    pub(crate) fn album_revision(&self) -> i32 {
        self.album_view().revision
    }

    pub(crate) fn album_focus(&self) -> i32 {
        self.album_view().focus
    }

    pub(crate) fn album_selecting(&self) -> bool {
        self.album_view().selecting
    }

    pub(crate) fn album_picked(&self) -> QList<bool> {
        self.album_view().picked.iter().copied().collect()
    }

    pub(crate) fn album_targets(&self) -> i32 {
        self.album_view().targets
    }

    pub(crate) fn album_option_focus(&self) -> i32 {
        self.album_view().option_focus
    }

    pub(crate) fn album_copy_refusal(&self) -> i32 {
        self.album_view().copy_refusal
    }

    pub(crate) fn album_drives(&self) -> QList<QVariant> {
        maps(self.album_view().drives.iter().map(|(label, size)| {
            [
                ("label", QVariant::from(&QString::from(label.as_str()))),
                ("bytes", QVariant::from(&bytes(*size))),
            ]
        }))
    }

    pub(crate) fn album_drive_focus(&self) -> i32 {
        self.album_view().drive_focus
    }

    pub(crate) fn picture_open(&self) -> bool {
        self.album_view().picture_open
    }

    pub(crate) fn picture_controls(&self) -> bool {
        self.album_view().controls
    }

    pub(crate) fn album_copy_state(&self) -> ffi::AlbumCopyState {
        copy_state(self.album_view().copy.as_ref())
    }

    pub(crate) fn album_copy_pictures(&self) -> i32 {
        let copy = self.album_view().copy.as_ref();
        copy.map_or(0, |copy| index(copy.pictures))
    }

    pub(crate) fn album_copied_bytes(&self) -> f64 {
        let progress = self.album_view().copy.and_then(|copy| copy.progress);
        progress.map_or(0.0, |(copied, _)| bytes(copied))
    }

    pub(crate) fn album_copy_bytes(&self) -> f64 {
        let progress = self.album_view().copy.and_then(|copy| copy.progress);
        progress.map_or(0.0, |(_, total)| bytes(total))
    }

    pub(crate) fn album_drive_in_use(&self) -> bool {
        let end = self.album_view().copy.and_then(|copy| copy.end);
        end.is_some_and(|end| !end.can_be_removed)
    }

    /// The title is that of the library, or of the file once the game is gone.
    pub(crate) fn album_title(&self, picture: i32) -> QString {
        let view = self.album_view();
        let Some(entry) = view.entry(picture) else {
            return QString::default();
        };
        let library = self.library();
        let game = library.position(&entry.game).and_then(|at| library.get(at));
        let title = match game {
            Some(game) => game.title.as_str(),
            None => {
                let titles = &view.contents.titles;
                titles.get(&entry.game).map_or("", String::as_str)
            }
        };
        QString::from(title)
    }

    pub(crate) fn album_moment(&self, picture: i32) -> f64 {
        let entry = self.album_view().entry(picture);
        entry.map_or(0.0, |entry| unix_ms(entry.taken_at) as f64)
    }

    pub(crate) fn album_thumbnail(&self, picture: i32) -> QUrl {
        let entry = self.album_view().entry(picture);
        let path = entry.map(|entry| self.album_files().thumbnail(entry));
        path.map(|path| local_file(&path)).unwrap_or_default()
    }

    pub(crate) fn album_picture(&self, picture: i32) -> QUrl {
        let entry = self.album_view().entry(picture);
        let path = entry.map(|entry| self.album_files().path(entry));
        path.map(|path| local_file(&path)).unwrap_or_default()
    }

    pub(crate) fn set_album_layout(self: Pin<&mut Self>, columns: i32, rows: i32) {
        self.handle_now(Input::AlbumLayout {
            columns: usize::try_from(columns).unwrap_or_default(),
            rows: usize::try_from(rows).unwrap_or_default(),
        });
    }
}

fn local_file(path: &std::path::Path) -> QUrl {
    path.to_str()
        .map(|path| QUrl::from_local_file(&QString::from(path)))
        .unwrap_or_default()
}
