//! Updating the system from a USB drive: the updates that the drives hold,
//! the one being applied, which goes on while its screens are closed, and
//! those screens, in Settings (`docs/design/lifecycle.md`, "Update").

use std::path::{Path, PathBuf};

use hearth_design::sounds::Sound;

use super::import::Copying;
use super::{Accepts, Act, Direction, Effect, NoticeKind, Place, PowerRequest, Shell, Subject};
use crate::drives::{Drive, DriveId};
use crate::updates::{Failure, Report, Update};

/// The removal of a drive is known up to this long after the read that it cut
/// short.
const REMOVAL_LAG_MS: u64 = 2000;

/// The charge an update asks for without the charger, in percent.
const MIN_CHARGE: u8 = 30;

/// The row of the System update page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UpdateRow {
    /// Leads to the update found, or to the one being applied.
    Install,
    /// Leads to the restart that ends the update.
    Restart,
}

/// What the stage of the update shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UpdateStep {
    /// The update of this drive.
    Found(DriveId),
    Applying,
    Ready,
    Stopped,
}

/// The buttons of the stage, in their order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UpdateButton {
    /// Goes on with the step; closes the stage of an update that stopped.
    Main,
    Later,
}

impl UpdateStep {
    pub fn buttons(self) -> &'static [UpdateButton] {
        match self {
            Self::Found(_) | Self::Ready => &[UpdateButton::Main, UpdateButton::Later],
            Self::Applying => &[],
            Self::Stopped => &[UpdateButton::Main],
        }
    }
}

/// Why an update stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stop {
    DriveRemoved,
    Failed(Failure),
}

/// How far the update is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub enum Progress {
    #[default]
    None,
    Applying {
        version: String,
        percent: u8,
        /// None when no connected drive holds what is read.
        drive: Option<DriveId>,
    },
    /// The version starts at the next boot.
    Ready { version: String },
    Stopped {
        stop: Stop,
        /// None when it was not known.
        drive: Option<DriveId>,
        at_ms: u64,
    },
}

/// What a drive holds.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Held {
    /// It is looked at.
    Unknown,
    Nothing,
    Update(Update),
    Untrusted,
}

/// A connected drive.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Source {
    drive: DriveId,
    mounts: Vec<PathBuf>,
    /// Whether what it holds is announced.
    announce: bool,
    held: Held,
    /// How many looks have not answered yet: only the last one counts.
    looks: usize,
    /// Whether the stage closed over its offer, to look at it again.
    withdrawn: bool,
}

