//! The shell's application state, without rendering or I/O.
//!
//! [`Shell::handle`] takes one [`Input`] (a controller action, a system
//! key, a compositor event, a game lifecycle report or the passage of time)
//! at a given time, and returns the [`Effect`]s the main loop must run, in
//! order. The view renders the screen and the focus; it never decides
//! anything itself. `docs/design/experience.md` ("States and transitions")
//! is the specification, and `docs/design/navigation.toml` its graph, which
//! the `conformance` tests walk.
//!
//! Game effects run one after the other on the game supervisor; display
//! effects run at once on the compositor connection. Game effects that the
//! design orders after a foreground change (resuming a game once it shows,
//! stopping a game once home shows) wait for the compositor's `foreground`
//! event naming the requested foreground. Whether quick access is mapped
//! follows from the screen: it is mapped on the `QuickAccess` screen, while the
//! dialog of a critical battery is over the game, which its window shows too,
//! and after leaving either for another foreground until that foreground is in
//! front.
//! The notice layer is mapped while notices or the level indicator show.

mod add;
mod additions;
mod airplane;
mod battery;
mod clock;
#[cfg(test)]
mod conformance;
mod controller_test;
mod controllers;
mod destination;
mod devices;
mod displays;
mod first_boot;
mod games_drives;
mod home;
mod idle;
mod import;
pub mod installer;
mod levels;
mod lost_controllers;
mod network;
mod no_controller;
mod notices;
mod options;
mod player_order;
mod profiles;
mod program_keyboard;
mod recipe;
mod settings;
mod sound;
mod sound_output;
mod storage;
#[cfg(test)]
pub(crate) mod tests;
mod touch;
pub mod transfers;
mod update;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::time::Duration;

pub use hearth_design::navigation::Direction;
use hearth_design::navigation::Repeat;
use hearth_design::sounds::Sound;
use hearth_design::text_entry::{
    self, Arrangement, Button as TextButton, Reply, Request, TextEntry, Typed,
};
use hearth_games::{
    ButtonLayout, ButtonMarks, ButtonPlaces, ControllerHints, Exit, GameButton, GameId, Position,
    ProfileId, ProgramSettings, SaveError, SeenButtons, SystemId,
};
use hearth_library::{Additions, Game, GamesDriveId, Play, Profile, Transfer, TransferId};
use hearth_wireless::{bluetooth, network as wireless};

use crate::clock::{ClockCommand, Date, Time, TimeZones};
use crate::drives::{Drive, DriveId, GamesDrives};
use crate::importer::{Report, VersionCommand};
use crate::installation::{self, Disk};
use crate::language::Language;
use crate::library::Library;
use crate::profiles::{Report as ProfileReport, Request as ProfileRequest};
use crate::recipes;
use crate::settings::{GameLayout, HourCycle, LayoutChoice, Preferences, Settings};
use crate::storage::{Command as StorageCommand, Report as StorageReport};
use crate::updates::{self, Update};
use add::Add;
use airplane::Radios;
use battery::{BatteryStatus, Change};
use devices::Pairing;
use displays::{DisplayEffect, Displays};
use games_drives::Drives;
pub use games_drives::{DriveAction, DriveFocus};
use idle::{Delays, Idle};
use import::ImportAccept;
use installer::Installer;
use levels::Indicator;
use lost_controllers::LostControllers;
use network::{Connections, Networks};
use no_controller::NoController;
use options::GameConditions;
use profiles::{ProfilesAccept, WhoPlays};
use program_keyboard::ProgramKeyboard;
use settings::Conditions;
use sound_output::OutputChange;
use storage::Storage;
use touch::Touched;
use transfers::{Event, Order, Run, RunId, Transfers};

pub use add::{AddRow, Listed, TransferAction};
pub use battery::{Battery, Charge, CriticalButton, CriticalDialog, Warning};
pub use clock::{ClockRow, Edited, Editor, Field, ZoneLists};
pub use controller_test::{ControllerTest, TestAxis, TestButton, TestEvent};
pub use controllers::{Connection, Controller, ControllerBattery, ControllerEvent, Controllers};
pub use destination::DestinationPage;
pub use devices::{Pairable, PairingHint};
pub use displays::{
    Configuration, Display, DisplayEvent, DisplayName, Identity, Key, Memory, Mode,
};
pub use first_boot::{FirstBoot, GamesButton, ProfileElement, Step};
pub use home::{Home, HomeView, LibraryTab, ROW_SLOTS, RecentRow, Slot, SystemButton};
pub use idle::{DIM_LEAD_MS, Light, LightChange};
pub use import::{Choice, Copying, Import, ImportStep, Outcome, ScanId};
pub use levels::{INDICATOR_MS, Level, LevelKey, Volume};
pub use network::{JoinError, SEARCH_MS, Search, Standing};
pub use no_controller::{
    CONNECT_MS, FAILED_MS, FILM_GRACE_MS, GRACE_MS, INTERRUPTED_GRACE_MS, KeyboardEvent, PRESS_MS,
    Prompt,
};
pub use notices::{
    Class, FAILURE_MS, INFO_MS, MAX_NOTICES, Notice, NoticeKind, NoticeTone, Notices,
    SAVE_ERROR_EVERY_MS, Subject,
};
pub use options::{
    AdditionsPage, ButtonChoice, ButtonsFocus, ButtonsPage, DetailsRow, GameOption, GamePage,
    Options, PreviousRow, Side,
};
pub use profiles::{ProfileRow, Profiles, ProfilesPlace};
pub use recipe::{RecipePage, RecipeRefusal, RecipeRow, Supply, SupplyFrom};
pub use settings::{
    ControllerRow, NetworkRow, Place, ResetButton, RowKind, Section, SettingsRow, SettingsScreen,
};
pub use sound_output::{SETTLE_MS, SoundOutput};
pub use storage::Room;
pub use touch::{Element, List, Touch};
pub use transfers::{
    Entry, Event as TransferEvent, Order as TransferOrder, Phase, REMAINING_AFTER_MS,
    RunId as TransferRun, Step as TransferStep, Stopped as TransferStopped,
};
pub use update::{OnlineSearch, Origin, Progress, Stop, SystemUpdate, UpdateButton, UpdateStep};

/// A launch shows its spinner, and can be cancelled, after this long.
pub const SPINNER_AFTER_MS: u64 = 1000;
/// Once shown, the spinner stays at least this long.
pub const SPINNER_MINIMUM_MS: u64 = 500;
/// After waking, the first action received this soon is swallowed: it is
/// the press that woke the console.
pub const WAKE_SWALLOW_MS: u64 = 500;

/// After an event the player did not cause changed what A does, the first A
/// this soon is swallowed: it was meant for what was there.
pub const ACCEPT_SWALLOW_MS: u64 = 500;
/// A game whose picture went is stopped if its unit has not ended by itself
/// after this long.
pub const GONE_GRACE_MS: u64 = 5000;
/// A launch waits this long for the game before it to end, then fails.
pub const CLOSING_WAIT_MS: u64 = 15_000;
/// HOME still held after this long opens or closes quick access; released
/// before, it goes home.
pub const HOME_HOLD_MS: u64 = 500;
/// The power key held this long opens the power menu. logind powers off after
/// 5 s, whatever the shell does.
pub const POWER_HOLD_MS: u64 = 3000;
/// The console goes to sleep once the power menu is left alone this long.
pub const POWER_MENU_SLEEP_MS: u64 = 10_000;
/// A menu waits this long for logind to refuse or announce what it was
/// asked: longer than the calls to logind may take.
pub const REQUEST_TIMEOUT_MS: u64 = 15_000;

/// A restart or a power off goes on after this long when the boot scene is
/// not reported to cover the primary output, as when none is on.
pub const SCENE_WAIT_MS: u64 = 1000;

/// Controller actions the shell reacts to, from `hearth_shell_v1.action`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    Accept,
    Back,
    /// Y: puts back the buttons of a game, on their page, and opens the page
    /// of the focused profile. It types, in text entry.
    Action,
    Up,
    Down,
    Left,
    Right,
    /// HOME: goes home on release; held for `HOME_HOLD_MS`, opens or closes
    /// quick access instead.
    Guide,
    /// The device's quick button: opens or closes quick access.
    Quick,
    /// ≡: the options of the focused game.
    Option,
    /// The previous tab; it moves the caret to the left, in text entry.
    L1,
    /// The next tab; it moves the caret to the right, in text entry.
    R1,
    /// The buttons that only type, in text entry.
    Context,
    L2,
    R2,
}

impl Action {
    fn direction(self) -> Option<Direction> {
        match self {
            Self::Up => Some(Direction::Up),
            Self::Down => Some(Direction::Down),
            Self::Left => Some(Direction::Left),
            Self::Right => Some(Direction::Right),
            _ => None,
        }
    }

    /// The button of text entry; none for HOME and `quick`, which act above it.
    fn text_button(self) -> Option<TextButton> {
        Some(match self {
            Self::Accept => TextButton::Accept,
            Self::Back => TextButton::Back,
            Self::Context => TextButton::Context,
            Self::Action => TextButton::Action,
            Self::Option => TextButton::Option,
            Self::L1 => TextButton::L1,
            Self::R1 => TextButton::R1,
            Self::L2 => TextButton::L2,
            Self::R2 => TextButton::R2,
            Self::Guide | Self::Quick => return None,
            Self::Up | Self::Down | Self::Left | Self::Right => TextButton::Move(self.direction()?),
        })
    }

    /// What the action does on every screen once it acts, outside text
    /// entry; none for ≡ and Y, which belong to home, for HOME and `quick`,
    /// which act above the screens, and for the buttons that only type.
    fn act(self) -> Option<Act> {
        match self {
            Self::Accept => Some(Act::Accept),
            Self::Back => Some(Act::Back),
            _ => self.direction().map(Act::Move),
        }
    }
}

/// A press, or a repeat of a held direction, as the screens act on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    Accept,
    Back,
    Move(Direction),
}

/// Something that happened, in the order it happened.
#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    /// A press of a key, or of a button whose controller does not matter.
    Pressed(Action),
    /// A press on this controller.
    PressedOn {
        controller: u32,
        action: Action,
    },
    Released(Action),
    /// A finger, or a key of a hardware keyboard, on text entry.
    Typing(text_entry::Input),
    /// A finger on home, or on a layer over it.
    Touch(Touch),
    /// `hearth_shell_v1.primary_touch`.
    TouchScreen(bool),
    /// `hearth_shell_v1.system_key` for the power key. After 5 s, logind
    /// powers off without the shell.
    PowerKey {
        pressed: bool,
    },
    /// `hearth_shell_v1.system_key` for a volume, mute or brightness key.
    LevelKey {
        key: LevelKey,
        pressed: bool,
    },
    /// The time given to [`Shell::handle`] has come; drives key repeat,
    /// the launch spinner, the waits for a game that ends, the expiry of
    /// notices and of the level indicator, and the idle timers.
    Tick,
    /// On startup, after the language and before the library, on a console
    /// whose first boot is not done: its first step not completed.
    FirstBoot(Step),
    /// On startup, in place of [`Input::FirstBoot`] on a console that started
    /// from the installation medium: what an earlier shell left.
    Installer(installation::Found),
    /// On startup, once: the library is open, with these games and profiles.
    LibraryOpened {
        library: Library,
        /// Oldest first.
        profiles: Vec<Profile>,
        /// The one of `profiles` whose history `library` has.
        current: ProfileId,
    },
    /// The systems whose engine needs something that this machine lacks. Comes once the
    /// machine is known, and again when that changes.
    Beyond(Vec<SystemId>),
    /// The first screen is loaded, after [`Effect::LoadScreens`]: it replaces
    /// the boot scene.
    ScreenReady,
    /// The boot scene of a console that restarts or powers off covers the
    /// primary output.
    SceneShown,
    /// The number of columns the view gives the library grid.
    LibraryColumns(usize),
    /// The number of columns the view gives the pictures of profiles.
    AvatarColumns(usize),
    /// How the view words the name of a player who chose none, `%1` its number.
    DefaultName(String),
    /// The answer to an [`Effect::Profile`].
    Profile(ProfileReport),
    /// The answer to an [`Effect::Storage`].
    Storage(StorageReport),
    /// `hearth_shell_v1.foreground`; `None` is home.
    Foreground(Option<String>),
    /// `hearth_shell_v1.game_mapped`.
    GameMapped(String),
    /// `hearth_shell_v1.game_gone`.
    GameGone(String),
    /// On startup, once: the game that survived a shell restart, if any.
    /// Arrives before or after the first `Foreground`; until it does, and
    /// until the game it names is adopted, no game is started.
    Recovered(Option<RecoveredGame>),
    /// On startup, before `Recovered`: a game that ended while no shell ran.
    EndedUnwatched {
        game: usize,
        exit: Exit,
    },
    /// The profile's history of a game after a pause or the end of a session
    /// of it recorded its play time; arrives before the end is reported.
    Played {
        game: GameId,
        play: Play,
    },
    /// A `StartGame` succeeded: the unit runs and its control socket is
    /// connected.
    GameStarted {
        instance: String,
    },
    /// How long the open game has been played since it started: answers
    /// `ReadSession`, and comes with each pause.
    SessionLength {
        length: Duration,
        /// What the library's record does not count yet.
        unrecorded: Duration,
    },
    /// Why the open game's last save failed, or none while its saves reach
    /// the storage.
    SaveError(Option<SaveError>),
    /// The disc drive of the open game's console, at first and at each change.
    Discs(Discs),
    /// Whether the console does not keep up with a game, by the last times it was
    /// played.
    Slow {
        game: GameId,
        slow: bool,
    },
    /// The open game did not take the disc of an [`Effect::ChangeDisc`].
    DiscNotTaken,
    /// A `StartGame` failed; the exit status when the unit ran.
    GameStartFailed(Option<Exit>),
    /// A `PauseGame`, a `ResumeGame`, a `ChangeDisc` or the settings of a
    /// `StoreSettings` failed: the game's state is unknown.
    GameEffectFailed,
    /// A game was frozen: after a `PauseGame`, or again after the recovery,
    /// a `StoreSettings` or a `ChangeDisc` thawed it.
    GameFrozen,
    /// A `StopGame` failed: the unit may still be alive.
    GameStopFailed,
    /// The game ended, by itself or after `StopGame`.
    GameExited(Exit),
    /// The installer that the player answers ended, by itself or after `StopGame`.
    InstallerEnded,
    /// The supervisor can no longer watch the game unit, which it stopped
    /// or killed.
    GameLost,
    /// logind's `PrepareForSleep(true)`: the system is about to suspend.
    GoingToSleep,
    /// logind's `PrepareForSleep(false)`: the system woke up.
    Woke,
    /// Whether logind can put the console to sleep; no until it says so.
    SleepAvailable(bool),
    /// logind refused what an [`Effect::Request`] asked.
    RequestRefused(PowerRequest),
    /// logind dropped what an [`Effect::Request`] asked: a sleep or a power
    /// off is already under way.
    RequestDropped(PowerRequest),
    /// An [`Effect::RequestReset`] failed: nothing is erased.
    ResetRefused,
    /// The console is about to restart or power off: logind's
    /// `PrepareForShutdown(true)`, or the restart of a factory reset.
    ShuttingDown,
    /// logind's `PrepareForShutdown(false)`: it does not after all.
    ShutdownCancelled,
    /// The volume of the output in use changed; none without an output.
    Volume(Option<Volume>),
    /// The sound comes out of this output now.
    SoundOutput(SoundOutput),
    /// The brightness of the console's panel changed, in percent; none
    /// without a backlight.
    Brightness(Option<u8>),
    /// UPower reported the battery; none without one.
    Battery(Option<Battery>),
    /// The language of the system changed.
    Language(Language),
    /// `hearth_shell_v1.button_labels`: the marks on the controller last used.
    Marks(ButtonMarks),
    /// `hearth_shell_v1.confirm_button`: whether the right button of that
    /// controller confirms, and not the bottom one.
    ConfirmsRight(bool),
    /// The time zone of the system, by its id.
    TimeZone(String),
    /// Whether the network's time sets the clock.
    NetworkTime(bool),
    /// Answers [`Effect::SetClock`]: the clock took the change, or stays as
    /// it was.
    ClockAnswered {
        command: ClockCommand,
        taken: bool,
    },
    /// Answers [`Effect::SetLanguage`]: the system took the language, or
    /// keeps its own.
    LanguageAnswered {
        language: Language,
        taken: bool,
    },
    /// Answers [`Effect::ReadTimeZones`].
    TimeZones(TimeZones),
    /// Answers [`Effect::ReadClock`].
    Clock {
        date: Date,
        time: Time,
    },
    /// The compositor reported a change of the controllers.
    Controller(ControllerEvent),
    /// An event of the controller tested.
    Test(TestEvent),
    /// UPower reported the batteries of the controllers.
    ControllerBatteries(Vec<ControllerBattery>),
    /// Every controller goes, and comes back by itself.
    ControllersInterrupted,
    /// It reported a change of the keyboards.
    Keyboard(KeyboardEvent),
    /// BlueZ reported a change of the Bluetooth devices, or of a pairing.
    Bluetooth(bluetooth::Event),
    Network(wireless::Event),
    /// The compositor reported a change of the displays, or logind one of
    /// the lid.
    Display(DisplayEvent),
    /// The USB drives, after each change of them.
    Drives(Vec<Drive>),
    /// `ext_idle_notification_v1`: whether no input has come for a while, the
    /// input of a program included.
    InputIdle(bool),
    /// `hearth_shell_v1.app_plays`.
    AppPlays(bool),
    /// The drives that keep games, after each change of them.
    GamesDrives(GamesDrives),
    /// The program in front enabled a field for text, or has none any more, as an
    /// input method is told.
    ProgramField(bool),
    /// Whether the program that starts, or that a new shell finds, is an app that
    /// opens the keyboard itself.
    AsksForKeyboard(bool),
    /// The disks that the installer may erase.
    Disks(Vec<Disk>),
    /// How the installation goes.
    Installation(installation::Report),
    /// The importer reported a scan or an import.
    Import(Report),
    /// The transfers that the library kept, once at startup.
    Transfers(Vec<Transfer>),
    /// The library accepted a transfer that the player asked for.
    TransferAdded(Transfer),
    /// What becomes of the recipe whose page is open, or of its files.
    Recipe(recipes::Report),
    /// What a run of a transfer tells of it.
    Transfer(TransferId, RunId, Event),
    /// The origin of a transfer is there again, or the drive that it needs.
    TransferOriginBack(TransferId),
    /// The number of lines the view shows at once of the list of what was
    /// not imported.
    ImportLines(usize),
    /// The same for the list of what was added to a game.
    AdditionLines(usize),
    /// What an update of the system comes to.
    Update(updates::Report),
}

impl Input {
    /// Whether the input tells what became of the open game, of the
    /// foreground or of the profiles: such a report may have to wait.
    fn is_report(&self) -> bool {
        matches!(
            self,
            Self::Foreground(_)
                | Self::GameMapped(_)
                | Self::GameGone(_)
                | Self::Played { .. }
                | Self::GameStarted { .. }
                | Self::SaveError(_)
                | Self::Discs(_)
                | Self::Slow { .. }
                | Self::DiscNotTaken
                | Self::GameStartFailed(_)
                | Self::GameEffectFailed
                | Self::GameStopFailed
                | Self::GameExited(_)
                | Self::GameLost
                | Self::InstallerEnded
                | Self::Profile(_)
        )
    }
}

/// Work for the main loop, in the order returned.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Effect {
    StartGame {
        game: usize,
    },
    /// `Pause()`, then `FreezeUnit`.
    PauseGame,
    /// Turns off the motors of every controller, which a frozen game may have
    /// left on.
    StopVibration,
    /// Tells the open game whether the console does work of its own from now on,
    /// which can hold it back.
    ConsoleBusy(bool),
    /// `hearth_controller_v1.start_input` of this controller, whose events are
    /// [`Input::Test`].
    StartTest(u32),
    /// Destroys the `hearth_controller_input_v1`.
    StopTest,
    /// `hearth_shell_v1.set_player_order`.
    SetPlayerOrder(Vec<u32>),
    /// Thaw, then `Resume()`.
    ResumeGame,
    StopGame,
    /// Has systemd kill the unit of a game that has nothing to resume and
    /// whose stop failed; its end is reported as any other.
    KillGame,
    /// The open game came to the front for the first time: its session
    /// counts as play, recorded in the library at each pause and at its end.
    GameShown,
    /// The library's record of a game changed: the title list shows it.
    TitleChanged {
        game: usize,
    },
    /// The library's history of every game changed, with the current profile.
    HistoryChanged,
    /// Asks the library to change the profiles, after the game effects issued
    /// before it.
    Profile(ProfileRequest),
    /// Asks logind for a sleep, a restart or a power off. The shell pauses
    /// or closes a game when logind announces it, whoever asked for it.
    Request(PowerRequest),
    /// Restarts the console, whose next start erases everything the player has;
    /// `Input::ShuttingDown` or `Input::ResetRefused` answers it, however
    /// long it takes.
    RequestReset,
    /// Releases the inhibitor of sleep and shutdown, after the game effects
    /// issued before it: the system may go on.
    ReleaseInhibitor,
    /// Takes the inhibitor again, unless it is still held.
    TakeInhibitor,
    /// Reads again what the menus show and nothing announces: whether the
    /// console can sleep, and the brightness. `Input::SleepAvailable` and
    /// `Input::Brightness` answer it.
    ReadConsole,
    /// Reads how long the open game has been played, for quick access over
    /// it. `Input::SessionLength` answers it.
    ReadSession,
    /// Puts the disc at this place in the discs of the open game in the drive
    /// of its console. `Input::Discs` tells what comes of it, or `Input::DiscNotTaken`.
    ChangeDisc(usize),
    /// An `Input::Volume` answers it once it is in effect.
    SetVolume(Volume),
    /// In percent; an `Input::Brightness` answers it once it is in effect.
    SetBrightness(u8),
    /// Loads the screens, behind the boot scene. `Input::ScreenReady`
    /// answers it.
    LoadScreens,
    ShowHome,
    ShowGame {
        instance: String,
    },
    /// `hearth_shell_v1.configure_outputs`; a `Display` input answers it.
    ConfigureDisplays {
        serial: u32,
        enabled: Vec<u32>,
        primary: u32,
    },
    /// `hearth_shell_v1.set_output_level`, on the output of a display.
    LightDisplay(LightChange),
    /// [`Shell::controller_hints`] changed: the game that is open, or starting,
    /// takes them.
    TellController,
    /// [`Shell::settings`] changed: they are stored, and the open game takes
    /// those of games.
    StoreSettings,
    /// Answered by [`Input::LanguageAnswered`].
    SetLanguage(Language),
    /// Answered by [`Input::ClockAnswered`].
    SetClock(ClockCommand),
    /// The network's time sets the clock, asked for at once, or no longer
    /// does.
    FollowNetworkTime(bool),
    /// Asks for the time zones to choose from, named in the language.
    ReadTimeZones,
    /// Asks for the date and time to edit.
    ReadClock,
    /// Records that the first boot is done up to this step.
    RecordFirstBoot(Step),
    /// Erases the disk and installs the system on it; `Input::Installation`
    /// answers it.
    Install(Disk),
    /// Scans a USB drive for games.
    ScanDrive {
        drive: DriveId,
        scan: ScanId,
        mounts: Vec<PathBuf>,
    },
    /// The USB drive is gone: nothing reads it any more.
    ForgetDrive(DriveId),
    /// Copies the games of [`Import::copying`]. `Report::Finished` answers
    /// it.
    StartImport,
    StopImport,
    /// The drive that the import copies to went.
    ImportPlaceGone,
    /// Answered by [`Input::Transfer`].
    Transfer(Order),
    /// Answered by [`Input::Recipe`] or [`Input::TransferAdded`].
    Recipe(recipes::Command),
    /// Deletes a game from the console, but for its saves and its history.
    /// `Report::Removed` answers it.
    RemoveGame(GameId),
    /// `Report::Additions`, `Report::WentBack` or `Report::PreviousDeleted` answers it.
    Version(VersionCommand),
    /// `Report::FreeSpace` answers it.
    ReadFreeSpace,
    /// `Input::Storage` answers it.
    Storage(StorageCommand),
    /// Looks for an update of the system on a USB drive; `Input::Update`
    /// answers it if there is one.
    LookForUpdate {
        drive: DriveId,
        mounts: Vec<PathBuf>,
    },
    /// Looks for an update of the system on the network; `Input::Update`
    /// answers.
    LookForUpdateOnline,
    ApplyUpdate(Update),
    Bluetooth(bluetooth::Command),
    Network(wireless::Command),
    /// Maps the no-controller layer, an `overlay` toplevel over quick
    /// access.
    MapNoController,
    UnmapNoController,
    /// Maps quick access, an `overlay` toplevel.
    MapMenu,
    /// Quick access leaves once its panel has slid out.
    UnmapMenu,
    /// Maps the keyboard over a program, a `keyboard` toplevel.
    MapKeyboard,
    /// The keyboard leaves once it has slid out.
    UnmapKeyboard,
    /// Sends the program in front what the player typed.
    Type(Vec<Typed>),
    /// Maps the notice layer, a `notice` toplevel.
    MapNotices,
    /// The notice layer leaves once what it shows has faded out.
    UnmapNotices,
    /// Focus cannot move this way, or the press has nothing to do: the
    /// focused element nudges, in the direction pressed if any.
    Boundary(Option<Direction>),
    /// A level key found its level at the limit: the level indicator nudges,
    /// or the quick access rows while it is open.
    LevelBoundary(Direction),
    /// A transition the level 3 scenarios wait for in the journal.
    Milestone(Milestone),
}

/// A transition with a stable journal line (`ARCHITECTURE.md`, "Shell
/// contract").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Milestone {
    /// The compositor reports home as the foreground, once the first
    /// screen is ready, at startup or after another foreground.
    HomeShown,
    /// The launched game comes to the front for the first time.
    GameLaunched { game: usize },
    /// The suspended game resumes in front: from home, after a sleep,
    /// or found paused there by a shell that starts.
    GameResumed { game: usize },
    /// An installer that the player answers comes to the front.
    InstallerShown,
}

/// An entry of quick access. Each one shows only where it applies
/// ([`Shell::menu_entries`]), in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MenuEntry {
    /// Left and right change it.
    Volume,
    /// Which screens are on: left and right change it.
    Screen,
    /// Of the console's panel: left and right change it.
    Brightness,
    /// A switches it.
    AirplaneMode,
    /// Opens the keyboard over the program in front.
    Keyboard,
    /// Lists the discs of the game in front.
    ChangeDisc,
    CloseGame,
    Sleep,
    /// Opens the power menu.
    Power,
}

/// What the console asks of logind; also the rows of the power menu, in
/// their order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PowerRequest {
    Sleep,
    Restart,
    PowerOff,
}

/// What a confirm dialog asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Confirm {
    /// Close the suspended game to play `to`; over home.
    Switch { to: usize },
    /// Close the open game; over quick access or its options panel.
    Close,
    /// Remove a game from the console; over its options panel or its details.
    RemoveGame { game: usize },
    /// Give a game the files of its previous version; over what was added to it.
    GoBack { game: usize },
    /// Delete the previous version of a game; over the same.
    DeletePrevious { game: usize },
    /// Forget a drive for games that is not connected; over its page.
    ForgetDrive { id: GamesDriveId },
    /// Erase the disk chosen to keep games on it; over Settings.
    PrepareDrive,
    /// Delete the focused save, whose game is not on the console; over the list
    /// of them.
    DeleteSave,
    /// Stop the import that copies; over its screen.
    StopImport,
    /// Install a program in place of another, or with its saves; over the page
    /// of its recipe.
    ReplaceProgram,
    /// Take the focused transfer off the list; over the list.
    RemoveTransfer,
    /// Open the installer of the focused transfer, in place of the open game; over the
    /// list.
    OpenInstaller,
    /// Close the open game for `to` to become the current profile; over
    /// Profiles.
    SwitchProfile { to: ProfileId },
    /// Remove the profile whose page shows; over it.
    RemoveProfile,
    /// Erase everything and restart; over Settings.
    Erase,
    /// Erase the disk chosen and install the system on it; over the installer.
    Install,
    /// Forget the network of the page open; over Settings, as those below.
    ForgetNetwork,
    /// Give up the join under way.
    Joining,
    /// Try again a join that failed.
    JoinFailed,
    /// Forget the paired device of the page open.
    ForgetDevice,
    /// Pair the device that shows the same code.
    CompareCode,
    /// Give up the pairing of a keyboard, on which the player types a code.
    TypeCode,
}

