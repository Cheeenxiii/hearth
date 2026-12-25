//! Notices: one sentence about a game or the console, shown for a fixed time
//! without taking focus.

use std::collections::VecDeque;

use hearth_design::sounds::Sound;
use hearth_games::{Exit, SaveError};
use hearth_library::TransferId;

use super::displays::DisplayName;
use super::recipe::RecipeRefusal;
use super::sound_output::SoundOutput;
use crate::drives::DriveId;

/// How long an info notice of one part shows.
pub const INFO_MS: u64 = 3000;
/// How long the others show.
pub const FAILURE_MS: u64 = 6000;
/// How often the notice of a game whose saves keep failing shows at most.
pub const SAVE_ERROR_EVERY_MS: u64 = 5 * 60 * 1000;
/// Notices shown at once.
pub const MAX_NOTICES: usize = 3;

/// The classes of notices, the most serious first
/// (`docs/design/feedback.md`, "Classes, durations and sound").
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Class {
    Failure,
    Warning,
    Info,
}

impl Class {
    /// What a notice sounds like when it appears.
    pub(super) fn sound(self) -> Sound {
        match self {
            Self::Failure => Sound::Error,
            Self::Warning | Self::Info => Sound::Notice,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum NoticeKind {
    /// The game ended unexpectedly.
    Crashed,
    /// The game was closed because its display connection was lost.
    DisplayLost,
    /// The game ended because its save could not be written.
    SaveFailed,
    /// The game's save could not be written; the game goes on.
    NotSaved(SaveError),
    /// The game the player closed could not write its save.
    ClosedUnsaved,
    /// The game ended unexpectedly while its saves were failing.
    CrashedUnsaved,
    /// The game ended unexpectedly while no shell ran.
    CrashedUnwatched,
    /// The game's content cannot be read.
    ContentUnreadable,
    /// The game could not set up its picture.
    DisplayFailed,
    /// The game ended before showing its first frame.
    StartFailed,
    /// The machine lacks what the engine of the game needs.
    GameBeyondConsole,
    /// The game stopped answering pause or resume and was closed.
    Unresponsive,
    /// Closing the game failed; it is still suspended.
    CloseFailed,
    /// The game could not be deleted from the console.
    NotRemoved,
    /// The game could not go back to its previous version: it is as it was.
    NotWentBack,
    /// The previous version of the game could not be deleted.
    PreviousNotDeleted,
    /// A save could not be deleted.
    SaveNotDeleted,
    /// The game was closed because its drive was removed.
    DriveRemovedInGame,
    /// The game is on the drive of this model, which is not connected.
    ConnectDrive(String),
    /// A drive can keep games: new ones go there.
    DriveReady,
    DriveNotPrepared,
    /// A drive can be taken away.
    DriveEjected,
    DriveNotEjected,
    DriveNotForgotten,
    /// A drive for games cannot be read.
    GamesDriveUnreadable,
    /// The console cannot sleep or power off while a drive is prepared.
    WaitForDrive,
    /// The disc chosen for the game could not go in the drive of its console.
    DiscNotChanged,
    /// logind could not put the console to sleep.
    SleepFailed,
    /// logind could not restart the console.
    RestartFailed,
    /// logind could not power the console off.
    PowerOffFailed,
    /// The factory reset could not be requested; nothing is erased.
    ResetFailed,
    /// The clock or its time zone could not be set.
    ClockFailed,
    /// The player cannot: the network's time does.
    NetworkSetsClock,
    /// The language could not be set.
    LanguageFailed,
    /// The picture moved to another display.
    NowShowing(DisplayName),
    /// The sound moved to another output.
    SoundOn(SoundOutput),
    /// The compositor could not apply a choice of screens.
    SwitchFailed,
    /// A USB drive connected holds this many games that are not on the
    /// console.
    GamesToImport(usize),
    /// It holds none, but the program of this title, which a recipe installs.
    ProgramFound(String),
    /// It holds none, but this many programs that recipes install.
    ProgramsToInstall(usize),
    /// A USB drive connected holds no game.
    NoGamesFound,
    DriveUnreadable,
    /// The USB drive that the Import screen read went.
    DriveRemoved,
    /// The USB drive of an import went before its end.
    RemovedDuringImport {
        imported: usize,
        games: usize,
    },
    ImportFinished {
        imported: usize,
        not_imported: usize,
    },
    /// An import ended that only added to games of the console.
    GamesUpdated {
        updated: usize,
        not_imported: usize,
    },
    /// The games chosen do not fit on the console.
    NotEnoughSpace,
    /// No game is chosen.
    NothingSelected,
    /// The program of a recipe cannot be installed.
    CannotInstall(RecipeRefusal),
    /// Neither the drive nor the library has what the recipe asks for.
    NothingToSupply,
    /// The game does not open while another version takes its place.
    BeingInstalled,
    /// What this transfer brings is on the console.
    TransferAdded(String),
    /// This transfer waits for something from the player.
    TransferNeedsPlayer(String),
    TransferFailed(String),
    /// The console cannot sleep or power off while an import copies.
    WaitForImport,
    /// The library could not add the profile.
    ProfileNotAdded,
    /// The library could not change a picture, or who the current profile is.
    ProfileNotChanged,
    ProfileNotRemoved,
    /// Nor while an update is applied.
    WaitForUpdate,
    /// Nor while the system is installed.
    WaitForInstallation,
    /// The battery is too low to start an update.
    ConnectToUpdate,
    /// Nor an installation.
    ConnectToInstall,
    /// A USB drive connected holds this newer version of the system.
    UpdateFound(String),
    /// This newer version is online.
    UpdateOnline(String),
    /// A USB drive connected holds an update that its signature does not
    /// match.
    UpdateDamaged,
    UpdateReady,
    UpdateStopped,
    /// This version runs since the restart.
    Updated(String),
    /// This version did not start, and the one before it runs again.
    RolledBack(String),
    ControllerConnected,
    ControllerDisconnected,
    /// The console cannot join a network that needs a user account.
    NetworkNeedsAccount,
    /// Nor one whose protection is too old.
    NetworkTooOld,
    /// A switch of the device keeps Wi-Fi off.
    WifiBlocked,
    /// Airplane mode keeps Bluetooth off: no controller can be paired.
    BluetoothOff,
    /// Bluetooth cannot go off: the player acts through it.
    BluetoothNeeded,
    /// The device chosen is being paired.
    DeviceConnecting,
    /// Another one is.
    WaitForDevice,
    /// The buttons of a controller are tested with no game open.
    CloseToTest,
    /// The open game is removed, or its drive ejected, once closed.
    CloseFirst,
    /// Neither can happen while the game is closing.
    GameClosing,
    /// The console cannot read the buttons of a controller.
    TestFailed,
    /// BlueZ could not remove a pairing.
    DeviceNotForgotten,
    /// In percent, as for the next two.
    BatteryLow(u8),
    BatteryAlmostEmpty(u8),
    Charging(u8),
    Charged,
}

/// How a notice reads: the colour of its icon
/// (`docs/design/feedback.md`, "Anatomy").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeTone {
    Info,
    Success,
    Warning,
    Danger,
}

impl NoticeKind {
    /// Whether it tells how an import ended.
    fn is_import_result(&self) -> bool {
        matches!(
            self,
            Self::ImportFinished { .. }
                | Self::GamesUpdated { .. }
                | Self::RemovedDuringImport { .. }
        )
    }

    pub fn class(&self) -> Class {
        match self {
            Self::NowShowing(_)
            | Self::SoundOn(_)
            | Self::GamesToImport(_)
            | Self::ProgramFound(_)
            | Self::ProgramsToInstall(_)
            | Self::NoGamesFound
            | Self::DriveRemoved
            | Self::RemovedDuringImport { .. }
            | Self::ImportFinished { .. }
            | Self::GamesUpdated { .. }
            | Self::TransferAdded(_)
            | Self::NotEnoughSpace
            | Self::NothingSelected
            | Self::CannotInstall(_)
            | Self::NothingToSupply
            | Self::BeingInstalled
            | Self::WaitForImport
            | Self::WaitForUpdate
            | Self::WaitForInstallation
            | Self::ConnectToUpdate
            | Self::ConnectToInstall
            | Self::UpdateFound(_)
            | Self::UpdateOnline(_)
            | Self::UpdateReady
            | Self::Updated(_)
            | Self::ControllerConnected
            | Self::ControllerDisconnected
            | Self::NetworkSetsClock
            | Self::NetworkNeedsAccount
            | Self::NetworkTooOld
            | Self::WifiBlocked
            | Self::GameBeyondConsole
            | Self::BluetoothOff
            | Self::BluetoothNeeded
            | Self::DeviceConnecting
            | Self::WaitForDevice
            | Self::CloseToTest
            | Self::CloseFirst
            | Self::GameClosing
            | Self::ConnectDrive(_)
            | Self::DriveReady
            | Self::DriveEjected
            | Self::WaitForDrive
            | Self::Charging(_)
            | Self::Charged => Class::Info,
            Self::DriveUnreadable
            | Self::GamesDriveUnreadable
            | Self::TransferNeedsPlayer(_)
            | Self::TransferFailed(_)
            | Self::UpdateDamaged
            | Self::RolledBack(_)
            | Self::BatteryLow(_)
            | Self::BatteryAlmostEmpty(_) => Class::Warning,
            Self::Crashed
            | Self::DisplayLost
            | Self::SaveFailed
            | Self::NotSaved(_)
            | Self::ClosedUnsaved
            | Self::CrashedUnsaved
            | Self::CrashedUnwatched
            | Self::ContentUnreadable
            | Self::DisplayFailed
            | Self::StartFailed
            | Self::Unresponsive
            | Self::CloseFailed
            | Self::NotRemoved
            | Self::NotWentBack
            | Self::PreviousNotDeleted
            | Self::SaveNotDeleted
            | Self::DriveRemovedInGame
            | Self::DriveNotPrepared
            | Self::DriveNotEjected
            | Self::DriveNotForgotten
            | Self::DiscNotChanged
            | Self::SleepFailed
            | Self::RestartFailed
            | Self::PowerOffFailed
            | Self::ResetFailed
            | Self::ClockFailed
            | Self::LanguageFailed
            | Self::SwitchFailed
            | Self::UpdateStopped
            | Self::DeviceNotForgotten
            | Self::TestFailed
            | Self::ProfileNotAdded
            | Self::ProfileNotChanged
            | Self::ProfileNotRemoved => Class::Failure,
        }
    }

    pub fn tone(&self) -> NoticeTone {
        match self.class() {
            Class::Failure => NoticeTone::Danger,
            Class::Warning => NoticeTone::Warning,
            Class::Info if matches!(self, Self::Updated(_) | Self::Charging(_) | Self::Charged) => {
                NoticeTone::Success
            }
            Class::Info => NoticeTone::Info,
        }
    }

    /// How long it shows: an info notice of two parts takes as long to read
    /// as a failure.
    fn duration_ms(&self) -> u64 {
        match self {
            Self::NowShowing(_)
            | Self::SoundOn(_)
            | Self::DriveRemoved
            | Self::NotEnoughSpace
            | Self::NothingSelected
            | Self::GameBeyondConsole
            | Self::CannotInstall(_)
            | Self::NothingToSupply
            | Self::BeingInstalled
            | Self::WaitForImport
            | Self::WaitForUpdate
            | Self::WaitForInstallation
            | Self::ConnectToUpdate
            | Self::ConnectToInstall
            | Self::Updated(_)
            | Self::ControllerConnected
            | Self::ControllerDisconnected
            | Self::DeviceConnecting
            | Self::WaitForDevice
            | Self::CloseToTest
            | Self::CloseFirst
            | Self::GameClosing
            | Self::WaitForDrive
            | Self::Charging(_)
            | Self::Charged => INFO_MS,
            _ => FAILURE_MS,
        }
    }

    /// The notice for a game that ended without being asked to; none for a
    /// normal end.
    pub fn of(exit: Exit) -> Option<Self> {
        match exit {
            Exit::Normal => None,
            Exit::DisplayLost => Some(Self::DisplayLost),
            Exit::SaveFailed => Some(Self::SaveFailed),
            Exit::ContentUnreadable => Some(Self::ContentUnreadable),
            Exit::GpuFailed => Some(Self::DisplayFailed),
            Exit::Crashed(_) => Some(Self::Crashed),
        }
    }

    /// The notice for a game that ended before showing its first frame.
    pub fn of_start(exit: Option<Exit>) -> Self {
        exit.and_then(Self::of).unwrap_or(Self::StartFailed)
    }
}

/// What a notice is about. A notice replaces the one shown or waiting
/// about the same subject (`docs/design/feedback.md`, "Stacking and
/// queueing").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subject {
    /// A game, by its index in the library.
    Game(usize),
    /// The console itself.
    Console,
    /// Which display shows the picture.
    Displays,
    /// Where the sound comes out.
    Sound,
    /// The import of games.
    Import,
    /// The drives that keep games.
    GamesDrives,
    Transfer(TransferId),
    /// The players.
    Profiles,
    /// The update of the system.
    Update,
    /// The update that is online.
    UpdateOnline,
    /// The installation of the system.
    Installation,
    /// The update that a USB drive holds.
    UpdateOn(DriveId),
    /// A USB drive.
    Drive(DriveId),
    Battery,
    /// A controller, by its player number.
    Controller(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub kind: NoticeKind,
    pub subject: Subject,
    expires_ms: u64,
}

/// A notice that waits for room, or to be seen.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Waiting {
    kind: NoticeKind,
    subject: Subject,
    since_ms: u64,
}

/// The notices shown, failures first and then the newest, and those waiting
/// for room.
///
/// A new notice takes the place of the oldest info notice when three are
/// shown. It waits when none of the three is an info notice, and shows when one of them
/// expires, its time counted from then; an info notice that has waited for
/// its own duration is dropped. Time stands still for all of them while the
/// player cannot see them ([`Notices::set_hidden`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Notices {
    shown: Vec<Notice>,
    waiting: VecDeque<Waiting>,
    /// Since when they are hidden, if they are.
    hidden_since_ms: Option<u64>,
    /// How long they were hidden before, in all.
    hidden_ms: u64,
}