impl Source {
    fn update(&self) -> Option<&Update> {
        match &self.held {
            Held::Update(update) => Some(update),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SystemUpdate {
    /// In the order they were connected.
    sources: Vec<Source>,
    progress: Progress,
}

impl SystemUpdate {
    pub fn progress(&self) -> &Progress {
        &self.progress
    }

    /// The update offered: that of the drive connected last.
    fn offer(&self) -> Option<&Update> {
        self.sources.iter().rev().find_map(Source::update)
    }

    /// The update that `drive` holds.
    fn on(&self, drive: DriveId) -> Option<&Update> {
        self.sources
            .iter()
            .find(|source| source.drive == drive)?
            .update()
    }

    /// The version offered, being applied or ready.
    fn version(&self) -> Option<&str> {
        match &self.progress {
            Progress::Applying { version, .. } | Progress::Ready { version } => Some(version),
            Progress::None | Progress::Stopped { .. } => {
                self.offer().map(|update| update.version.as_str())
            }
        }
    }

    pub fn row(&self) -> Option<UpdateRow> {
        match self.progress {
            Progress::Ready { .. } => Some(UpdateRow::Restart),
            _ => self.version().map(|_| UpdateRow::Install),
        }
    }

    pub(super) fn applying(&self) -> bool {
        matches!(self.progress, Progress::Applying { .. })
    }

    /// Whether `drive` holds an update, damaged or not; none while it is
    /// looked at.
    pub(super) fn holds_one(&self, drive: DriveId) -> Option<bool> {
        let source = self.sources.iter().find(|source| source.drive == drive);
        match source?.held {
            Held::Unknown => None,
            Held::Nothing => Some(false),
            Held::Update(_) | Held::Untrusted => Some(true),
        }
    }

    /// The player knows why the last update stopped, or has another one.
    fn forget_stop(&mut self) {
        if matches!(self.progress, Progress::Stopped { .. }) {
            self.progress = Progress::None;
        }
    }

    /// Whether the only update there is, on a drive, is damaged.
    pub fn damaged(&self) -> bool {
        self.progress == Progress::None
            && self.offer().is_none()
            && self
                .sources
                .iter()
                .any(|source| source.held == Held::Untrusted)
    }

    /// The drive seen at `mount`.
    fn mounted_at(&self, mount: &Path) -> Option<DriveId> {
        self.sources
            .iter()
            .find(|source| source.mounts.iter().any(|seen| seen == mount))
            .map(|source| source.drive)
    }

    fn source_mut(&mut self, drive: DriveId) -> Option<&mut Source> {
        self.sources.iter_mut().find(|source| source.drive == drive)
    }
}

impl Shell {
    pub fn system_update(&self) -> &SystemUpdate {
        &self.update
    }

    /// The version that the screens of the update name: the one the stage
    /// offers, though another drive may have brought a newer one since.
    pub fn update_version(&self) -> Option<&str> {
        match self.update_step() {
            Some(UpdateStep::Found(drive)) => {
                self.update.on(drive).map(|update| update.version.as_str())
            }
            _ => self.update.version(),
        }
    }

    /// Whether the battery is too low to start an update.
    pub fn update_needs_charger(&self) -> bool {
        self.battery()
            .is_some_and(|battery| battery.is_short_of(MIN_CHARGE))
    }

    /// The step the stage shows, under the HOME menu or not.
    fn update_step(&self) -> Option<UpdateStep> {
        match self.settings_screen.place() {
            Place::UpdateStage { step, .. } if self.settings_open() => Some(step),
            _ => None,
        }
    }

    fn show_update_step(&mut self, step: UpdateStep) {
        self.settings_screen.place = Place::UpdateStage {
            step,
            focus: UpdateButton::Main,
        };
        self.stop_repeat();
    }

    fn leave_update_stage(&mut self) {
        self.settings_screen.place = Place::Update;
        self.stop_repeat();
    }

    /// Looks for an update on each of `drives` that is new or changed.
    pub(super) fn follow_update_drives(&mut self, drives: &[Drive]) -> Vec<Effect> {
        let mut effects = Vec::new();
        let mut before = std::mem::take(&mut self.update.sources);
        for drive in drives {
            let known = before
                .iter()
                .position(|source| source.drive == drive.id && source.mounts == drive.mounts)
                .map(|index| before.remove(index));
            let source = known.unwrap_or_else(|| {
                let (mut looks, withdrawn) = before
                    .iter()
                    .find(|source| source.drive == drive.id)
                    .map_or((0, false), |source| (source.looks, source.withdrawn));
                let held = if drive.mounts.is_empty() {
                    Held::Nothing
                } else {
                    effects.push(Effect::LookForUpdate {
                        drive: drive.id,
                        mounts: drive.mounts.clone(),
                    });
                    looks += 1;
                    Held::Unknown
                };
                Source {
                    drive: drive.id,
                    mounts: drive.mounts.clone(),
                    announce: drive.plugged_in,
                    held,
                    looks,
                    withdrawn,
                }
            });
            self.update.sources.push(source);
        }
        let lost = self.close_lost_offer();
        if let Some(source) = lost.and_then(|drive| self.update.source_mut(drive)) {
            source.withdrawn = true;
        }
        for gone in before {
            let drive = gone.drive;
            if self.update.source_mut(drive).is_some() {
                continue;
            }
            self.notices.remove(Subject::UpdateOn(drive));
            // The end of a copy from the drive tells of its removal.
            if (gone.withdrawn || lost == Some(drive))
                && self.import.copying().map(Copying::drive) != Some(drive)
            {
                self.tell_of_update_on(drive, NoticeKind::DriveRemoved);
            }
        }
        if let Progress::Stopped {
            stop,
            drive: Some(drive),
            at_ms,
        } = &mut self.update.progress
            && self.now_ms <= *at_ms + REMOVAL_LAG_MS
            && !drives.iter().any(|connected| connected.id == *drive)
        {
            *stop = Stop::DriveRemoved;
        }
        effects
    }

    /// Withdraws what `drive` offers, once the end of a copy from it has told
    /// that it is gone.
    pub(super) fn forget_update_drive(&mut self, drive: DriveId) {
        self.update.sources.retain(|source| source.drive != drive);
        self.notices.remove(Subject::UpdateOn(drive));
        self.close_lost_offer();
    }

    /// Closes the stage when its drive holds the update it offers no longer;
    /// that drive.
    fn close_lost_offer(&mut self) -> Option<DriveId> {
        let Some(UpdateStep::Found(drive)) = self.update_step() else {
            return None;
        };
        if self.update.on(drive).is_some() {
            return None;
        }
        self.leave_update_stage();
        Some(drive)
    }

    pub(super) fn update_reported(&mut self, report: Report) {
        match report {
            Report::Found(update) => {
                let notice = NoticeKind::UpdateFound(update.version.clone());
                self.looked(update.drive, Held::Update(update), Some(notice));
            }
            Report::NotFound(drive) => self.looked(drive, Held::Nothing, None),
            Report::Untrusted(drive) => {
                self.looked(drive, Held::Untrusted, Some(NoticeKind::UpdateDamaged));
            }
            Report::Applying {
                version,
                source,
                progress: percent,
            } => {
                // A shell that restarts during an update did not choose its
                // drive.
                let drive = match self.update.progress {
                    Progress::Applying {
                        drive: Some(drive), ..
                    } => Some(drive),
                    _ => self.update.mounted_at(&source),
                };
                self.update.progress = Progress::Applying {
                    version,
                    percent,
                    drive,
                };
            }
            Report::Ready { version } => {
                self.update_ended(
                    Progress::Ready { version },
                    UpdateStep::Ready,
                    NoticeKind::UpdateReady,
                );
            }
            Report::Stopped(failure) => {
                let from = match self.update.progress {
                    Progress::Applying { drive, .. } => drive,
                    _ => None,
                };
                let stop = if from.is_some_and(|drive| self.update.source_mut(drive).is_none()) {
                    Stop::DriveRemoved
                } else {
                    Stop::Failed(failure)
                };
                self.update_ended(
                    Progress::Stopped {
                        stop,
                        drive: from,
                        at_ms: self.now_ms,
                    },
                    UpdateStep::Stopped,
                    NoticeKind::UpdateStopped,
                );
            }
            Report::Updated { version } => self.tell_update(NoticeKind::Updated(version)),
            Report::RolledBack { version } => self.tell_update(NoticeKind::RolledBack(version)),
        }
    }

    /// `drive` holds `held`, which `notice` tells of when it was plugged in.
    fn looked(&mut self, drive: DriveId, held: Held, notice: Option<NoticeKind>) {
        let Some(source) = self.update.source_mut(drive) else {
            return;
        };
        source.looks = source.looks.saturating_sub(1);
        if source.looks > 0 || source.mounts.is_empty() {
            return;
        }
        // What a drive brings takes the place of why the last update stopped.
        let replaces = held != Held::Nothing;
        source.held = held;
        source.withdrawn = false;
        if replaces && self.update_step() != Some(UpdateStep::Stopped) {
            self.update.forget_stop();
        }
        self.close_lost_offer();
        let Some(source) = self.update.source_mut(drive) else {
            return;
        };
        if std::mem::take(&mut source.announce)
            && let Some(notice) = notice
        {
            self.announce_update(drive, notice);
        }
        self.announce_scan(drive);
    }

    /// Tells of the update that `drive` holds, unless the screens of the
    /// update show it, or one that waits for the restart takes its place.
    fn announce_update(&mut self, drive: DriveId, kind: NoticeKind) {
        let shown = self.settings_open()
            && match self.settings_screen.place() {
                Place::Update => kind != NoticeKind::UpdateDamaged || self.update.damaged(),
                Place::UpdateStage { .. } => kind != NoticeKind::UpdateDamaged,
                _ => false,
            };
        if !shown
            && matches!(
                self.update.progress,
                Progress::None | Progress::Stopped { .. }
            )
        {
            self.tell_of_update_on(drive, kind);
        }
    }

    fn tell_of_update_on(&mut self, drive: DriveId, kind: NoticeKind) {
        self.notify(kind, Subject::UpdateOn(drive));
    }

    fn tell_update(&mut self, kind: NoticeKind) {
        self.notify(kind, Subject::Update);
    }

    /// The end shows in place of the progress, or in a notice when its stage
    /// is closed.
    fn update_ended(&mut self, progress: Progress, step: UpdateStep, notice: NoticeKind) {
        self.update.progress = progress;
        if self.update_step() == Some(UpdateStep::Applying) {
            self.show_update_step(step);
            if step == UpdateStep::Stopped {
                self.sound = Some(Sound::Error);
            }
        } else {
            self.tell_update(notice);
        }
    }

    pub(super) fn act_update_page(&mut self, action: Act, repeat: bool) -> Vec<Effect> {
        match action {
            Act::Back => {
                self.settings_screen.place = Place::Rows;
                self.stop_repeat();
                Vec::new()
            }
            Act::Accept => {
                match self.update.row() {
                    Some(UpdateRow::Restart) => self.show_update_step(UpdateStep::Ready),
                    Some(UpdateRow::Install) if self.update.applying() => {
                        self.show_update_step(UpdateStep::Applying);
                    }
                    Some(UpdateRow::Install) => {
                        if let Some(drive) = self.update.offer().map(|update| update.drive) {
                            self.show_update_step(UpdateStep::Found(drive));
                        }
                    }
                    None => {}
                }
                Vec::new()
            }
            Act::Move(direction) => self.boundary(Some(direction), repeat),
        }
    }

    pub(super) fn act_update_stage(
        &mut self,
        step: UpdateStep,
        focus: UpdateButton,
        action: Act,
        repeat: bool,
    ) -> Vec<Effect> {
        if self.request_pending() {
            return Vec::new();
        }
        match action {
            Act::Accept if focus == UpdateButton::Main && step != UpdateStep::Stopped => {
                self.go_on_with_update(step)
            }
            Act::Accept | Act::Back => {
                if step == UpdateStep::Stopped {
                    self.update.forget_stop();
                }
                self.leave_update_stage();
                Vec::new()
            }
            Act::Move(direction @ (Direction::Up | Direction::Down)) => {
                match super::step_in(step.buttons(), Some(focus), direction) {
                    Some(focus) => {
                        self.settings_screen.place = Place::UpdateStage { step, focus };
                        Vec::new()
                    }
                    None => self.boundary(Some(direction), repeat),
                }
            }
            Act::Move(direction) => self.boundary(Some(direction), repeat),
        }
    }

    fn go_on_with_update(&mut self, step: UpdateStep) -> Vec<Effect> {
        match step {
            UpdateStep::Found(_) if self.update_needs_charger() => {
                self.notify(NoticeKind::ConnectToUpdate, Subject::Battery);
                Vec::new()
            }
            UpdateStep::Found(drive) => {
                let Some(update) = self.update.on(drive).cloned() else {
                    return Vec::new();
                };
                self.update.progress = Progress::Applying {
                    version: update.version.clone(),
                    percent: 0,
                    drive: Some(update.drive),
                };
                self.notices.remove(Subject::UpdateOn(drive));
                self.show_update_step(UpdateStep::Applying);
                vec![Effect::ApplyUpdate(update)]
            }
            UpdateStep::Ready if self.writing() => {
                self.ask_to_wait();
                Vec::new()
            }
            UpdateStep::Ready => self.request(PowerRequest::Restart),
            UpdateStep::Applying | UpdateStep::Stopped => Vec::new(),
        }
    }

    pub(super) fn update_accepts(&self, step: UpdateStep, focus: UpdateButton) -> Accepts {
        let refused = focus == UpdateButton::Main
            && match step {
                UpdateStep::Found(_) => self.update_needs_charger(),
                UpdateStep::Ready => self.writing(),
                UpdateStep::Applying | UpdateStep::Stopped => false,
            };
        if step.buttons().contains(&focus) && !refused {
            Accepts::Update(step, focus)
        } else {
            Accepts::Nothing
        }
    }
}
