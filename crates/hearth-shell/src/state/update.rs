//! Updating the system from a USB drive or the network: the updates that the
//! drives hold, the one online, the one being applied, which goes on while its
//! screens are closed, and those screens, in Settings
//! (`docs/design/lifecycle.md`, "Update").

use std::path::{Path, PathBuf};

use hearth_design::sounds::Sound;

use super::{
    Accepts, Act, Direction, Effect, NoticeKind, Place, PowerRequest, SPINNER_MINIMUM_MS, Screen,
    Shell, Sleep, Subject,
};
use crate::drives::{Drive, DriveId};
use crate::updates::{self, Failure, Report, Update};

/// The removal of a drive is known up to this long after the read that it cut
/// short.
const REMOVAL_LAG_MS: u64 = 2000;

/// The charge an update asks for without the charger, in percent.
const MIN_CHARGE: u8 = 30;

/// Where an update comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Origin {
    Drive(DriveId),
    Online,
}

/// What the stage of the update shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UpdateStep {
    /// Neither a drive nor the network has an update.
    Waiting,
    /// The update from there.
    Found(Origin),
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
            Self::Waiting | Self::Applying => &[],
            Self::Stopped => &[UpdateButton::Main],
        }
    }
}

/// Why an update stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stop {
    DriveRemoved,
    /// What came from the network is not whole, for want of a connection or
    /// for any other reason.
    NotDownloaded,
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
        from: Option<Origin>,
    },
    /// The version starts at the next boot.
    Ready { version: String },
    Stopped {
        stop: Stop,
        /// None when it was not known.
        from: Option<Origin>,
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
}

impl Source {
    fn update(&self) -> Option<&Update> {
        match &self.held {
            Held::Update(update) => Some(update),
            _ => None,
        }
    }
}

/// How long after a look for an update online the console looks again by
/// itself.
const LOOK_AGAIN_MS: u64 = 24 * 60 * 60 * 1000;
/// The same after a look without an answer.
pub(super) const RETRY_MS: u64 = 15 * 60 * 1000;

/// When the console looks for updates online by itself: when it starts, when
/// it wakes and once a day.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Schedule {
    due_ms: u64,
    /// The version that a notice told of: once is enough.
    told: Option<String>,
}

/// The look for an update online.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Online {
    /// Whether a stage waits for it, rather than the console by itself.
    asked: bool,
    /// When the look under way started, or the stage that waits for it opened.
    since_ms: Option<u64>,
    /// Held while the spinner of the look has not shown long enough.
    answer: Option<updates::Online>,
}

impl Online {
    fn is_idle(&self) -> bool {
        self.since_ms.is_none() && self.answer.is_none()
    }

    /// The answer, once the look is over.
    fn shown(&self) -> Option<&updates::Online> {
        self.answer.as_ref().filter(|_| self.since_ms.is_none())
    }
}

/// What a stage that waits for an update tells of the network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnlineSearch {
    Searching,
    UpToDate,
    Unanswered,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SystemUpdate {
    /// In the order they were connected.
    sources: Vec<Source>,
    online: Online,
    schedule: Schedule,
    progress: Progress,
}

impl SystemUpdate {
    pub fn progress(&self) -> &Progress {
        &self.progress
    }

    /// The update offered: that of the drive connected last.
    fn offer(&self) -> Option<(DriveId, &Update)> {
        let mut last_first = self.sources.iter().rev();
        last_first.find_map(|source| Some((source.drive, source.update()?)))
    }

    /// The update that `drive` holds.
    fn on(&self, drive: DriveId) -> Option<&Update> {
        self.sources
            .iter()
            .find(|source| source.drive == drive)?
            .update()
    }

    /// The version online.
    fn online_version(&self) -> Option<&str> {
        match self.online.shown() {
            Some(updates::Online::Newer(version) | updates::Online::Tried(version)) => {
                Some(version)
            }
            _ => None,
        }
    }

    /// The version that `origin` offers.
    fn version_from(&self, origin: Origin) -> Option<&str> {
        match origin {
            Origin::Drive(drive) => self.on(drive).map(|update| update.version.as_str()),
            Origin::Online => self.online_version(),
        }
    }