impl Confirm {
    /// The buttons of its dialog, in their order; the first has the focus when
    /// it opens.
    pub fn buttons(self) -> &'static [DialogButton] {
        match self {
            Self::Switch { .. }
            | Self::SwitchProfile { .. }
            | Self::RemoveProfile
            | Self::Close
            | Self::RemoveGame { .. }
            | Self::GoBack { .. }
            | Self::DeletePrevious { .. }
            | Self::DeleteSave
            | Self::ForgetDrive { .. }
            | Self::PrepareDrive
            | Self::StopImport
            | Self::ReplaceProgram
            | Self::RemoveTransfer
            | Self::OpenInstaller
            | Self::Erase
            | Self::Install
            | Self::ForgetNetwork
            | Self::ForgetDevice
            | Self::CompareCode => &[DialogButton::Cancel, DialogButton::Confirm],
            Self::Joining | Self::TypeCode => &[DialogButton::Cancel],
            Self::JoinFailed => &[DialogButton::Confirm, DialogButton::Cancel],
        }
    }

    fn is_about_network(self) -> bool {
        matches!(self, Self::ForgetNetwork | Self::Joining | Self::JoinFailed)
    }

    fn is_about_code(self) -> bool {
        matches!(self, Self::CompareCode | Self::TypeCode)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DialogButton {
    /// The one that changes nothing.
    Cancel,
    Confirm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Dialog {
    pub confirm: Confirm,
    pub focus: DialogButton,
}

impl Dialog {
    fn new(confirm: Confirm) -> Self {
        Self {
            confirm,
            focus: confirm.buttons()[0],
        }
    }
}

/// How far the first screen is, on startup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FirstScreen {
    Loading,
    /// Loaded while the console shuts down, which it may still give up.
    Ready,
    Shown,
}

/// The one current-screen type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Screen {
    /// The first screen is not ready yet: the boot scene shows, or the
    /// picture a previous shell left, and nothing acts.
    Starting,
    /// Home in front, with the options panel of a game over it or not, and a
    /// confirm dialog over them or not.
    Home {
        options: Option<Options>,
        dialog: Option<Dialog>,
    },
    /// The Settings screen, with a confirm dialog over it or not;
    /// [`Shell::settings_screen`] tells where in it.
    Settings { dialog: Option<Dialog> },
    /// The first boot; [`Shell::first_boot`] tells where in it.
    FirstBoot,
    /// The installer, with a confirm dialog over it or not;
    /// [`Shell::installer`] tells where in it.
    Installer { dialog: Option<Dialog> },
    /// The page "Add", or its list of transfers, with a confirm dialog over it
    /// or not.
    Add { dialog: Option<Dialog> },
    /// The Import screen, with a confirm dialog over it or not;
    /// [`Shell::import`] tells what it shows.
    Import { dialog: Option<Dialog> },
    /// The Profiles screen, with a confirm dialog over it or not;
    /// [`Shell::profiles`] tells what it shows.
    Profiles { dialog: Option<Dialog> },
    /// From the chosen game to its first frame.
    Launching(Launch),
    /// The game, nothing else.
    Playing,
    /// Quick access over `over`, with the close dialog over it or not.
    QuickAccess {
        over: MenuOver,
        dialog: Option<Dialog>,
    },
    /// The console restarts or powers off; nothing acts any more.
    ShuttingDown,
}

/// A launch, on screen or under quick access.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Launch {
    pub game: usize,
    pub spinner: Spinner,
    /// HOME was pressed: the game stays suspended behind home once it maps.
    pub behind_home: bool,
}

/// The spinner of a launch: once it shows, B cancels the launch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Spinner {
    /// It shows at `at`, unless the game shows first.
    Waiting {
        at: u64,
    },
    Shown,
}

/// What text entry asks for, which the view words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextSubject {
    Name,
    Password,
    /// The password of the network to join.
    NetworkPassword,
    /// The same, after a wrong one.
    WrongPassword,
    /// The name of a network that does not show it.
    NetworkName,
}

impl TextSubject {
    fn is_about_network(self) -> bool {
        matches!(
            self,
            Self::NetworkPassword | Self::WrongPassword | Self::NetworkName
        )
    }
}

/// What a screen does with the text it asked for; none when the player
/// cancels.
pub type TextAnswer = fn(&mut Shell, Option<String>) -> Vec<Effect>;

/// What text entry opens over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asker {
    Home,
    /// The options panel of a game.
    Options,
    /// A page over that panel.
    GamePage,
    Settings,
    Profiles,
    FirstBoot,
}

/// The line of text a screen asks for.
#[derive(Debug, Clone)]
struct AskedText {
    subject: TextSubject,
    /// The screen that asks.
    over: Option<Asker>,
    entry: TextEntry,
    answer: TextAnswer,
}

/// What quick access opened over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MenuOver {
    /// The game in front, which goes on without the controllers.
    Game,
    /// Home, with what was open over it, which the menu gives back when it
    /// closes.
    Home {
        options: Option<Options>,
        dialog: Option<Dialog>,
    },
    /// Settings, with the dialog it showed, as over home.
    Settings {
        dialog: Option<Dialog>,
    },
    FirstBoot,
    /// The installer, with its dialog, as home.
    Installer {
        dialog: Option<Dialog>,
    },
    /// The page "Add", with its dialog, as home.
    Add {
        dialog: Option<Dialog>,
    },
    /// The Import screen, with its dialog, as home.
    Import {
        dialog: Option<Dialog>,
    },
    /// The Profiles screen, with its dialog, as home.
    Profiles {
        dialog: Option<Dialog>,
    },
    /// A launch, which goes on under the menu.
    Launching(Launch),
}

impl MenuOver {
    const HOME: Self = Self::Home {
        options: None,
        dialog: None,
    };
}

impl Screen {
    const HOME: Self = Self::home(None);
    const SETTINGS: Self = Self::Settings { dialog: None };
    const INSTALLER: Self = Self::Installer { dialog: None };
    const MENU_OVER_GAME: Self = Self::QuickAccess {
        over: MenuOver::Game,
        dialog: None,
    };

    /// Home, with the options panel or without.
    const fn home(options: Option<Options>) -> Self {
        Self::Home {
            options,
            dialog: None,
        }
    }

    /// Whether the shell receives controller actions other than HOME on
    /// this screen.
    fn takes_input(&self) -> bool {
        matches!(
            self,
            Self::Home { .. }
                | Self::Settings { .. }
                | Self::FirstBoot
                | Self::Installer { .. }
                | Self::Add { .. }
                | Self::Import { .. }
                | Self::Profiles { .. }
                | Self::QuickAccess { .. }
        )
    }

    fn dialog_mut(&mut self) -> Option<&mut Dialog> {
        match self {
            Self::Home { dialog, .. }
            | Self::Settings { dialog }
            | Self::Installer { dialog }
            | Self::Add { dialog }
            | Self::Import { dialog }
            | Self::Profiles { dialog }
            | Self::QuickAccess { dialog, .. } => dialog.as_mut(),
            Self::Starting
            | Self::FirstBoot
            | Self::Launching(_)
            | Self::Playing
            | Self::ShuttingDown => None,
        }
    }

    /// Whether the console starts or stops: nothing acts and no layer shows.
    fn is_boot_scene(&self) -> bool {
        matches!(self, Self::Starting | Self::ShuttingDown)
    }

    /// Whether the game is in front, or under quick access.
    fn shows_the_game(&self) -> bool {
        matches!(
            self,
            Self::Playing
                | Self::QuickAccess {
                    over: MenuOver::Game,
                    ..
                }
        )
    }
}

/// What follows a requested stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum AfterStop {
    Home,
    /// The start of `program`, which fails if the stop is not over at `by`.
    Start {
        program: Program,
        by: u64,
    },
}

/// What the shell opens in front of the player.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Program {
    /// A game or an app, by its index in the library.
    Game(usize),
    /// An installer that the player answers, by its transfer.
    Installer(TransferId),
}

impl Program {
    fn game(self) -> Option<usize> {
        match self {
            Self::Game(game) => Some(game),
            Self::Installer(_) => None,
        }
    }
}

/// The unit the shell supervises; at most one.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Session {
    program: Program,
    /// The unit's name, also its Wayland instance id; known once started.
    instance: Option<String>,
    /// Set from the moment the game is closing, for the player or because it
    /// failed.
    stopping: Option<AfterStop>,
    /// The game's picture went, usually with its unit: the shell stops the
    /// unit at this time if it has not ended by itself.
    stop_at: Option<u64>,
    /// Why the shell stopped a game the player did not close: the notice of
    /// its end.
    failed: Option<NoticeKind>,
    /// Whether the launch is over: the game has a picture, in front or behind
    /// home.
    launched: bool,
    /// Whether the game leads the recent row. It takes that place once it
    /// hides home, which the player still sees during the cross-fade, or once
    /// home shows again.
    leads: bool,
    /// Whether the game has come to the front once.
    shown: bool,
    /// Whether an installer whose window went from the front brings back the next one: the
    /// player has pressed nothing since.
    comes_back: bool,
    /// The time played since the game started, as last read.
    length: Duration,
    /// What the library's record does not count of it yet.
    unrecorded: Duration,
    /// Whether the console works, as the game was told last.
    console_busy: bool,
}

impl Session {
    fn new(program: Program, instance: Option<String>) -> Self {
        Self {
            program,
            instance,
            stopping: None,
            stop_at: None,
            failed: None,
            launched: false,
            shown: false,
            comes_back: false,
            leads: false,
            length: Duration::ZERO,
            unrecorded: Duration::ZERO,
            console_busy: false,
        }
    }
}

/// The discs of an open game, and the one in the drive of its console.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Discs {
    /// The number on each disc; none for a game that has no other to change to.
    pub numbers: Vec<u32>,
    /// The place in `numbers` of the one in the drive, or going in.
    pub current: usize,
    /// The last change failed.
    pub failed: bool,
}

/// What a choice asked of the system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Asked {
    Power(PowerRequest),
    Reset,
}

/// What became of the open game's saves; also of a recovered game that is
/// still to be adopted.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Saves {
    /// Why the last one failed, or none while they reach the storage.
    error: Option<SaveError>,
    /// When the player was last told that one failed, or resumed the game
    /// since.
    told_ms: Option<u64>,
}

impl Saves {
    /// When the player is next told that saves fail; none while they reach
    /// the storage.
    fn due_ms(&self) -> Option<u64> {
        self.error?;
        Some(self.told_ms.map_or(0, |told| told + SAVE_ERROR_EVERY_MS))
    }
}

/// The power menu while it is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PowerMenu {
    focus: PowerRequest,
    /// When the console goes to sleep if the menu is left alone; none once it
    /// has asked to.
    sleep_at_ms: Option<u64>,
}

/// A request that a menu or a dialog waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Pending {
    asked: Asked,
    /// Unanswered then, it counts as refused; none for a request that may
    /// still succeed.
    until_ms: Option<u64>,
    /// Whether the critical battery dialog asked: closed by the charger, it
    /// leaves nothing that waits.
    by_critical_dialog: bool,
}

/// A foreground the shell asked for and the compositor has not reported
/// yet, and the effects to run once it does.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Awaited {
    /// `None` is home.
    foreground: Option<String>,
    effects: Vec<Effect>,
}

/// A game that survived a shell restart.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RecoveredGame {
    pub game: usize,
    pub instance: String,
    /// Whether its unit is frozen or its engine paused.
    pub paused: bool,
}

/// Where the console is in a sleep (`docs/design/lifecycle.md`, "Sleep and
/// wake").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Sleep {
    Awake,
    /// From logind's announcement of the sleep until the wake: actions are
    /// ignored and notices wait.
    Asleep,
    /// Woken; the first action before `swallow_until_ms` is swallowed.
    Woken {
        swallow_until_ms: u64,
    },
}

/// What A does on the focused element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Accepts {
    Nothing,
    /// Plays or resumes the game, or asks to close the one `open` first.
    Game {
        game: usize,
        open: Option<Program>,
    },
    Library,
    GamePage(GameOption),
    /// Lists what the button can do.
    ChooseFor(Position),
    /// Has the button do that of the game's console.
    Choose(Position, GameButton),
    Close {
        game: usize,
    },
    RemoveGame(usize),
    /// Shows what was added to the game of the details.
    ShowAdditions,
    Previous(PreviousRow),
    StorageGame {
        game: usize,
        removable: bool,
    },
    DeleteSave(ProfileId, GameId),
    DrivePage(GamesDriveId, Option<DriveAction>),
    System(SystemButton),
    Section(Section),
    Row(SettingsRow),
    NetworkPage {
        row: NetworkRow,
        connected: bool,
    },
    ControllerPage(ControllerRow),
    /// The device found that has the focus, on the page that pairs. The page
    /// follows which one it is.
    PairDevice,
    /// Edits the date or the time.
    Clock {
        edited: Edited,
        set_by_network: bool,
    },
    /// With the focused button of its last step.
    FirstBoot(Option<GamesButton>),
    Installer(installer::Element),
    AddRow(AddRow),
    /// Shows the import, or what can be done with the focused transfer.
    Listed(Listed),
    TransferAction(TransferAction),
    Import(ImportAccept),
    Profiles(ProfilesAccept),
    Reset(ResetButton),
    Update(UpdateStep, UpdateButton),
    Entry(MenuEntry),
    /// The disc at this place of the list.
    Disc(usize),
    Button(Dialog),
    Power(PowerRequest),
    /// A button of the critical battery dialog: what it asks of logind, or
    /// whether closing the dialog goes back to a game.
    CriticalPower(PowerRequest),
    CriticalDismiss {
        resumes: bool,
    },
    /// Goes on with the game without the controllers that went.
    Continue,
}

/// A spinner that has shown on a game's tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct SpinnerShown {
    game: usize,
    since_ms: u64,
}

/// A held direction or level key, until it is released or reaches an edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Held<T> {
    what: T,
    repeat: Repeat,
}

impl<T: Copy> Held<T> {
    fn new(what: T, now_ms: u64) -> Self {
        Self {
            what,
            repeat: Repeat::pressed(now_ms),
        }
    }

    /// What repeats now, if its time has come.
    fn due(&mut self, now_ms: u64) -> Option<T> {
        self.repeat.due(now_ms).then_some(self.what)
    }
}

/// The element of `list` after `focused`, or before it; none at the end.
fn step_in<T: Copy + PartialEq>(list: &[T], focused: Option<T>, direction: Direction) -> Option<T> {
    let index = list.iter().position(|&item| Some(item) == focused)?;
    let next = match direction {
        Direction::Up | Direction::Left => index.checked_sub(1)?,
        Direction::Down | Direction::Right => index + 1,
    };
    list.get(next).copied()
}

fn bluetooth_effects(commands: Vec<bluetooth::Command>) -> Vec<Effect> {
    commands.into_iter().map(Effect::Bluetooth).collect()
}

/// What a game sees for each button of the controllers with some marks.
pub type GameButtons = [(ButtonMarks, SeenButtons); ButtonMarks::ALL.len()];

#[derive(Debug, Clone)]
pub struct Shell {
    library: Library,
    home: Home,
    settings_screen: SettingsScreen,
    networks: Networks,
    /// While the page that pairs a controller is open.
    pairing: Option<Pairing>,
    /// The controller whose buttons show, while its page is in front.
    test: Option<ControllerTest>,
    /// The controllers that took a number, while the stage that puts the
    /// players in order is open.
    new_order: Vec<u32>,
    radios: Radios,
    /// None once it is done.
    first_boot: Option<FirstBoot>,
    /// The lists of the time zones, while they are open.
    zone_lists: Option<ZoneLists>,
    /// The date or the time being edited, over the row that shows it.
    editor: Option<Editor>,
    /// The system's.
    time_zone: String,
    /// Whether the network's time sets the clock, as far as timesyncd tells.
    network_time: bool,
    /// The networks whose time was last asked for, once they are known.
    time_connections: Option<Connections>,
    /// The one the system was asked to take, until it answers.
    chosen_zone: Option<String>,
    /// The same, for `language`.
    chosen_language: Option<Language>,
    /// While it is open, under Import or not.
    add: Option<Add>,
    transfers: Transfers,
    /// What programs said of the files of the player that they refused.
    refused_files: HashMap<TransferId, String>,
    transfer_runs: HashMap<TransferId, Run>,
    next_run: RunId,
    import: Import,
    /// The games whose files change, which cannot start meanwhile.
    changing: HashSet<GameId>,
    /// What was added to the game whose details were opened last, once it was read.
    additions: Option<(GameId, Additions)>,
    /// The lines of the list of it that the view shows at once.
    addition_lines: usize,
    storage: Storage,
    drives: Drives,
    profiles: Profiles,
    /// "Who's playing?", under the switch dialog or quick access or not.
    who_plays: Option<WhoPlays>,
    update: SystemUpdate,
    /// The settings but for the memory of the displays, which `displays`
    /// keeps.
    preferences: Preferences,
    /// The buttons of the games that the player set apart from the console's.
    game_layouts: BTreeMap<GameId, GameLayout>,
    marks: ButtonMarks,
    confirms_right: bool,
    screen: Screen,
    /// Over home and Settings, and under every other layer.
    asked_text: Option<AskedText>,
    program_keyboard: ProgramKeyboard,
    /// In the installer, whose screens replace home.
    installer: Option<Installer>,
    /// The focused entry of quick access; none while it is closed or has no
    /// entry.
    menu_entry: Option<MenuEntry>,
    /// The focused disc of the list that quick access opens over the game in
    /// front; none while it is closed.
    disc_menu: Option<usize>,
    /// The power menu while it is open, over any other layer.
    power_menu: Option<PowerMenu>,
    lost_controllers: LostControllers,
    /// The dialog of a critical battery, over any other layer but a power menu
    /// that opened later.
    critical_dialog: Option<CriticalDialog>,
    /// What a choice in a menu or a dialog asked of the system, which has not
    /// answered: until it does, the menu or the dialog offers nothing else.
    pending: Option<Pending>,
    /// logind announced a sleep or a shutdown, and the shell has yet to let
    /// it go on.
    release_due: bool,
    /// While the console shuts down, until the boot scene covers the
    /// primary output: when the shell stops waiting for it.
    scene_due_ms: Option<u64>,
    first_screen: FirstScreen,
    sleep_available: bool,
    volume: Option<Volume>,
    sound_output: OutputChange,
    brightness: Option<u8>,
    battery: BatteryStatus,
    indicator: Option<Indicator>,
    language: Language,
    session: Option<Session>,
    /// Instance ids of the games that have mapped a toplevel.
    mapped: BTreeSet<String>,
    /// The last `Foreground`, once one has arrived.
    foreground: Option<Option<String>>,
    /// Until `Recovered` arrives, and the game it names is adopted, games
    /// cannot be started.
    recovering: bool,
    /// A recovered game, until the first `Foreground` is known.
    recovered: Option<RecoveredGame>,
    awaited: Option<Awaited>,
    /// After leaving quick access for another foreground, the menu stays
    /// mapped until that foreground (`None` is home) is in front.
    menu_until: Option<Option<String>>,
    /// Whether the effects issued so far leave quick access mapped.
    menu_mapped: bool,
    /// Whether the effects issued so far leave the notice layer mapped.
    notices_mapped: bool,
    /// The spinner on a launching tile, once shown.
    spinner_shown: Option<SpinnerShown>,
    notices: Notices,
    saves: Saves,
    /// The discs of the open game; none until its engine tells.
    discs: Option<Discs>,
    controllers: Controllers,
    controller_batteries: Vec<ControllerBattery>,
    no_controller: NoController,
    touch: Touched,
    displays: Displays,
    held: Option<Held<Direction>>,
    /// The level key that repeats; it does so whatever has the focus.
    held_level_key: Option<Held<LevelKey>>,
    /// The first A before this time is swallowed.
    accept_from_ms: Option<u64>,
    /// When HOME was pressed, until it acts: on its release, or once held for
    /// `HOME_HOLD_MS`.
    guide_pressed_ms: Option<u64>,
    /// When the power key was pressed, until it acts: on its release, or once
    /// held for `POWER_HOLD_MS`.
    power_pressed_ms: Option<u64>,
    sleep: Sleep,
    idle: Idle,
    input_idle: bool,
    app_plays: bool,
    /// The reports that wait, in order.
    waiting_reports: Vec<Input>,
    /// Whether the game in front was paused by a sleep, or by a shell that
    /// this one replaces, and is to resume.
    resume_due: bool,
    now_ms: u64,
    /// What the input handled last sounds like.
    sound: Option<Sound>,
    /// When the focus last moved with a sound.
    move_sound_ms: Option<u64>,
    /// Whether the input handled last pressed the focused element.
    element_pressed: bool,
    /// The controller of the press that the last input was.
    pressed_by: Option<u32>,
}

impl Shell {
    pub fn new(settings: Settings) -> Self {
        Self {
            library: Library::default(),
            home: Home::default(),
            settings_screen: SettingsScreen::default(),
            networks: Networks::default(),
            pairing: None,
            test: None,
            new_order: Vec::new(),
            radios: Radios::default(),
            first_boot: None,
            zone_lists: None,
            editor: None,
            time_zone: String::new(),
            network_time: false,
            time_connections: None,
            chosen_zone: None,
            chosen_language: None,
            add: None,
            transfers: Transfers::default(),
            refused_files: HashMap::new(),
            transfer_runs: HashMap::new(),
            next_run: RunId::FIRST,
            import: Import::default(),
            changing: HashSet::new(),
            additions: None,
            addition_lines: 0,
            storage: Storage::default(),
            drives: Drives::default(),
            profiles: Profiles::default(),
            who_plays: None,
            update: SystemUpdate::default(),
            preferences: settings.preferences,
            game_layouts: settings.game_layouts,
            marks: ButtonMarks::Unknown,
            confirms_right: false,
            screen: Screen::Starting,
            asked_text: None,
            program_keyboard: ProgramKeyboard::default(),
            installer: None,
            menu_entry: None,
            disc_menu: None,
            power_menu: None,
            lost_controllers: LostControllers::default(),
            critical_dialog: None,
            pending: None,
            release_due: false,
            scene_due_ms: None,
            first_screen: FirstScreen::Loading,
            sleep_available: false,
            volume: None,
            sound_output: OutputChange::default(),
            brightness: None,
            battery: BatteryStatus::default(),
            indicator: None,
            language: Language::default(),
            session: None,
            mapped: BTreeSet::new(),
            foreground: None,
            recovering: true,
            recovered: None,
            awaited: None,
            menu_until: None,
            menu_mapped: false,
            notices_mapped: false,
            spinner_shown: None,
            notices: Notices::default(),
            saves: Saves::default(),
            discs: None,
            controllers: Controllers::default(),
            controller_batteries: Vec::new(),
            no_controller: NoController::default(),
            touch: Touched::default(),
            displays: Displays::new(settings.displays),
            held: None,
            held_level_key: None,
            accept_from_ms: None,
            guide_pressed_ms: None,
            power_pressed_ms: None,
            sleep: Sleep::Awake,
            idle: Idle::default(),
            input_idle: false,
            app_plays: false,
            waiting_reports: Vec::new(),
            resume_due: false,
            now_ms: 0,
            sound: None,
            move_sound_ms: None,
            element_pressed: false,
            pressed_by: None,
        }
    }

    pub fn library(&self) -> &Library {
        &self.library
    }

    pub fn screen(&self) -> &Screen {
        &self.screen
    }

    /// Opens text entry over home, Settings, Profiles or the first boot, which
    /// asks for one text at a time; `answer` gets the text, or none when the
    /// player cancels or leaves that screen. The list of what a button does
    /// closes. The letters stand as the player last chose.
    pub fn ask_text(&mut self, subject: TextSubject, request: Request, answer: TextAnswer) {
        self.held = None;
        self.set_button_choice(None);
        self.asked_text = Some(AskedText {
            subject,
            over: self.asker(),
            entry: TextEntry::new(request, self.arrangement()),
            answer,
        });
    }

    /// The arrangement of the letters: the language's, until the player
    /// chooses another.
    pub fn arrangement(&self) -> Arrangement {
        self.preferences
            .keyboard
            .unwrap_or_else(|| self.arrangement_of_language())
    }

    fn arrangement_of_language(&self) -> Arrangement {
        Arrangement::of_locale(self.language().locale())
    }

    /// Back on the language's arrangement, the keyboard follows the language
    /// again.
    fn arrange_keyboard(&mut self, arrangement: Arrangement) -> Vec<Effect> {
        let chosen = arrangement != self.arrangement_of_language();
        self.preferences.keyboard = chosen.then_some(arrangement);
        vec![Effect::StoreSettings]
    }

    /// What text entry asks for, and its state, while it is open.
    pub fn text_entry(&self) -> Option<(TextSubject, &TextEntry)> {
        self.asked_text
            .as_ref()
            .map(|asked| (asked.subject, &asked.entry))
    }

    /// Whether buttons, keys and fingers go to text entry: no other layer is
    /// over it.
    pub fn is_typing(&self) -> bool {
        self.asked_text.is_some()
            && !self.no_controller.is_open()
            && !self.system_layer_open()
            && matches!(
                self.screen,
                Screen::Home { dialog: None, .. }
                    | Screen::Settings { dialog: None }
                    | Screen::Profiles { dialog: None }
                    | Screen::FirstBoot
            )
    }

    fn type_text(&mut self, input: text_entry::Input) -> Vec<Effect> {
        let Some(asked) = &mut self.asked_text else {
            return Vec::new();
        };
        let reply = asked.entry.handle(self.now_ms, input);
        self.sound = Self::text_answer(input, &reply).or(self.sound);
        match reply {
            Reply::Nothing | Reply::SideChanged => Vec::new(),
            Reply::Boundary(direction) => vec![Effect::Boundary(direction)],
            Reply::Arranged(arrangement) => self.arrange_keyboard(arrangement),
            Reply::Done(text) => self.answer_text(Some(text)),
            Reply::Cancelled => self.answer_text(None),
        }
    }

    /// What is in front, or under quick access, when it is one that asks
    /// for text.
    fn asker(&self) -> Option<Asker> {
        match self.screen {
            Screen::Home { options, .. }
            | Screen::QuickAccess {
                over: MenuOver::Home { options, .. },
                ..
            } => Some(match options {
                Some(options) if options.page.is_some() => Asker::GamePage,
                Some(_) => Asker::Options,
                None => Asker::Home,
            }),
            Screen::Settings { .. }
            | Screen::QuickAccess {
                over: MenuOver::Settings { .. },
                ..
            } => Some(Asker::Settings),
            Screen::Profiles { .. }
            | Screen::QuickAccess {
                over: MenuOver::Profiles { .. },
                ..
            } => Some(Asker::Profiles),
            Screen::FirstBoot
            | Screen::QuickAccess {
                over: MenuOver::FirstBoot,
                ..
            } => Some(Asker::FirstBoot),
            Screen::Starting
            | Screen::Installer { .. }
            | Screen::Launching { .. }
            | Screen::Playing
            | Screen::Add { .. }
            | Screen::Import { .. }
            | Screen::QuickAccess { .. }
            | Screen::ShuttingDown => None,
        }
    }

    fn answer_text(&mut self, text: Option<String>) -> Vec<Effect> {
        match self.asked_text.take() {
            Some(asked) => (asked.answer)(self, text),
            None => Vec::new(),
        }
    }