impl Notices {
    /// Replaces the notice shown about `subject`, or waits.
    pub fn push(&mut self, kind: NoticeKind, subject: Subject, now_ms: u64) {
        let seen_ms = self.seen_ms(now_ms);
        if let Some(notice) = self
            .shown
            .iter_mut()
            .find(|notice| notice.subject == subject)
        {
            notice.expires_ms = seen_ms + kind.duration_ms();
            notice.kind = kind;
            self.stack();
        } else {
            self.wait(kind, subject, seen_ms);
        }
    }

    fn wait(&mut self, kind: NoticeKind, subject: Subject, since_ms: u64) {
        let new = Waiting {
            kind,
            subject,
            since_ms,
        };
        match self.waiting.iter_mut().find(|w| w.subject == subject) {
            Some(waiting) => *waiting = new,
            None => self.waiting.push_back(new),
        }
    }

    /// Withdraws the notice about `subject`, shown or waiting.
    pub fn remove(&mut self, subject: Subject) {
        self.shown.retain(|notice| notice.subject != subject);
        self.waiting.retain(|waiting| waiting.subject != subject);
    }

    /// Hides or shows them all: hidden, they keep the time they have left, and
    /// new ones wait.
    pub fn set_hidden(&mut self, hidden: bool, now_ms: u64) {
        if hidden {
            self.hidden_since_ms.get_or_insert(now_ms);
        } else if let Some(since_ms) = self.hidden_since_ms.take() {
            self.hidden_ms += now_ms - since_ms;
        }
    }