    /// Where the update offered comes from: a drive, which needs no download,
    /// before the network.
    fn origin(&self) -> Option<Origin> {
        match self.offer() {
            Some((drive, _)) => Some(Origin::Drive(drive)),
            None => self.online_version().map(|_| Origin::Online),
        }
    }

    /// The version offered, being applied or ready.
    fn version(&self) -> Option<&str> {
        match &self.progress {
            Progress::Applying { version, .. } | Progress::Ready { version } => Some(version),
            Progress::None | Progress::Stopped { .. } => self.version_from(self.origin()?),
        }
    }

    /// The step the update is at.
    fn step(&self) -> UpdateStep {
        match self.progress {
            Progress::Applying { .. } => UpdateStep::Applying,
            Progress::Ready { .. } => UpdateStep::Ready,
            Progress::Stopped { .. } => UpdateStep::Stopped,
            Progress::None => self.origin().map_or(UpdateStep::Waiting, UpdateStep::Found),
        }
    }

    /// When the spinner of a look that has its answer has shown long enough.
    fn spinner_end_ms(&self) -> Option<u64> {
        let online = &self.online;
        online.answer.as_ref()?;
        Some(online.since_ms? + SPINNER_MINIMUM_MS)
    }

    /// Has the console look online by itself at the next opportunity.
    pub(super) fn look_again(&mut self) {
        self.schedule.due_ms = 0;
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
            Some(UpdateStep::Found(origin)) => self.update.version_from(origin),
            _ => self.update.version(),
        }
    }

    /// Where the update offered by the stage, or being applied, comes from.
    pub fn update_origin(&self) -> Option<Origin> {
        match (&self.update.progress, self.update_step()) {
            (Progress::Applying { from, .. }, _) => *from,
            (_, Some(UpdateStep::Found(origin))) => Some(origin),
            _ => None,
        }
    }

    /// Whether the battery is too low to start an update.
    pub fn update_needs_charger(&self) -> bool {
        self.battery()
            .is_some_and(|battery| battery.is_short_of(MIN_CHARGE))
    }

    /// The step the stage shows, under quick access or not.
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

    pub(super) fn open_update_stage(&mut self) {
        self.show_update_step(self.update.step());
    }

    /// Moves a stage to the step the update is at: when it waits for one, when
    /// the one it offers is gone, or when a drive brings one in place of a
    /// download.
    fn settle_update_stage(&mut self) {
        let step = self.update.step();
        let stale = match self.update_step() {
            Some(UpdateStep::Waiting) => step != UpdateStep::Waiting,
            Some(UpdateStep::Found(origin)) => {
                self.update.version_from(origin).is_none()
                    || origin == Origin::Online && self.update.offer().is_some()
            }
            _ => false,
        };
        if stale {
            self.show_update_step(step);
        }
    }

    /// Looks for an update online each time the stage opens without any, each
    /// time the console connects while it waits, and by itself at the times of
    /// the schedule.
    pub(super) fn follow_update_online(&mut self) -> Option<Effect> {
        let now_ms = self.now_ms;
        let asked = matches!(
            self.update_step(),
            Some(UpdateStep::Waiting | UpdateStep::Found(Origin::Online))
        );
        if !self.connected() {
            let lost = std::mem::take(&mut self.update.online);
            if lost.since_ms.is_some() && lost.answer.is_none() {
                self.update.look_again();
            }
        }
        if self.screen.shows_the_game() || self.current_launch().is_some() {
            self.notices.remove(Subject::UpdateOnline);
        }
        let online = &mut self.update.online;
        if asked && !online.asked {
            online.since_ms = online.since_ms.map(|_| now_ms);
        }
        online.asked = asked;
        if online.answer.is_some() {
            online
                .since_ms
                .take_if(|since_ms| now_ms >= *since_ms + SPINNER_MINIMUM_MS);
        }
        if asked {
            // The stage tells of it.
            if let Some(version) = self.update.online_version() {
                self.update.schedule.told = Some(version.to_owned());
            }
        } else {
            self.tell_update_online();
        }
        self.settle_update_stage();
        let waits = self.update_step() == Some(UpdateStep::Waiting)
            && self.connected()
            && self.sleep != Sleep::Asleep;
        let looks = self.update.online.is_idle()
            && (waits
                || self
                    .next_look_online_ms()
                    .is_some_and(|due_ms| now_ms >= due_ms));
        looks.then(|| {
            self.update.online.since_ms = Some(now_ms);
            self.update.schedule.due_ms = now_ms + RETRY_MS;
            Effect::LookForUpdateOnline
        })
    }

    /// Whether home shows, over a paused game or not.
    fn at_home(&self) -> bool {
        matches!(self.screen, Screen::Home { .. }) && self.sleep != Sleep::Asleep
    }

    /// When the console looks online by itself; none while it does not, as
    /// during play.
    fn next_look_online_ms(&self) -> Option<u64> {
        let looks = self.preferences.look_for_updates
            && self.connected()
            && self.at_home()
            && self.update.online.is_idle()
            && self.update.step() == UpdateStep::Waiting;
        looks.then_some(self.update.schedule.due_ms)
    }

    pub(super) fn update_deadline_ms(&self) -> Option<u64> {
        let spinner = self.update.spinner_end_ms();
        spinner.into_iter().chain(self.next_look_online_ms()).min()
    }

    /// Tells once of the version that a look found while no stage waited for
    /// it, unless the console could not start it. The notice waits for home, so
    /// that it never shows over a game, and for the picture to be on.
    fn tell_update_online(&mut self) {
        let Some(answer) = self.update.online.shown().cloned() else {
            return;
        };
        let told = match answer {
            updates::Online::Newer(version) if self.preferences.look_for_updates => version,
            _ => {
                self.update.online = Online::default();
                return;
            }
        };
        if !self.at_home() || self.idle.is_idle() {
            return;
        }
        self.update.online = Online::default();
        if self.update.step() == UpdateStep::Waiting
            && self.update.schedule.told.as_ref() != Some(&told)
        {
            let notice = NoticeKind::UpdateOnline(told.clone());
            self.notify(notice, Subject::UpdateOnline);
            self.update.schedule.told = Some(told);
        }
    }

    /// What the stage tells of the network while it waits for an update; none
    /// without a connection.
    pub fn online_search(&self) -> Option<OnlineSearch> {
        if self.update_step() != Some(UpdateStep::Waiting) {
            return None;
        }
        let online = &self.update.online;
        match online.shown() {
            None => online.since_ms.map(|_| OnlineSearch::Searching),
            Some(updates::Online::UpToDate) => Some(OnlineSearch::UpToDate),
            Some(updates::Online::Unanswered) => Some(OnlineSearch::Unanswered),
            Some(updates::Online::Newer(_) | updates::Online::Tried(_)) => None,
        }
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
                let mut looks = before
                    .iter()
                    .find(|source| source.drive == drive.id)
                    .map_or(0, |source| source.looks);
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
                }
            });
            self.update.sources.push(source);
        }
        self.settle_update_stage();
        for Source { drive, .. } in before {
            if self.update.source_mut(drive).is_none() {
                self.notices.remove(Subject::UpdateOn(drive));
            }
        }
        if let Progress::Stopped {
            stop,
            from: Some(Origin::Drive(drive)),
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
        self.settle_update_stage();
    }

    pub(super) fn update_reported(&mut self, report: Report) {
        match report {
            Report::Found {
                drive,
                version,
                directory,
            } => {
                let notice = NoticeKind::UpdateFound(version.clone());
                let source = updates::Source::Drive { drive, directory };
                self.looked(
                    drive,
                    Held::Update(Update { version, source }),
                    Some(notice),
                );
            }
            Report::NotFound(drive) => self.looked(drive, Held::Nothing, None),
            Report::Untrusted(drive) => {
                self.looked(drive, Held::Untrusted, Some(NoticeKind::UpdateDamaged));
            }
            // A look that lost its connection is over.
            Report::Online(answer) if !self.update.online.is_idle() => {
                if answer != updates::Online::Unanswered {
                    self.update.schedule.due_ms = self.now_ms + LOOK_AGAIN_MS;
                }
                self.update.online.answer = Some(answer);
            }
            Report::Online(_) => {}
            Report::Applying {
                version,
                directory,
                progress: percent,
            } => {
                // A shell that restarts during an update did not choose its
                // source.
                let from = match (self.update.progress(), directory) {
                    (Progress::Applying { from, .. }, _) if from.is_some() => *from,
                    (_, Some(directory)) => self.update.mounted_at(&directory).map(Origin::Drive),
                    (_, None) => Some(Origin::Online),
                };
                self.update.progress = Progress::Applying {
                    version,
                    percent,
                    from,
                };
                self.settle_update_stage();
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
                    Progress::Applying { from, .. } => from,
                    _ => None,
                };
                let stop = match from {
                    Some(Origin::Online) => Stop::NotDownloaded,
                    Some(Origin::Drive(drive)) if self.update.source_mut(drive).is_none() => {
                        Stop::DriveRemoved
                    }
                    _ => Stop::Failed(failure),
                };
                self.update_ended(
                    Progress::Stopped {
                        stop,
                        from,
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
        if replaces && self.update_step() != Some(UpdateStep::Stopped) {
            self.update.forget_stop();
        }
        self.settle_update_stage();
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
        let shown = self.update_step().is_some_and(|step| {
            kind != NoticeKind::UpdateDamaged
                || step == UpdateStep::Waiting && self.update.damaged()
        });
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
        if matches!(
            self.update_step(),
            Some(UpdateStep::Waiting | UpdateStep::Applying)
        ) {
            self.show_update_step(step);
            if step == UpdateStep::Stopped {
                self.sound = Some(Sound::Error);
            }
        } else {
            self.tell_update(notice);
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
            Act::Accept if step.buttons().is_empty() => Vec::new(),
            Act::Accept if focus == UpdateButton::Main && step != UpdateStep::Stopped => {
                self.go_on_with_update(step)
            }
            Act::Accept | Act::Back => {
                if step == UpdateStep::Stopped {
                    self.update.forget_stop();
                }
                self.settings_screen.place = Place::Rows;
                self.stop_repeat();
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
            UpdateStep::Found(Origin::Drive(drive)) if self.import.holds(drive) => {
                self.notify(NoticeKind::WaitForCopy, Subject::Album);
                Vec::new()
            }
            UpdateStep::Found(origin) => {
                let update = match origin {
                    Origin::Drive(drive) => self.update.on(drive).cloned(),
                    Origin::Online => self.update.online_version().map(|version| Update {
                        version: version.to_owned(),
                        source: updates::Source::Online,
                    }),
                };
                let Some(update) = update else {
                    return Vec::new();
                };
                self.update.progress = Progress::Applying {
                    version: update.version.clone(),
                    percent: 0,
                    from: Some(origin),
                };
                match origin {
                    Origin::Drive(drive) => self.notices.remove(Subject::UpdateOn(drive)),
                    Origin::Online => self.update.online = Online::default(),
                }
                self.show_update_step(UpdateStep::Applying);
                vec![Effect::ApplyUpdate(update)]
            }
            UpdateStep::Ready if self.writing() => {
                self.ask_to_wait();
                Vec::new()
            }
            UpdateStep::Ready => self.request(PowerRequest::Restart),
            UpdateStep::Waiting | UpdateStep::Applying | UpdateStep::Stopped => Vec::new(),
        }
    }

    pub(super) fn update_accepts(&self, step: UpdateStep, focus: UpdateButton) -> Accepts {
        let refused = focus == UpdateButton::Main
            && match step {
                UpdateStep::Found(origin) => {
                    self.update_needs_charger()
                        || matches!(origin, Origin::Drive(drive) if self.import.holds(drive))
                }
                UpdateStep::Ready => self.writing(),
                UpdateStep::Waiting | UpdateStep::Applying | UpdateStep::Stopped => false,
            };
        if step.buttons().contains(&focus) && !refused {
            Accepts::Update(step, focus)
        } else {
            Accepts::Nothing
        }
    }
}