    pub fn home(&self) -> &Home {
        &self.home
    }

    /// The options panel of a game, under quick access or not; none while it
    /// is closed.
    pub fn options(&self) -> Option<Options> {
        match self.screen {
            Screen::Home { options, .. }
            | Screen::QuickAccess {
                over: MenuOver::Home { options, .. },
                ..
            } => options,
            _ => None,
        }
    }

    fn options_mut(&mut self) -> Option<&mut Options> {
        match &mut self.screen {
            Screen::Home { options, .. }
            | Screen::QuickAccess {
                over: MenuOver::Home { options, .. },
                ..
            } => options.as_mut(),
            _ => None,
        }
    }

    /// The entries of the options panel; none while it is closed.
    pub fn option_entries(&self) -> Vec<GameOption> {
        self.options().map_or_else(Vec::new, |options| {
            Options::entries(self.game_conditions(options.game))
        })
    }

    fn game_conditions(&self, game: usize) -> GameConditions {
        GameConditions {
            suspended: self.suspended_game() == Some(game),
            runs: self.runs(game),
            removable: self.is_removable(game),
            has_buttons: self.library.buttons(game).is_some(),
        }
    }

    /// Whether the console runs `game`, as far as is known.
    pub fn runs(&self, game: usize) -> bool {
        self.library
            .get(game)
            .is_none_or(|title| self.library.runs(title.system))
    }

    /// Whether the game can leave the console: its files are within reach, it has no
    /// unit, nor may it have one that a previous shell left.
    pub fn is_removable(&self, game: usize) -> bool {
        !self.recovering && self.session_game() != Some(game) && self.missing_drive(game).is_none()
    }

    /// A page of the panel, which is a screen of its own, stays where the
    /// layers close; the panel, if it shows, closes with them.
    fn without_layers(options: Option<Options>) -> Option<Options> {
        options
            .filter(|options| options.page.is_some())
            .map(Options::without_choice)
    }

    /// Where the buttons of the game's console are, on the open page of its
    /// buttons.
    pub fn placed_buttons(&self) -> Option<ButtonPlaces> {
        let options = self.options()?;
        let page = options.buttons_page()?;
        let marks = page.choice.map_or(self.marks, |choice| choice.marks);
        self.button_places(options.game, marks)
    }

    /// The layout chosen for the game; the console's when the places kept for
    /// it are not those of its buttons.
    pub fn layout_choice(&self, game: usize) -> LayoutChoice {
        match self.game_layout(game) {
            Some(layout) if layout.choice != LayoutChoice::Custom => layout.choice,
            Some(_) if self.custom_places(game).is_some() => LayoutChoice::Custom,
            _ => LayoutChoice::Console,
        }
    }

    fn game_layout(&self, game: usize) -> Option<&GameLayout> {
        self.game_layouts.get(&self.library.get(game)?.id)
    }

    /// Where the player last put each button of the game, if they did.
    fn custom_places(&self, game: usize) -> Option<&ButtonPlaces> {
        let console = self.library.buttons(game)?;
        let custom = self.game_layout(game)?.custom.as_ref();
        custom.filter(|places| console.accepts(places))
    }

    /// Where the buttons of the game are on a controller with `marks`, if its
    /// engine places them.
    fn button_places(&self, game: usize, marks: ButtonMarks) -> Option<ButtonPlaces> {
        let console = self.library.buttons(game)?;
        let layout = match self.layout_choice(game) {
            LayoutChoice::Console => self.preferences.buttons_in_games,
            LayoutChoice::Original => ButtonLayout::Original,
            LayoutChoice::Matching => ButtonLayout::Matching,
            LayoutChoice::Custom => return self.custom_places(game).cloned(),
        };
        Some(console.places(layout, marks))
    }

    pub fn marks(&self) -> ButtonMarks {
        self.marks
    }

    /// Whether the right button confirms on the controller last used.
    pub fn confirms_right(&self) -> bool {
        self.confirms_right
    }

    /// What has the focus in the recent row or the library; none in the
    /// system row and in an empty library.
    fn focused_slot(&self) -> Option<Slot> {
        match self.home.view {
            HomeView::Recent if self.home.system_focus.is_some() => None,
            HomeView::Recent => self.recent().slot(self.home.recent_focus),
            HomeView::Library => self.focused_in_library().map(Slot::Game),
        }
    }

    /// The game whose tile has the focus.
    fn focused_game(&self) -> Option<usize> {
        match self.focused_slot()? {
            Slot::Game(game) => Some(game),
            Slot::Library | Slot::Empty => None,
        }
    }

    pub fn settings_screen(&self) -> &SettingsScreen {
        &self.settings_screen
    }

    /// Whether the Settings screen shows, under quick access or not.
    pub fn settings_open(&self) -> bool {
        matches!(
            self.screen,
            Screen::Settings { .. }
                | Screen::QuickAccess {
                    over: MenuOver::Settings { .. },
                    ..
                }
        )
    }

    /// The dialog over Settings, under quick access or not.
    pub(crate) fn settings_dialog(&self) -> Option<Confirm> {
        match self.screen {
            Screen::Settings { dialog }
            | Screen::QuickAccess {
                over: MenuOver::Settings { dialog },
                ..
            } => dialog.map(|dialog| dialog.confirm),
            _ => None,
        }
    }

    fn show_settings_dialog(&mut self, confirm: Option<Confirm>) {
        if let Screen::Settings { dialog }
        | Screen::QuickAccess {
            over: MenuOver::Settings { dialog },
            ..
        } = &mut self.screen
        {
            *dialog = confirm.map(Dialog::new);
        }
    }

    /// The rows of the Settings section shown.
    pub fn settings_rows(&self) -> Vec<SettingsRow> {
        self.settings_screen.rows(self.conditions())
    }

    /// The row of the Settings section shown that has the focus, or takes it
    /// when the focus enters the rows.
    pub fn settings_row(&self) -> Option<SettingsRow> {
        self.settings_screen.row(self.conditions())
    }

    fn conditions(&self) -> Conditions {
        let listed = |paired| if self.bluetooth_wanted() { paired } else { 0 };
        Conditions {
            screen_choice: self.displays.mode().is_some(),
            can_sleep: self.sleep_available,
            volume: self.volume.is_some(),
            panel: self.displays.has_panel(),
            screen_filled: self.preferences.picture.fill_screen,
            wired: self.networks.has_wired(),
            wifi: self.networks.wifi().is_some(),
            networks: self.networks.listed(),
            radio: self.has_radio(),
            bluetooth: self.has_bluetooth(),
            airplane_mode: self.airplane_mode(),
            controllers: self.unpaired_controllers().count(),
            players: self.can_order_players(),
            games: !self.storage_games().is_empty(),
            kept_saves: !self.kept_saves().is_empty(),
            places: self.has_places(),
            drives: self.games_drives().len(),
            disks: self.preparable_disks().len(),
            devices: listed(self.paired_devices().count()),
            headphones: listed(self.paired_headphones().count()),
        }
    }

    /// The installer; none on a console that has the system.
    pub fn installer(&self) -> Option<&Installer> {
        self.installer.as_ref()
    }

    pub fn settings_sections(&self) -> Vec<Section> {
        Section::shown(self.conditions())
    }

    /// The first boot, until it is done.
    pub fn first_boot(&self) -> Option<&FirstBoot> {
        self.first_boot.as_ref()
    }

    pub fn zone_lists(&self) -> Option<&ZoneLists> {
        self.zone_lists.as_ref()
    }

    pub fn editor(&self) -> Option<&Editor> {
        self.editor.as_ref()
    }

    /// The id of the time zone chosen, or else of the system's; empty until
    /// it is known.
    pub fn time_zone(&self) -> &str {
        self.chosen_zone.as_ref().unwrap_or(&self.time_zone)
    }

    /// The hour cycle chosen, or else the one of the language.
    pub fn hour_cycle(&self) -> HourCycle {
        self.preferences
            .hour_cycle
            .unwrap_or_else(|| self.language().hour_cycle())
    }

    pub fn preferences(&self) -> &Preferences {
        &self.preferences
    }

    /// Everything the settings file keeps.
    pub fn settings(&self) -> Settings {
        Settings {
            preferences: self.preferences,
            displays: self.displays.memory().clone(),
            game_layouts: self.game_layouts.clone(),
        }
    }

    /// The recent row: the open game once it leads, then the others by most
    /// recent activity.
    pub fn recent(&self) -> RecentRow {
        let open = self
            .session
            .as_ref()
            .filter(|session| session.leads)
            .and_then(|session| session.program.game());
        let order = open.into_iter().chain(
            self.library
                .by_activity()
                .into_iter()
                .filter(|&game| Some(game) != open),
        );
        RecentRow::new(order, self.library.len())
    }

    /// The entries of quick access; none while it is closed. Close game
    /// shows while a game is open or an installer runs, Keyboard over a
    /// program until it is open, Change disc over a game of several discs,
    /// Screen while there is a choice of screens, Airplane mode on a console
    /// to carry, with a radio. Sleep and Power hide while something is
    /// written.
    pub fn menu_entries(&self) -> Vec<MenuEntry> {
        if !matches!(self.screen, Screen::QuickAccess { .. }) {
            return Vec::new();
        }
        let installs = matches!(self.open_program(), Some(Program::Installer(_)));
        let program_open = installs || self.suspended_program().is_some();
        [
            (MenuEntry::Volume, true),
            (MenuEntry::Screen, self.displays.mode().is_some()),
            (MenuEntry::Brightness, self.brightness().is_some()),
            (
                MenuEntry::AirplaneMode,
                self.battery().is_some() && self.has_radio() && self.is_set_up(),
            ),
            (MenuEntry::Keyboard, self.program_keyboard_offered()),
            (MenuEntry::ChangeDisc, self.discs().is_some()),
            (MenuEntry::CloseGame, program_open),
            (MenuEntry::Sleep, self.sleep_offered()),
            (MenuEntry::Power, !self.writing()),
        ]
        .into_iter()
        .filter_map(|(entry, shows)| shows.then_some(entry))
        .collect()
    }

    /// The focused entry of quick access, the first when none was focused.
    /// When the one focused before does not show any more, the next one, or
    /// else the one before it.
    pub fn menu_entry(&self) -> Option<MenuEntry> {
        let entries = self.menu_entries();
        entries
            .iter()
            .find(|&&entry| Some(entry) >= self.menu_entry)
            .or(entries.last())
            .copied()
    }

    /// Whether the console is installed and its first boot is done.
    fn is_set_up(&self) -> bool {
        self.first_boot.is_none() && self.installer.is_none()
    }

    /// The discs that quick access lets the player change; none unless it is
    /// open over a game that has several.
    pub fn discs(&self) -> Option<&Discs> {
        let over_game = matches!(
            self.screen,
            Screen::QuickAccess {
                over: MenuOver::Game,
                ..
            }
        );
        self.suspended_game().filter(|_| over_game)?;
        let discs = self.discs.as_ref()?;
        (discs.numbers.len() > 1).then_some(discs)
    }

    /// The focused disc of their list; none while it is closed.
    pub fn disc_menu(&self) -> Option<usize> {
        self.disc_menu
    }

    /// The console does not sleep before it is set up, nor during a write.
    fn sleep_offered(&self) -> bool {
        self.can_sleep() && !self.writing()
    }

    fn can_sleep(&self) -> bool {
        self.sleep_available && self.is_set_up()
    }

    /// The rows of the power menu. Under a pending request they stay as they
    /// are, greyed, even once a write starts.
    pub fn power_rows(&self) -> Vec<PowerRequest> {
        [
            (PowerRequest::Sleep, self.can_sleep()),
            (PowerRequest::Restart, true),
            (PowerRequest::PowerOff, true),
        ]
        .into_iter()
        .filter_map(|(row, shows)| shows.then_some(row))
        .collect()
    }

    fn on_battery(&self) -> bool {
        self.battery()
            .is_some_and(|battery| battery.charge == Charge::Discharging)
    }

    fn idle_delays(&self) -> Delays {
        let sleep_minutes =
            if !self.sleep_offered() || self.transfers.holds_sleep_timer(self.on_battery()) {
                None
            } else if self.displays.picture_on_panel() {
                self.preferences.sleep_after.minutes()
            } else {
                self.preferences.sleep_after_on_tv.minutes()
            };
        Delays {
            screen_off: self.preferences.screen_off,
            sleep_minutes,
        }
    }

    /// When the console goes to sleep under the power menu, left alone.
    fn power_menu_sleep_ms(&self) -> Option<u64> {
        self.power_menu?.sleep_at_ms.filter(|_| {
            self.sleep_offered()
                && !self.request_pending()
                && self.power_menu_in_front()
                && self.power_pressed_ms.is_none()
        })
    }

    /// Whether the player can answer the power menu.
    fn power_menu_in_front(&self) -> bool {
        self.power_menu.is_some()
            && !self.critical_dialog_in_front()
            && !self.lost_dialog_in_front()
            && !self.no_controller.is_open()
    }

    /// The player answers the power menu, or sees it again: its sleep counts
    /// from now, unless a choice made there waits for logind.
    fn renew_power_menu(&mut self) {
        if !self.request_pending()
            && let Some(menu) = &mut self.power_menu
        {
            menu.sleep_at_ms = Some(self.now_ms + POWER_MENU_SLEEP_MS);
        }
    }

    /// The focused row of the power menu; none while it is closed.
    pub fn power_menu(&self) -> Option<PowerRequest> {
        self.power_menu.map(|menu| menu.focus)
    }

    /// Whether the power menu, the dialog about lost controllers or the critical
    /// battery dialog is open, over the screen and its own layers.
    pub fn system_layer_open(&self) -> bool {
        self.power_menu.is_some()
            || self.lost_controllers.is_open()
            || self.critical_dialog.is_some()
    }

    /// The players whose controllers went during the game in front, which the
    /// dialog tells about; none while it is closed.
    pub fn lost_players(&self) -> impl Iterator<Item = u32> {
        self.lost_controllers.players()
    }

    /// Whether no power menu is over the dialog about lost controllers.
    pub fn lost_dialog_over_power_menu(&self) -> bool {
        self.lost_controllers.is_open()
            && (self.lost_controllers.is_over_power_menu() || self.power_menu.is_none())
    }

    /// Whether that dialog is the topmost layer.
    fn lost_dialog_in_front(&self) -> bool {
        self.lost_dialog_over_power_menu() && self.critical_dialog.is_none()
    }

    /// The dialog of a critical battery; none while it is closed.
    pub fn critical_dialog(&self) -> Option<CriticalDialog> {
        self.critical_dialog
    }

    /// Whether the critical battery dialog is the topmost layer.
    pub fn critical_dialog_in_front(&self) -> bool {
        self.critical_dialog
            .is_some_and(|dialog| dialog.over_power_menu || self.power_menu.is_none())
    }

    /// Whether a dialog pauses the game in front, or is about to.
    pub fn game_held(&self) -> bool {
        self.dialog_holds_game() && self.game_in_front()
    }

    /// Whether the dialog of a critical battery or of lost controllers keeps a
    /// game paused, the latter from the loss on: it may have to wait to open.
    fn dialog_holds_game(&self) -> bool {
        self.critical_dialog.is_some()
            || self.lost_controllers.is_open()
            || self.lost_controllers.any() && self.misses_controllers()
    }

    /// Whether the controllers that went had the time to come back by
    /// themselves.
    fn misses_controllers(&self) -> bool {
        self.sleep != Sleep::Asleep && !self.no_controller.in_grace()
    }

    /// Whether a game is in front, under quick access or not.
    fn game_in_front(&self) -> bool {
        self.screen.shows_the_game() && self.shown_instance().is_some()
    }

    /// The seconds before the console sleeps or powers off; none without a
    /// count.
    pub fn critical_seconds(&self) -> Option<u64> {
        self.critical_dialog?.seconds(self.now_ms)
    }

    /// What a critical battery leads to: a sleep, or a power off where the
    /// console cannot sleep; nothing during a write.
    fn critical_request(&self) -> Option<PowerRequest> {
        if self.writing() {
            None
        } else if self.sleep_offered() {
            Some(PowerRequest::Sleep)
        } else {
            Some(PowerRequest::PowerOff)
        }
    }

    /// Whether one of these layers is over the game without quick access, whose
    /// window then shows them.
    pub fn layers_over_game(&self) -> bool {
        self.screen == Screen::Playing && self.system_layer_open()
    }

    /// Whether the menu or the dialog that asked something of the system waits
    /// for the answer.
    pub fn request_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// The volume of the output in use; none without an output.
    pub fn volume(&self) -> Option<Volume> {
        self.volume
    }

    /// The brightness of the console's panel, in percent; none while no
    /// panel with a backlight is on.
    pub fn brightness(&self) -> Option<u8> {
        self.brightness.filter(|_| self.displays.panel_enabled())
    }

    /// The console's battery; none on a console without one.
    pub fn battery(&self) -> Option<Battery> {
        self.battery.current()
    }

    /// The level the indicator shows; none while it is hidden.
    pub fn level_indicator(&self) -> Option<Level> {
        self.indicator.map(|indicator| indicator.level)
    }

    /// Whether there is anything to adjust.
    fn has_level(&self, level: Level) -> bool {
        match level {
            Level::Volume => self.volume.is_some(),
            Level::Brightness => self.brightness().is_some(),
        }
    }

    /// Whether a Screen row, of quick access or of Settings, has the focus.
    fn screen_row_focused(&self) -> bool {
        !self.system_layer_open()
            && match self.screen {
                Screen::QuickAccess { dialog: None, .. } => {
                    self.menu_entry() == Some(MenuEntry::Screen)
                }
                Screen::Settings { dialog: None } => {
                    self.settings_screen.place() == Place::Rows
                        && self.settings_row() == Some(SettingsRow::Screen)
                }
                _ => false,
            }
    }

    /// The mode the Screen rows show, which applies once it has rested; none
    /// while there is no choice of screens.
    pub fn screen_choice(&self) -> Option<Mode> {
        self.displays.mode()
    }

    /// The mode the screens are in; none while there is no choice of
    /// screens.
    pub fn display_mode(&self) -> Option<Mode> {
        self.displays.mode_in_effect()
    }

    /// The game that home has given way to: launching, in front, or under
    /// quick access.
    pub fn launched_game(&self) -> Option<usize> {
        match self.screen {
            Screen::Playing
            | Screen::QuickAccess {
                over: MenuOver::Game,
                ..
            } => self.session_game(),
            _ => self.current_launch().map(|launch| launch.game),
        }
    }

    /// The game whose tile shows the spinner: a launch that takes long, and
    /// for `SPINNER_MINIMUM_MS` once its spinner has shown.
    pub fn spinner_game(&self) -> Option<usize> {
        self.launch_with_spinner().or_else(|| {
            self.spinner_shown
                .filter(|shown| self.now_ms < shown.since_ms + SPINNER_MINIMUM_MS)
                .map(|shown| shown.game)
        })
    }

    /// The game whose launch shows its spinner.
    fn launch_with_spinner(&self) -> Option<usize> {
        self.current_launch()
            .filter(|launch| launch.spinner == Spinner::Shown)
            .map(|launch| launch.game)
    }

    /// The launch in progress, on screen or under quick access.
    fn current_launch(&self) -> Option<Launch> {
        match self.screen {
            Screen::Launching(launch)
            | Screen::QuickAccess {
                over: MenuOver::Launching(launch),
                ..
            } => Some(launch),
            Screen::Starting
            | Screen::Home { .. }
            | Screen::Settings { .. }
            | Screen::Profiles { .. }
            | Screen::FirstBoot
            | Screen::Installer { .. }
            | Screen::Add { .. }
            | Screen::Import { .. }
            | Screen::Playing
            | Screen::QuickAccess { .. }
            | Screen::ShuttingDown => None,
        }
    }

    /// Whether B cancels the launch: its own spinner shows, with nothing
    /// over it.
    pub fn launch_cancellable(&self) -> bool {
        matches!(
            self.screen,
            Screen::Launching(Launch {
                spinner: Spinner::Shown,
                ..
            })
        ) && !self.system_layer_open()
    }

    fn current_launch_mut(&mut self) -> Option<&mut Launch> {
        match &mut self.screen {
            Screen::Launching(launch)
            | Screen::QuickAccess {
                over: MenuOver::Launching(launch),
                ..
            } => Some(launch),
            Screen::Starting
            | Screen::Home { .. }
            | Screen::Settings { .. }
            | Screen::Profiles { .. }
            | Screen::FirstBoot
            | Screen::Installer { .. }
            | Screen::Add { .. }
            | Screen::Import { .. }
            | Screen::Playing
            | Screen::QuickAccess { .. }
            | Screen::ShuttingDown => None,
        }
    }

    /// The game that has a unit, which keeps it from being removed and the buttons
    /// of controllers from being tested, and whether it is closing.
    pub fn blocked_by(&self) -> Option<(usize, bool)> {
        let session = self.session.as_ref()?;
        Some((session.program.game()?, session.stopping.is_some()))
    }

    /// The game whose unit is alive, whatever it is doing.
    pub fn session_game(&self) -> Option<usize> {
        self.session.as_ref()?.program.game()
    }

    /// The transfer of the installer that is open, or closing.
    pub fn session_installer(&self) -> Option<TransferId> {
        match self.session.as_ref()?.program {
            Program::Installer(id) => Some(id),
            Program::Game(_) => None,
        }
    }

    /// What the open game sees for each button of a controller, by the marks
    /// on it: the game is told nothing, its controllers are.
    pub fn game_buttons(&self) -> Option<GameButtons> {
        let game = self.session_game()?;
        let console = self.library.buttons(game);
        Some(ButtonMarks::ALL.map(|marks| {
            let places = self.button_places(game, marks);
            let seen = console
                .zip(places)
                .map(|(console, places)| console.seen(&places));
            (marks, seen.unwrap_or_default())
        }))
    }

    /// The game that runs or is paused, has a toplevel to show and is not
    /// being closed: the one A resumes.
    pub fn suspended_game(&self) -> Option<usize> {
        self.suspended_program()?.game()
    }

    /// The same, for an installer too.
    fn suspended_program(&self) -> Option<Program> {
        self.shown_instance()?;
        self.open_program()
    }

    /// The game whose unit is alive and that the shell is not closing.
    fn open_game(&self) -> Option<usize> {
        self.open_program()?.game()
    }

    /// The same, for an installer too.
    fn open_program(&self) -> Option<Program> {
        self.session
            .as_ref()
            .filter(|session| session.stopping.is_none())
            .map(|session| session.program)
    }

    /// Why the open game's last save failed, or none while its saves reach
    /// the storage.
    pub fn save_error(&self) -> Option<SaveError> {
        self.saves.error
    }

    /// The time played since the open game started, as last read.
    pub fn session_length(&self) -> Duration {
        self.session
            .as_ref()
            .map_or(Duration::ZERO, |session| session.length)
    }

    /// How long the open game has been played in all, as last read.
    pub fn play_time(&self) -> Duration {
        let session = self.session.as_ref();
        session
            .and_then(|session| Some((session.program.game()?, session.unrecorded)))
            .map_or(Duration::ZERO, |(game, unrecorded)| {
                self.library.play(game).play_time + unrecorded
            })
    }

    pub fn notices(&self) -> &[Notice] {
        self.notices.as_slice()
    }

    pub fn controllers(&self) -> &Controllers {
        &self.controllers
    }

    /// What the no-controller layer tells the player, while it is open.
    pub fn no_controller(&self) -> Option<Prompt> {
        self.no_controller
            .is_open()
            .then(|| self.no_controller.prompt())
    }

    /// Whether nothing drives the interface: it waits for the first press of
    /// a controller, and a key comes from a keyboard that does not count.
    pub fn awaits_controller(&self) -> bool {
        self.no_controller.is_listening()
    }