    /// The time, not counting that spent hidden: every time held here is one.
    fn seen_ms(&self, now_ms: u64) -> u64 {
        self.hidden_since_ms.unwrap_or(now_ms) - self.hidden_ms
    }

    /// Removes the notices whose time is up.
    pub fn expire(&mut self, now_ms: u64) {
        let seen_ms = self.seen_ms(now_ms);
        self.shown.retain(|notice| notice.expires_ms > seen_ms);
    }

    /// Withdraws the notices shown, as before sleep; those waiting stay. The
    /// result of an import waits for the wake: with the lid closed, the
    /// console sleeps as soon as the import ends.
    pub fn withdraw(&mut self, now_ms: u64) {
        let seen_ms = self.seen_ms(now_ms);
        for Notice { kind, subject, .. } in self.shown.drain(..) {
            if kind.is_import_result() {
                self.waiting.push_back(Waiting {
                    kind,
                    subject,
                    since_ms: seen_ms,
                });
            }
        }
    }

    /// Shows waiting notices, oldest first, while there is room; none while
    /// they are hidden. Returns the most serious class among those that
    /// appear.
    pub fn show_waiting(&mut self, now_ms: u64) -> Option<Class> {
        if self.hidden_since_ms.is_some() {
            return None;
        }
        let seen_ms = self.seen_ms(now_ms);
        self.waiting.retain(|waiting| match waiting.kind.class() {
            Class::Failure | Class::Warning => true,
            Class::Info => seen_ms < waiting.since_ms + waiting.kind.duration_ms(),
        });
        let mut appeared = None;
        while !self.waiting.is_empty() && self.make_room() {
            let Some(Waiting { kind, subject, .. }) = self.waiting.pop_front() else {
                break;
            };
            let class = kind.class();
            appeared = Some(appeared.map_or(class, |other: Class| other.min(class)));
            self.shown.insert(
                0,
                Notice {
                    expires_ms: seen_ms + kind.duration_ms(),
                    kind,
                    subject,
                },
            );
            self.stack();
        }
        appeared
    }

    /// Whether one more notice can show, once the oldest info notice has
    /// made room for it if need be.
    fn make_room(&mut self) -> bool {
        if self.shown.len() < MAX_NOTICES {
            return true;
        }
        let oldest = self
            .shown
            .iter()
            .rposition(|notice| notice.kind.class() == Class::Info);
        oldest.map(|oldest| self.shown.remove(oldest)).is_some()
    }

    /// Failures go above the others; both keep the newest first.
    fn stack(&mut self) {
        self.shown
            .sort_by_key(|notice| notice.kind.class() != Class::Failure);
    }

    pub fn next_expiry_ms(&self) -> Option<u64> {
        if self.hidden_since_ms.is_some() {
            return None;
        }
        let first = self.shown.iter().map(|notice| notice.expires_ms).min();
        first.map(|expires_ms| expires_ms + self.hidden_ms)
    }

    pub fn as_slice(&self) -> &[Notice] {
        &self.shown
    }
}

#[cfg(test)]
mod tests {
    use hearth_games::Termination;

    use super::*;

    /// A notice pushed while the console is awake.
    fn push(notices: &mut Notices, kind: NoticeKind, subject: Subject, now_ms: u64) {
        notices.push(kind, subject, now_ms);
        notices.show_waiting(now_ms);
    }