    /// When the main loop must send the next `Tick`, if ever.
    pub fn next_deadline_ms(&self) -> Option<u64> {
        let spinner = self
            .current_launch()
            .and_then(|launch| match launch.spinner {
                Spinner::Waiting { at } => Some(at),
                Spinner::Shown => None,
            });
        let session = self
            .session
            .as_ref()
            .filter(|_| self.sleep != Sleep::Asleep);
        let (stop, wait) = session.map_or((None, None), |session| {
            let wait = match session.stopping {
                Some(AfterStop::Start { by, .. }) => Some(by),
                Some(AfterStop::Home) | None => None,
            };
            (session.stop_at, wait)
        });
        [
            stop,
            wait,
            self.pending.and_then(|pending| pending.until_ms),
            self.critical_dialog
                .and_then(|dialog| dialog.next_second_ms(self.now_ms)),
            self.scene_due_ms,
            self.guide_pressed_ms.map(|at| at + HOME_HOLD_MS),
            self.power_pressed_ms.map(|at| at + POWER_HOLD_MS),
            self.power_menu_sleep_ms(),
            self.held.map(|held| held.repeat.next_ms()),
            self.held_level_key.map(|held| held.repeat.next_ms()),
            self.indicator.map(|indicator| indicator.until_ms),
            self.spinner_shown
                .filter(|_| self.launch_with_spinner().is_none())
                .map(|shown| shown.since_ms + SPINNER_MINIMUM_MS),
            spinner,
            self.profiles.next_deadline_ms(),
            self.drives.next_deadline_ms(),
            self.displays.next_deadline_ms(),
            self.sound_output
                .next_deadline_ms()
                .filter(|_| self.sleep != Sleep::Asleep),
            self.notices.next_expiry_ms(),
            self.asked_text
                .as_ref()
                .and_then(|asked| asked.entry.next_deadline_ms()),
            self.program_keyboard()
                .and_then(TextEntry::next_deadline_ms),
            self.networks
                .next_deadline_ms(self.now_ms)
                .filter(|_| self.sleep != Sleep::Asleep),
            self.update_deadline_ms(),
            self.pairing_deadline_ms(),
            self.saves
                .due_ms()
                .filter(|_| self.screen.shows_the_game() && self.sleep != Sleep::Asleep),
            self.no_controller
                .next_deadline_ms()
                .filter(|_| self.sleep != Sleep::Asleep),
            self.idle
                .next_deadline_ms(self.idle_delays())
                .filter(|_| self.sleep != Sleep::Asleep),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    pub fn handle(&mut self, now_ms: u64, input: Input) -> Vec<Effect> {
        self.now_ms = now_ms;
        self.sound = None;
        self.element_pressed = false;
        self.pressed_by = None;
        let accepted = (input.is_report()
            || matches!(
                input,
                Input::Woke
                    | Input::ShutdownCancelled
                    | Input::ScreenReady
                    | Input::Recovered(_)
                    | Input::Display(_)
                    | Input::SleepAvailable(_)
                    | Input::Battery(_)
                    | Input::Drives(_)
                    | Input::GamesDrives(_)
                    | Input::Import(_)
                    | Input::Storage(_)
                    | Input::Transfer(..)
                    | Input::TransferAdded(_)
                    | Input::Recipe(_)
                    | Input::TransferOriginBack(_)
                    | Input::Bluetooth(_)
                    | Input::Network(_)
                    | Input::NetworkTime(_)
                    | Input::Update(_)
                    | Input::Disks(_)
                    | Input::Installation(_)
            ))
        .then(|| self.accepts());
        let menu_was_open = self.menu_open();
        let choices_were_covered = !self.choices_in_front();
        let layers = self.layers();
        let (screen, view) = (std::mem::discriminant(&self.screen), self.home.view);
        let sleep_offered = self.sleep_offered();
        let copied = self.import.copying().is_some();
        let transfer_held_sleep = self.transfers.holds_sleep_timer(self.on_battery());
        let on_panel = self.displays.picture_on_panel();
        let power_menu_was_in_front = self.power_menu_in_front();
        let storage_was_shown = self.storage_shown();
        let mut effects = self.dispatch(input);
        let copies = self.import.copying().is_some();
        if copies != copied {
            effects.extend(self.set_drive_taken(copies));
        }
        effects.extend(self.follow_open_programs());
        self.settle_critical_dialog();
        self.settle_power_menu();
        effects.extend(self.follow_controllers());
        self.settle_lost_dialog();
        effects.extend(self.pause_under_layers());
        effects.extend(self.resume_if_due());
        if (self.sleep_offered() && !sleep_offered) || self.displays.picture_on_panel() != on_panel
        {
            self.idle.restart_sleep(now_ms);
            self.renew_power_menu();
        }
        if transfer_held_sleep && !self.transfers.holds_sleep_timer(self.on_battery()) {
            self.idle.restart_sleep(now_ms);
        }
        if self.power_menu_in_front() && !power_menu_was_in_front {
            self.renew_power_menu();
        }
        // Sleep closes a menu too, but waking shows the focus as it was.
        if choices_were_covered && self.choices_in_front() && self.sleep != Sleep::Asleep {
            self.return_to_choices();
        }
        // What covers an editor ends it, and a time zone is chosen under a
        // menu only.
        if !self.choices_in_front() || self.no_controller.is_open() || self.network_sets_clock() {
            self.editor = None;
        }
        if !self.settings_open() && self.first_boot.is_none() {
            self.zone_lists = None;
        }
        if !menu_was_open && self.menu_open() {
            effects.push(Effect::ReadConsole);
            if self.screen.shows_the_game() {
                effects.push(Effect::ReadSession);
            }
        }
        let asker = self.asker();
        if self
            .asked_text
            .as_ref()
            .is_some_and(|asked| asker.is_none() || asked.over != asker)
        {
            effects.extend(self.answer_text(None));
        }
        effects.extend(self.follow_networks());
        effects.extend(self.follow_update_online());
        effects.extend(self.follow_storage(storage_was_shown));
        effects.extend(self.follow_test());
        effects.extend(self.follow_network_time());
        effects.extend(self.follow_devices());
        effects.extend(self.follow_player_order());
        effects.extend(self.follow_radios());
        effects.extend(self.follow_work());
        effects.extend(self.let_go());
        effects.extend(self.show_next_history());
        self.profiles.follow_spinner(now_ms);
        if !matches!(
            self.screen,
            Screen::Home { .. }
                | Screen::QuickAccess {
                    over: MenuOver::Home { .. },
                    ..
                }
        ) {
            self.who_plays = None;
        }
        if self.discs().is_none() {
            self.disc_menu = None;
        }
        // The game could not be closed: A resumes it, and Resume never asks.
        let suspended = self.suspended_game();
        self.who_plays.take_if(|who| suspended == Some(who.game));
        if let Some(game) = self.options().map(|options| options.game) {
            let conditions = self.game_conditions(game);
            if let Some(options) = self.options_mut() {
                options.settle(conditions);
            }
        }
        self.settle_transfer_options();
        let other_layers = self.layers() != layers;
        if other_layers {
            self.held = None;
        }
        // What a finger was doing concerned what was in front.
        if other_layers || std::mem::discriminant(&self.screen) != screen || self.home.view != view
        {
            self.touch.interrupt();
        }
        // A mode that the Screen row shows applies at once when focus leaves
        // the row.
        if !self.screen_row_focused() {
            let applied = self.displays.apply_resting();
            effects.extend(self.display_effects(applied));
        }
        if accepted.is_some_and(|before| before != self.accepts()) {
            self.swallow_accept();
        }
        if !self.import_open() {
            self.import.close();
            if !self.add_open() {
                self.add = None;
            }
        }
        let menu_wanted = matches!(self.screen, Screen::QuickAccess { .. })
            || self.layers_over_game()
            || self.menu_until.is_some();
        if menu_wanted != self.menu_mapped {
            self.menu_mapped = menu_wanted;
            // The menu maps before anything else, so it answers at once.
            if menu_wanted {
                effects.insert(0, Effect::MapMenu);
            } else {
                effects.push(Effect::UnmapMenu);
            }
        }
        // A key held when the shell's window loses keyboard focus is never
        // released to it.
        if !self.screen.takes_input() && !self.system_layer_open() {
            self.held = None;
        }
        // Nor are a button and a finger, once another layer takes them.
        if !self.is_typing() || self.sleep == Sleep::Asleep {
            effects.extend(self.type_text(text_entry::Input::ReleaseAll));
        }
        effects.extend(self.follow_program_keyboard());
        // Those that arrive while asleep or before the first screen wait for it.
        let overlays_show = self.sleep != Sleep::Asleep && !self.screen.is_boot_scene();
        // The rows of quick access show the levels in its place.
        let indicator_shows = overlays_show && !matches!(self.screen, Screen::QuickAccess { .. });
        self.indicator = self
            .indicator
            .filter(|indicator| indicator_shows && self.has_level(indicator.level));
        let hidden = !overlays_show || self.indicator.is_some();
        self.notices.set_hidden(hidden, self.now_ms);
        let appeared = self.notices.show_waiting(self.now_ms);
        if let Some(class) = appeared
            && !self.playing()
        {
            self.sound = Some(class.sound());
        }
        let notices_wanted = !self.notices.as_slice().is_empty() || self.indicator.is_some();
        if notices_wanted != self.notices_mapped {
            self.notices_mapped = notices_wanted;
            effects.push(if notices_wanted {
                Effect::MapNotices
            } else {
                Effect::UnmapNotices
            });
        }
        self.home
            .clamp(self.recent().elements(), self.in_tab().len());
        if !self.system_layer_open() || !matches!(self.screen, Screen::QuickAccess { .. }) {
            self.menu_entry = self.menu_entry();
        }
        // Under a layer or asleep, the return gives focus back to a row that
        // shows again.
        let settings_in_front = self.screen == Screen::SETTINGS && !self.system_layer_open();
        if settings_in_front && self.sleep != Sleep::Asleep {
            self.settings_screen.settle_row(self.conditions());
        }
        if self.can_idle() {
            self.idle.run(self.now_ms);
        } else if self.sleep != Sleep::Asleep {
            self.idle.stop();
        }
        let lights = self.idle.light_displays(self.displays.enabled());
        effects.extend(lights.into_iter().map(Effect::LightDisplay));
        if !self.preferences.interface_sounds {
            self.sound = None;
        }
        effects
    }

    /// Pairs any gamepad found while nothing drives the interface, under a
    /// layer that takes every input; where a finger is enough, only once a
    /// controller is missed. The layer does not light a screen that
    /// idle has dimmed: a controller that turns itself off is not a player. It
    /// waits for the critical battery dialog to close, which is more urgent,
    /// and for a film to end.
    fn follow_controllers(&mut self) -> Vec<Effect> {
        if self.no_controller.is_driven() {
            self.touch.misses_controller = false;
        }
        if !self.app_in_front() {
            self.no_controller.film_left();
        }
        let missed = if self.touch_is_enough() {
            self.touch.misses_controller && !self.no_controller.is_driven()
        } else {
            self.no_controller.is_alone()
        };
        let watched = !self.no_controller.is_open() && self.film_plays();
        let listening = missed
            && !watched
            && !self.recovering
            && self.sleep != Sleep::Asleep
            && !self.screen.is_boot_scene();
        let mut effects = bluetooth_effects(self.no_controller.listen(listening));
        let open = listening
            && (self.no_controller.is_open()
                || !self.idle.is_idle() && self.critical_dialog.is_none());
        let changed = self.no_controller.set_open(open);
        if changed {
            effects.push(if open {
                Effect::MapNoController
            } else {
                Effect::UnmapNoController
            });
        }
        effects
    }

    /// Announces the controllers that came and went, but for those that come
    /// back by themselves. One that goes during a game has a dialog instead,
    /// unless another takes its place. A film goes on without a controller. A
    /// player turned on one that comes, which lights the screen.
    fn controllers_changed(&mut self) {
        let changes = self
            .no_controller
            .controllers_changed(self.controllers.as_slice(), self.now_ms);
        let in_game = self.game_in_front() && !self.film_plays();
        if in_game {
            for &number in &changes.disconnected {
                self.lost_controllers.went(number);
                self.notices.remove(Subject::Controller(number));
            }
        }
        for &number in &changes.connected {
            if self.lost_controllers.came(number) {
                self.uncover_game();
                self.swallow_accept();
            }
        }
        if !self.misses_controllers() {
            return;
        }
        if !changes.disconnected.is_empty()
            && self.no_controller.is_alone()
            && !self.idle.is_idle()
            && matches!(self.screen, Screen::Home { .. })
            && self.touch_is_enough()
        {
            self.touch.misses_controller = true;
        }
        if !in_game {
            for number in changes.disconnected {
                self.controller_notice(NoticeKind::ControllerDisconnected, number);
            }
        }
        if !changes.connected.is_empty() {
            self.idle.activity(self.now_ms);
        }
        for number in changes.connected {
            self.controller_notice(NoticeKind::ControllerConnected, number);
        }
    }

    fn controller_notice(&mut self, kind: NoticeKind, number: u32) {
        self.notices
            .push(kind, Subject::Controller(number), self.now_ms);
    }

    /// Whether the controller `id` does not drive the interface, which another
    /// one or a keyboard does: a gamepad paired here that nobody pressed in
    /// time, until it is gone.
    pub fn ignores_controller(&self, id: u32) -> bool {
        !self.awaits_controller() && self.no_controller.is_stranger(id)
    }

    /// The controller used last.
    fn active_controller(&self) -> Option<&Controller> {
        let active = self.controllers.active()?;
        let mut connected = self.controllers.as_slice().iter();
        connected.find(|controller| controller.id == active)
    }

    /// A press while nothing drives the interface: the controller drives it
    /// from now on, and the press does nothing else.
    fn first_press(&mut self) -> Vec<Effect> {
        let Some(pressed) = self.active_controller() else {
            return Vec::new();
        };
        let number = pressed.number;
        let pressed = pressed.clone();
        let Some(commands) = self.no_controller.adopt(&pressed) else {
            return Vec::new();
        };
        self.idle.activity(self.now_ms);
        self.controller_notice(NoticeKind::ControllerConnected, number);
        bluetooth_effects(commands)
    }

    /// Which layers are open: the options panel, a page over it, the list of
    /// what a button does over that, "Who's playing?", a dialog over home,
    /// quick access, a dialog over it, the options of a transfer, the power
    /// menu, the no-controller layer, the dialog about lost controllers, and
    /// that of a critical battery.
    fn layers(&self) -> [bool; 13] {
        let options = self.options();
        let (over_home, menu, over_menu) = match self.screen {
            Screen::Home { dialog, .. }
            | Screen::Settings { dialog }
            | Screen::Installer { dialog }
            | Screen::Add { dialog }
            | Screen::Import { dialog }
            | Screen::Profiles { dialog } => (dialog.is_some(), false, false),
            Screen::QuickAccess { over, dialog } => {
                let under = matches!(
                    over,
                    MenuOver::Home {
                        dialog: Some(_),
                        ..
                    } | MenuOver::Settings { dialog: Some(_) }
                        | MenuOver::Installer { dialog: Some(_) }
                        | MenuOver::Add { dialog: Some(_) }
                        | MenuOver::Import { dialog: Some(_) }
                        | MenuOver::Profiles { dialog: Some(_) }
                );
                (under, true, dialog.is_some())
            }
            _ => (false, false, false),
        };
        [
            options.is_some(),
            options.is_some_and(|options| options.page.is_some()),
            self.button_choice().is_some(),
            self.who_plays.is_some(),
            over_home,
            menu,
            over_menu,
            self.transfer_options().is_some(),
            self.disc_menu.is_some(),
            self.power_menu.is_some(),
            self.no_controller.is_open(),
            self.lost_controllers.is_open(),
            self.critical_dialog.is_some(),
        ]
    }

    /// The language chosen, or else the system's.
    pub fn language(&self) -> Language {
        self.chosen_language.unwrap_or(self.language)
    }

    /// The buttons of the controller last used, as the hints show them.
    pub fn controller_hints(&self) -> ControllerHints {
        ControllerHints {
            marks: self.marks,
            confirms_right: self.confirms_right,
        }
    }

    /// What a native program is told as it starts, for the current profile.
    pub fn program_settings(&self) -> ProgramSettings {
        ProgramSettings {
            language: self.language().code(),
            interface_size: self.preferences().ui_scale.as_str(),
            reduced_motion: self.preferences().reduced_motion,
            controller: self.controller_hints(),
            player: self.profiles.current_name().unwrap_or_default(),
        }
    }

    /// Whether the idle timers run: not while a game is in front or starting
    /// or the player waits for a change of profile, nor on the boot scene.
    /// Asleep, a change that waits leaves the displays off.
    fn can_idle(&self) -> bool {
        if self.sleep != Sleep::Asleep && self.profiles.waiting().is_some() {
            return false;
        }
        match self.screen {
            Screen::Home { .. }
            | Screen::Settings { .. }
            | Screen::FirstBoot
            | Screen::Installer { .. }
            | Screen::Add { .. }
            | Screen::Import { .. }
            | Screen::Profiles { .. } => true,
            // Nobody plays a game that waits for a controller.
            Screen::Playing
            | Screen::QuickAccess {
                over: MenuOver::Game,
                ..
            } => {
                self.no_controller.is_listening()
                    || self.app_in_front() && self.input_idle && !self.film_plays()
            }
            Screen::QuickAccess { over, .. } => !matches!(over, MenuOver::Launching(_)),
            Screen::Starting | Screen::Launching(_) | Screen::ShuttingDown => false,
        }
    }

    /// Whether somebody may watch the app in front. One that Hearth paused
    /// still says that it plays.
    fn film_plays(&self) -> bool {
        self.app_in_front() && self.app_plays && !self.resume_due
    }

    /// Whether an app is in front, under quick access or not.
    fn app_in_front(&self) -> bool {
        self.screen.shows_the_game()
            && self
                .session_game()
                .and_then(|game| self.library.get(game))
                .is_some_and(Game::is_app)
    }

    /// Whether quick access or a layer of the system is open.
    fn menu_open(&self) -> bool {
        matches!(self.screen, Screen::QuickAccess { .. }) || self.system_layer_open()
    }

    /// Whether the game in front has the controllers: nothing is over it.
    fn playing(&self) -> bool {
        self.screen == Screen::Playing && !self.system_layer_open()
    }

    fn dispatch(&mut self, input: Input) -> Vec<Effect> {
        if input.is_report() && self.reports_wait() {
            // A game found meanwhile is adopted as the compositor has it.
            if let Input::GameMapped(instance) = &input {
                self.mapped.insert(instance.clone());
            }
            self.waiting_reports.push(input);
            return Vec::new();
        }
        match input {
            Input::Pressed(action) => self.pressed(action),
            Input::PressedOn { controller, action } => {
                self.pressed_by = Some(controller);
                self.pressed(action)
            }
            Input::Released(action) => self.released(action),
            Input::Typing(input) => self.typed(input),
            Input::Touch(touch) => self.touched(touch),
            Input::TouchScreen(present) => {
                self.touch_screen_changed(present);
                Vec::new()
            }
            Input::PowerKey { pressed } => self.power_key(pressed),
            Input::LevelKey { key, pressed } => self.level_key(key, pressed),
            Input::Tick => self.tick(),
            Input::FirstBoot(step) => {
                self.first_boot = Some(FirstBoot::new(
                    step,
                    self.language(),
                    self.preferences.ui_scale,
                ));
                Vec::new()
            }
            Input::Installer(found) => {
                self.installer = Some(Installer::new(self.language(), &found));
                Vec::new()
            }
            Input::LibraryOpened {
                library,
                profiles,
                current,
            } => {
                self.library = library;
                self.profiles.load(profiles, current);
                vec![Effect::LoadScreens]
            }
            Input::Beyond(systems) => {
                self.library.set_beyond(systems);
                Vec::new()
            }
            Input::ScreenReady => self.screen_ready(),
            Input::SceneShown => {
                self.scene_due_ms = None;
                Vec::new()
            }
            Input::LibraryColumns(columns) => {
                self.home.columns = columns.max(1);
                Vec::new()
            }
            Input::AvatarColumns(columns) => {
                self.profiles.set_picture_columns(columns);
                Vec::new()
            }
            Input::DefaultName(wording) => {
                self.profiles.set_default_name(wording);
                Vec::new()
            }
            Input::Profile(report) => self.profile_reported(report),
            Input::Foreground(foreground) => self.foreground_changed(foreground),
            Input::GameMapped(instance) => self.game_mapped(instance),
            Input::GameGone(instance) => self.game_gone(instance),
            Input::Recovered(recovered) => {
                self.recovering = recovered.is_some();
                self.recovered = recovered;
                self.recovered()
            }
            Input::EndedUnwatched { game, exit } => {
                // Whether its last save was written is not known.
                let kind = match NoticeKind::of(exit) {
                    Some(NoticeKind::Crashed) => Some(NoticeKind::CrashedUnwatched),
                    kind => kind,
                };
                if let Some(kind) = kind {
                    self.notify(kind, Subject::Game(game));
                }
                Vec::new()
            }
            Input::Played { game, play } => {
                self.profiles.played(game, play);
                let in_row = self.recent().slot(self.home.recent_focus);
                let in_tab = self.focused_in_library();
                let Some(game) = self.library.set_play(game, play) else {
                    return Vec::new();
                };
                self.follow_in_tab(in_tab);
                self.follow_in_row(in_row);
                if let Some(session) = self
                    .session
                    .as_mut()
                    .filter(|open| open.program == Program::Game(game))
                {
                    session.unrecorded = Duration::ZERO;
                }
                vec![Effect::TitleChanged { game }]
            }
            Input::GameStarted { instance } => self.started(instance),
            Input::SessionLength { length, unrecorded } => {
                if let Some(session) = &mut self.session {
                    session.length = length;
                    session.unrecorded = unrecorded;
                }
                Vec::new()
            }
            Input::SaveError(error) => {
                self.saves.error = error;
                self.tell_save_error();
                Vec::new()
            }
            Input::Slow { game, slow } => {
                self.library.set_slow(&game, slow);
                Vec::new()
            }
            Input::Discs(discs) => {
                self.discs_changed(discs);
                Vec::new()
            }
            Input::DiscNotTaken => {
                self.tell_disc_not_changed();
                Vec::new()
            }
            Input::GameStartFailed(exit) => self.start_failed(exit),
            Input::GameEffectFailed => self.control_failed(),
            Input::GameFrozen => vec![Effect::StopVibration],
            Input::GameStopFailed => self.stop_failed(),
            Input::GameExited(exit) => self.ended(Some(exit)),
            Input::InstallerEnded => self.installer_ended(),
            Input::GoingToSleep => self.going_to_sleep(),
            Input::Woke => self.woke(),
            Input::SleepAvailable(available) => {
                self.sleep_available = available;
                if let Some(menu) = &mut self.power_menu
                    && !available
                {
                    menu.focus = menu.focus.max(PowerRequest::Restart);
                }
                Vec::new()
            }
            Input::RequestRefused(request) => {
                self.answered(Asked::Power(request));
                self.request_failed(Asked::Power(request));
                Vec::new()
            }
            Input::RequestDropped(request) => {
                self.answered(Asked::Power(request));
                Vec::new()
            }
            Input::ResetRefused => {
                self.answered(Asked::Reset);
                self.request_failed(Asked::Reset);
                Vec::new()
            }
            Input::ShuttingDown => self.shutting_down(),
            Input::ShutdownCancelled => self.shutdown_cancelled(),
            Input::Language(language) => {
                self.language = language;
                Vec::new()
            }
            Input::InputIdle(idle) => {
                self.input_idle = idle;
                if !idle && self.app_in_front() && self.sleep != Sleep::Asleep {
                    self.idle.activity(self.now_ms);
                }
                Vec::new()
            }
            Input::ProgramField(enabled) => {
                self.program_field(enabled);
                Vec::new()
            }
            Input::AsksForKeyboard(on_request) => {
                self.program_asks_for_keyboard(on_request);
                Vec::new()
            }
            Input::AppPlays(plays) => {
                let played = self.film_plays();
                self.app_plays = plays;
                if played && !plays {
                    self.no_controller.film_ended(self.now_ms);
                }
                Vec::new()
            }
            Input::Marks(marks) => {
                let changed = std::mem::replace(&mut self.marks, marks) != marks;
                changed
                    .then_some(Effect::TellController)
                    .into_iter()
                    .collect()
            }
            Input::ConfirmsRight(right) => {
                let changed = std::mem::replace(&mut self.confirms_right, right) != right;
                changed
                    .then_some(Effect::TellController)
                    .into_iter()
                    .collect()
            }
            Input::TimeZone(id) => {
                self.time_zone = id;
                Vec::new()
            }
            Input::NetworkTime(set) => {
                self.network_time = set;
                Vec::new()
            }
            Input::ClockAnswered { command, taken } => {
                self.clock_answered(command, taken);
                Vec::new()
            }
            Input::LanguageAnswered { language, taken } => {
                self.language_answered(language, taken);
                Vec::new()
            }
            Input::TimeZones(zones) => {
                if self.focused_clock_row() == Some(ClockRow::TimeZone) {
                    let open = if self.first_boot.is_some() {
                        ZoneLists::of_new_console
                    } else {
                        ZoneLists::new
                    };
                    self.zone_lists = Some(open(zones, self.time_zone()));
                    self.stop_repeat();
                }
                Vec::new()
            }
            Input::Clock { date, time } => {
                if let Some(edited) = self.focused_clock_row().and_then(ClockRow::edited) {
                    self.editor = Some(Editor::new(edited, date, time));
                    self.stop_repeat();
                }
                Vec::new()
            }
            Input::Volume(volume) => {
                self.volume = volume;
                Vec::new()
            }
            Input::SoundOutput(output) => {
                self.sound_output.output(output, self.now_ms);
                Vec::new()
            }
            Input::Brightness(brightness) => {
                self.brightness = brightness;
                Vec::new()
            }
            Input::Battery(battery) => {
                self.battery_changed(battery);
                Vec::new()
            }
            Input::GameLost => self.lost(),
            Input::Controller(event) => {
                let done = event == ControllerEvent::Done;
                let listed = self.last_listed();
                self.controllers.apply(event);
                if done {
                    self.listed_anew(&listed);
                    self.controllers_changed();
                }
                Vec::new()
            }
            Input::Test(event) => self.tested(event),
            Input::ControllerBatteries(batteries) => {
                self.controller_batteries = batteries;
                Vec::new()
            }
            Input::ControllersInterrupted => {
                self.no_controller.interrupted(self.now_ms);
                Vec::new()
            }
            Input::Keyboard(event) => {
                if self.no_controller.keyboard(event) && self.misses_controllers() {
                    self.idle.activity(self.now_ms);
                }
                Vec::new()
            }
            Input::Bluetooth(event) => self.bluetooth_event(event),
            Input::Network(event) => {
                self.network_event(event);
                Vec::new()
            }
            Input::Display(event) => self.display_changed(event),
            Input::Disks(disks) => {
                self.disks_changed(disks);
                Vec::new()
            }
            Input::Installation(report) => {
                self.installation_reported(report);
                Vec::new()
            }
            Input::Drives(drives) => {
                let mut effects = self.follow_update_drives(&drives);
                effects.extend(self.drives_changed(drives));
                effects
            }
            Input::Import(report) => self.import_reported(report),
            Input::GamesDrives(drives) => self.games_drives_changed(drives),
            Input::Storage(report) => self.storage_reported(report),
            Input::Recipe(report) => self.recipe_reported(report),
            Input::Transfers(kept) => self.keep_transfers(kept),
            Input::TransferAdded(transfer) => self.add_transfer(transfer),
            Input::Transfer(id, run, event) => self.transfer_reported(id, run, event),
            Input::TransferOriginBack(id) => self.transfer_origin_back(id),
            Input::ImportLines(lines) => {
                self.import.set_visible_lines(lines);
                Vec::new()
            }
            Input::AdditionLines(lines) => {
                self.set_addition_lines(lines);
                Vec::new()
            }
            Input::Update(report) => {
                self.update_reported(report);
                Vec::new()
            }
        }
    }

    /// Lists a game just imported, or updates the one it completes. The focus
    /// stays on the same game, in the recent row and in the library.
    fn add_game(&mut self, game: hearth_library::Game) -> Vec<Effect> {
        let in_row = self.recent().slot(self.home.recent_focus);
        let in_tab = self.focused_in_library();
        if let Some(game) = self.library.update(&game) {
            self.follow_in_row(in_row);
            return vec![Effect::TitleChanged { game }];
        }
        if self.library.add(game).is_none() {
            return Vec::new();
        }
        self.follow_in_tab(in_tab);
        self.follow_in_row(in_row);
        Vec::new()
    }

    /// The player confirmed that a game goes: its tile does at once, with the
    /// layers and the page over it, and its row in Settings with the dialog
    /// alone.
    fn remove_game(&mut self, game: usize) -> Vec<Effect> {
        if self.settings_open() {
            self.dismiss_dialog();
        } else {
            self.screen = Screen::HOME;
        }
        let Some(id) = self.unlist(game) else {
            return Vec::new();
        };
        self.import_removes(id);
        vec![Effect::RemoveGame(id)]
    }

    /// The game leaves the lists, and the layers about it close. The focus goes to
    /// the next game, or else to the one before.
    fn unlist(&mut self, game: usize) -> Option<GameId> {
        self.close_layers_about(game);
        let listed = self.listed_game(game);
        let in_row = self.recent().slot(self.home.recent_focus);
        let in_tab = self.focused_in_library();
        let (id, _) = self.library.remove(game)?;
        self.follow_in_tab(in_tab);
        self.follow_in_row(in_row);
        let row = self.recent();
        if in_row == Some(Slot::Game(game)) && !row.library_tile() {
            let last = row.games().len().saturating_sub(1);
            self.home.recent_focus = self.home.recent_focus.min(last);
        }
        if self.home.view == HomeView::Library && !row.library_tile() {
            self.home.view = HomeView::Recent;
        }
        if let Some(row) = listed {
            self.listed_game_removed(row);
        }
        Some(id)
    }

    /// The files of the game are out of reach: a dialog that asks to remove it, to
    /// close another one for it, or who plays it, closes.
    fn close_questions(&mut self, game: usize) {
        self.who_plays.take_if(|who| who.game == game);
        let about = |dialog: &mut Option<Dialog>| {
            dialog.take_if(|dialog| {
                [Confirm::RemoveGame { game }, Confirm::Switch { to: game }]
                    .contains(&dialog.confirm)
            });
        };
        if let Screen::Home { dialog, .. }
        | Screen::Settings { dialog }
        | Screen::QuickAccess {
            over: MenuOver::Home { dialog, .. } | MenuOver::Settings { dialog },
            ..
        } = &mut self.screen
        {
            about(dialog);
        }
    }

    /// Closes the panel, the page and the dialogs about a game that leaves the
    /// library, under quick access or not.
    fn close_layers_about(&mut self, game: usize) {
        if let Screen::Home { options, dialog }
        | Screen::QuickAccess {
            over: MenuOver::Home { options, dialog },
            ..
        } = &mut self.screen
        {
            let about = options.is_some_and(|options| options.game == game)
                || dialog.is_some_and(|dialog| dialog.confirm == Confirm::Switch { to: game });
            if about {
                (*options, *dialog) = (None, None);
            }
        }
        if self.settings_dialog() == Some(Confirm::RemoveGame { game }) {
            self.show_settings_dialog(None);
        }
    }

    /// Moves the focus of the library, which was on `game`, to its new place
    /// in the tab. A tab that emptied gives way to the first one.
    fn follow_in_tab(&mut self, game: Option<usize>) {
        let tabs = self.library_tabs();
        if !tabs.contains(&self.home.library_tab)
            && let Some(&first) = tabs.first()
        {
            self.home.show_tab(first);
        }
        let place = self.in_tab().iter().position(|&at| Some(at) == game);
        if let Some(place) = place {
            self.home.library_focus = place;
        }
    }

    /// Moves the focus of the recent row, which was on `slot`, to its new
    /// place there.
    fn follow_in_row(&mut self, slot: Option<Slot>) {
        let row = self.recent();
        let place = match slot {
            Some(Slot::Game(game)) => row.games().iter().position(|&at| at == game),
            Some(Slot::Library) => Some(row.elements() - 1),
            Some(Slot::Empty) | None => None,
        };
        if let Some(place) = place {
            self.home.recent_focus = place;
        }
    }

    /// The charger closes the critical battery dialog, and leaves a power menu
    /// that opened over it.
    fn battery_changed(&mut self, battery: Option<Battery>) {
        let playing = self.playing();
        if battery.is_none() {
            self.notices.remove(Subject::Battery);
        }
        if battery.is_none_or(|battery| battery.charge != Charge::Discharging)
            && self.critical_dialog.take().is_some()
        {
            self.pending.take_if(|pending| pending.by_critical_dialog);
            self.uncover_game();
        }
        let notice = match self.battery.update(battery) {
            Some(Change::Warn(notice)) => notice,
            Some(Change::Tell(notice)) if !playing => notice,
            Some(Change::Tell(_)) => return self.notices.remove(Subject::Battery),
            None => return,
        };
        self.notify(notice, Subject::Battery);
    }

    /// A critical battery that the player has not answered opens its dialog
    /// over whatever shows, once the console is awake and the game a previous
    /// shell left is known. The dialog starts anew when what it leads to
    /// changes.
    fn settle_critical_dialog(&mut self) {
        let request = self.critical_request();
        if let Some(dialog) = &mut self.critical_dialog {
            if dialog.request != request {
                *dialog = CriticalDialog::new(request, dialog.over_power_menu, self.now_ms);
                self.idle.activity(self.now_ms);
                // Also while a request holds the dialog, whose answer lets A
                // act again.
                self.swallow_accept();
            }
        } else if self.battery.is_unanswered()
            && !self.recovering
            && self.sleep != Sleep::Asleep
            && !self.screen.is_boot_scene()
        {
            self.notices.remove(Subject::Battery);
            self.idle.activity(self.now_ms);
            self.guide_pressed_ms = None;
            self.sound = Some(Sound::Error);
            self.critical_dialog = Some(CriticalDialog::new(
                request,
                self.power_menu.is_some(),
                self.now_ms,
            ));
        }
        let is_pending = self.request_pending();
        if let Some(dialog) = &mut self.critical_dialog {
            dialog.follow_request(is_pending, self.now_ms);
        }
    }

    /// A dialog that closed by itself leaves the other one, the game in front,
    /// or quick access under the power menu that opened over it.
    fn uncover_game(&mut self) {
        let other_remains = self
            .critical_dialog
            .is_some_and(|dialog| !dialog.over_power_menu)
            || self.lost_controllers.is_open() && !self.lost_controllers.is_over_power_menu();
        if other_remains {
            return;
        }
        if self.screen == Screen::Playing && self.power_menu.is_some() {
            self.screen = Screen::MENU_OVER_GAME;
        } else if self.playing() {
            self.forget_held_home();
        }
    }

    /// A player's controller that went during the game in front opens a dialog,
    /// once it had the time to come back by itself and that of a critical
    /// battery, which is more urgent, is closed. The no-controller layer takes
    /// its place when nothing can answer it, and it closes when the game leaves
    /// the front: a notice then tells what it had yet to.
    fn settle_lost_dialog(&mut self) {
        let misses = self.misses_controllers();
        if !self.game_in_front() {
            for number in self.lost_controllers.forget() {
                if misses && self.screen != Screen::ShuttingDown {
                    self.controller_notice(NoticeKind::ControllerDisconnected, number);
                }
            }
            return;
        }
        if misses && self.no_controller.is_alone() {
            self.lost_controllers.forget();
        }
        let waits = !misses || self.critical_dialog.is_some() || self.request_pending();
        if !waits && self.lost_controllers.tell(self.power_menu.is_some()) {
            self.guide_pressed_ms = None;
            self.sound = Some(Sound::Error);
            self.swallow_accept();
        }
    }

    /// The dialogs of the system and the no-controller layer pause the game in
    /// front, under quick access or not, until they close.
    fn pause_under_layers(&mut self) -> Vec<Effect> {
        if self.game_held() || self.no_controller.is_open() && self.screen.shows_the_game() {
            self.pause_until_due()
        } else {
            Vec::new()
        }
    }

    fn screen_ready(&mut self) -> Vec<Effect> {
        if self.first_screen == FirstScreen::Shown {
            return Vec::new();
        }
        self.first_screen = FirstScreen::Ready;
        if self.screen == Screen::Starting {
            self.show_first_screen()
        } else {
            Vec::new()
        }
    }

    /// The first boot or home, unless a previous shell left a game. A press
    /// begun before it does not act on it.
    fn show_first_screen(&mut self) -> Vec<Effect> {
        self.first_screen = FirstScreen::Shown;
        self.no_controller.start(self.now_ms);
        self.release_all();
        self.enter_first_screen();
        let mut effects = Vec::new();
        if self.foreground == Some(None) {
            effects.push(Effect::Milestone(Milestone::HomeShown));
        }
        if self.sleep != Sleep::Asleep {
            effects.extend(self.adopt());
            effects.extend(self.act_on_reports());
        }
        effects
    }

    fn display_changed(&mut self, event: DisplayEvent) -> Vec<Effect> {
        let effects = self.displays.handle(event, self.now_ms);
        self.display_effects(effects)
    }

    fn notify(&mut self, kind: NoticeKind, subject: Subject) {
        self.notices.push(kind, subject, self.now_ms);
    }

    /// Runs what the display policy decided: its notices here, the rest by
    /// the main loop.
    fn display_effects(&mut self, decided: Vec<DisplayEffect>) -> Vec<Effect> {
        let mut effects = Vec::new();
        for effect in decided {
            match effect {
                DisplayEffect::Configure {
                    serial,
                    enabled,
                    primary,
                } => {
                    self.sound_output.displays_changed(self.now_ms);
                    effects.push(Effect::ConfigureDisplays {
                        serial,
                        enabled,
                        primary,
                    });
                }
                DisplayEffect::Moved(name) => {
                    self.sound_output.displays_changed(self.now_ms);
                    self.notify(NoticeKind::NowShowing(name), Subject::Displays);
                }
                DisplayEffect::Returned => self.notices.remove(Subject::Displays),
                DisplayEffect::Refused => {
                    self.notify(NoticeKind::SwitchFailed, Subject::Displays);
                }
                DisplayEffect::Remember => effects.push(Effect::StoreSettings),
            }
        }
        effects
    }

    /// Whether a press or release is ignored: while asleep, and the first
    /// one within `WAKE_SWALLOW_MS` of waking.
    fn swallowed(&mut self) -> bool {
        match self.sleep {
            Sleep::Awake => false,
            Sleep::Asleep => true,
            Sleep::Woken { swallow_until_ms } => {
                self.sleep = Sleep::Awake;
                self.now_ms < swallow_until_ms
            }
        }
    }

    fn pressed(&mut self, action: Action) -> Vec<Effect> {
        if self.swallowed() {
            return Vec::new();
        }
        if self.no_controller.is_listening() {
            return self.first_press();
        }
        if self.idle.activity(self.now_ms) {
            return Vec::new();
        }
        let focus_was_hidden = self.focus_hidden();
        self.touch.interrupt();
        if action == Action::Accept && self.accept_comes_too_soon() {
            return Vec::new();
        }
        self.keep_installer_behind();
        match action {
            Action::Accept | Action::Option if focus_was_hidden => return Vec::new(),
            Action::Guide => {
                self.guide_pressed_ms = Some(self.now_ms);
                return Vec::new();
            }
            Action::Quick => return self.answer_home(Self::toggle_menu),
            _ => {}
        }
        if self.is_typing() {
            let button = action.text_button().map(text_entry::Input::Pressed);
            return button.map_or_else(Vec::new, |input| self.type_text(input));
        }
        if self.types_in_program() {
            let button = action.text_button().map(text_entry::Input::Pressed);
            return button.map_or_else(Vec::new, |input| self.type_in_program(input));
        }
        if let Some(direction) = action.direction() {
            self.held = Some(Held::new(direction, self.now_ms));
        }
        match action.act() {
            Some(act) => self.act(act, false),
            None => match action {
                Action::Option => {
                    let before = self.scene();
                    self.toggle_options();
                    if matches!(self.screen, Screen::Import { dialog: None }) {
                        self.open_destinations();
                    }
                    self.sound = self.options_answer(&before);
                    Vec::new()
                }
                Action::Action => {
                    let effects = self.reset_buttons();
                    let acted = self.edit_profile() || !effects.is_empty();
                    self.sound = acted.then_some(Sound::Accept);
                    effects
                }
                Action::L1 => self.change_tab(Direction::Left),
                Action::R1 => self.change_tab(Direction::Right),
                _ => Vec::new(),
            },
        }
    }

    fn released(&mut self, action: Action) -> Vec<Effect> {
        if self.swallowed() {
            return Vec::new();
        }
        if self.idle.activity(self.now_ms) {
            self.guide_pressed_ms = None;
        }
        if action == Action::Guide {
            return match self.guide_pressed_ms.take() {
                Some(at) if self.now_ms >= at + HOME_HOLD_MS => self.answer_home(Self::toggle_menu),
                Some(_) => self.answer_home(Self::press_home),
                None => Vec::new(),
            };
        }
        if self
            .held
            .is_some_and(|held| Some(held.what) == action.direction())
        {
            self.held = None;
        }
        if self.is_typing() {
            let button = action.text_button().map(text_entry::Input::Released);
            return button.map_or_else(Vec::new, |input| self.type_text(input));
        }
        if self.types_in_program() {
            let button = action.text_button().map(text_entry::Input::Released);
            return button.map_or_else(Vec::new, |input| self.type_in_program(input));
        }
        Vec::new()
    }

    /// The keyboard's own input: a finger on it, a key of a connected one.
    fn typed(&mut self, input: text_entry::Input) -> Vec<Effect> {
        if self.swallowed() || input.is_press() && self.idle.activity(self.now_ms) {
            Vec::new()
        } else if self.is_typing() {
            self.type_text(input)
        } else if self.types_in_program() {
            self.type_in_program(input)
        } else {
            Vec::new()
        }
    }

    fn accepts(&self) -> Accepts {
        if self.request_pending() {
            return Accepts::Nothing;
        }
        if let Some(dialog) = self
            .critical_dialog
            .filter(|_| self.critical_dialog_in_front())
        {
            return match dialog.focus {
                CriticalButton::Power(request) => Accepts::CriticalPower(request),
                CriticalButton::Dismiss => Accepts::CriticalDismiss {
                    resumes: self.game_held(),
                },
            };
        }
        if self.lost_dialog_in_front() {
            return Accepts::Continue;
        }
        if let Some(row) = self.power_menu() {
            return Accepts::Power(row);
        }
        if let Some(focus) = self.disc_menu {
            return Accepts::Disc(focus);
        }
        match self.screen {
            Screen::Home {
                dialog: Some(dialog),
                ..
            }
            | Screen::Installer {
                dialog: Some(dialog),
            }
            | Screen::Add {
                dialog: Some(dialog),
            }
            | Screen::Import {
                dialog: Some(dialog),
            }
            | Screen::Settings {
                dialog: Some(dialog),
            }
            | Screen::Profiles {
                dialog: Some(dialog),
            }
            | Screen::QuickAccess {
                dialog: Some(dialog),
                ..
            } => {
                let refused = dialog.confirm == Confirm::Erase
                    && dialog.focus == DialogButton::Confirm
                    && self.writing();
                if refused {
                    Accepts::Nothing
                } else {
                    Accepts::Button(dialog)
                }
            }
            Screen::Home { dialog: None, .. }
            | Screen::Settings { dialog: None }
            | Screen::Profiles { dialog: None }
                if self.asked_text.is_some() =>
            {
                Accepts::Nothing
            }
            Screen::Home { dialog: None, .. } if self.who_plays.is_some() => {
                self.profiles_accepts()
            }
            Screen::Home {
                options: Some(options),
                dialog: None,
            } => match options.focus {
                _ if options.page.is_some() => match options.page {
                    Some(GamePage::Buttons(ButtonsPage {
                        focus: ButtonsFocus::Button(position),
                        choice,
                    })) => choice.map_or(Accepts::ChooseFor(position), |choice| {
                        Accepts::Choose(position, choice.focus)
                    }),
                    Some(GamePage::Details(focus)) => {
                        match self.details_focus(options.game, focus) {
                            Some(DetailsRow::Additions) => Accepts::ShowAdditions,
                            Some(DetailsRow::Remove) => Accepts::RemoveGame(options.game),
                            None => Accepts::Nothing,
                        }
                    }
                    Some(GamePage::Additions(page))
                        if self.previous_rows(options.game).contains(&page.focus) =>
                    {
                        Accepts::Previous(page.focus)
                    }
                    _ => Accepts::Nothing,
                },
                GameOption::Play => Accepts::Game {
                    game: options.game,
                    open: self.suspended_program(),
                },
                GameOption::Details | GameOption::Buttons => Accepts::GamePage(options.focus),
                GameOption::Close => Accepts::Close { game: options.game },
                GameOption::Remove => Accepts::RemoveGame(options.game),
            },
            Screen::Home {
                options: None,
                dialog: None,
            } => {
                if let (HomeView::Recent, Some(button)) = (self.home.view, self.home.system_focus) {
                    return if button == SystemButton::Power && self.writing() {
                        Accepts::Nothing
                    } else {
                        Accepts::System(button)
                    };
                }
                match self.focused_slot() {
                    Some(Slot::Game(game)) => Accepts::Game {
                        game,
                        open: self.suspended_program(),
                    },
                    Some(Slot::Library) => Accepts::Library,
                    Some(Slot::Empty) | None => Accepts::Nothing,
                }
            }
            Screen::Settings { dialog: None } => match self.settings_screen.place() {
                Place::Sections => Accepts::Section(self.settings_screen.section()),
                Place::Rows => self
                    .settings_row()
                    .filter(|row| row.kind() != RowKind::Value)
                    .map_or(Accepts::Nothing, Accepts::Row),
                Place::UpdateStage { step, focus } => self.update_accepts(step, focus),
                Place::DateAndTime(edited) => self.clock_accepts(edited),
                Place::Language(_) | Place::About => Accepts::Nothing,
                Place::StorageGames(game) => Accepts::StorageGame {
                    game,
                    removable: self.is_removable(game),
                },
                Place::KeptSaves(row) => {
                    self.kept_saves().get(row).map_or(Accepts::Nothing, |save| {
                        Accepts::DeleteSave(save.profile, save.game)
                    })
                }
                Place::GamesDrive { id, focus } => match focus {
                    DriveFocus::Action => Accepts::DrivePage(id, self.drive_action(id)),
                    DriveFocus::Game(game) => Accepts::StorageGame {
                        game,
                        removable: self.is_removable(game),
                    },
                },
                Place::Network(row) => Accepts::NetworkPage {
                    row,
                    connected: self
                        .focused_network()
                        .is_some_and(|(_, standing)| standing == Standing::Connected),
                },
                Place::Controller(row) => Accepts::ControllerPage(row),
                Place::ControllerTest | Place::PlayerOrder => Accepts::Nothing,
                Place::Pairing => Accepts::PairDevice,
                Place::FactoryReset(button) => Accepts::Reset(button),
            },
            Screen::Add { dialog: None } => self.add_accepts(),
            Screen::Import { dialog: None } => self.import_accepts(),
            Screen::Profiles { dialog: None } => self.profiles_accepts(),
            Screen::QuickAccess { dialog: None, .. } => match self.menu_entry() {
                Some(MenuEntry::Volume | MenuEntry::Screen | MenuEntry::Brightness) | None => {
                    Accepts::Nothing
                }
                Some(entry) => Accepts::Entry(entry),
            },
            Screen::FirstBoot
                if self.first_boot.as_ref().is_some_and(FirstBoot::help)
                    || self.focused_clock_row() == Some(ClockRow::TimeFormat) =>
            {
                Accepts::Nothing
            }
            Screen::FirstBoot if self.first_boot_pictures() => self.profiles_accepts(),
            Screen::FirstBoot => match self.focused_clock_row().and_then(ClockRow::edited) {
                Some(edited) => self.clock_accepts(edited),
                None => Accepts::FirstBoot(self.focused_games_button()),
            },
            Screen::Installer { dialog: None } => self.installer_accepts(),
            Screen::Starting | Screen::Launching(_) | Screen::Playing | Screen::ShuttingDown => {
                Accepts::Nothing
            }
        }
    }

    /// The game focused in the library.
    fn focused_in_library(&self) -> Option<usize> {
        self.in_tab().get(self.home.library_focus).copied()
    }

    /// The tabs of the library that hold something.
    pub fn library_tabs(&self) -> Vec<LibraryTab> {
        let holds = |&tab: &LibraryTab| !self.titles_of(tab).is_empty();
        LibraryTab::ALL.into_iter().filter(holds).collect()
    }

    /// What the tab of the library holds, in its order.
    pub fn in_tab(&self) -> Vec<usize> {
        self.titles_of(self.home.library_tab)
    }

    /// Every title, those of each tab in its order.
    pub fn titles(&self) -> Vec<usize> {
        let tabs = [LibraryTab::Games, LibraryTab::Apps];
        tabs.into_iter()
            .flat_map(|tab| self.titles_of(tab))
            .collect()
    }

    fn titles_of(&self, tab: LibraryTab) -> Vec<usize> {
        match tab {
            LibraryTab::Games => {
                let is_game = |&&index: &&usize| !self.library.get(index).is_some_and(Game::is_app);
                self.library
                    .rows()
                    .iter()
                    .filter(is_game)
                    .copied()
                    .collect()
            }
            LibraryTab::Apps => self.library.apps_by_opening(),
        }
    }

    /// L1 and R1 show the tab on the side `direction`.
    fn change_tab(&mut self, direction: Direction) -> Vec<Effect> {
        let in_library = self.screen == Screen::HOME
            && self.home.view == HomeView::Library
            && self.who_plays.is_none()
            && !self.system_layer_open();
        if !in_library {
            return self.change_avatar_tab(direction);
        }
        let tabs = self.library_tabs();
        let current = tabs.iter().position(|&tab| tab == self.home.library_tab);
        let next = current.and_then(|current| match direction {
            Direction::Left => current.checked_sub(1),
            _ => current.checked_add(1),
        });
        if let Some(&tab) = next.and_then(|next| tabs.get(next)) {
            self.home.show_tab(tab);
            self.stop_repeat();
            self.sound = self.move_sound(false);
            Vec::new()
        } else {
            self.sound = Some(Sound::Boundary);
            self.boundary(Some(direction), false)
        }
    }

    /// Whether A comes just after what it does has changed.
    fn accept_comes_too_soon(&mut self) -> bool {
        self.accept_from_ms
            .take()
            .is_some_and(|from| self.now_ms < from)
    }

    fn swallow_accept(&mut self) {
        self.accept_from_ms = Some(self.now_ms + ACCEPT_SWALLOW_MS);
    }

    /// A short press asks for sleep, or opens the power menu where the
    /// console cannot sleep; it does not light a console left alone by
    /// itself. A hold opens the power menu, over that console too. During a
    /// write, a notice asks to wait.
    fn power_key(&mut self, pressed: bool) -> Vec<Effect> {
        if self.swallowed() {
            return Vec::new();
        }
        if pressed {
            self.power_pressed_ms = Some(self.now_ms);
            self.renew_power_menu();
            Vec::new()
        } else if let Some(at) = self.power_pressed_ms.take() {
            self.act_power_key(self.now_ms >= at + POWER_HOLD_MS)
        } else {
            Vec::new()
        }
    }

    fn act_power_key(&mut self, held: bool) -> Vec<Effect> {
        if self.request_pending() || self.screen.is_boot_scene() {
            Vec::new()
        } else if self.writing() {
            self.ask_to_wait()
        } else if self.sleep_offered() && !held {
            if self.power_menu.is_some() {
                self.request(PowerRequest::Sleep)
            } else {
                vec![Effect::Request(PowerRequest::Sleep)]
            }
        } else if self.no_controller.is_listening() {
            // No menu can be used: the key shows what the console waits for.
            self.idle.activity(self.now_ms);
            Vec::new()
        } else {
            self.power_key_menu()
        }
    }

    /// Whether something is written that sleep or a restart would break: an
    /// import or a transfer that copies from a drive, an update or an
    /// installation.
    pub fn writing(&self) -> bool {
        self.import.copying().is_some()
            || self.transfers.blocks_power()
            || self.update.applying()
            || self.installing()
            || self.preparing_disk().is_some()
    }

    /// Tells the open game when the console begins to work, and when it is done.
    fn follow_work(&mut self) -> Option<Effect> {
        let busy = self.writing();
        let started = |session: &&mut Session| session.instance.is_some();
        let session = self.session.as_mut().filter(started)?;
        (std::mem::replace(&mut session.console_busy, busy) != busy)
            .then_some(Effect::ConsoleBusy(busy))
    }

    /// A level key acts on every screen, a game in front included, and over
    /// every layer.
    fn level_key(&mut self, key: LevelKey, pressed: bool) -> Vec<Effect> {
        if self.swallowed() || self.screen.is_boot_scene() {
            return Vec::new();
        }
        let was_idle = self.idle.activity(self.now_ms);
        if !pressed {
            self.held_level_key.take_if(|held| held.what == key);
        }
        if !pressed || was_idle {
            return Vec::new();
        }
        self.held_level_key = match key {
            LevelKey::Step { .. } => Some(Held::new(key, self.now_ms)),
            LevelKey::Mute => None,
        };
        self.act_level_key(key, false)
    }

    /// Asks for the change and shows the indicator. At the limit, a press
    /// nudges it, and a key that is held stops there.
    fn act_level_key(&mut self, key: LevelKey, repeat: bool) -> Vec<Effect> {
        let (level, change) = match key {
            LevelKey::Step { level, up } => (level, self.step_level(level, up)),
            LevelKey::Mute => (
                Level::Volume,
                self.volume
                    .map(|volume| Effect::SetVolume(volume.toggle_mute())),
            ),
        };
        if change.is_none() {
            self.held_level_key = None;
        }
        if !self.has_level(level) || (repeat && change.is_none()) {
            return Vec::new();
        }
        self.indicator = Some(Indicator {
            level,
            until_ms: self.now_ms + INDICATOR_MS,
        });
        if !self.playing() {
            let sound = match &change {
                Some(Effect::SetVolume(volume)) if volume.muted => None,
                Some(_) => self.move_sound(repeat),
                None => Some(Sound::Boundary),
            };
            self.sound = sound.or(self.sound);
        }
        let up = matches!(key, LevelKey::Step { up: true, .. });
        vec![change.unwrap_or(Effect::LevelBoundary(if up {
            Direction::Right
        } else {
            Direction::Left
        }))]
    }

    /// The change a step of a level asks for; none at the limit, and without
    /// anything to adjust.
    fn step_level(&self, level: Level, up: bool) -> Option<Effect> {
        match level {
            Level::Volume => self
                .volume
                .and_then(|volume| volume.step(up))
                .map(Effect::SetVolume),
            Level::Brightness => self
                .brightness()
                .and_then(|percent| levels::step_brightness(percent, up))
                .map(Effect::SetBrightness),
        }
    }

    /// The notice that tells to wait for the end of a write.
    fn ask_to_wait(&mut self) -> Vec<Effect> {
        let (kind, subject) = if self.update.applying() {
            (NoticeKind::WaitForUpdate, Subject::Update)
        } else if self.installing() {
            (NoticeKind::WaitForInstallation, Subject::Installation)
        } else if self.preparing_disk().is_some() {
            (NoticeKind::WaitForDrive, Subject::GamesDrives)
        } else {
            (NoticeKind::WaitForImport, Subject::Import)
        };
        self.notify(kind, subject);
        Vec::new()
    }

    /// The power menu over whatever shows; over a game in front, over quick
    /// access, which opens first.
    fn power_key_menu(&mut self) -> Vec<Effect> {
        if self.power_menu.is_some() {
            return Vec::new();
        }
        if self.playing() {
            self.screen = Screen::MENU_OVER_GAME;
        }
        self.open_power_menu();
        Vec::new()
    }

    /// A write that starts under the power menu closes it, unless a choice made
    /// there waits for its answer.
    fn settle_power_menu(&mut self) {
        if self.power_menu.is_some() && self.writing() && !self.request_pending() {
            self.power_menu = None;
            self.ask_to_wait();
        }
    }

    fn open_power_menu(&mut self) {
        self.sound = Some(Sound::PanelOpen);
        self.idle.activity(self.now_ms);
        self.power_menu = self.power_rows().first().map(|&focus| PowerMenu {
            focus,
            sleep_at_ms: Some(self.now_ms + POWER_MENU_SLEEP_MS),
        });
    }

    /// A choice asks something of logind: the menu it was made in waits for
    /// the answer.
    fn request(&mut self, request: PowerRequest) -> Vec<Effect> {
        if let Some(menu) = &mut self.power_menu {
            menu.sleep_at_ms = None;
        }
        self.pending = Some(Pending {
            asked: Asked::Power(request),
            until_ms: Some(self.now_ms + REQUEST_TIMEOUT_MS),
            by_critical_dialog: false,
        });
        vec![Effect::Request(request)]
    }

    /// As [`Shell::request`], for the critical battery dialog.
    fn request_critical(&mut self, request: PowerRequest) -> Vec<Effect> {
        let effects = self.request(request);
        if let Some(pending) = &mut self.pending {
            pending.by_critical_dialog = true;
        }
        effects
    }

    /// The menu or the dialog waits no longer for the answer to `asked`. The
    /// power key asks without waiting, but over the power menu: its answer may
    /// come while a choice waits for another.
    fn answered(&mut self, asked: Asked) {
        self.pending.take_if(|pending| pending.asked == asked);
    }

    fn request_failed(&mut self, asked: Asked) {
        let kind = match asked {
            Asked::Power(PowerRequest::Sleep) => NoticeKind::SleepFailed,
            Asked::Power(PowerRequest::Restart) => NoticeKind::RestartFailed,
            Asked::Power(PowerRequest::PowerOff) => NoticeKind::PowerOffFailed,
            Asked::Reset => NoticeKind::ResetFailed,
        };
        self.notify(kind, Subject::Console);
    }

    /// logind is about to suspend, whatever asked for it. A game in front
    /// pauses, until the wake; a launch is cancelled. Every layer closes. The
    /// shell then lets the system sleep.
    fn going_to_sleep(&mut self) -> Vec<Effect> {
        let mut effects = match self.screen {
            Screen::Playing
            | Screen::QuickAccess {
                over: MenuOver::Game,
                ..
            } => {
                self.screen = Screen::Playing;
                self.pause_until_due()
            }
            Screen::Launching(_)
            | Screen::QuickAccess {
                over: MenuOver::Launching(_),
                ..
            } => self.cancel_launch(),
            Screen::Home { options, .. }
            | Screen::QuickAccess {
                over: MenuOver::Home { options, .. },
                ..
            } => {
                self.who_plays = None;
                self.screen = Screen::home(Self::without_layers(options));
                Vec::new()
            }
            Screen::Settings { .. }
            | Screen::QuickAccess {
                over: MenuOver::Settings { .. },
                ..
            } => {
                self.screen = Screen::SETTINGS;
                Vec::new()
            }
            Screen::FirstBoot
            | Screen::QuickAccess {
                over: MenuOver::FirstBoot,
                ..
            } => {
                self.screen = Screen::FirstBoot;
                Vec::new()
            }
            Screen::Installer { .. }
            | Screen::QuickAccess {
                over: MenuOver::Installer { .. },
                ..
            } => {
                self.screen = Screen::INSTALLER;
                Vec::new()
            }
            Screen::Add { .. }
            | Screen::QuickAccess {
                over: MenuOver::Add { .. },
                ..
            } => {
                self.screen = Screen::Add { dialog: None };
                self.close_transfer_options();
                Vec::new()
            }
            Screen::Import { .. }
            | Screen::QuickAccess {
                over: MenuOver::Import { .. },
                ..
            } => {
                self.screen = Screen::Import { dialog: None };
                Vec::new()
            }
            Screen::Profiles { .. }
            | Screen::QuickAccess {
                over: MenuOver::Profiles { .. },
                ..
            } => {
                self.screen = Screen::Profiles { dialog: None };
                Vec::new()
            }
            Screen::Starting | Screen::ShuttingDown => Vec::new(),
        };
        self.release_all();
        self.sleep = Sleep::Asleep;
        self.idle.sleep();
        self.notices.withdraw(self.now_ms);
        effects.extend(self.display_changed(DisplayEvent::GoingToSleep));
        if self.recovered.is_some() {
            effects.extend(self.recovered());
        }
        self.release_due = true;
        effects
    }

    /// Lets a sleep or a shutdown go on, once no game can lose what it has
    /// not saved: the game a previous shell left is known and, before a
    /// shutdown, home hides the open game, which is then stopped. A shutdown
    /// also waits for the boot scene, the last picture the console shows.
    fn let_go(&mut self) -> Vec<Effect> {
        if !self.release_due || self.recovering {
            return Vec::new();
        }
        let mut effects = Vec::new();
        if self.screen == Screen::ShuttingDown {
            if self.awaited.is_some() || self.foreground != Some(None) {
                return Vec::new();
            }
            if let Some(session) = &mut self.session {
                let left_to_end = session.stop_at.take().is_some();
                if session.stopping.replace(AfterStop::Home).is_none() || left_to_end {
                    effects.push(Effect::StopGame);
                }
            }
            if self.scene_due_ms.is_some() {
                return effects;
            }
        }
        self.release_due = false;
        effects.push(Effect::ReleaseInhibitor);
        effects
    }

    /// The power menu, the dialogs of the system and an editor close,
    /// nothing is held any more, and no screen waits for an answer: logind has
    /// given its own, and a reset still goes on.
    fn release_all(&mut self) {
        self.power_menu = None;
        self.lost_controllers.close();
        self.critical_dialog = None;
        self.editor = None;
        self.pending = None;
        self.held = None;
        self.held_level_key = None;
        self.guide_pressed_ms = None;
        self.power_pressed_ms = None;
        self.touch.interrupt();
    }

    /// logind is about to restart or power off, whatever asked for it. A game
    /// being launched is cancelled; an open one writes its save and is
    /// stopped once home hides it. The shell then lets the system go on.
    fn shutting_down(&mut self) -> Vec<Effect> {
        let mut effects = self.woke();
        effects.extend(match self.screen {
            Screen::Playing
            | Screen::QuickAccess {
                over: MenuOver::Game,
                ..
            } => self.pause(),
            Screen::Launching(_)
            | Screen::QuickAccess {
                over: MenuOver::Launching(_),
                ..
            } => self.cancel_launch(),
            _ => Vec::new(),
        });
        self.resume_due = false;
        self.release_all();
        self.sleep = Sleep::Awake;
        self.notices.withdraw(self.now_ms);
        self.screen = Screen::ShuttingDown;
        self.scene_due_ms = Some(self.now_ms + SCENE_WAIT_MS);
        let heading = match &self.awaited {
            Some(awaited) => Some(&awaited.foreground),
            None => self.foreground.as_ref(),
        };
        if heading != Some(&None) {
            self.awaited = None;
            self.menu_until = self.menu_mapped.then_some(None);
            effects.extend(self.show_home(Vec::new()));
        }
        effects.extend(self.adopt());
        effects.extend(self.act_on_reports());
        self.release_due = true;
        effects
    }

    /// The console stays on: what sets it up shows again, or home with the
    /// game suspended if it was not stopped yet. A press begun during the
    /// shutdown does not act on it.
    fn shutdown_cancelled(&mut self) -> Vec<Effect> {
        if self.screen != Screen::ShuttingDown {
            return Vec::new();
        }
        self.release_due = false;
        self.scene_due_ms = None;
        self.release_all();
        let mut effects = vec![Effect::TakeInhibitor];
        match self.first_screen {
            FirstScreen::Loading => self.screen = Screen::Starting,
            FirstScreen::Ready => effects.extend(self.show_first_screen()),
            FirstScreen::Shown => self.enter_first_screen(),
        }
        effects
    }

    /// Whether a game report waits: for the wake while asleep, and for the
    /// first screen when a previous shell left a game, which is adopted then.
    fn reports_wait(&self) -> bool {
        self.sleep == Sleep::Asleep || self.screen == Screen::Starting && self.recovered.is_some()
    }

    /// Acts on the game reports that no longer wait.
    fn act_on_reports(&mut self) -> Vec<Effect> {
        if self.reports_wait() {
            return Vec::new();
        }
        std::mem::take(&mut self.waiting_reports)
            .into_iter()
            .flat_map(|report| self.dispatch(report))
            .collect()
    }

    fn woke(&mut self) -> Vec<Effect> {
        if self.sleep != Sleep::Asleep {
            return Vec::new();
        }
        self.sleep = Sleep::Woken {
            swallow_until_ms: self.now_ms + WAKE_SWALLOW_MS,
        };
        self.release_due = false;
        self.idle.activity(self.now_ms);
        self.no_controller.woke(self.now_ms);
        self.sound_output.woke(self.now_ms);
        self.update.look_again();
        let mut effects = vec![Effect::TakeInhibitor, Effect::ReadConsole];
        effects.extend(self.display_changed(DisplayEvent::Woke));
        effects.extend(self.adopt());
        effects.extend(self.act_on_reports());
        effects
    }

    fn tick(&mut self) -> Vec<Effect> {
        self.notices.expire(self.now_ms);
        let now_ms = self.now_ms;
        self.scene_due_ms.take_if(|due| now_ms >= *due);
        self.indicator
            .take_if(|indicator| now_ms >= indicator.until_ms);
        if let Some(unanswered) = self
            .pending
            .take_if(|pending| pending.until_ms.is_some_and(|until| now_ms >= until))
        {
            self.request_failed(unanswered.asked);
        }
        if let Some(launch) = self.current_launch_mut()
            && let Spinner::Waiting { at } = launch.spinner
            && now_ms >= at
        {
            launch.spinner = Spinner::Shown;
            let game = launch.game;
            self.spinner_shown = Some(SpinnerShown {
                game,
                since_ms: now_ms,
            });
        }
        if self.spinner_game().is_none() {
            self.spinner_shown = None;
        }
        if self.screen.shows_the_game() && self.sleep != Sleep::Asleep {
            self.tell_save_error();
        }
        if self.sleep != Sleep::Asleep
            && let Some(output) = self.sound_output.tick(now_ms)
        {
            self.notify(NoticeKind::SoundOn(output), Subject::Sound);
        }
        let mut effects = self.closing_deadlines();
        if let Some(dialog) = self.critical_dialog
            && let Some(request) = dialog.due(now_ms)
        {
            effects.extend(self.request_critical(request));
        }
        effects.extend(bluetooth_effects(self.no_controller.tick(self.now_ms)));
        self.tick_drives();
        let applied = self.displays.tick(self.now_ms);
        effects.extend(self.display_effects(applied));
        effects.extend(self.repeat());
        if self
            .guide_pressed_ms
            .take_if(|at| now_ms >= *at + HOME_HOLD_MS)
            .is_some()
        {
            effects.extend(self.answer_home(Self::toggle_menu));
        }
        if self
            .power_pressed_ms
            .take_if(|at| now_ms >= *at + POWER_HOLD_MS)
            .is_some()
        {
            effects.extend(self.act_power_key(true));
        }
        if self.power_menu_sleep_ms().is_some_and(|at| now_ms >= at) {
            effects.extend(self.request(PowerRequest::Sleep));
        }
        effects.extend(self.type_text(text_entry::Input::Tick));
        effects.extend(self.type_in_program(text_entry::Input::Tick));
        if self.sleep != Sleep::Asleep && self.idle.tick(self.now_ms, self.idle_delays()) {
            effects.push(Effect::Request(PowerRequest::Sleep));
        }
        if self.idle.is_idle() {
            self.editor = None;
        }
        effects
    }

    /// Stops the unit of a game whose picture went and that did not end by
    /// itself, and fails a launch that has waited too long for the game
    /// before it to end. Neither happens while asleep.
    fn closing_deadlines(&mut self) -> Vec<Effect> {
        if self.sleep == Sleep::Asleep {
            return Vec::new();
        }
        let now_ms = self.now_ms;
        let Some(session) = &mut self.session else {
            return Vec::new();
        };
        let gone = session.stop_at.take_if(|at| now_ms >= *at).is_some();
        if gone {
            session.failed = Some(NoticeKind::DisplayFailed);
        }
        if let Some(AfterStop::Start { program, by }) = session.stopping
            && now_ms >= by
        {
            session.stopping = Some(AfterStop::Home);
            match program {
                Program::Game(game) => {
                    self.notify(NoticeKind::StartFailed, Subject::Game(game));
                    self.leave_launch();
                }
                Program::Installer(id) => self.tell_installer_waits(id),
            }
            self.swallow_accept();
        }
        if gone {
            vec![Effect::StopGame]
        } else {
            Vec::new()
        }
    }

    /// Repeats a held direction and a held level key.
    fn repeat(&mut self) -> Vec<Effect> {
        let now_ms = self.now_ms;
        let mut effects = Vec::new();
        if let Some(direction) = self.held.as_mut().and_then(|held| held.due(now_ms)) {
            effects.extend(self.act(Act::Move(direction), true));
        }
        if let Some(key) = self
            .held_level_key
            .as_mut()
            .and_then(|held| held.due(now_ms))
        {
            effects.extend(self.act_level_key(key, true));
        }
        effects
    }

    /// Acts on a press, or on a repeat of a held direction, with its sound.
    fn act(&mut self, action: Act, repeat: bool) -> Vec<Effect> {
        let before = self.scene();
        let effects = self.act_on_front(action, repeat);
        self.sound = self.answer(action, repeat, &before, &effects);
        self.element_pressed =
            action == Act::Accept && self.sound.is_some_and(|sound| sound != Sound::Boundary);
        effects
    }

    /// Acts on HOME or `quick`, with the sound of what it changes.
    fn answer_home(&mut self, act: fn(&mut Self) -> Vec<Effect>) -> Vec<Effect> {
        let before = self.scene();
        let effects = act(self);
        self.sound = self.home_answer(&before, &effects);
        effects
    }

    /// Acts on the layer in front.
    fn act_on_front(&mut self, action: Act, repeat: bool) -> Vec<Effect> {
        if self.critical_dialog_in_front()
            && let Some(dialog) = self.critical_dialog
        {
            return self.act_critical_dialog(dialog, action, repeat);
        }
        if self.lost_dialog_in_front() {
            return self.act_lost_dialog(action, repeat);
        }
        if let Some(menu) = self.power_menu {
            return self.act_power_menu(menu, action, repeat);
        }
        if let Some(focus) = self.disc_menu {
            return self.act_disc_menu(focus, action, repeat);
        }
        if self.screen.dialog_mut().is_some() {
            return self.act_dialog(action, repeat);
        }
        match self.screen {
            Screen::Home { .. } if let Some(who) = self.who_plays => {
                self.act_who_plays(who, action, repeat)
            }
            Screen::Home {
                options: Some(options),
                ..
            } => self.act_options(options, action, repeat),
            Screen::Home { .. } => self.act_home(action, repeat),
            Screen::Settings { .. } => self.act_settings(action, repeat),
            Screen::FirstBoot => self.act_first_boot(action, repeat),
            Screen::Installer { .. } => self.act_installer(action, repeat),
            Screen::Add { .. } => self.act_add(action, repeat),
            Screen::Import { .. } => self.act_import(action, repeat),
            Screen::Profiles { .. } => self.act_profiles(action, repeat),
            Screen::Launching(launch) => match (action, launch.spinner) {
                (Act::Back, Spinner::Shown) => self.cancel_launch(),
                _ => Vec::new(),
            },
            Screen::Starting | Screen::Playing | Screen::ShuttingDown => Vec::new(),
            Screen::QuickAccess { over, .. } => self.act_menu(over, action, repeat),
        }
    }

    /// HOME goes home, its row first focused; every layer closes without
    /// acting. The first boot and the installer have no home to go to. Over a
    /// launch, it asks for the game to stay behind home, and only the layers
    /// over the launch close.
    fn press_home(&mut self) -> Vec<Effect> {
        if self.request_pending() || self.first_boot.is_some() || self.installer.is_some() {
            return Vec::new();
        }
        self.held = None;
        let covered = self.system_layer_open();
        self.power_menu = None;
        self.lost_controllers.dismiss();
        self.dismiss_critical_dialog();
        match self.screen {
            Screen::Launching(launch)
            | Screen::QuickAccess {
                over: MenuOver::Launching(launch),
                ..
            } => {
                self.screen = Screen::Launching(Launch {
                    behind_home: true,
                    ..launch
                });
                Vec::new()
            }
            Screen::HOME
                if !covered
                    && self.asked_text.is_none()
                    && self.who_plays.is_none()
                    && self.home.view == HomeView::Recent
                    && self.home.system_focus.is_none()
                    && self.home.recent_focus == 0 =>
            {
                self.boundary(None, false)
            }
            Screen::Starting | Screen::ShuttingDown => Vec::new(),
            Screen::Home { .. }
            | Screen::Settings { .. }
            | Screen::Profiles { .. }
            | Screen::FirstBoot
            | Screen::Installer { .. }
            | Screen::Add { .. }
            | Screen::Import { .. }
            | Screen::Playing
            | Screen::QuickAccess { .. } => self.go_home(),
        }
    }

    /// The home screen shows, its row first focused, with an open game
    /// suspended first in it. Over the game, quick access leaves once home
    /// is in front.
    fn go_home(&mut self) -> Vec<Effect> {
        let in_front = self.screen.shows_the_game();
        let mut effects = self.answer_text(None);
        if in_front {
            effects.extend(self.pause());
        }
        self.enter_home();
        if in_front {
            self.menu_until = self.menu_mapped.then_some(None);
            effects.extend(self.show_home(Vec::new()));
        }
        effects
    }

    /// A hold of HOME, or `quick`: opens quick access over the place, or
    /// closes it. A dialog that also opens over the menu, the power menu, a
    /// dialog of the system, the close dialog or the list of discs, closes
    /// with it, and never stays under it.
    fn toggle_menu(&mut self) -> Vec<Effect> {
        if self.request_pending() {
            return Vec::new();
        }
        self.power_menu = None;
        self.lost_controllers.dismiss();
        self.dismiss_critical_dialog();
        let over = match self.screen {
            Screen::QuickAccess { over, .. } => {
                self.close_menu(over);
                return Vec::new();
            }
            Screen::Playing => MenuOver::Game,
            Screen::Starting | Screen::ShuttingDown => return Vec::new(),
            Screen::Home { options, dialog } => MenuOver::Home {
                options,
                dialog: dialog.filter(|dialog| dialog.confirm != Confirm::Close),
            },
            Screen::Settings { dialog } => MenuOver::Settings { dialog },
            Screen::Profiles { dialog } => MenuOver::Profiles { dialog },
            Screen::FirstBoot => MenuOver::FirstBoot,
            Screen::Installer { dialog } => MenuOver::Installer { dialog },
            Screen::Add { dialog } => MenuOver::Add { dialog },
            Screen::Import { dialog } => MenuOver::Import { dialog },
            Screen::Launching(launch) => MenuOver::Launching(launch),
        };
        self.screen = Screen::QuickAccess { over, dialog: None };
        Vec::new()
    }

    /// "Keep playing" closes every layer; B, "Cancel" and "OK" close the
    /// dialog.
    fn act_critical_dialog(
        &mut self,
        mut dialog: CriticalDialog,
        action: Act,
        repeat: bool,
    ) -> Vec<Effect> {
        match action {
            Act::Move(direction) => {
                let Some(focus) = dialog.focus_after(direction) else {
                    return self.boundary(Some(direction), repeat);
                };
                dialog.focus = focus;
                self.critical_dialog = Some(dialog);
                Vec::new()
            }
            Act::Accept | Act::Back if self.request_pending() => Vec::new(),
            Act::Accept => match dialog.focus {
                CriticalButton::Power(request) => self.request_critical(request),
                CriticalButton::Dismiss => {
                    let over_game = self.game_held();
                    self.dismiss_critical_dialog();
                    if over_game && dialog.request.is_some() {
                        self.power_menu = None;
                        self.lost_controllers.dismiss();
                        self.screen = Screen::Playing;
                    }
                    Vec::new()
                }
            },
            Act::Back => {
                self.dismiss_critical_dialog();
                Vec::new()
            }
        }
    }

    /// "Continue without it" closes every layer; B closes the dialog.
    fn act_lost_dialog(&mut self, action: Act, repeat: bool) -> Vec<Effect> {
        match action {
            Act::Move(direction) => return self.boundary(Some(direction), repeat),
            Act::Accept => {
                self.power_menu = None;
                self.screen = Screen::Playing;
            }
            Act::Back => {}
        }
        self.lost_controllers.dismiss();
        Vec::new()
    }

    fn dismiss_critical_dialog(&mut self) {
        if self.critical_dialog.take().is_some() {
            self.battery.dismiss();
        }
    }

    fn act_power_menu(&mut self, menu: PowerMenu, action: Act, repeat: bool) -> Vec<Effect> {
        self.renew_power_menu();
        match action {
            Act::Move(direction @ (Direction::Up | Direction::Down)) => {
                match step_in(&self.power_rows(), Some(menu.focus), direction) {
                    Some(focus) => {
                        if let Some(menu) = &mut self.power_menu {
                            menu.focus = focus;
                        }
                        Vec::new()
                    }
                    None => self.boundary(Some(direction), repeat),
                }
            }
            Act::Move(direction) => self.boundary(Some(direction), repeat),
            Act::Accept | Act::Back if self.request_pending() => Vec::new(),
            Act::Accept => self.request(menu.focus),
            Act::Back => {
                self.power_menu = None;
                Vec::new()
            }
        }
    }

    /// A disc other than the one in the drive goes in, and the game shows again
    /// for the player to go on. So does the same one once a change has failed:
    /// the lid may still be open.
    fn act_disc_menu(&mut self, focus: usize, action: Act, repeat: bool) -> Vec<Effect> {
        let Some(discs) = self.discs() else {
            return Vec::new();
        };
        match action {
            Act::Move(direction) => {
                let last = discs.numbers.len() - 1;
                let next = match direction {
                    Direction::Up => focus.checked_sub(1),
                    Direction::Down => Some(focus + 1).filter(|&next| next <= last),
                    Direction::Left | Direction::Right => None,
                };
                match next {
                    Some(next) => {
                        self.disc_menu = Some(next);
                        Vec::new()
                    }
                    None => self.boundary(Some(direction), repeat),
                }
            }
            Act::Accept if focus != discs.current || discs.failed => {
                self.close_menu(MenuOver::Game);
                vec![Effect::ChangeDisc(focus)]
            }
            Act::Accept | Act::Back => {
                self.disc_menu = None;
                Vec::new()
            }
        }
    }

    /// The edge feedback for a move that cannot happen, or for a press with
    /// nothing to do. A held direction stops at the edge: it does not repeat
    /// the feedback, and nothing repeats it until it is pressed again.
    fn boundary(&mut self, direction: Option<Direction>, repeat: bool) -> Vec<Effect> {
        if direction.is_some() {
            self.stop_repeat();
        }
        if repeat {
            Vec::new()
        } else {
            vec![Effect::Boundary(direction)]
        }
    }

    /// The held direction acts again only once pressed again.
    fn stop_repeat(&mut self) {
        self.held = None;
    }

    /// ≡ opens the options panel of the focused game, and closes it.
    fn toggle_options(&mut self) {
        if let Screen::Home {
            options,
            dialog: None,
        } = self.screen
            && self.who_plays.is_none()
            && !self.system_layer_open()
        {
            match options {
                Some(options) if options.page.is_some() => {}
                Some(_) => self.screen = Screen::HOME,
                None => {
                    self.screen = Screen::home(
                        self.focused_game()
                            .map(|game| Options::new(game, self.game_conditions(game))),
                    )
                }
            }
        }
    }

    /// The options panel, or a page over it.
    fn act_options(&mut self, mut options: Options, action: Act, repeat: bool) -> Vec<Effect> {
        if let Some(page) = options.page {
            return self.act_game_page(options, page, action, repeat);
        }
        match action {
            Act::Back => {
                self.screen = Screen::HOME;
                Vec::new()
            }
            Act::Move(direction @ (Direction::Up | Direction::Down)) => {
                if options.move_focus(direction, self.game_conditions(options.game)) {
                    self.screen = Screen::home(Some(options));
                    Vec::new()
                } else {
                    self.boundary(Some(direction), repeat)
                }
            }
            Act::Move(direction) => self.boundary(Some(direction), repeat),
            Act::Accept => match options.focus {
                GameOption::Play => self.activate(options.game),
                GameOption::Details => self.open_details(options),
                GameOption::Buttons => {
                    options.page = Some(GamePage::Buttons(ButtonsPage::OPENED));
                    self.screen = Screen::home(Some(options));
                    Vec::new()
                }
                GameOption::Close => {
                    self.ask(Confirm::Close);
                    Vec::new()
                }
                GameOption::Remove => {
                    self.ask(Confirm::RemoveGame { game: options.game });
                    Vec::new()
                }
            },
        }
    }

    /// A page over the options panel of a game: B gives the panel back.
    fn act_game_page(
        &mut self,
        mut options: Options,
        page: GamePage,
        action: Act,
        repeat: bool,
    ) -> Vec<Effect> {
        match (action, page) {
            (
                _,
                GamePage::Buttons(ButtonsPage {
                    focus: ButtonsFocus::Button(position),
                    choice: Some(choice),
                }),
            ) => return self.act_button_choice(position, choice, action, repeat),
            (_, GamePage::Details(focus)) => {
                return self.act_details(options, focus, action, repeat);
            }
            (_, GamePage::Additions(page)) => {
                return self.act_additions(options, page, action, repeat);
            }
            (Act::Back, _) => options.page = None,
            (Act::Move(direction), GamePage::Buttons(page)) => {
                return self.move_on_buttons(options, page, direction, repeat);
            }
            (Act::Accept, GamePage::Buttons(page)) => {
                let ButtonsFocus::Button(position) = page.focus else {
                    return Vec::new();
                };
                let Some(places) = self.placed_buttons() else {
                    return Vec::new();
                };
                let does = places.at(position);
                let choice = does
                    .or(places.iter().map(|(button, _)| button).next())
                    .map(|focus| ButtonChoice {
                        focus,
                        marks: self.marks,
                    });
                options.page = Some(GamePage::Buttons(ButtonsPage { choice, ..page }));
            }
        }
        self.screen = Screen::home(Some(options));
        Vec::new()
    }

    /// Up and down go through the buttons, left and right to the other side of
    /// the controller; on the layout, they change it.
    fn move_on_buttons(
        &mut self,
        mut options: Options,
        page: ButtonsPage,
        direction: Direction,
        repeat: bool,
    ) -> Vec<Effect> {
        if page.focus == ButtonsFocus::Layout
            && matches!(direction, Direction::Left | Direction::Right)
        {
            self.stop_repeat();
            return self.change_layout(options.game, direction == Direction::Right);
        }
        let Some(focus) = page.focus.step(direction) else {
            return self.boundary(Some(direction), repeat);
        };
        options.page = Some(GamePage::Buttons(ButtonsPage { focus, ..page }));
        self.screen = Screen::home(Some(options));
        Vec::new()
    }

    /// The list of what the button at `position` can do.
    fn act_button_choice(
        &mut self,
        position: Position,
        choice: ButtonChoice,
        action: Act,
        repeat: bool,
    ) -> Vec<Effect> {
        match action {
            Act::Move(direction @ (Direction::Up | Direction::Down)) => {
                let places = self.placed_buttons();
                let buttons: Vec<_> = places
                    .iter()
                    .flat_map(ButtonPlaces::iter)
                    .map(|(button, _)| button)
                    .collect();
                let Some(focus) = step_in(&buttons, Some(choice.focus), direction) else {
                    return self.boundary(Some(direction), repeat);
                };
                self.set_button_choice(Some(ButtonChoice { focus, ..choice }));
                Vec::new()
            }
            Act::Move(direction) => self.boundary(Some(direction), repeat),
            Act::Accept => self.choose_button(position, choice.focus),
            Act::Back => {
                self.set_button_choice(None);
                Vec::new()
            }
        }
    }

    /// The next layout for the game, or the one before; the player's own is
    /// one of them once they have made it.
    fn change_layout(&mut self, game: usize, forward: bool) -> Vec<Effect> {
        let mut choice = self.layout_choice(game);
        let choices: &[_] = if self.custom_places(game).is_some() {
            &LayoutChoice::ALL
        } else {
            &LayoutChoice::PRESETS
        };
        settings::cycle(&mut choice, choices, forward);
        let custom = self.custom_places(game).cloned();
        self.set_game_layout(game, GameLayout { choice, custom })
    }

    fn set_game_layout(&mut self, game: usize, layout: GameLayout) -> Vec<Effect> {
        let Some(id) = self.library.get(game).map(|game| game.id) else {
            return Vec::new();
        };
        if layout == GameLayout::default() {
            self.game_layouts.remove(&id);
        } else {
            self.game_layouts.insert(id, layout);
        }
        vec![Effect::StoreSettings]
    }

    /// Y on the page of the buttons of a game gives it the console's layout
    /// again. The player's own, if any, is kept among the layouts.
    fn reset_buttons(&mut self) -> Vec<Effect> {
        let Screen::Home {
            options: Some(options),
            dialog: None,
        } = self.screen
        else {
            return Vec::new();
        };
        let on_page = options
            .buttons_page()
            .is_some_and(|page| page.choice.is_none());
        let game = options.game;
        if !on_page
            || self.power_menu.is_some()
            || self.layout_choice(game) == LayoutChoice::Console
        {
            return Vec::new();
        }
        let custom = self.custom_places(game).cloned();
        self.set_game_layout(
            game,
            GameLayout {
                choice: LayoutChoice::Console,
                custom,
            },
        )
    }

    /// The list of what a button does, while it is open.
    pub fn button_choice(&self) -> Option<ButtonChoice> {
        self.options()?.buttons_page()?.choice
    }

    fn set_button_choice(&mut self, choice: Option<ButtonChoice>) {
        if let Some(Options {
            page: Some(GamePage::Buttons(page)),
            ..
        }) = self.options_mut()
        {
            page.choice = choice;
        }
    }

    /// The button at `position` does `button` of the game's console from now
    /// on, and what it did goes to the button that did that. The layout becomes
    /// the player's own, from the places shown; it stays as it is when nothing
    /// changes.
    fn choose_button(&mut self, position: Position, button: GameButton) -> Vec<Effect> {
        let shown = self.placed_buttons();
        self.set_button_choice(None);
        let Some((mut places, options)) = shown.zip(self.options()) else {
            return Vec::new();
        };
        if places.get(button) == Some(position) {
            return Vec::new();
        }
        places.put(button, position);
        self.set_game_layout(
            options.game,
            GameLayout {
                choice: LayoutChoice::Custom,
                custom: Some(places),
            },
        )
    }

    /// Opens a confirm dialog over home, and over the options panel if it is
    /// open.
    fn ask(&mut self, confirm: Confirm) {
        self.screen = Screen::Home {
            options: self.options(),
            dialog: Some(Dialog::new(confirm)),
        };
    }

    fn act_home(&mut self, action: Act, repeat: bool) -> Vec<Effect> {
        if let Act::Move(direction) = action {
            let moved = match self.home.view {
                HomeView::Recent => self.home.move_recent(direction, self.recent().elements()),
                HomeView::Library => self.home.move_library(direction, self.in_tab().len()),
            };
            return if moved {
                Vec::new()
            } else {
                self.boundary(Some(direction), repeat)
            };
        }
        if self.home.view == HomeView::Recent
            && let Some(button) = self.home.system_focus
        {
            return self.act_system_row(button, action);
        }
        match (self.home.view, action) {
            (HomeView::Recent, Act::Accept) => match self.recent().slot(self.home.recent_focus) {
                Some(Slot::Game(game)) => self.activate(game),
                Some(Slot::Library) => {
                    let first = self.library_tabs().first().copied();
                    self.home.open_library(first.unwrap_or_default());
                    Vec::new()
                }
                // Nothing acts on an empty slot, and no sound plays.
                Some(Slot::Empty) | None => Vec::new(),
            },
            (HomeView::Recent, Act::Back) => self.boundary(None, false),
            (HomeView::Library, Act::Accept) => match self.focused_in_library() {
                Some(game) => self.activate(game),
                None => Vec::new(),
            },
            (HomeView::Library, Act::Back) => {
                self.home.view = HomeView::Recent;
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    /// On a button of home, A opens its screen or its menu and B goes back to
    /// the recent row.
    fn act_system_row(&mut self, button: SystemButton, action: Act) -> Vec<Effect> {
        match (action, button) {
            (Act::Accept, SystemButton::Profile) => self.open_profiles(),
            (Act::Accept, SystemButton::Add) => self.open_add(),
            (Act::Accept, SystemButton::Power) if self.writing() => return self.ask_to_wait(),
            (Act::Accept, SystemButton::Power) => self.open_power_menu(),
            (Act::Accept, SystemButton::Settings) => {
                self.settings_screen = SettingsScreen::default();
                self.storage.forget();
                self.screen = Screen::SETTINGS;
            }
            (Act::Back, _) => self.home.system_focus = None,
            (Act::Move(_), _) => {}
        }
        Vec::new()
    }

    /// B goes up one place: from a page to the row that opened it, from the
    /// rows to the sections, and from there to home.
    fn act_settings(&mut self, action: Act, repeat: bool) -> Vec<Effect> {
        if self.editor.is_some() {
            return self.act_editor(action, repeat);
        }
        if self.zone_lists.is_some() {
            return self.act_zone_lists(action, repeat);
        }
        match (self.settings_screen.place(), action) {
            (Place::Sections, Act::Back) => {
                self.screen = Screen::HOME;
                Vec::new()
            }
            (Place::Sections, Act::Move(direction @ (Direction::Up | Direction::Down))) => {
                let conditions = self.conditions();
                if self.settings_screen.move_section(direction, conditions) {
                    Vec::new()
                } else {
                    self.boundary(Some(direction), repeat)
                }
            }
            (Place::Sections, Act::Accept | Act::Move(Direction::Right))
                if self.settings_row().is_some() =>
            {
                self.settings_screen.place = Place::Rows;
                self.stop_repeat();
                Vec::new()
            }
            (Place::Sections, Act::Accept) => self.boundary(None, repeat),
            (Place::Rows, _) => self.act_settings_row(action, repeat),
            (Place::Controller(row), Act::Move(direction @ (Direction::Up | Direction::Down))) => {
                match step_in(&self.controller_rows(), Some(row), direction) {
                    Some(row) => {
                        self.settings_screen.place = Place::Controller(row);
                        Vec::new()
                    }
                    None => self.boundary(Some(direction), repeat),
                }
            }
            (Place::Controller(ControllerRow::Test), Act::Accept) => self.act_test_buttons(),
            (Place::Controller(ControllerRow::Forget), Act::Accept) => {
                self.show_settings_dialog(Some(Confirm::ForgetDevice));
                Vec::new()
            }
            (Place::StorageGames(game), Act::Move(direction)) => {
                match step_in(&self.storage_games(), Some(game), direction) {
                    Some(game) => {
                        self.settings_screen.place = Place::StorageGames(game);
                        Vec::new()
                    }
                    None => self.boundary(Some(direction), repeat),
                }
            }
            (Place::StorageGames(game), Act::Accept) => {
                self.act_storage_game(game);
                Vec::new()
            }
            (Place::KeptSaves(row), Act::Move(direction)) => {
                let rows: Vec<_> = (0..self.kept_saves().len()).collect();
                match step_in(&rows, Some(row), direction) {
                    Some(row) => {
                        self.settings_screen.place = Place::KeptSaves(row);
                        Vec::new()
                    }
                    None => self.boundary(Some(direction), repeat),
                }
            }
            (Place::KeptSaves(_), Act::Accept) => {
                self.show_settings_dialog(Some(Confirm::DeleteSave));
                Vec::new()
            }
            (Place::GamesDrive { id, focus }, Act::Move(direction)) => {
                if self.move_on_drive_page(id, focus, direction) {
                    Vec::new()
                } else {
                    self.boundary(Some(direction), repeat)
                }
            }
            (Place::GamesDrive { id, focus }, Act::Accept) => self.act_drive_page(id, focus),
            (Place::ControllerTest, Act::Back) => {
                self.settings_screen.place = Place::Controller(ControllerRow::Test);
                Vec::new()
            }
            (Place::PlayerOrder, Act::Accept) => self.assign_player(),
            (Place::Pairing, Act::Accept) => self.pair_focused(),
            (Place::Pairing, Act::Move(direction)) => {
                if self.move_among_found(direction) {
                    Vec::new()
                } else {
                    self.boundary(Some(direction), repeat)
                }
            }
            (Place::UpdateStage { step, focus }, _) => {
                self.act_update_stage(step, focus, action, repeat)
            }
            (Place::Sections, Act::Move(direction)) => self.boundary(Some(direction), repeat),
            (
                Place::Network(_)
                | Place::Controller(_)
                | Place::ControllerTest
                | Place::PlayerOrder
                | Place::Pairing
                | Place::StorageGames(_)
                | Place::KeptSaves(_)
                | Place::GamesDrive { .. }
                | Place::Language(_)
                | Place::DateAndTime(_)
                | Place::About
                | Place::FactoryReset(_),
                _,
            ) => self.act_settings_page(action, repeat),
        }
    }

    /// A language chosen applies at once, and its page closes.
    fn act_settings_page(&mut self, action: Act, repeat: bool) -> Vec<Effect> {
        match (action, self.settings_screen.place()) {
            (Act::Move(direction), _) => {
                if self.settings_screen.move_on_page(direction) {
                    Vec::new()
                } else {
                    self.boundary(Some(direction), repeat)
                }
            }
            (Act::Accept, Place::Language(language)) => {
                self.settings_screen.place = Place::Rows;
                self.stop_repeat();
                self.chosen_language = Some(language);
                vec![Effect::SetLanguage(language)]
            }
            (Act::Accept, Place::DateAndTime(_)) => self.edit_clock(),
            (Act::Accept, Place::Network(row)) => self.act_network_page(row),
            (Act::Back, _) | (Act::Accept, Place::FactoryReset(ResetButton::Back)) => {
                self.settings_screen.place = Place::Rows;
                self.stop_repeat();
                Vec::new()
            }
            (Act::Accept, Place::FactoryReset(ResetButton::Erase)) => {
                self.screen = Screen::Settings {
                    dialog: Some(Dialog::new(Confirm::Erase)),
                };
                Vec::new()
            }
            (Act::Accept, _) => Vec::new(),
        }
    }

    fn act_settings_row(&mut self, action: Act, repeat: bool) -> Vec<Effect> {
        let row = self.settings_row();
        match (action, row.map(SettingsRow::kind)) {
            (Act::Move(direction @ (Direction::Up | Direction::Down)), _) => {
                let conditions = self.conditions();
                if self.settings_screen.move_row(direction, conditions) {
                    Vec::new()
                } else {
                    self.boundary(Some(direction), repeat)
                }
            }
            (Act::Move(direction), Some(RowKind::Value)) if row == Some(SettingsRow::Volume) => {
                self.adjust_level(Level::Volume, direction, repeat)
            }
            (Act::Move(direction), Some(RowKind::Value)) => {
                self.change_setting(row, direction == Direction::Right)
            }
            (Act::Accept, Some(RowKind::Toggle)) => self.change_setting(row, true),
            (Act::Accept, Some(RowKind::Page(page))) => {
                self.settings_screen.open(page, self.language());
                self.stop_repeat();
                Vec::new()
            }
            (Act::Accept, Some(RowKind::TimeZones)) => vec![Effect::ReadTimeZones],
            (Act::Accept, Some(RowKind::SystemUpdate)) => {
                self.open_update_stage();
                Vec::new()
            }
            (Act::Accept, Some(RowKind::Network)) => self.act_network(),
            (Act::Accept, Some(RowKind::OtherNetwork)) => self.act_other_network(),
            (Act::Accept, Some(RowKind::Device)) => {
                self.open_device_page();
                Vec::new()
            }
            (Act::Accept, Some(RowKind::PlayerOrder)) => {
                self.settings_screen.place = Place::PlayerOrder;
                self.stop_repeat();
                Vec::new()
            }
            (Act::Accept, Some(RowKind::Pairing)) => self.act_pair(),
            (Act::Accept, Some(RowKind::StorageGames)) => {
                if let Some(&largest) = self.storage_games().first() {
                    self.settings_screen.place = Place::StorageGames(largest);
                    self.stop_repeat();
                }
                Vec::new()
            }
            (Act::Accept, Some(RowKind::KeptSaves)) => {
                self.settings_screen.place = Place::KeptSaves(0);
                self.stop_repeat();
                Vec::new()
            }
            (Act::Accept, Some(RowKind::GamesDrive)) => {
                if let Some(SettingsRow::GamesDrive(row)) = row {
                    self.open_drive_page(row);
                }
                Vec::new()
            }
            (Act::Accept, Some(RowKind::Disk)) => match row {
                Some(SettingsRow::Disk(row)) => self.act_disk(row),
                _ => Vec::new(),
            },
            (Act::Back | Act::Move(Direction::Left), _) => {
                self.settings_screen.place = Place::Sections;
                self.stop_repeat();
                Vec::new()
            }
            (Act::Move(direction), _) => self.boundary(Some(direction), repeat),
            (Act::Accept, _) => Vec::new(),
        }
    }

    fn clock_accepts(&self, edited: Edited) -> Accepts {
        Accepts::Clock {
            edited,
            set_by_network: self.network_sets_clock(),
        }
    }

    /// The editor opens on the clock's own value, unless the network sets it.
    fn edit_clock(&mut self) -> Vec<Effect> {
        if self.network_sets_clock() {
            self.notify(NoticeKind::NetworkSetsClock, Subject::Console);
            return Vec::new();
        }
        vec![Effect::ReadClock]
    }

    /// Whether the clock follows the network's time, so that the player does
    /// not set it.
    pub fn network_sets_clock(&self) -> bool {
        self.network_time
            && self
                .networks
                .connections()
                .is_some_and(|connections| connections.any())
    }

    /// The network's time sets the clock while the console is connected. It is
    /// asked for again at each change: the network before may have given none.
    fn follow_network_time(&mut self) -> Option<Effect> {
        let connections = self.networks.connections()?;
        let follow = connections.any();
        let before = self.time_connections.replace(connections);
        (before != self.time_connections).then_some(Effect::FollowNetworkTime(follow))
    }

    fn clock_answered(&mut self, command: ClockCommand, taken: bool) {
        if let ClockCommand::SetTimeZone(zone) = command {
            // A later choice still waits for its own answer.
            self.chosen_zone.take_if(|chosen| *chosen == zone);
            if taken {
                self.time_zone = zone;
            }
        }
        if !taken {
            self.notify(NoticeKind::ClockFailed, Subject::Console);
        }
    }

    fn language_answered(&mut self, language: Language, taken: bool) {
        self.chosen_language.take_if(|chosen| *chosen == language);
        if taken {
            self.language = language;
        } else {
            self.notify(NoticeKind::LanguageFailed, Subject::Console);
        }
    }

    /// Whether the first boot, the installer or Settings shows, with no menu
    /// over it.
    fn choices_in_front(&self) -> bool {
        matches!(
            self.screen,
            Screen::FirstBoot | Screen::INSTALLER | Screen::SETTINGS
        ) && !self.system_layer_open()
    }

    /// The first boot, the installer or Settings shows again once a menu over
    /// it closes: a list of choices focuses the current one, the rest keeps its
    /// focus.
    fn return_to_choices(&mut self) {
        let language = self.language();
        if let Place::Language(focused) = &mut self.settings_screen.place {
            *focused = language;
        }
        if let Some(first_boot) = &mut self.first_boot {
            first_boot.focus_choices(language, self.preferences.ui_scale);
        }
        if let Some(installer) = &mut self.installer {
            installer.focus_language(language);
        }
        if let Some(lists) = &mut self.zone_lists {
            lists.focus_start_city();
        }
    }

    /// The row of the clock that has the focus, in the first boot or in
    /// Settings, with nothing over it.
    fn focused_clock_row(&self) -> Option<ClockRow> {
        if !self.choices_in_front()
            || self.no_controller.is_open()
            || self.zone_lists.is_some()
            || self.editor.is_some()
        {
            return None;
        }
        if self.screen == Screen::SETTINGS {
            return match self.settings_screen.place() {
                Place::Rows => self
                    .settings_row()
                    .filter(|&row| row == SettingsRow::TimeZone)
                    .map(|_| ClockRow::TimeZone),
                Place::DateAndTime(Edited::Date) => Some(ClockRow::Date),
                Place::DateAndTime(Edited::Time) => Some(ClockRow::Time),
                Place::Sections
                | Place::Network(_)
                | Place::Controller(_)
                | Place::ControllerTest
                | Place::PlayerOrder
                | Place::Pairing
                | Place::StorageGames(_)
                | Place::KeptSaves(_)
                | Place::GamesDrive { .. }
                | Place::Language(_)
                | Place::About
                | Place::FactoryReset(_)
                | Place::UpdateStage { .. } => None,
            };
        }
        self.first_boot
            .as_ref()
            .filter(|first_boot| first_boot.step() == Step::DateAndTime)
            .map(FirstBoot::clock_row)
    }

    /// The focused button of the last step, a menu over it or not; none under
    /// the help on preparing a drive.
    pub(super) fn focused_games_button(&self) -> Option<GamesButton> {
        let first_boot = self
            .first_boot
            .as_ref()
            .filter(|first_boot| first_boot.step() == Step::Games && !first_boot.help())?;
        Some(first_boot.games_button(self.import.new_games()))
    }

    /// Whether the pictures show over the step of the profile.
    pub fn first_boot_pictures(&self) -> bool {
        self.first_boot.is_some() && self.profiles.place() == ProfilesPlace::Picture
    }

    /// The help on preparing a drive has nothing to focus.
    fn act_first_boot_help(&mut self, action: Act, repeat: bool) -> Vec<Effect> {
        match action {
            Act::Move(direction) => self.boundary(Some(direction), repeat),
            Act::Back => {
                if let Some(first_boot) = &mut self.first_boot {
                    first_boot.help = false;
                }
                self.stop_repeat();
                Vec::new()
            }
            Act::Accept => Vec::new(),
        }
    }

    fn act_first_boot(&mut self, action: Act, repeat: bool) -> Vec<Effect> {
        if self.editor.is_some() {
            return self.act_editor(action, repeat);
        }
        if self.zone_lists.is_some() {
            return self.act_zone_lists(action, repeat);
        }
        if self.first_boot.as_ref().is_some_and(FirstBoot::help) {
            return self.act_first_boot_help(action, repeat);
        }
        if self.first_boot_pictures() {
            return self.act_profiles(action, repeat);
        }
        let games = self.import.new_games();
        let clock_row = self.focused_clock_row();
        let language = self.language();
        let Some(first_boot) = &mut self.first_boot else {
            return Vec::new();
        };
        match action {
            Act::Move(direction @ (Direction::Up | Direction::Down)) => {
                if first_boot.move_focus(direction, &self.controllers, games) {
                    Vec::new()
                } else {
                    self.boundary(Some(direction), repeat)
                }
            }
            Act::Move(_) if clock_row == Some(ClockRow::TimeFormat) => {
                self.stop_repeat();
                self.change_time_format()
            }
            Act::Move(direction) => self.boundary(Some(direction), repeat),
            Act::Back => {
                if first_boot.back(language, self.preferences.ui_scale) {
                    self.stop_repeat();
                    Vec::new()
                } else {
                    self.boundary(None, false)
                }
            }
            Act::Accept => self.accept_first_boot(),
        }
    }

    /// A on a step: what it chooses applies at once, and the next step shows.
    fn accept_first_boot(&mut self) -> Vec<Effect> {
        let mut language = self.language();
        let games_button = self.focused_games_button();
        let Some(first_boot) = &mut self.first_boot else {
            return Vec::new();
        };
        let step = first_boot.step();
        let mut effects = match step {
            Step::Language => {
                language = first_boot.language();
                self.chosen_language = Some(language);
                vec![Effect::SetLanguage(language)]
            }
            Step::Controller => {
                if !first_boot.check_controller(&self.controllers) {
                    return Vec::new();
                }
                Vec::new()
            }
            Step::DateAndTime => match first_boot.clock_row() {
                ClockRow::TimeZone => return vec![Effect::ReadTimeZones],
                ClockRow::Date | ClockRow::Time => return self.edit_clock(),
                ClockRow::TimeFormat => return Vec::new(),
                ClockRow::Next => Vec::new(),
            },
            Step::InterfaceSize => {
                self.preferences.ui_scale = first_boot.ui_scale();
                vec![Effect::StoreSettings]
            }
            Step::Profile => match first_boot.profile_element() {
                ProfileElement::Name => {
                    self.ask_name();
                    return Vec::new();
                }
                ProfileElement::Picture => {
                    self.profiles.open_pictures(ProfilesPlace::Picture);
                    return Vec::new();
                }
                ProfileElement::Next => Vec::new(),
            },
            Step::Games => {
                if games_button == Some(GamesButton::PrepareDrive) {
                    first_boot.help = true;
                    self.stop_repeat();
                    return Vec::new();
                }
                Vec::new()
            }
        };
        effects.extend(first_boot.complete().map(Effect::RecordFirstBoot));
        if let Some(next) = step.next() {
            first_boot.enter_next(next, language, self.preferences.ui_scale);
        } else {
            self.first_boot = None;
            self.enter_home();
            if games_button == Some(GamesButton::Import) {
                effects.extend(self.open_import());
            }
        }
        self.stop_repeat();
        effects
    }

    /// A keeps the value edited, B gives it up.
    fn act_editor(&mut self, action: Act, repeat: bool) -> Vec<Effect> {
        match action {
            Act::Move(direction) => {
                let moved = self
                    .editor
                    .as_mut()
                    .is_some_and(|editor| editor.act(direction));
                if moved {
                    Vec::new()
                } else {
                    self.boundary(Some(direction), repeat)
                }
            }
            Act::Accept => {
                self.stop_repeat();
                self.editor
                    .take()
                    .map(|editor| Effect::SetClock(editor.command()))
                    .into_iter()
                    .collect()
            }
            Act::Back => {
                self.stop_repeat();
                self.editor = None;
                Vec::new()
            }
        }
    }

    /// A opens a region, then sets the time zone of a city and closes both
    /// lists; B goes back from the cities to the regions, then to the row.
    fn act_zone_lists(&mut self, action: Act, repeat: bool) -> Vec<Effect> {
        let Some(lists) = &mut self.zone_lists else {
            return Vec::new();
        };
        match action {
            Act::Move(direction) => {
                if lists.step(direction) {
                    Vec::new()
                } else {
                    self.boundary(Some(direction), repeat)
                }
            }
            Act::Accept => {
                let zone = lists.accept();
                self.stop_repeat();
                let Some(zone) = zone else {
                    return Vec::new();
                };
                self.zone_lists = None;
                self.chosen_zone = Some(zone.clone());
                vec![Effect::SetClock(ClockCommand::SetTimeZone(zone))]
            }
            Act::Back => {
                if !lists.back() {
                    self.zone_lists = None;
                }
                self.stop_repeat();
                Vec::new()
            }
        }
    }

    fn change_time_format(&mut self) -> Vec<Effect> {
        self.preferences.hour_cycle = Some(match self.hour_cycle() {
            HourCycle::TwentyFour => HourCycle::Twelve,
            HourCycle::Twelve => HourCycle::TwentyFour,
        });
        vec![Effect::StoreSettings]
    }

    /// Applies the next value of a row at once, but for the Screen row, whose
    /// value rests first. A value that cycles changes once per press.
    fn change_setting(&mut self, row: Option<SettingsRow>, forward: bool) -> Vec<Effect> {
        self.stop_repeat();
        match row {
            Some(SettingsRow::Screen) => {
                self.displays.step(forward, self.now_ms);
                Vec::new()
            }
            Some(SettingsRow::KeyboardLayout) => {
                let mut arrangement = self.arrangement();
                settings::cycle(&mut arrangement, &Arrangement::ALL, forward);
                self.arrange_keyboard(arrangement)
            }
            Some(SettingsRow::TimeFormat) => self.change_time_format(),
            Some(SettingsRow::WiredConnection) => self.switch_wired(),
            Some(SettingsRow::Wifi) => self.switch_wifi(),
            Some(SettingsRow::AirplaneMode) => self.switch_airplane_mode(),
            Some(SettingsRow::Bluetooth) => self.switch_bluetooth(),
            Some(SettingsRow::NewGamesPlace) => self.change_new_games_place(forward),
            Some(row) => {
                self.preferences.change(row, forward);
                if row == SettingsRow::LookForUpdates {
                    self.update.look_again();
                }
                vec![Effect::StoreSettings]
            }
            None => Vec::new(),
        }
    }

    /// A on a game, from its tile or its options panel: resumes it, or plays
    /// it once the player has told who plays. A game a previous
    /// shell left running may still be adopted: nothing starts until
    /// recovery is done.
    fn activate(&mut self, game: usize) -> Vec<Effect> {
        if self.recovering {
            Vec::new()
        } else if self.open_game() == Some(game) {
            self.resume_from_home()
        } else if !self.runs(game) {
            self.notify(NoticeKind::GameBeyondConsole, Subject::Game(game));
            Vec::new()
        } else if self.asks_for_drive(game) || self.ask_who_plays(game) {
            Vec::new()
        } else {
            self.play(game)
        }
    }

    /// Tells to connect the drive of `game`, if it is away.
    fn asks_for_drive(&mut self, game: usize) -> bool {
        let Some(drive) = self.missing_drive(game) else {
            return false;
        };
        if self.drive_damaged(drive.id) {
            self.notify(NoticeKind::GamesDriveUnreadable, Subject::GamesDrives);
        } else {
            let kind = NoticeKind::ConnectDrive(drive.model.clone());
            self.notify(kind, Subject::Game(game));
        }
        true
    }

    /// Launches `game`, once the player has agreed to close the open one.
    fn play(&mut self, game: usize) -> Vec<Effect> {
        if self.awaits_its_files(game) {
            return Vec::new();
        }
        let Some(session) = &self.session else {
            return self.start(game);
        };
        if session.stopping.is_some() {
            self.launch_after_stop(game);
            return Vec::new();
        }
        self.ask(Confirm::Switch { to: game });
        Vec::new()
    }

    /// Whether the files of `game` are being replaced, which the player is told.
    fn awaits_its_files(&mut self, game: usize) -> bool {
        let id = self.library.get(game).map(|game| game.id);
        let awaits = id.is_some_and(|id| self.is_being_installed(&id));
        if awaits {
            self.notify(NoticeKind::BeingInstalled, Subject::Game(game));
        }
        awaits
    }

    fn launch(&mut self, game: usize) {
        self.take_who_plays();
        self.screen = Screen::Launching(Launch {
            game,
            spinner: Spinner::Waiting {
                at: self.now_ms + SPINNER_AFTER_MS,
            },
            behind_home: false,
        });
    }

    /// Launches `game` once the game that is closing has ended.
    fn launch_after_stop(&mut self, game: usize) {
        if let Some(session) = &mut self.session {
            session.stopping = Some(AfterStop::Start {
                program: Program::Game(game),
                by: self.now_ms + CLOSING_WAIT_MS,
            });
        }
        self.launch(game);
    }

    fn start(&mut self, game: usize) -> Vec<Effect> {
        self.launch(game);
        self.begin(game)
    }

    /// The game starts for the current profile, once that is the one chosen. Its drive may
    /// have gone while another game closed.
    fn begin(&mut self, game: usize) -> Vec<Effect> {
        if self.asks_for_drive(game) {
            if self.is_launching(Program::Game(game)) {
                self.leave_launch();
            }
            return self.change_profile();
        }
        if !self.profiles.settled() {
            return self.change_profile();
        }
        self.session = Some(Session::new(Program::Game(game), None));
        vec![Effect::StartGame { game }]
    }

    /// The suspended game shows first and resumes once it is in front: a
    /// game is never hidden while running. It then counts as resumed, or as
    /// launched when it stayed behind home until now.
    fn resume_from_home(&mut self) -> Vec<Effect> {
        let Some(instance) = self.shown_instance() else {
            return Vec::new();
        };
        self.screen = Screen::Playing;
        let first = self.first_shown();
        let mut then = vec![Effect::ResumeGame];
        if first.is_empty() {
            then.extend(self.resumed());
        }
        self.forget_held_home();
        let mut effects = self.show_game(instance, then);
        effects.extend(first);
        effects
    }

    /// The game in front pauses, if it is not already, until
    /// [`Self::resume_if_due`] resumes it.
    fn pause_until_due(&mut self) -> Vec<Effect> {
        let effects = self.pause();
        self.resume_due = true;
        effects
    }

    /// The paused game that a sleep, a restart of the shell, the end of a
    /// controller or a critical battery left in front resumes once the
    /// console is awake, something drives it and no dialog holds it, unless
    /// what happened meanwhile took it away. So does an installer without a
    /// window, which nothing else would resume.
    fn resume_if_due(&mut self) -> Vec<Effect> {
        if self.sleep == Sleep::Asleep
            || !self.no_controller.is_driven()
            || self.dialog_holds_game()
            || !std::mem::take(&mut self.resume_due)
        {
            return Vec::new();
        }
        if self.shown_instance().is_none()
            && matches!(self.open_program(), Some(Program::Installer(_)))
        {
            return vec![Effect::ResumeGame];
        }
        if !self.screen.shows_the_game() || self.shown_instance().is_none() {
            return Vec::new();
        }
        let mut then = vec![Effect::ResumeGame];
        then.extend(self.resumed());
        match &mut self.awaited {
            Some(awaited) => {
                awaited.effects = then;
                Vec::new()
            }
            None => then,
        }
    }

    /// The open game resumes in front: its milestone. The wait before the
    /// player is told again of failing saves starts anew, since none was
    /// tried meanwhile.
    fn resumed(&mut self) -> Option<Effect> {
        if let Some(told) = &mut self.saves.told_ms {
            *told = self.now_ms;
        }
        self.session_game()
            .map(|game| Effect::Milestone(Milestone::GameResumed { game }))
    }

    /// Asks for a game to come to the front, and holds `then` until it is.
    /// A menu waiting for another foreground waits for this one instead: the
    /// compositor may never report a foreground it was asked for and then
    /// left.
    fn show_game(&mut self, instance: String, then: Vec<Effect>) -> Vec<Effect> {
        if self.menu_until.is_some() {
            self.menu_until = Some(Some(instance.clone()));
        }
        let mut effects = self.await_foreground(Some(instance.clone()), then);
        effects.push(Effect::ShowGame { instance });
        effects
    }

    /// The controllers go to the game, so a HOME still held has no release of
    /// its own.
    fn forget_held_home(&mut self) {
        self.guide_pressed_ms = None;
    }

    /// Asks for home to come to the front, and holds `then` until it is.
    fn show_home(&mut self, then: Vec<Effect>) -> Vec<Effect> {
        let mut effects = self.await_foreground(None, then);
        effects.push(Effect::ShowHome);
        effects
    }

    fn act_dialog(&mut self, action: Act, repeat: bool) -> Vec<Effect> {
        if self.request_pending() {
            return Vec::new();
        }
        let Some(dialog) = self.screen.dialog_mut() else {
            return Vec::new();
        };
        let confirm = dialog.confirm;
        match (action, dialog.focus) {
            (Act::Move(direction @ (Direction::Left | Direction::Right)), focus) => {
                match step_in(confirm.buttons(), Some(focus), direction) {
                    Some(button) => {
                        dialog.focus = button;
                        Vec::new()
                    }
                    None => self.boundary(Some(direction), repeat),
                }
            }
            (Act::Accept, DialogButton::Confirm) => self.confirm(confirm),
            (Act::Accept, DialogButton::Cancel) | (Act::Back, _) => {
                self.dismiss_dialog();
                Vec::new()
            }
            (Act::Move(direction), _) => self.boundary(Some(direction), repeat),
        }
    }

    /// Closes the dialog; focus returns to the screen under it.
    fn dismiss_dialog(&mut self) {
        if let Screen::Home { dialog, .. }
        | Screen::Settings { dialog }
        | Screen::Installer { dialog }
        | Screen::Add { dialog }
        | Screen::Import { dialog }
        | Screen::Profiles { dialog }
        | Screen::QuickAccess { dialog, .. } = &mut self.screen
        {
            *dialog = None;
        }
    }

    fn confirm(&mut self, confirm: Confirm) -> Vec<Effect> {
        match (confirm, self.screen) {
            (Confirm::Switch { to }, _) => self.switch_to(to),
            (Confirm::Close, Screen::QuickAccess { over, .. }) => self.close_from_menu(over),
            (Confirm::Close, _) => self.close_suspended(),
            (Confirm::RemoveGame { game }, _) => self.remove_game(game),
            (Confirm::GoBack { game }, _) => self.go_back(game),
            (Confirm::DeletePrevious { game }, _) => self.delete_previous(game),
            (Confirm::DeleteSave, _) => self.delete_save(),
            (Confirm::ForgetDrive { id }, _) => self.forget_drive(id),
            (Confirm::PrepareDrive, _) => self.prepare_drive(),
            (Confirm::StopImport, _) => self.stop_import(),
            (Confirm::ReplaceProgram, _) => self.replace_program(),
            (Confirm::RemoveTransfer, _) => self.remove_transfer(),
            (Confirm::OpenInstaller, _) => self.open_installer(),
            (Confirm::Install, _) => self.install(),
            (Confirm::SwitchProfile { to }, _) => self.close_and_switch(to),
            (Confirm::RemoveProfile, _) => self.remove_profile(),
            (Confirm::ForgetNetwork, _) => self.forget_network(),
            (Confirm::JoinFailed, _) => self.retry_join(),
            // It has no such button.
            (Confirm::Joining | Confirm::TypeCode, _) => Vec::new(),
            (Confirm::ForgetDevice, _) => self.forget_device(),
            (Confirm::CompareCode, _) => self.confirm_code(),
            (Confirm::Erase, _) if self.writing() => self.ask_to_wait(),
            (Confirm::Erase, _) => {
                self.pending = Some(Pending {
                    asked: Asked::Reset,
                    until_ms: None,
                    by_critical_dialog: false,
                });
                vec![Effect::RequestReset]
            }
        }
    }

    /// Stops the suspended game, then starts `game` once it has ended.
    fn switch_to(&mut self, game: usize) -> Vec<Effect> {
        // Its files may have had their turn since the question.
        if self.awaits_its_files(game) {
            self.dismiss_dialog();
            return Vec::new();
        }
        if self.session.is_none() {
            return self.start(game);
        }
        self.launch_after_stop(game);
        vec![Effect::StopGame]
    }

    /// The screen that launched a game shows again, its tile focused: the
    /// launch failed, or the game it replaces could not be closed. Quick
    /// access over the launch stays.
    fn leave_launch(&mut self) {
        self.screen = match self.screen {
            Screen::QuickAccess {
                over: MenuOver::Launching(_),
                dialog,
            } => Screen::QuickAccess {
                over: MenuOver::HOME,
                dialog,
            },
            _ => Screen::HOME,
        };
    }

    /// Gives up a launch that takes too long: the game is stopped, or not
    /// started after the game it replaces has ended. The screen that
    /// launched it shows again, its tile focused.
    fn cancel_launch(&mut self) -> Vec<Effect> {
        self.screen = Screen::HOME;
        match &mut self.session {
            Some(session) => {
                let already_stopping = session.stopping.is_some();
                session.stopping = Some(AfterStop::Home);
                if already_stopping {
                    Vec::new()
                } else {
                    vec![Effect::StopGame]
                }
            }
            None => Vec::new(),
        }
    }

    fn act_menu(&mut self, over: MenuOver, action: Act, repeat: bool) -> Vec<Effect> {
        let focused = self.menu_entry();
        match action {
            Act::Move(direction @ (Direction::Up | Direction::Down)) => {
                match step_in(&self.menu_entries(), focused, direction) {
                    Some(entry) => {
                        self.menu_entry = Some(entry);
                        Vec::new()
                    }
                    None => self.boundary(Some(direction), repeat),
                }
            }
            Act::Move(direction) => self.adjust(focused, direction, repeat),
            Act::Back | Act::Accept if self.request_pending() => Vec::new(),
            Act::Back => {
                self.close_menu(over);
                Vec::new()
            }
            Act::Accept => match focused {
                Some(MenuEntry::ChangeDisc) => {
                    self.disc_menu = self.discs().map(|discs| discs.current);
                    Vec::new()
                }
                Some(MenuEntry::Keyboard) => {
                    self.close_menu(over);
                    self.open_program_keyboard();
                    Vec::new()
                }
                Some(MenuEntry::CloseGame) => {
                    self.screen = Screen::QuickAccess {
                        over,
                        dialog: Some(Dialog::new(Confirm::Close)),
                    };
                    Vec::new()
                }
                Some(MenuEntry::AirplaneMode) => self.switch_airplane_mode(),
                Some(MenuEntry::Sleep) => self.request(PowerRequest::Sleep),
                Some(MenuEntry::Power) => {
                    self.open_power_menu();
                    Vec::new()
                }
                Some(MenuEntry::Volume | MenuEntry::Screen | MenuEntry::Brightness) | None => {
                    Vec::new()
                }
            },
        }
    }

    /// Left or right on an entry of quick access. The levels stay live while
    /// a request is pending; the choice of screens does not.
    fn adjust(
        &mut self,
        entry: Option<MenuEntry>,
        direction: Direction,
        repeat: bool,
    ) -> Vec<Effect> {
        match entry {
            Some(MenuEntry::Volume) => self.adjust_level(Level::Volume, direction, repeat),
            Some(MenuEntry::Brightness) => self.adjust_level(Level::Brightness, direction, repeat),
            Some(MenuEntry::Screen) if !self.request_pending() => {
                self.displays
                    .step(direction == Direction::Right, self.now_ms);
                self.stop_repeat();
                Vec::new()
            }
            _ => self.boundary(Some(direction), repeat),
        }
    }

    /// Left or right on the row of a level.
    fn adjust_level(&mut self, level: Level, direction: Direction, repeat: bool) -> Vec<Effect> {
        match self.step_level(level, direction == Direction::Right) {
            Some(effect) => vec![effect],
            None => self.boundary(Some(direction), repeat),
        }
    }

    /// Pauses the game in front, unless it is already, until a resume that is
    /// due. One shown but not yet resumed stays paused.
    fn pause(&mut self) -> Vec<Effect> {
        if std::mem::take(&mut self.resume_due) {
            return Vec::new();
        }
        match &mut self.awaited {
            Some(awaited) if awaited.effects.contains(&Effect::ResumeGame) => {
                awaited.effects.clear();
                Vec::new()
            }
            _ => vec![Effect::PauseGame],
        }
    }

    /// B, `quick` or a hold of HOME in the menu: what is under it takes the
    /// focus back.
    fn close_menu(&mut self, over: MenuOver) {
        self.screen = match over {
            MenuOver::Game => Screen::Playing,
            MenuOver::Home { options, dialog } => Screen::Home { options, dialog },
            MenuOver::Settings { dialog } => Screen::Settings { dialog },
            MenuOver::FirstBoot => Screen::FirstBoot,
            MenuOver::Installer { dialog } => Screen::Installer { dialog },
            MenuOver::Add { dialog } => Screen::Add { dialog },
            MenuOver::Import { dialog } => Screen::Import { dialog },
            MenuOver::Profiles { dialog } => Screen::Profiles { dialog },
            MenuOver::Launching(launch) => Screen::Launching(launch),
        };
    }

    /// The suspended game's instance, while it has a toplevel to show.
    fn shown_instance(&self) -> Option<String> {
        self.session
            .as_ref()
            .and_then(|session| session.instance.clone())
            .filter(|instance| self.mapped.contains(instance))
    }

    /// Over the game, which pauses, home shows first and the game is stopped
    /// once home is in front, the row keeping its place focused; over another
    /// screen, that screen stays as it was.
    fn close_from_menu(&mut self, over: MenuOver) -> Vec<Effect> {
        let stop = self.close_suspended();
        match over {
            MenuOver::Game => {
                let mut effects = self.pause();
                self.enter_home();
                self.menu_until = Some(None);
                effects.extend(self.show_home(stop));
                effects
            }
            MenuOver::Home { options, .. } => {
                self.who_plays = None;
                self.screen = Screen::home(Self::without_layers(options));
                stop
            }
            MenuOver::Launching(_) => stop,
            MenuOver::Settings { .. } => {
                self.screen = Screen::SETTINGS;
                stop
            }
            MenuOver::Add { .. } => {
                self.screen = Screen::Add { dialog: None };
                stop
            }
            MenuOver::Import { .. } => {
                self.screen = Screen::Import { dialog: None };
                stop
            }
            MenuOver::Profiles { .. } => {
                self.screen = Screen::Profiles { dialog: None };
                stop
            }
            MenuOver::FirstBoot => {
                self.screen = Screen::FirstBoot;
                stop
            }
            MenuOver::Installer { .. } => {
                self.screen = Screen::INSTALLER;
                stop
            }
        }
    }

    /// The player closes the suspended game; home shows, without the layers
    /// that were over it.
    fn close_suspended(&mut self) -> Vec<Effect> {
        if let Some(session) = &mut self.session {
            session.stopping = Some(AfterStop::Home);
        }
        self.screen = Screen::HOME;
        vec![Effect::StopGame]
    }

    /// The installer, or the first boot until it is done, then home.
    fn enter_first_screen(&mut self) {
        if self.installer.is_some() {
            self.screen = Screen::INSTALLER;
        } else if self.first_boot.is_some() {
            self.screen = Screen::FirstBoot;
        } else {
            self.enter_home();
        }
    }

    fn enter_home(&mut self) {
        self.who_plays = None;
        self.screen = Screen::HOME;
        self.arrange_home();
    }

    /// Readies home as the player finds it after a game: the open game, if
    /// it is launched, leads the recent row, whose first tile is focused.
    fn arrange_home(&mut self) {
        if let Some(session) = &mut self.session {
            session.leads = session.launched;
        }
        self.home.show_recent(0);
    }

    /// Holds `effects` until the compositor reports `foreground`. The
    /// foreground it replaces is no longer awaited: its effects are returned
    /// to run now.
    fn await_foreground(
        &mut self,
        foreground: Option<String>,
        effects: Vec<Effect>,
    ) -> Vec<Effect> {
        self.awaited
            .replace(Awaited {
                foreground,
                effects,
            })
            .map(|awaited| awaited.effects)
            .unwrap_or_default()
    }

    fn foreground_changed(&mut self, foreground: Option<String>) -> Vec<Effect> {
        let home_shown = foreground.is_none() && self.foreground != Some(None);
        self.foreground = Some(foreground.clone());
        let mut effects = Vec::new();
        if home_shown && self.first_screen == FirstScreen::Shown {
            effects.push(Effect::Milestone(Milestone::HomeShown));
        }
        effects.extend(self.adopt());
        if foreground.is_some() && self.screen.shows_the_game() {
            self.arrange_home();
        }
        match self
            .awaited
            .take_if(|awaited| awaited.foreground == foreground)
        {
            Some(awaited) => effects.extend(awaited.effects),
            // Home came to the front without the shell asking. While another
            // foreground is awaited, home may still be reported from an
            // earlier request.
            None if foreground.is_none()
                && self.awaited.is_none()
                && self.screen.shows_the_game() =>
            {
                effects.extend(self.game_failed(NoticeKind::DisplayFailed));
            }
            None => {}
        }
        if self.menu_until.as_ref() == Some(&foreground) {
            self.menu_until = None;
        }
        effects
    }

    /// The game's last connection to the compositor closed. The end of its
    /// unit usually follows; a unit that still runs after a while can never
    /// show again, and is stopped. A launch goes on until its unit ends.
    fn game_gone(&mut self, instance: String) -> Vec<Effect> {
        let had_window = self.mapped.remove(&instance);
        if self.session_installer().is_some() {
            if had_window {
                self.installer_hidden();
            }
            return Vec::new();
        }
        let stop_at = self.now_ms + GONE_GRACE_MS;
        let launching = self
            .open_program()
            .is_some_and(|program| self.is_launching(program));
        if let Some(session) = self.session.as_mut().filter(|session| {
            session.instance.as_ref() == Some(&instance) && session.stopping.is_none() && !launching
        }) {
            session.stopping = Some(AfterStop::Home);
            session.stop_at = Some(stop_at);
            self.leave_game(false);
        }
        Vec::new()
    }

    /// The open game can no longer be played: the shell leaves it and stops
    /// its unit, so it never runs hidden. Its end shows `notice`.
    fn game_failed(&mut self, notice: NoticeKind) -> Vec<Effect> {
        let Some(session) = self
            .session
            .as_mut()
            .filter(|session| session.stopping.is_none())
        else {
            return Vec::new();
        };
        let program = session.program;
        session.stopping = Some(AfterStop::Home);
        session.failed = Some(notice);
        self.leave_game(self.is_launching(program));
        vec![Effect::StopGame]
    }

    /// Leaves a game that ended, or that the shell stops because it failed.
    /// From a launch (`launching`), the screen that launched it shows again;
    /// from the game, home, its row first focused, and quick access over
    /// the game stays over home, without the game's entries. Elsewhere the
    /// screen stays, and a dialog about the game closes.
    fn leave_game(&mut self, launching: bool) {
        // Nothing waits for a game that is left.
        self.awaited = None;
        if matches!(self.menu_until, Some(Some(_))) {
            self.menu_until = None;
        }
        if launching {
            self.leave_launch();
        } else if self.screen.shows_the_game() {
            self.arrange_home();
            self.screen = match self.screen {
                Screen::QuickAccess { .. } => Screen::QuickAccess {
                    over: MenuOver::HOME,
                    dialog: None,
                },
                _ => Screen::HOME,
            };
        }
        // Removing a profile or another game is not about the game.
        let close_dialog = |dialog: &mut Option<Dialog>| {
            dialog.take_if(|dialog| {
                matches!(
                    dialog.confirm,
                    Confirm::Switch { .. } | Confirm::Close | Confirm::SwitchProfile { .. }
                )
            });
        };
        match &mut self.screen {
            Screen::Home { dialog, .. } | Screen::Profiles { dialog } => close_dialog(dialog),
            Screen::QuickAccess {
                over: MenuOver::Home { dialog: under, .. },
                dialog,
            }
            | Screen::QuickAccess {
                over: MenuOver::Profiles { dialog: under },
                dialog,
            } => {
                close_dialog(under);
                *dialog = None;
            }
            Screen::QuickAccess {
                over: MenuOver::Settings { .. } | MenuOver::Add { .. } | MenuOver::Import { .. },
                dialog,
            } => *dialog = None,
            Screen::Starting
            | Screen::Settings { .. }
            | Screen::Launching(_)
            | Screen::FirstBoot
            | Screen::Installer { .. }
            | Screen::Add { .. }
            | Screen::Import { .. }
            | Screen::Playing
            | Screen::QuickAccess { .. }
            | Screen::ShuttingDown => {}
        }
        self.forget_gone_entry();
    }

    /// The focused entry may have gone with what it was about: the menu then
    /// shows as if opened anew.
    fn forget_gone_entry(&mut self) {
        let entries = self.menu_entries();
        self.menu_entry.take_if(|entry| !entries.contains(entry));
    }

    /// Brings home to the front, unless it is there or on its way. What
    /// waited for another foreground is dropped.
    fn bring_home(&mut self) -> Vec<Effect> {
        let heading = match self.awaited.take() {
            Some(awaited) => Some(awaited.foreground),
            None => self.foreground.clone(),
        };
        if heading == Some(None) {
            Vec::new()
        } else {
            self.show_home(Vec::new())
        }
    }

    fn game_mapped(&mut self, instance: String) -> Vec<Effect> {
        let is_session = self
            .session
            .as_ref()
            .is_some_and(|session| session.instance.as_ref() == Some(&instance));
        self.mapped.insert(instance);
        if is_session {
            self.launched()
        } else {
            Vec::new()
        }
    }

    fn started(&mut self, instance: String) -> Vec<Effect> {
        let Some(session) = self
            .session
            .as_mut()
            .filter(|session| session.instance.is_none())
        else {
            return Vec::new();
        };
        session.instance = Some(instance.clone());
        if self.mapped.contains(&instance) {
            self.launched()
        } else {
            Vec::new()
        }
    }

    /// The launched game has mapped its first toplevel: it comes to the
    /// front, under quick access if it is open over the launch, or if the
    /// power menu or the critical battery dialog is. After HOME, it pauses
    /// behind home instead, under the menus that are open.
    fn launched(&mut self) -> Vec<Effect> {
        if self.session_installer().is_some() {
            return self.installer_opened();
        }
        let Some(launch) = self.current_launch() else {
            return Vec::new();
        };
        let Some(session) = self.session.as_mut().filter(|session| {
            session.program == Program::Game(launch.game) && session.stopping.is_none()
        }) else {
            return Vec::new();
        };
        let Some(instance) = session.instance.clone() else {
            return Vec::new();
        };
        session.launched = true;
        let menu_open = matches!(self.screen, Screen::QuickAccess { .. });
        if launch.behind_home {
            self.enter_home();
            if menu_open {
                self.screen = Screen::QuickAccess {
                    over: MenuOver::HOME,
                    dialog: None,
                };
            }
            return vec![Effect::PauseGame];
        }
        self.bring_forward(instance)
    }

    /// The program that opened comes to the front, under quick access and the layers of the
    /// system that are open.
    fn bring_forward(&mut self, instance: String) -> Vec<Effect> {
        let mut effects = self.show_game(instance, Vec::new());
        effects.extend(self.first_shown());
        if self.menu_open() {
            self.screen = Screen::MENU_OVER_GAME;
        } else {
            self.forget_held_home();
            self.screen = Screen::Playing;
        }
        effects
    }

    /// The open game comes to the front: the first time, its session starts
    /// to count as play.
    fn first_shown(&mut self) -> Vec<Effect> {
        match &mut self.session {
            Some(session) if !session.shown => {
                session.shown = true;
                match session.program {
                    Program::Game(game) => vec![
                        Effect::GameShown,
                        Effect::Milestone(Milestone::GameLaunched { game }),
                    ],
                    Program::Installer(_) => vec![Effect::Milestone(Milestone::InstallerShown)],
                }
            }
            _ => Vec::new(),
        }
    }

    /// The game a previous shell left has a picture: it was launched, and
    /// counts as shown.
    fn adopt_as_shown(&mut self) -> Vec<Effect> {
        match &mut self.session {
            Some(session) => {
                session.launched = true;
                session.shown = true;
                vec![Effect::GameShown]
            }
            None => Vec::new(),
        }
    }

    /// The supervisor told which game a previous shell left. One found while
    /// asleep pauses before the sleep goes on, and is adopted on waking.
    fn recovered(&mut self) -> Vec<Effect> {
        if self.sleep != Sleep::Asleep {
            return self.adopt();
        }
        self.recovering = false;
        match &mut self.recovered {
            Some(game) if !game.paused => {
                game.paused = true;
                vec![Effect::PauseGame]
            }
            _ => Vec::new(),
        }
    }

    /// Rebuilds the state a previous shell left, once the first screen is
    /// ready and both the recovered game and the foreground are known
    /// (`docs/design/experience.md`, recovery table). The compositor sends
    /// `game_mapped` for every mapped game before the first `foreground`.
    fn adopt(&mut self) -> Vec<Effect> {
        if self.foreground.is_none() || self.screen == Screen::Starting {
            return Vec::new();
        }
        let Some(RecoveredGame {
            game,
            instance,
            paused,
        }) = self.recovered.take()
        else {
            return Vec::new();
        };
        self.recovering = false;
        let mapped = self.mapped.contains(&instance);
        let in_front = self.foreground.as_ref() == Some(&Some(instance.clone()));
        self.session = Some(Session::new(Program::Game(game), Some(instance)));
        // A game started: the first boot was done, even if its record was lost.
        self.first_boot = None;
        self.tell_save_error();
        if self.screen == Screen::ShuttingDown {
            return self.adopt_to_stop(mapped, paused);
        }
        if !mapped {
            self.launch(game);
            return if paused {
                vec![Effect::ResumeGame]
            } else {
                Vec::new()
            };
        }
        let mut effects = self.adopt_as_shown();
        self.arrange_home();
        self.screen = match (in_front, paused) {
            (true, paused) => {
                self.resume_due = paused;
                if self.menu_open() {
                    Screen::MENU_OVER_GAME
                } else {
                    Screen::Playing
                }
            }
            (false, true) => Screen::HOME,
            (false, false) => {
                effects.push(Effect::PauseGame);
                Screen::HOME
            }
        };
        effects
    }

    /// The recovered game is only stopped, at once if it never showed;
    /// otherwise [`Shell::let_go`] stops it once home hides it.
    fn adopt_to_stop(&mut self, mapped: bool, paused: bool) -> Vec<Effect> {
        if !mapped {
            if let Some(session) = &mut self.session {
                session.stopping = Some(AfterStop::Home);
            }
            return vec![Effect::StopGame];
        }
        let mut effects = self.adopt_as_shown();
        if !paused {
            effects.push(Effect::PauseGame);
        }
        effects
    }

    fn start_failed(&mut self, exit: Option<Exit>) -> Vec<Effect> {
        let Some(session) = self.session.take() else {
            return Vec::new();
        };
        if session.stopping.is_none()
            && let Program::Game(game) = session.program
        {
            self.notify(NoticeKind::of_start(exit), Subject::Game(game));
            if self.is_launching(session.program) {
                self.leave_launch();
            }
        }
        self.follow_stop(session.stopping)
    }

    /// What waited for the end of the program that was open.
    fn follow_stop(&mut self, stopping: Option<AfterStop>) -> Vec<Effect> {
        match stopping {
            Some(AfterStop::Start {
                program: Program::Game(game),
                ..
            }) => self.begin(game),
            Some(AfterStop::Start {
                program: Program::Installer(id),
                ..
            }) => self.begin_installer(id),
            Some(AfterStop::Home) | None => self.change_profile(),
        }
    }

    /// Whether `program` is launching, under quick access or not.
    fn is_launching(&self, program: Program) -> bool {
        self.current_launch()
            .is_some_and(|launch| Program::Game(launch.game) == program)
    }

    /// The game ended; `exit` is `None` when the supervisor lost track of
    /// it. An end has the notice of the failure the shell stopped the game
    /// for, or of its exit when it ended by itself.
    fn ended(&mut self, exit: Option<Exit>) -> Vec<Effect> {
        let focused = self.recent().slot(self.home.recent_focus);
        let saves = std::mem::take(&mut self.saves);
        self.discs = None;
        let Some(session) = self.session.take() else {
            // The game a previous shell left can end before the first
            // `Foreground` lets it be adopted: there is nothing to adopt.
            if self.recovered.take().is_some() {
                self.recovering = false;
            }
            return Vec::new();
        };
        // A launch ends with its game only when the shell did not stop it:
        // a game stopped to start again launches anew.
        let launching = session.stopping.is_none() && self.is_launching(session.program);
        // The game's place in the row may change with its end: focus stays on
        // the same element.
        if let Some(Slot::Game(_)) = focused {
            self.follow_in_row(focused);
        }
        // Every other exit follows a last save that was written.
        let unsaved = match exit {
            Some(Exit::SaveFailed) => true,
            Some(Exit::Crashed(_)) | None => saves.error.is_some(),
            Some(_) => false,
        };
        let notice = match (session.stopping, session.failed) {
            (Some(_), failed) if session.stop_at.is_none() => {
                failed.or(unsaved.then_some(NoticeKind::ClosedUnsaved))
            }
            (None, _) if launching => Some(NoticeKind::of_start(exit)),
            _ => match exit.map_or(Some(NoticeKind::Crashed), NoticeKind::of) {
                Some(NoticeKind::Crashed) if unsaved => Some(NoticeKind::CrashedUnsaved),
                notice => notice,
            },
        };
        if let Some(kind) = notice
            && let Program::Game(game) = session.program
        {
            self.notify(kind, Subject::Game(game));
        }
        self.leave_game(launching);
        self.follow_stop(session.stopping)
    }

    /// Tells the player that the open game could not save, unless they were
    /// told less than [`SAVE_ERROR_EVERY_MS`] ago.
    fn tell_save_error(&mut self) {
        if let Some(game) = self.session_game()
            && let Some(error) = self.saves.error
            && self.saves.due_ms().is_some_and(|due| due <= self.now_ms)
        {
            self.saves.told_ms = Some(self.now_ms);
            self.notify(NoticeKind::NotSaved(error), Subject::Game(game));
        }
    }

    /// Tells the player of a change that failed since the engine told of the
    /// drive last.
    fn discs_changed(&mut self, discs: Discs) {
        let failed = discs.failed;
        let before = self.discs.replace(discs);
        if failed && before.is_some_and(|before| !before.failed) {
            self.tell_disc_not_changed();
        }
    }

    fn tell_disc_not_changed(&mut self) {
        if let Some(game) = self.session_game() {
            self.notify(NoticeKind::DiscNotChanged, Subject::Game(game));
        }
    }

    /// The supervisor lost track of the game and ended it; it may still
    /// show: home is brought to the front, as after a failed pause or
    /// resume.
    fn lost(&mut self) -> Vec<Effect> {
        if self.session.is_none() {
            return self.ended(None);
        }
        let mut effects = self.bring_home();
        effects.extend(self.ended(None));
        effects
    }

    /// The game's state is unknown after a failed pause, resume or change of
    /// its settings or of its disc: home shows and the game is stopped.
    fn control_failed(&mut self) -> Vec<Effect> {
        if self
            .session
            .as_ref()
            .is_none_or(|session| session.stopping.is_some())
        {
            return Vec::new();
        }
        let mut effects = self.bring_home();
        effects.extend(self.game_failed(NoticeKind::Unresponsive));
        effects
    }

    /// A suspended game that the player closed is suspended again: the stop
    /// may have thawed it. Any other has nothing to resume, and is killed.
    fn stop_failed(&mut self) -> Vec<Effect> {
        let resumable = self.shown_instance().is_some();
        let Some(session) = &mut self.session else {
            return Vec::new();
        };
        // An installer was told to end anyway.
        let Some(game) = session
            .program
            .game()
            .filter(|_| resumable && session.launched && session.failed.is_none())
        else {
            return vec![Effect::KillGame];
        };
        let after = session.stopping.take();
        self.profiles.drop_choice();
        self.notify(NoticeKind::CloseFailed, Subject::Game(game));
        if matches!(after, Some(AfterStop::Start { .. })) {
            self.leave_launch();
        }
        vec![Effect::PauseGame]
    }
}