    /// A tick while the console is awake.
    fn expire(notices: &mut Notices, now_ms: u64) {
        notices.expire(now_ms);
        notices.show_waiting(now_ms);
    }

    fn subjects(notices: &Notices) -> Vec<Subject> {
        notices
            .as_slice()
            .iter()
            .map(|notice| notice.subject)
            .collect()
    }

    #[test]
    fn a_fourth_notice_waits_and_shows_for_its_full_time() {
        let mut notices = Notices::default();
        for game in 0..4 {
            push(
                &mut notices,
                NoticeKind::Crashed,
                Subject::Game(game),
                game as u64 * 1000,
            );
        }
        assert_eq!(
            subjects(&notices),
            [Subject::Game(2), Subject::Game(1), Subject::Game(0)],
            "at most three, newest first; the fourth waits"
        );
        assert_eq!(notices.next_expiry_ms(), Some(FAILURE_MS));
        expire(&mut notices, FAILURE_MS);
        assert_eq!(
            subjects(&notices),
            [Subject::Game(3), Subject::Game(2), Subject::Game(1)]
        );
        expire(&mut notices, 2000 + FAILURE_MS);
        assert_eq!(notices.next_expiry_ms(), Some(2 * FAILURE_MS));
        expire(&mut notices, 2 * FAILURE_MS);
        assert_eq!(notices.next_expiry_ms(), None);
    }

    #[test]
    fn a_notice_about_the_same_subject_replaces_the_one_shown() {
        let mut notices = Notices::default();
        push(&mut notices, NoticeKind::Crashed, Subject::Game(4), 0);
        push(
            &mut notices,
            NoticeKind::SleepFailed,
            Subject::Console,
            1000,
        );
        push(
            &mut notices,
            NoticeKind::StartFailed,
            Subject::Game(4),
            2000,
        );
        assert_eq!(subjects(&notices), [Subject::Console, Subject::Game(4)]);
        assert_eq!(notices.as_slice()[1].kind, NoticeKind::StartFailed);
        assert_eq!(notices.next_expiry_ms(), Some(1000 + FAILURE_MS));
        expire(&mut notices, 1000 + FAILURE_MS);
        assert_eq!(
            notices.next_expiry_ms(),
            Some(2000 + FAILURE_MS),
            "timer restarted"
        );
    }

    #[test]
    fn a_notice_about_a_waiting_subject_replaces_it() {
        let mut notices = Notices::default();
        for game in 0..3 {
            push(&mut notices, NoticeKind::Crashed, Subject::Game(game), 0);
        }
        push(&mut notices, NoticeKind::Crashed, Subject::Game(7), 0);
        push(&mut notices, NoticeKind::DisplayLost, Subject::Game(7), 0);
        expire(&mut notices, FAILURE_MS);
        assert_eq!(subjects(&notices), [Subject::Game(7)]);
        assert_eq!(notices.as_slice()[0].kind, NoticeKind::DisplayLost);
    }

    #[test]
    fn withdrawn_notices_leave_the_waiting_ones() {
        let mut notices = Notices::default();
        for game in 0..4 {
            push(&mut notices, NoticeKind::Crashed, Subject::Game(game), 0);
        }
        notices.withdraw(0);
        assert_eq!(notices.next_expiry_ms(), None);
        notices.show_waiting(500);
        assert_eq!(subjects(&notices), [Subject::Game(3)]);
    }

    fn moved() -> NoticeKind {
        NoticeKind::NowShowing(DisplayName::External)
    }

    #[test]
    fn failures_stack_above_an_info_notice_and_push_it_out() {
        let mut notices = Notices::default();
        for game in 0..2 {
            push(&mut notices, NoticeKind::Crashed, Subject::Game(game), 0);
        }
        push(&mut notices, moved(), Subject::Displays, 0);
        assert_eq!(
            subjects(&notices),
            [Subject::Game(1), Subject::Game(0), Subject::Displays]
        );
        assert_eq!(notices.next_expiry_ms(), Some(INFO_MS));
        push(&mut notices, NoticeKind::Crashed, Subject::Game(2), 0);
        assert_eq!(
            subjects(&notices),
            [Subject::Game(2), Subject::Game(1), Subject::Game(0)]
        );
    }

    #[test]
    fn a_warning_stacks_by_age_and_only_info_makes_room() {
        let mut notices = Notices::default();
        push(&mut notices, moved(), Subject::Displays, 0);
        push(
            &mut notices,
            NoticeKind::BatteryLow(15),
            Subject::Battery,
            0,
        );
        push(&mut notices, NoticeKind::Crashed, Subject::Game(0), 0);
        assert_eq!(
            subjects(&notices),
            [Subject::Game(0), Subject::Battery, Subject::Displays]
        );
        push(&mut notices, NoticeKind::Crashed, Subject::Game(1), 0);
        let full = [Subject::Game(1), Subject::Game(0), Subject::Battery];
        assert_eq!(subjects(&notices), full);
        push(&mut notices, NoticeKind::Crashed, Subject::Game(2), 0);
        assert_eq!(subjects(&notices), full, "it waits");

        let mut notices = Notices::default();
        push(
            &mut notices,
            NoticeKind::BatteryLow(15),
            Subject::Battery,
            0,
        );
        push(&mut notices, moved(), Subject::Displays, 0);
        push(&mut notices, moved(), Subject::Game(0), 0);
        push(&mut notices, NoticeKind::Crashed, Subject::Game(1), 0);
        assert_eq!(
            subjects(&notices),
            [Subject::Game(1), Subject::Game(0), Subject::Battery],
            "the oldest info goes, not the older warning"
        );
    }

    #[test]
    fn a_notice_that_becomes_a_failure_goes_above_the_others() {
        let mut notices = Notices::default();
        push(&mut notices, moved(), Subject::Game(0), 0);
        push(&mut notices, moved(), Subject::Displays, 0);
        assert_eq!(subjects(&notices), [Subject::Displays, Subject::Game(0)]);
        push(&mut notices, NoticeKind::Crashed, Subject::Game(0), 0);
        assert_eq!(subjects(&notices), [Subject::Game(0), Subject::Displays]);
    }

    #[test]
    fn a_waiting_info_notice_is_dropped_after_its_own_time() {
        let mut notices = Notices::default();
        for game in 0..3 {
            push(&mut notices, NoticeKind::Crashed, Subject::Game(game), 0);
        }
        push(&mut notices, moved(), Subject::Displays, 1000);
        expire(&mut notices, FAILURE_MS);
        assert_eq!(subjects(&notices), []);

        for game in 0..3 {
            push(&mut notices, NoticeKind::Crashed, Subject::Game(game), 0);
        }
        push(&mut notices, moved(), Subject::Displays, FAILURE_MS - 1000);
        expire(&mut notices, FAILURE_MS);
        assert_eq!(subjects(&notices), [Subject::Displays]);
        assert_eq!(notices.next_expiry_ms(), Some(FAILURE_MS + INFO_MS));
    }

    #[test]
    fn an_info_notice_from_the_sleep_shows_at_the_wake() {
        let mut notices = Notices::default();
        notices.set_hidden(true, 0);
        notices.push(moved(), Subject::Displays, 0);
        notices.show_waiting(INFO_MS);
        assert_eq!(subjects(&notices), []);
        notices.set_hidden(false, 10 * INFO_MS);
        notices.show_waiting(10 * INFO_MS);
        assert_eq!(subjects(&notices), [Subject::Displays]);
        assert_eq!(notices.next_expiry_ms(), Some(11 * INFO_MS));
    }

    #[test]
    fn the_result_of_an_import_shows_again_after_a_sleep() {
        let mut notices = Notices::default();
        let result = NoticeKind::ImportFinished {
            imported: 8,
            not_imported: 0,
        };
        push(&mut notices, result.clone(), Subject::Import, 0);
        push(&mut notices, moved(), Subject::Displays, 0);
        notices.withdraw(100);
        notices.set_hidden(true, 100);
        assert!(notices.as_slice().is_empty());
        notices.set_hidden(false, 10 * INFO_MS);
        notices.show_waiting(10 * INFO_MS);
        assert_eq!(subjects(&notices), [Subject::Import]);
        assert_eq!(notices.as_slice()[0].kind, result);
    }

    #[test]
    fn what_an_import_held_back_does_not_show_again_after_a_sleep() {
        let mut notices = Notices::default();
        push(&mut notices, NoticeKind::WaitForImport, Subject::Import, 0);
        notices.withdraw(100);
        notices.set_hidden(true, 100);
        notices.set_hidden(false, 10 * INFO_MS);
        notices.show_waiting(10 * INFO_MS);
        assert!(notices.as_slice().is_empty());
    }

    #[test]
    fn a_removed_notice_goes_shown_or_waiting() {
        let mut notices = Notices::default();
        push(&mut notices, moved(), Subject::Displays, 0);
        notices.remove(Subject::Displays);
        assert_eq!(subjects(&notices), []);
        notices.push(moved(), Subject::Displays, 0);
        notices.remove(Subject::Displays);
        notices.show_waiting(0);
        assert_eq!(subjects(&notices), []);
    }

    #[test]
    fn a_normal_exit_has_no_notice_except_before_the_first_frame() {
        assert_eq!(NoticeKind::of(Exit::Normal), None);
        assert_eq!(
            NoticeKind::of(Exit::DisplayLost),
            Some(NoticeKind::DisplayLost)
        );
        assert_eq!(
            NoticeKind::of(Exit::SaveFailed),
            Some(NoticeKind::SaveFailed)
        );
        assert_eq!(
            NoticeKind::of(Exit::Crashed(Termination::Unknown)),
            Some(NoticeKind::Crashed)
        );
        assert_eq!(
            NoticeKind::of_start(Some(Exit::Normal)),
            NoticeKind::StartFailed
        );
        assert_eq!(NoticeKind::of_start(None), NoticeKind::StartFailed);
        assert_eq!(
            NoticeKind::of_start(Some(Exit::GpuFailed)),
            NoticeKind::DisplayFailed
        );
    }
}
