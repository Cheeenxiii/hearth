//! Scenario evaluation from the guest journal.
//!
//! Every compositor event is attributed to the compositor process it concerns, so the
//! verdict does not depend on the order in which the journal delivers the entries: the
//! systemd-coredump entry of a crashed compositor can arrive after the first frames of
//! its replacement.

use std::ffi::OsStr;
use std::fmt;
use std::path::Path;

use clap::ValueEnum;
use hearth_test_sega_8_bit::System;
use serde::{Serialize, Serializer};

use super::budget::Usage;
use super::journal::Entry;
use super::output::{Output, expected_primary};

/// User unit of the compositor.
pub const COMPOSITOR_UNIT: &str = "hearth-compositor.service";

/// User unit of the shell.
pub const SHELL_UNIT: &str = "hearth-shell.service";

/// User unit that reports on the machine each time the compositor starts.
const MACHINE_UNIT: &str = "hearth-machine.service";

/// User unit of the recovery client, which takes the shell's place once it has failed for good.
pub const RECOVERY_UNIT: &str = "hearth-recovery.service";

/// System unit that runs the player's session.
const SESSION_UNIT: &str = "hearth-session.service";

/// `SYSLOG_IDENTIFIER` of the compositor's journal entries.
const COMPOSITOR_IDENTIFIER: &str = "hearth-compositor";

/// Executable of the compositor, as systemd-coredump reports it in `COREDUMP_EXE`.
const COMPOSITOR_EXE: &str = "/usr/bin/hearth-compositor";

/// Start of the message the compositor logs once per output after presenting its first
/// frame; `<connector> <W>x<H>` follows.
const FIRST_FRAME_PREFIX: &str = "first-frame output=";

/// Start of the message the compositor logs when another output becomes the primary one;
/// its connector follows.
const PRIMARY_OUTPUT_PREFIX: &str = "primary-output output=";

/// `MESSAGE_ID` of the entry systemd-coredump logs for each core dump.
const COREDUMP_MESSAGE_ID: &str = "fc2e22bc6ee647b6b90729ab34a250b1";

pub const UNIT_STARTED_MESSAGE_ID: &str = "39f53479d3a045ac8e11786248231fbf";
const UNIT_FAILED_MESSAGE_ID: &str = "d9b373ed55a64feb8242e02dbe79a49c";
const UNIT_RESTART_MESSAGE_ID: &str = "5eb03494b6584870a536b337290809b3";

/// System units of the modes a boot that cannot reach the session ends in.
const EMERGENCY_UNIT: &str = "emergency.service";
const RESCUE_UNIT: &str = "rescue.service";

/// System unit that fails boot in the boot failure scenarios.
pub const FAILURE_UNIT: &str = "hearth-vm-failure.service";

/// System unit of the update scenarios that logs the version of the system, and the
/// `SYSLOG_IDENTIFIER` it logs under.
pub const VERSION_UNIT: &str = "hearth-vm-version.service";
pub const VERSION_IDENTIFIER: &str = "hearth-vm-version";

/// System unit that shows a sentence once no session can run.
const LAST_RESORT_UNIT: &str = "hearth-last-resort.service";

/// Restarts of the session that systemd schedules before that; its start limit refuses the
/// last one.
const SESSION_RESTARTS: u32 = 3;

/// System unit that waits for the first screen of a version on trial, and restarts the
/// machine when the shell fails.
const CONFIRM_UNIT: &str = "hearth-confirm-boot.service";

/// User unit of the scenarios that follow the player's data, which writes or checks it, the
/// `SYSLOG_IDENTIFIER` it logs under, and what it logs.
pub const DATA_UNIT: &str = "hearth-vm-data.service";
pub const DATA_IDENTIFIER: &str = "hearth-vm-data";
pub const DATA_WRITTEN: &str = "written";
pub const DATA_INTACT: &str = "intact";
pub const DATA_LOST: &str = "lost";

/// System unit that ends the trial of a version.
const BLESS_UNIT: &str = "systemd-bless-boot.service";

/// Attempts a new version gets (`TriesLeft=` of its kernel image).
const TRIAL_BOOTS: usize = 3;

/// Start and end of the kernel's message about a block whose hash dm-verity finds wrong.
const VERITY_PREFIX: &str = "device-mapper: verity: ";
const VERITY_CORRUPTED: &str = " is corrupted";

/// Boots ending in emergency or rescue mode that a scenario needs to prove that the
/// machine restarts.
const RESTARTED_BOOTS: usize = 2;

/// System unit of the scenarios that drive the console with a virtual gamepad, and the
/// `SYSLOG_IDENTIFIER` it logs under.
pub const GAMEPAD_UNIT: &str = "hearth-vm-gamepad.service";
const GAMEPAD_IDENTIFIER: &str = "hearth-test-gamepad";
/// What it logs to ask the harness for a television unplugged, or plugged in.
const UNPLUG_TELEVISION: &str = "unplug the television";
const PLUG_TELEVISION: &str = "plug the television in";
const UNPLUG_GAMES_DRIVE: &str = "unplug the drive for games";
const PLUG_GAMES_DRIVE: &str = "plug the drive for games in";
/// Start of what it logs to ask for a finger on a key of the on-screen keyboard; the row and
/// the column of the key follow.
const TOUCH_PREFIX: &str = "touch ";

/// `SYSLOG_IDENTIFIER`s of the shell and of the game host, and what they log as a game
/// starts, comes back to the front, and as the game host writes its save on its way out.
const SHELL_IDENTIFIER: &str = "hearth-shell";
/// The shell's `MESSAGE` when it reads the system locale, with the interface's language
/// in `LANGUAGE`.
const SYSTEM_LOCALE: &str = "system locale";
/// The shell's `MESSAGE` when nothing drives it, then when the pairing of a gamepad that
/// it paired by itself lasts, which takes a press on that gamepad.
const NO_CONTROLLER: &str = "no controller";
const GAMEPAD_KEPT: &str = "gamepad kept";
/// The language the services and install scenarios choose.
const CHOSEN_LANGUAGE: &str = "fr_FR";
const APPLYING_UPDATE: &str = "applying the update";
const UPDATED: &str = "the system is updated";
const ROLLED_BACK: &str = "the update did not start";
const ENGINE_IDENTIFIER: &str = "hearth-emu";
const WINDOWS_ENGINE_IDENTIFIER: &str = "hearth-pc";
const NATIVE_ENGINE_IDENTIFIER: &str = "hearth-native";
const GAME_LAUNCHED: &str = "game launched";
const GAME_RESUMED: &str = "game resumed";
const ENGINE_STARTING: &str = "starting";
const ENGINE_EXITING: &str = "save written; exiting";
/// The same, from the engines that keep no save of their own.
const PROGRAM_EXITING: &str = "exiting";

/// Prefix of the transient user units of games.
pub const GAME_UNIT_PREFIX: &str = "hearth-game-";

/// `MESSAGE_ID` of logind's entry about the power key held past its long press.
const POWER_KEY_LONG_PRESS_MESSAGE_ID: &str = "3e0117101eb243c1b9a50db3494ab10b";

/// Trips from the game to home and back in the round trips scenario.
pub const ROUND_TRIPS: u32 = 50;

/// Names of the pictures the virtual gamepad asks for on the way from the game to home: the game
/// first, then quick access over it, then home.
pub const GAME_PICTURE: &str = "game";
const ROUND_TRIP_PICTURES: [&str; 3] = [GAME_PICTURE, "quick-access", "home"];
/// Names of pictures it asks for in the import scenario: the games to choose from, then home.
/// The picture of what became of them differs from the first by a few words only.
pub const HOME_IMPORTED_PICTURE: &str = "home-imported";
const IMPORT_PICTURES: [&str; 3] = ["import", HOME_IMPORTED_PICTURE, "game-to-remove"];
/// The pictures it asks for in the games drive scenario that show each another screen: the
/// question before the drive is erased, then as in the import scenario.
const GAMES_DRIVE_PICTURES: [&str; 3] = ["drive-to-erase", "import", HOME_IMPORTED_PICTURE];
/// The pictures it asks for in the two screens scenario, with a button held: before the
/// television is unplugged, while it is, and once it is plugged in again.
pub const PANEL_ALONE_PICTURE: &str = "panel-alone";
const TWO_SCREENS_PICTURES: [&str; 3] = ["both-outputs", PANEL_ALONE_PICTURE, "both-outputs-again"];
/// The pictures it asks for in the two discs scenario: the games to choose from, the game with
/// its first disc, the choice of the disc over it, then the game with the second.
pub const FIRST_DISC_PICTURE: &str = "first-disc";
pub const SECOND_DISC_PICTURE: &str = "second-disc";
const TWO_DISCS_PICTURES: [&str; 4] = [
    "import",
    FIRST_DISC_PICTURE,
    "disc-menu",
    SECOND_DISC_PICTURE,
];

/// A console of the several consoles scenario, whose game is played, closed, then played again.
/// Its game fills the picture with a colour, and with another once it finds its save.
pub struct Console {
    /// Names of the pictures of the game, of which the gamepad's drive is given the first.
    pub first_picture: &'static str,
    pub again_picture: &'static str,
    pub colours: [[u8; 3]; 2],
}

/// The consoles, in the order of the titles of their games, which is that of home.
pub const CONSOLES: [Console; 2] = [
    Console {
        first_picture: "game-gear",
        again_picture: "game-gear-again",
        colours: System::GameGear.colours(),
    },
    Console {
        first_picture: "master-system",
        again_picture: "master-system-again",
        colours: System::MasterSystem.colours(),
    },
];
const SEVERAL_CONSOLES_PICTURES: [&str; 5] = [
    "import",
    CONSOLES[0].first_picture,
    CONSOLES[0].again_picture,
    CONSOLES[1].first_picture,
    CONSOLES[1].again_picture,
];

/// The pictures it asks for in the scenario of a game that fits the machine: the games to choose
/// from, home once the console refused to start one, then the details of the game it does not keep
/// up with.
const MACHINE_FIT_PICTURES: [&str; 3] = ["import", "refused", "too-slow"];

/// The pictures it asks for in the profiles scenario that show each another screen.
const PROFILES_PICTURES: [&str; 3] = ["profile-pictures", "name-by-touch", "who-plays-first"];

/// The pictures it asks for in the native game scenario that show each another screen. That of
/// the recipes of the drive differs from the page of one by a few words and a button only.
const NATIVE_GAME_PICTURES: [&str; 5] = [
    "recipe",
    "home-installed",
    "profile-pictures",
    "name-by-touch",
    "who-plays-first",
];

/// What the compositor logs when InputPlumber announces a controller, and when it
/// cannot take a controller's input away from games.
const CONTROLLER_CONNECTED: &str = "controller connected";
const INTERCEPT_MODE_REFUSED: &str = "cannot set the intercept mode";
/// What the compositor logs when a display goes.
const DISPLAY_DISCONNECTED: &str = "display disconnected";
/// What the compositor logs when it learns of a keyboard.
const KEYBOARD_CONNECTED: &str = "keyboard connected";
/// What the compositor logs when it learns a controller's button labels, the journal field
/// that holds them, and the labels of the virtual gamepad, an Xbox 360 controller.
const CONTROLLER_LABELS: &str = "controller labels";
const LABELS_FIELD: &str = "F_LABELS";
const GAMEPAD_LABELS: &str = "Xbox";

/// System unit that installs the system on the internal disk, as the guest names it.
const INSTALLER_UNIT: &str = "hearth-install@vda.service";

/// User units of the install scenario: on the medium, checks that the installer
/// refuses it; on the installed system, checks what the installation brought from there.
pub const MEDIUM_UNIT: &str = "hearth-vm-medium.service";
pub const INSTALLED_UNIT: &str = "hearth-vm-installed.service";

/// User unit of the services scenario.
pub const SERVICES_UNIT: &str = "hearth-vm-services.service";

/// User unit of the wireless scenario.
pub const WIRELESS_UNIT: &str = "hearth-vm-wireless.service";

/// User unit of the games scenario, and the `SYSLOG_IDENTIFIER` it logs its checks under.
pub const GAMES_CHECK_UNIT: &str = "hearth-vm-games.service";
pub const GAMES_CHECK_IDENTIFIER: &str = "hearth-games-check";

#[derive(Clone, Copy, PartialEq, Eq, Debug, ValueEnum, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Scenario {
    /// Every output shows a first frame at the expected size and the shell is ready. A film
    /// of the outputs shows no seam, at the start and at the power-off.
    Boot,
    /// The compositor is aborted once ready, dumps core, restarts and shows every output again.
    Crash,
    /// As `crash`, but the compositor is aborted while the shell is still starting; the
    /// session carries on.
    EarlyCrash,
    /// As `crash`, but the compositor hangs, and its watchdog aborts it.
    Hang,
    /// A boot step fails in the initrd; every boot enters emergency mode and restarts the
    /// machine, without a session.
    InitrdFailure,
    /// A boot step fails after the initrd; every boot enters emergency mode and restarts
    /// the machine, without a session.
    SystemFailure,
    /// Every boot is asked for rescue mode, which restarts the machine, without a session.
    Rescue,
    /// One sector of the system partition differs from the built image, where only
    /// dm-verity can tell; every boot enters emergency mode and restarts the machine,
    /// without a session.
    DamagedSystem,
    /// One option of the kernel command line in the kernel image differs from the built
    /// image, where only the signature can tell; the firmware refuses it and nothing starts.
    AlteredKernel,
    /// The player's session applies the update on a USB drive and restarts. The boot loader
    /// finds an unusable kernel image, as after a power cut right after the update: the
    /// installed version is back and applies the update again. The new version then shows the
    /// first screen, which ends its trial.
    Update,
    /// The player's session finds the update online, with a cable plugged in, downloads it
    /// and restarts. The new version shows the first screen, which ends its trial.
    OnlineUpdate,
    /// The player's session applies the update on a USB drive and restarts, but the shell
    /// cannot start in a version on trial; after three attempts the previous version is back,
    /// with its session.
    Rollback,
    /// As `update`, but the power is cut at a random instant of the update, again and again;
    /// the installed version is back each time with the player's data and starts the update
    /// again, which in the end succeeds.
    PowerCuts,
    /// With a gamepad alone, the player installs the system, in French, from the installation
    /// medium on a USB drive to an internal disk that held the same version; the internal
    /// disk then boots as in `boot`, from its own system partition, in French, with the first
    /// boot past its choice of the language.
    Install,
    /// The compositor boots as in `boot` from the self-test drive, on a machine whose internal
    /// disk holds the same version. The drive then holds a report on the machine and its
    /// start, and the disk is as it was.
    SelfTest,
    /// With a gamepad, the player has the console erase everything from Settings while an
    /// update is being written; the same version then boots as in `boot`, without the
    /// player's data, and the player goes through the first boot again.
    FactoryReset,
    /// The shell cannot draw, and reaches its start limit. With a gamepad, the player has the
    /// recovery client erase everything; the same version then boots as in `boot`, without
    /// the player's data, with a shell that starts, and the player goes through the first boot.
    Recovery,
    /// Neither the shell nor the recovery client can draw, so each session ends in failure.
    /// After the last one, every output shows the sentence that tells it, and the power key
    /// still powers off.
    NoSession,
    /// The compositor boots as in `boot`, a USB gamepad is plugged in, and InputPlumber
    /// hands it to the compositor, which sets its intercept mode. Whether the replayed
    /// events reach a reader is left to the scenarios that run a game or the shell.
    Controller,
    /// The compositor boots as in `boot`, and the player's session sets the time zone and
    /// the language, which the shell follows, and mounts a USB drive without a prompt,
    /// read-only, after a writable mount is refused.
    Services,
    /// The compositor boots as in `boot` on a machine without a keyboard. The shell misses a
    /// controller, pairs a Bluetooth gamepad over a simulated radio and is driven by it at its
    /// first press; over another one, the player's session joins and forgets Wi-Fi networks. That
    /// session also turns off and on a cable that is plugged in from the start, and pairs
    /// headphones, which its sound reaches.
    Wireless,
    /// The compositor boots as in `boot`, and every `hearth-games` check passes against it:
    /// game units start, pause, stop, recover and stay in their sandbox on the real image.
    Games,
    /// With a gamepad alone, the first boot is done, then the first game of the library
    /// starts and is played for ten minutes with replayed input; then the power key is held,
    /// and the game writes its save as the console powers off. The sound card must have
    /// played the game's sound.
    Play,
    /// As `play`, but the game has two screens, and the player first has the console use both
    /// the television and its own panel, from the menu. After ten minutes on both, the
    /// television is unplugged during play, then plugged in again: the same game carries on,
    /// on the panel alone, then on both.
    TwoScreens,
    /// As `play`, but instead of playing, the player goes from the game to home and back
    /// fifty times, then plays on; the same game process carries on throughout. The first
    /// trip goes through the menu that a hold of HOME opens, the others are a press of HOME
    /// out of the game and A on its tile back into it.
    RoundTrips,
    /// As `play`, but the shell is killed during play: the game carries on, the shell comes
    /// back once, and the player goes to home and back through it.
    ShellKilled,
    /// With a gamepad alone, the first boot of a console without games, in which the player
    /// chooses the language, the time zone and the time format, leads to the import of those of
    /// a USB drive. A damaged package is refused; the first of the others shows on home at once,
    /// with its cover, is played, closed from quick access, removed, and imported again from the
    /// drive, which stayed plugged in. After a restart of the console, which kept these choices,
    /// it finds its save, is played again, and ends as the console powers off.
    Import,
    /// As `import`, but a second drive is plugged in and prepared for games from Settings
    /// first, and the game goes to it. That drive is unplugged during play, which closes the
    /// game. The console restarts without it, and asks for it when the player chooses the
    /// game. Once it is back, the game finds its save and is played until the power key is
    /// held.
    GamesDrive,
    /// As `import`, but the drive holds the installer of a Windows game of several files, which
    /// draws with Direct3D: it is installed, and left for home and played on before it is
    /// closed.
    WindowsGame,
    /// As `import`, with a PlayStation game of two discs, which shows the one it reads: from
    /// quick access, the player changes to the second, and the same game carries on with it.
    /// The game has no sound and keeps no save.
    TwoDiscs,
    /// As `import`, with a game for each of several consoles: the player plays each, closes it,
    /// then plays it again, and it finds its save. The games have no sound.
    SeveralConsoles,
    /// As `import`, on a machine whose processor lacks what one of the games asks for: that game is
    /// not chosen, and does not start once imported all the same. The other, a PSP game, starts at
    /// its console's size. Played for some minutes, it is drawn larger at its next start, and still
    /// is after the restart. The player then makes its scene far too heavy, three times: it is
    /// drawn smaller, and its page says that it runs slower than it should.
    MachineFit,
    /// With a gamepad, the player gives the profile of the console a name, then adds another
    /// one, whose name a finger types on the touch screen. The first plays the game of the
    /// library, then the second, then the first again, until the power key is held. Each profile
    /// must have its own save, play time and last play date of the game.
    Profiles,
    /// As `profiles`, on a console without games: with the gamepad, the player first installs a
    /// native game from the recipe of a USB drive, which asks for a file that the drive has and
    /// prepares it. No player may find the save of the other.
    NativeGame,
    /// As `play`, but InputPlumber is killed during play: the game carries on, InputPlumber
    /// comes back with the gamepad, and the player plays on. The game then waits each time the
    /// gamepad is unplugged, and goes on once it is back; last, a trip to home and back.
    InputPlumberKilled,
}

impl fmt::Display for Scenario {
    /// Writes the name it has in the evidence, which is also the one the command line takes.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.serialize(f)
    }
}

impl Scenario {
    /// Whether the scenario plays a game until the console powers off.
    pub fn plays(self) -> bool {
        matches!(
            self,
            Self::Play
                | Self::TwoScreens
                | Self::RoundTrips
                | Self::ShellKilled
                | Self::Import
                | Self::GamesDrive
                | Self::WindowsGame
                | Self::TwoDiscs
                | Self::SeveralConsoles
                | Self::MachineFit
                | Self::Profiles
                | Self::NativeGame
                | Self::InputPlumberKilled
        )
    }

    /// Times the game is started, in the last boot of a scenario that restarts the console; every
    /// start but the last ends as the player closes the game.
    pub fn game_starts(self) -> usize {
        match self {
            Self::Profiles | Self::NativeGame => 3,
            Self::SeveralConsoles => 2 * CONSOLES.len(),
            Self::MachineFit => 4,
            _ => 1,
        }
    }

    /// Times the game is started before the scenario restarts the console; every one ends as the
    /// player closes the game.
    fn starts_before_restart(self) -> usize {
        match self {
            Self::MachineFit => 2,
            _ => 1,
        }
    }

    /// Whether its game uses too little for systemd to say how much ([`super::budget`]).
    pub fn plays_small_program(self) -> bool {
        matches!(self, Self::NativeGame)
    }

    /// Whether a finger touches the screen.
    pub fn touches(self) -> bool {
        matches!(self, Self::Profiles | Self::NativeGame)
    }

    /// Whether the game it plays is given a recording, and keeps in its save and in its sound
    /// what it saw of it.
    pub fn plays_recording(self) -> bool {
        self.plays()
            && !matches!(
                self,
                Self::TwoDiscs | Self::SeveralConsoles | Self::MachineFit
            )
    }

    /// Whether the player imports the games of a USB drive.
    pub fn imports(self) -> bool {
        matches!(
            self,
            Self::Import
                | Self::GamesDrive
                | Self::TwoDiscs
                | Self::SeveralConsoles
                | Self::MachineFit
                | Self::WindowsGame
                | Self::NativeGame
        )
    }

    /// Names of the pictures taken during the scenario that show each another screen.
    pub fn pictures(self) -> &'static [&'static str] {
        match self {
            Self::RoundTrips | Self::WindowsGame => &ROUND_TRIP_PICTURES,
            Self::Import => &IMPORT_PICTURES,
            Self::GamesDrive => &GAMES_DRIVE_PICTURES,
            Self::TwoScreens => &TWO_SCREENS_PICTURES,
            Self::TwoDiscs => &TWO_DISCS_PICTURES,
            Self::SeveralConsoles => &SEVERAL_CONSOLES_PICTURES,
            Self::MachineFit => &MACHINE_FIT_PICTURES,
            Self::Profiles => &PROFILES_PICTURES,
            Self::NativeGame => &NATIVE_GAME_PICTURES,
            _ => &[],
        }
    }

    /// Whether the outputs are filmed from the start to the power-off.
    pub fn films(self) -> bool {
        self == Self::Boot
    }

    /// Whether the scenario starts an update, and then restarts the guest.
    pub fn updates(self) -> bool {
        matches!(
            self,
            Self::Update
                | Self::OnlineUpdate
                | Self::Rollback
                | Self::PowerCuts
                | Self::FactoryReset
        )
    }

    /// Whether the television is unplugged, then plugged in again.
    pub fn unplugs_television(self) -> bool {
        self == Self::TwoScreens
    }

    /// Whether a USB drive is plugged in.
    pub fn uses_usb_drive(self) -> bool {
        (self.updates() && self != Self::OnlineUpdate)
            || self.imports()
            || self.starts_usb_drive()
            || self == Self::Services
    }

    /// Whether the firmware starts the USB drive, as the internal disk has no boot files.
    pub fn starts_usb_drive(self) -> bool {
        matches!(self, Self::Install | Self::SelfTest)
    }

    /// Whether it plays a game, restarts the console and plays that game again.
    pub fn plays_after_restart(self) -> bool {
        matches!(
            self,
            Self::Import | Self::GamesDrive | Self::MachineFit | Self::WindowsGame
        )
    }

    /// Whether the guest restarts by itself.
    pub fn restarts(self) -> bool {
        self.updates()
            || self.plays_after_restart()
            || matches!(self, Self::Install | Self::Recovery)
            || (self.ends_before_session() && self != Self::AlteredKernel)
    }

    /// Whether every boot of the scenario ends before the session, so that the guest never
    /// has a session to show or power off.
    pub fn ends_before_session(self) -> bool {
        matches!(
            self,
            Self::InitrdFailure
                | Self::SystemFailure
                | Self::Rescue
                | Self::DamagedSystem
                | Self::AlteredKernel
        )
    }
}

/// What the image is expected to find in the machine it boots on.
#[derive(Clone, Copy)]
pub struct Machine<'a> {
    pub outputs: &'a [Output],
    /// Controllers built into the machine.
    pub controllers: u32,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct FirstFrame {
    pub output: String,
    pub width: u32,
    pub height: u32,
}

/// What one compositor process showed.
#[derive(Debug, PartialEq, Eq)]
pub struct CompositorRun {
    pub pid: u32,
    pub first_frames: Vec<FirstFrame>,
    /// The connector of the primary output, once the process logged it.
    pub primary: Option<String>,
    /// A display of the machine went.
    pub display_gone: bool,
}

/// A compositor core dump reported by systemd-coredump.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct CoreDump {
    /// Process that dumped core.
    pub pid: u32,
    /// Path of the stored core file in the guest, if systemd-coredump kept one.
    pub filename: Option<String>,
}

impl CoreDump {
    /// Name of the stored core file, as exported from the guest's core dump directory.
    pub fn file_name(&self) -> Option<&OsStr> {
        Path::new(self.filename.as_deref()?).file_name()
    }
}

/// What the journal reported of the latest boot, and of each boot in `boots`.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Observations {
    /// Compositor processes that showed a first frame, in order of first appearance.
    pub runs: Vec<CompositorRun>,
    /// Compositor core dumps, in order of arrival.
    pub core_dumps: Vec<CoreDump>,
    /// What the user manager reported of the compositor unit.
    pub compositor_unit: UnitEvents,
    /// What the user manager reported of the shell unit.
    pub shell_unit: UnitEvents,
    /// How the report on the machine ended since the compositor last started, as for
    /// `services`.
    pub machine_report: Option<bool>,
    /// The user manager began to start the recovery client.
    pub recovery_started: bool,
    /// Times the system manager restarted the whole session.
    pub session_restarts: u32,
    /// What the system manager reported in each boot, in order of first entry.
    pub boots: Vec<Boot>,
    /// Results of the `hearth-games` checks.
    pub games: GameChecks,
    /// Controllers the compositor saw connected.
    pub controllers_connected: u32,
    /// The compositor learnt that a controller has the virtual gamepad's button labels.
    pub gamepad_labels: bool,
    /// Times the compositor could not set a controller's intercept mode.
    pub intercept_mode_refusals: u32,
    pub gamepad: GamepadReplay,
    /// How the services scenario's unit ended: `Some(true)` once it finished, `Some(false)`
    /// if it failed.
    pub services: Option<bool>,
    /// The same for the wireless scenario's unit.
    pub wireless: Option<bool>,
    pub first_controller: FirstController,
    /// The language the shell last took from the system locale.
    pub language: Option<String>,
    /// The shell changed to the language the services scenario chose.
    pub language_followed: bool,
    /// The same for the install scenario's unit of the installed system.
    pub installed: Option<bool>,
    /// The shell started to apply the update.
    pub update_started: bool,
    /// The firmware refused to start the kernel image.
    pub kernel_refused: bool,
    pub play: Play,
    pub usage: Usage,
    /// Boot ids seen, in order.
    boot_ids: Vec<String>,
}

/// How the shell comes to its first controller when nothing else drives it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum FirstController {
    #[default]
    NotMissed,
    Missed,
    /// The shell paired it, and it was pressed.
    Kept,
}

/// What the shell, the game host and logind reported of play.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Play {
    pub games_launched: usize,
    pub games_resumed: u32,
    /// Game host processes that started, in order.
    pub engines: Vec<u32>,
    /// Game host processes that wrote their save and exited before the power key was
    /// held, then after it.
    pub exits_in_play: Vec<u32>,
    pub exits_at_power_off: Vec<u32>,
    /// logind saw the power key held past its long press.
    pub power_off: bool,
    /// A game unit failed.
    pub game_unit_failed: bool,
}

impl Play {
    fn record(&mut self, entry: &Entry) -> bool {
        let is_game = |unit: Option<&str>| unit.is_some_and(|u| u.starts_with(GAME_UNIT_PREFIX));
        let unit = entry.text("_SYSTEMD_USER_UNIT");
        let identifier = entry.text("SYSLOG_IDENTIFIER");
        let message = entry.text("MESSAGE");
        let message_id = entry.text("MESSAGE_ID");
        if unit == Some(SHELL_UNIT) && identifier == Some(SHELL_IDENTIFIER) {
            match message {
                Some(GAME_LAUNCHED) => self.games_launched += 1,
                Some(GAME_RESUMED) => self.games_resumed += 1,
                _ => return false,
            }
        } else if is_game(unit)
            && let Some(exiting) = match identifier {
                Some(ENGINE_IDENTIFIER) => Some(ENGINE_EXITING),
                Some(WINDOWS_ENGINE_IDENTIFIER | NATIVE_ENGINE_IDENTIFIER) => Some(PROGRAM_EXITING),
                _ => None,
            }
        {
            let pid = entry.text("_PID").and_then(|pid| pid.parse::<u32>().ok());
            match message {
                Some(ENGINE_STARTING) => self.engines.extend(pid),
                Some(message) if message == exiting && self.power_off => {
                    self.exits_at_power_off.extend(pid)
                }
                Some(message) if message == exiting => self.exits_in_play.extend(pid),
                _ => return false,
            }
        } else if message_id == Some(POWER_KEY_LONG_PRESS_MESSAGE_ID) {
            self.power_off = true;
        } else if is_game(entry.text("USER_UNIT")) && message_id == Some(UNIT_FAILED_MESSAGE_ID) {
            self.game_unit_failed = true;
        } else {
            return false;
        }
        true
    }

    /// Fails on what must not happen during play, in which the game is started `starts` times:
    /// a failed game unit, a last game host that exited, or more game hosts than starts.
    fn failure(&self, starts: usize) -> Option<String> {
        if self.game_unit_failed {
            return Some("a game unit failed".to_owned());
        }
        if let Some(pid) = self.exits_in_play.get(starts - 1) {
            return Some(format!("game host {pid} exited during play"));
        }
        (self.engines.len() > starts).then(|| {
            format!(
                "{} game host processes started, expected {starts}",
                self.engines.len()
            )
        })
    }

    /// Checks, once the guest powered off, that each of `starts` game hosts wrote its save and
    /// exited, the last one after the power key was held.
    pub fn check_power_off(&self, starts: usize) -> Option<String> {
        if let Some(failure) = self.failure(starts) {
            return Some(failure);
        }
        if !self.power_off {
            return Some("logind did not report the power key's long press".to_owned());
        }
        match (self.engines.as_slice(), self.exits_at_power_off.as_slice()) {
            ([closed @ .., engine], [exited])
                if engine == exited && closed == self.exits_in_play =>
            {
                None
            }
            _ => Some(format!(
                "a game host did not write its save: started {:?}, exited {:?}, then {:?} as the \
                 console powered off",
                self.engines, self.exits_in_play, self.exits_at_power_off
            )),
        }
    }
}

/// What the user manager reported of a `Type=notify` user unit.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct UnitEvents {
    /// Times the unit started, that is signalled readiness.
    pub starts: u32,
    pub failures: u32,
    /// Times the user manager scheduled a restart.
    pub restarts: u32,
}

impl UnitEvents {
    /// Counts the user manager's entry about `unit`, if `entry` is one.
    fn record(&mut self, unit: &str, entry: &Entry) -> bool {
        if entry.text("USER_UNIT") != Some(unit) {
            return false;
        }
        match entry.text("MESSAGE_ID") {
            Some(UNIT_STARTED_MESSAGE_ID) if entry.text("JOB_RESULT") == Some("done") => {
                self.starts += 1;
            }
            Some(UNIT_FAILED_MESSAGE_ID) => self.failures += 1,
            Some(UNIT_RESTART_MESSAGE_ID) => self.restarts += 1,
            _ => {}
        }
        true
    }
}

/// How the replay of the controller scenario went.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct GamepadReplay {
    pub done: bool,
    pub failed: bool,
}

/// What the system manager reported in one boot.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Boot {
    pub id: String,
    /// The boot failure scenarios' unit failed.
    pub injected_failure: bool,
    /// dm-verity refused to read a block of the system partition.
    pub damage_detected: bool,
    pub emergency_mode: bool,
    pub rescue_mode: bool,
    /// Version of the system, in the update scenarios.
    pub version: Option<String>,
    /// The version ended its trial.
    pub confirmed: bool,
    /// The version on trial was refused because its shell failed.
    pub refused: bool,
    /// The shell told the player how the trial of an update ended.
    pub told: Option<Trial>,
    /// What became of the player's data, in the power cuts scenario.
    pub data: Option<PlayerData>,
    /// Whether the installer refused the medium it runs from, in the install scenario.
    pub medium_refused: Option<bool>,
    /// The system was installed on the internal disk.
    pub installed: bool,
    /// The sentence shows that no session can run.
    pub last_resort: bool,
}

/// How the trial of an update ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Trial {
    Updated,
    RolledBack,
}

/// What the power cuts scenario's unit reports of the player's data in one boot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PlayerData {
    Written,
    Intact,
    Lost,
}

/// What the `hearth-games` checks logged: `check=<name> result=pass|fail|blocked[ detail=…]`
/// per check, then `done passed=<n> failed=<n> blocked=<n>`, or `error detail=…` if the run
/// could not go on.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct GameChecks {
    pub passed: Vec<String>,
    /// Checks that failed or were blocked, with their log line.
    pub not_passed: Vec<String>,
    /// The `done` line's counts: passed, failed, blocked.
    pub done: Option<(u32, u32, u32)>,
    /// The run's `error` line, or the failure of its unit.
    pub error: Option<String>,
}

impl GameChecks {
    fn record(&mut self, message: &str) {
        if let Some(check) = message.strip_prefix("check=") {
            let mut fields = check.split(' ');
            let name = fields.next().unwrap_or_default();
            match fields.next() {
                Some("result=pass") => self.passed.push(name.to_owned()),
                _ => self.not_passed.push(message.to_owned()),
            }
        } else if let Some(counts) = message.strip_prefix("done ") {
            match done_counts(counts) {
                Some(counts) => self.done = Some(counts),
                None => {
                    self.error
                        .get_or_insert_with(|| format!("unreadable line {message:?}"));
                }
            }
        } else if message.starts_with("error ") {
            self.error.get_or_insert_with(|| message.to_owned());
        }
    }

    fn verdict(&self) -> Verdict {
        if let Some(error) = &self.error {
            return Verdict::Failed(format!("game unit checks: {error}"));
        }
        if let Some(line) = self.not_passed.first() {
            return Verdict::Failed(format!("game unit check did not pass: {line}"));
        }
        match self.done {
            None => Verdict::Pending,
            Some((passed, 0, 0))
                if passed > 0 && u32::try_from(self.passed.len()) == Ok(passed) =>
            {
                Verdict::Passed
            }
            Some((passed, failed, blocked)) => Verdict::Failed(format!(
                "game unit checks done with passed={passed} failed={failed} blocked={blocked}, \
                 {} passes logged",
                self.passed.len()
            )),
        }
    }
}

/// Parses `passed=<n> failed=<n> blocked=<n>`.
fn done_counts(counts: &str) -> Option<(u32, u32, u32)> {
    let mut values = counts.split(' ').map(|field| field.split_once('='));
    let mut count = |key: &str| match values.next()? {
        Some((name, value)) if name == key => value.parse().ok(),
        _ => None,
    };
    let counts = (count("passed")?, count("failed")?, count("blocked")?);
    values.next().is_none().then_some(counts)
}

impl Observations {
    /// Id of the latest boot.
    pub fn boot_id(&self) -> Option<&str> {
        self.boot_ids.last().map(String::as_str)
    }

    /// Takes note of `entry` if it reports an event that a scenario depends on.
    pub fn record(&mut self, entry: &Entry) {
        if let Some(boot_id) = entry.text("_BOOT_ID")
            && !self.boot_ids.iter().any(|id| id == boot_id)
        {
            self.boot_ids.push(boot_id.to_owned());
            *self = Self {
                boots: std::mem::take(&mut self.boots),
                boot_ids: std::mem::take(&mut self.boot_ids),
                usage: std::mem::take(&mut self.usage).after_restart(),
                ..Self::default()
            };
        }
        self.usage.record(entry);
        if self.play.record(entry) {
            return;
        }
        if let Some((pid, frame)) = first_frame(entry) {
            self.run(pid).first_frames.push(frame);
        } else if let Some((pid, connector)) = primary_output(entry) {
            self.run(pid).primary = Some(connector);
        } else if let Some(pid) = display_disconnected(entry) {
            self.run(pid).display_gone = true;
        } else if let Some(core_dump) = compositor_core_dump(entry) {
            self.core_dumps.push(core_dump);
        } else if session_restarted(entry) {
            self.session_restarts += 1;
        } else if let Some((boot_id, event)) = system_event(entry) {
            let index = match self.boots.iter().position(|boot| boot.id == boot_id) {
                Some(index) => index,
                None => {
                    self.boots.push(Boot {
                        id: boot_id.to_owned(),
                        injected_failure: false,
                        damage_detected: false,
                        emergency_mode: false,
                        rescue_mode: false,
                        version: None,
                        confirmed: false,
                        refused: false,
                        told: None,
                        data: None,
                        medium_refused: None,
                        installed: false,
                        last_resort: false,
                    });
                    self.boots.len() - 1
                }
            };
            let boot = &mut self.boots[index];
            match event {
                SystemEvent::InjectedFailure => boot.injected_failure = true,
                SystemEvent::DamageDetected => boot.damage_detected = true,
                SystemEvent::EmergencyMode => boot.emergency_mode = true,
                SystemEvent::RescueMode => boot.rescue_mode = true,
                SystemEvent::Version(version) => boot.version = Some(version.to_owned()),
                SystemEvent::Confirmed => boot.confirmed = true,
                SystemEvent::Refused => boot.refused = true,
                SystemEvent::Told(trial) => boot.told = Some(trial),
                SystemEvent::Data(data) => boot.data = Some(data),
                SystemEvent::MediumRefused(refused) => {
                    boot.medium_refused.get_or_insert(refused);
                }
                SystemEvent::Installed => boot.installed = true,
                SystemEvent::LastResort => boot.last_resort = true,
            }
        } else if let Some(message) = compositor_message(entry) {
            if message == CONTROLLER_CONNECTED {
                self.controllers_connected += 1;
            } else if message == INTERCEPT_MODE_REFUSED {
                self.intercept_mode_refusals += 1;
            } else if message == CONTROLLER_LABELS {
                self.gamepad_labels |= entry.text(LABELS_FIELD) == Some(GAMEPAD_LABELS);
            }
        } else if let Some(event) = gamepad_event(entry) {
            match event {
                GamepadEvent::Done => self.gamepad.done = true,
                GamepadEvent::Failed => self.gamepad.failed = true,
            }
        } else if let Some(finished) = unit_end(SERVICES_UNIT, entry) {
            self.services.get_or_insert(finished);
        } else if let Some(finished) = unit_end(WIRELESS_UNIT, entry) {
            self.wireless.get_or_insert(finished);
        } else if let Some(language) = shell_language(entry) {
            let before = self.language.replace(language.to_owned());
            self.language_followed |=
                language == CHOSEN_LANGUAGE && before.is_some_and(|before| before != language);
        } else if shell_message(entry) == Some(NO_CONTROLLER) {
            self.first_controller = FirstController::Missed;
        } else if shell_message(entry) == Some(GAMEPAD_KEPT) {
            if self.first_controller == FirstController::Missed {
                self.first_controller = FirstController::Kept;
            }
        } else if let Some(finished) = unit_end(INSTALLED_UNIT, entry) {
            self.installed.get_or_insert(finished);
        } else if update_started(entry) {
            self.update_started = true;
        } else if let Some(message) = games_check_message(entry) {
            self.games.record(message);
        } else if games_check_failed(entry) {
            self.games
                .error
                .get_or_insert_with(|| format!("{GAMES_CHECK_UNIT} failed"));
        } else if entry.text("USER_UNIT") == Some(RECOVERY_UNIT) {
            self.recovery_started = true;
        } else if let Some(finished) = unit_end(MACHINE_UNIT, entry) {
            self.machine_report = Some(finished);
        } else if self.compositor_unit.record(COMPOSITOR_UNIT, entry) {
            if unit_end(COMPOSITOR_UNIT, entry) == Some(true) {
                self.machine_report = None;
            }
        } else {
            self.shell_unit.record(SHELL_UNIT, entry);
        }
    }

    /// The run of the compositor process `pid`, begun by its first entry.
    fn run(&mut self, pid: u32) -> &mut CompositorRun {
        let index = match self.runs.iter().position(|run| run.pid == pid) {
            Some(index) => index,
            None => {
                self.runs.push(CompositorRun {
                    pid,
                    first_frames: Vec::new(),
                    primary: None,
                    display_gone: false,
                });
                self.runs.len() - 1
            }
        };
        &mut self.runs[index]
    }

    /// Processes that showed every output, in order of first appearance.
    ///
    /// Fails if a process showed a first frame on an unknown output or at the wrong size,
    /// or showed every output with another primary than the VM's displays call for. One that
    /// lost a display is complete once the primary is back.
    fn complete_runs(&self, outputs: &[Output]) -> Result<Vec<u32>, String> {
        let mut complete = Vec::new();
        for run in &self.runs {
            if check_run(outputs, run)
                .map_err(|reason| format!("compositor process {}: {reason}", run.pid))?
            {
                complete.push(run.pid);
            }
        }
        Ok(complete)
    }
}

/// Serializes compositor runs as an object from process id to first frames, keeping the
/// order of first appearance.
pub fn serialize_runs<S: Serializer>(
    runs: &[CompositorRun],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_map(
        runs.iter()
            .map(|run| (run.pid.to_string(), &run.first_frames)),
    )
}

#[derive(PartialEq, Eq, Debug)]
pub enum Verdict {
    Pending,
    Passed,
    Failed(String),
}

/// The verdict of a scenario that passes once `boot` passes and `unit` finished, given how
/// that unit ended so far.
fn boot_and_unit(
    machine: Machine<'_>,
    observations: &Observations,
    unit: &str,
    finished: Option<bool>,
) -> Verdict {
    if finished == Some(false) {
        return Verdict::Failed(format!("{unit} failed"));
    }
    match evaluate(Scenario::Boot, machine, observations) {
        Verdict::Passed if finished.is_none() => Verdict::Pending,
        verdict => verdict,
    }
}

/// Decides `scenario` from the observations so far.
///
/// - Boot passes once one compositor process showed every output and the user manager
///   reported the compositor and shell units started, with no other compositor process,
///   core dump, or failure, restart or second start of either unit, and once the report on
///   the machine is written and the compositor saw every controller built into the machine.
///   It fails if that report does. Self-test passes as Boot does.
/// - Crash passes once a process P1 showed every output and dumped core, and a later
///   process P2 showed every output, with each unit started twice, failed and restarted
///   at most once, and no third process: the shell, which loses its compositor, comes
///   back once with it. Both processes see every controller built into the machine, and the
///   report on the machine is written again after P2 started. A core
///   dump of a process that had not shown every output fails: a dead process logs no more
///   frames. Hang is decided as Crash, and early crash too, except that the shell starts
///   once: it was not ready yet when the compositor died.
/// - Initrd and system failure pass once two boots each logged the failure of the
///   injected unit and entered emergency mode; rescue passes once two boots entered
///   rescue mode; damaged system passes once two boots each logged a block that dm-verity
///   refused and entered emergency mode. All four fail if a compositor process starts.
/// - Altered kernel passes once the firmware refused the kernel image. It fails if a
///   system starts.
/// - Update passes once the installed version applied the update, and the new version, in
///   the next boot, ended its trial and passes as Boot does; rollback once the new version
///   booted three times without ending its trial, and the installed one then passes as Boot
///   does. Both fail if the update cannot be applied or on any other sequence of versions.
/// - Power cuts passes once the installed version booted any number of times and the new
///   version once, ended its trial and passes as Boot does, with the player's data intact
///   in every boot after the first. It fails as Update does.
/// - Install passes once the medium installed the system in the first boot, after it refused
///   to install it on itself, and the second passes as Boot does, in the language chosen in
///   the first, with the state that the first gave the installer. It fails on a third boot,
///   or if a unit of the scenario fails.
/// - Factory reset passes once the installed version booted twice, each time without the
///   player's data, and in the second boot, which passes as Boot does, the gamepad's drive
///   is done with the first boot. It fails if the drive does.
/// - Controller passes once Boot passes, the virtual gamepad replayed its recording and
///   the compositor saw a controller connected and one with the gamepad's button labels,
///   which the image's udev hwdb gives it; it fails if the replay fails or the
///   compositor cannot set a controller's intercept mode.
/// - Services passes once Boot passes, its unit finished and the shell took the language it
///   chose; it fails if the unit failed.
/// - Wireless passes as Boot does, once its unit finished, the compositor saw the gamepad
///   connected, and the shell, which had missed a controller, kept it.
/// - Games passes once the compositor booted as in Boot, with the shell masked, and the
///   game unit checks logged `done` with every check passed; it fails on any failed or
///   blocked check, an `error` line, a failure of the checks' unit or a shell start.
/// - Play, two screens, round trips, shell killed, two discs and InputPlumber killed pass
///   once the session is up, one game was launched in one game host process, the gamepad's
///   drive is done and the game was resumed as often as the scenario goes home; the shell
///   starts twice in shell killed, and the television is the primary output again in two
///   screens. They fail if the drive or a game unit fails, or the game host exits during play.
///   Profiles and several consoles pass the same way, with more starts of a game and an exit
///   after each but the last.
/// - Import, machine fit and Windows game pass once the gamepad's drive closed the game and
///   restarted the guest, and the second boot passes as Play does. They fail in the first boot if
///   a game unit fails, the game is launched more often than the scenario starts it, or the
///   session fails as in Play. Machine fit starts the game twice in the first boot, and four
///   times in the second, with an exit after each of the first three.
/// - No session passes once the sentence shows, after the restarts that the session is
///   allowed.
///
/// All fail on a first frame on an output the VM does not have or at the wrong size, if the
/// session as a whole restarts, but in no session, and, but for two screens, if the
/// compositor loses a display.
/// A passing verdict holds only for the entries seen so far: the caller keeps watching
/// for a while and decides again.
pub fn evaluate(scenario: Scenario, machine: Machine<'_>, observations: &Observations) -> Verdict {
    let complete = match observations.complete_runs(machine.outputs) {
        Ok(complete) => complete,
        Err(reason) => return Verdict::Failed(reason),
    };
    if scenario != Scenario::NoSession && observations.session_restarts > 0 {
        return Verdict::Failed("the whole session restarted".to_owned());
    }
    if !scenario.unplugs_television() && observations.runs.iter().any(|run| run.display_gone) {
        return Verdict::Failed("the compositor lost a display".to_owned());
    }
    match scenario {
        Scenario::Games => match session(machine, observations, &complete, 0) {
            Verdict::Passed => observations.games.verdict(),
            Verdict::Pending => match observations.games.verdict() {
                failed @ Verdict::Failed(_) => failed,
                _ => Verdict::Pending,
            },
            failed @ Verdict::Failed(_) => failed,
        },
        Scenario::Controller => {
            if observations.gamepad.failed {
                return Verdict::Failed(format!("{GAMEPAD_UNIT} failed"));
            }
            if observations.intercept_mode_refusals > 0 {
                return Verdict::Failed(
                    "the compositor could not set a controller's intercept mode".to_owned(),
                );
            }
            match evaluate(Scenario::Boot, machine, observations) {
                Verdict::Passed
                    if observations.gamepad.done
                        && observations.controllers_connected > 0
                        && observations.gamepad_labels =>
                {
                    Verdict::Passed
                }
                Verdict::Passed | Verdict::Pending => Verdict::Pending,
                failed @ Verdict::Failed(_) => failed,
            }
        }
        Scenario::Install => {
            let failures = [
                (GAMEPAD_UNIT, observations.gamepad.failed),
                (INSTALLED_UNIT, observations.installed == Some(false)),
            ];
            if let Some((unit, _)) = failures.into_iter().find(|&(_, failed)| failed) {
                return Verdict::Failed(format!("{unit} failed"));
            }
            match (
                observations.boot_ids.as_slice(),
                observations.boots.as_slice(),
            ) {
                ([] | [_], _) => Verdict::Pending,
                // The medium's unit is logged as started on the installed system too, where
                // its condition skips it.
                ([medium, _], [first, others @ ..])
                    if first.id == *medium
                        && first.installed
                        && first.medium_refused == Some(true)
                        && !others.iter().any(|boot| boot.installed) =>
                {
                    let in_french = observations.language.as_deref() == Some(CHOSEN_LANGUAGE);
                    match session(machine, observations, &complete, 1) {
                        Verdict::Passed if observations.installed.is_none() || !in_french => {
                            Verdict::Pending
                        }
                        verdict => verdict,
                    }
                }
                (boots, _) => Verdict::Failed(format!(
                    "the guest booted {} without one installation in the first, on another disk \
                     than the medium",
                    times(boots.len() as u32)
                )),
            }
        }
        Scenario::Services => {
            match boot_and_unit(machine, observations, SERVICES_UNIT, observations.services) {
                Verdict::Passed if !observations.language_followed => Verdict::Pending,
                verdict => verdict,
            }
        }
        Scenario::Wireless => {
            match boot_and_unit(machine, observations, WIRELESS_UNIT, observations.wireless) {
                Verdict::Passed
                    if observations.first_controller != FirstController::Kept
                        || observations.controllers_connected <= machine.controllers =>
                {
                    Verdict::Pending
                }
                verdict => verdict,
            }
        }
        Scenario::Boot | Scenario::SelfTest => session(machine, observations, &complete, 1),
        Scenario::NoSession => match observations.boots.as_slice() {
            [.., boot] if boot.last_resort => match observations.session_restarts {
                SESSION_RESTARTS => Verdict::Passed,
                restarts => Verdict::Failed(format!("the session restarted {}", times(restarts))),
            },
            _ => Verdict::Pending,
        },
        Scenario::FactoryReset | Scenario::Recovery => {
            if observations.gamepad.failed {
                return Verdict::Failed(format!("{GAMEPAD_UNIT} failed"));
            }
            match reset(observations) {
                Verdict::Passed if !observations.gamepad.done => Verdict::Pending,
                Verdict::Passed => session(machine, observations, &complete, 1),
                verdict => verdict,
            }
        }
        Scenario::Update | Scenario::OnlineUpdate | Scenario::Rollback | Scenario::PowerCuts => {
            if observations.gamepad.failed {
                return Verdict::Failed(format!("{GAMEPAD_UNIT} failed"));
            }
            let update = match scenario {
                Scenario::PowerCuts => interrupted(observations),
                _ => trial(scenario, &observations.boots),
            };
            match update {
                Verdict::Passed => session(machine, observations, &complete, 1),
                other => other,
            }
        }
        Scenario::Play
        | Scenario::TwoScreens
        | Scenario::RoundTrips
        | Scenario::ShellKilled
        | Scenario::Import
        | Scenario::GamesDrive
        | Scenario::WindowsGame
        | Scenario::TwoDiscs
        | Scenario::SeveralConsoles
        | Scenario::MachineFit
        | Scenario::Profiles
        | Scenario::NativeGame
        | Scenario::InputPlumberKilled => {
            if observations.gamepad.failed {
                return Verdict::Failed(format!("{GAMEPAD_UNIT} failed"));
            }
            let play = &observations.play;
            if scenario.plays_after_restart() {
                match observations.boot_ids.len() {
                    0 | 1 => {
                        let starts = scenario.starts_before_restart();
                        return closed_before_restart(machine, observations, &complete, starts);
                    }
                    2 => {}
                    boots => {
                        return Verdict::Failed(format!(
                            "the guest booted {}",
                            times(boots as u32)
                        ));
                    }
                }
            }
            let starts = scenario.game_starts();
            if let Some(failure) = play.failure(starts) {
                return Verdict::Failed(failure);
            }
            if play.games_launched > starts {
                return Verdict::Failed(format!(
                    "the game was launched more than {}",
                    times(starts as u32)
                ));
            }
            let shell_starts = if scenario == Scenario::ShellKilled {
                2
            } else {
                1
            };
            match session(machine, observations, &complete, shell_starts) {
                Verdict::Passed => {
                    let resumed = match scenario {
                        Scenario::RoundTrips => ROUND_TRIPS,
                        Scenario::ShellKilled | Scenario::InputPlumberKilled => 1,
                        _ => 0,
                    };
                    if observations.gamepad.done
                        && play.games_launched == starts
                        && play.engines.len() == starts
                        && play.games_resumed >= resumed
                    {
                        Verdict::Passed
                    } else {
                        Verdict::Pending
                    }
                }
                other => other,
            }
        }
        Scenario::InitrdFailure
        | Scenario::SystemFailure
        | Scenario::Rescue
        | Scenario::DamagedSystem => {
            if let Some(run) = observations.runs.first() {
                return Verdict::Failed(format!(
                    "compositor process {} started: boot reached the session",
                    run.pid
                ));
            }
            let restarted = observations
                .boots
                .iter()
                .filter(|boot| match scenario {
                    Scenario::Rescue => boot.rescue_mode,
                    Scenario::DamagedSystem => boot.damage_detected && boot.emergency_mode,
                    _ => boot.injected_failure && boot.emergency_mode,
                })
                .count();
            if restarted >= RESTARTED_BOOTS {
                Verdict::Passed
            } else {
                Verdict::Pending
            }
        }
        Scenario::AlteredKernel => {
            if !observations.boot_ids.is_empty() {
                Verdict::Failed("the altered kernel image started".to_owned())
            } else if observations.kernel_refused {
                Verdict::Passed
            } else {
                Verdict::Pending
            }
        }
        Scenario::Crash | Scenario::EarlyCrash | Scenario::Hang => {
            let shell_starts = if scenario == Scenario::EarlyCrash {
                1
            } else {
                2
            };
            let (compositor, shell) = (&observations.compositor_unit, &observations.shell_unit);
            for (unit, events) in [(COMPOSITOR_UNIT, compositor), (SHELL_UNIT, shell)] {
                if events.failures > 1 || events.restarts > 1 {
                    return Verdict::Failed(format!("{unit} failed or restarted more than once"));
                }
            }
            for (unit, events, starts) in [
                (COMPOSITOR_UNIT, compositor, 2),
                (SHELL_UNIT, shell, shell_starts),
            ] {
                if events.starts > starts {
                    return Verdict::Failed(format!("{unit} started more than {}", times(starts)));
                }
            }
            if observations.recovery_started {
                return Verdict::Failed(RECOVERY_STARTED.to_owned());
            }
            if observations.runs.len() > 2 {
                return Verdict::Failed("the compositor started more than twice".to_owned());
            }
            match observations.core_dumps.as_slice() {
                [] => Verdict::Pending,
                [core_dump] => {
                    let Some(position) = complete.iter().position(|&pid| pid == core_dump.pid)
                    else {
                        return Verdict::Failed(format!(
                            "compositor process {} dumped core before showing every output",
                            core_dump.pid
                        ));
                    };
                    if position + 1 < complete.len()
                        && compositor.starts == 2
                        && shell.starts == shell_starts
                        && observations.controllers_connected >= 2 * machine.controllers
                    {
                        reported(observations)
                    } else {
                        Verdict::Pending
                    }
                }
                _ => Verdict::Failed("the compositor dumped core more than once".to_owned()),
            }
        }
    }
}

/// Decides the boots of the update scenarios. In update: the installed version twice, as the
/// first update is lost, then the new one with its trial ended. In online update: each once.
/// In rollback: the installed
/// version, then the new one as often as its trial allows, before the installed one is back.
/// The last boot tells the player which it is.
fn trial(scenario: Scenario, boots: &[Boot]) -> Verdict {
    let versions: Vec<&str> = boots
        .iter()
        .filter_map(|boot| boot.version.as_deref())
        .collect();
    let Some(&installed) = versions.first() else {
        return Verdict::Pending;
    };
    let lost = usize::from(scenario == Scenario::Update);
    let Some(&new) = versions.iter().find(|&&version| version != installed) else {
        return if versions.len() > lost + 1 {
            Verdict::Failed("the update never starts".to_owned())
        } else {
            Verdict::Pending
        };
    };
    let expected = if scenario == Scenario::Rollback {
        [&[installed][..], &[new; TRIAL_BOOTS], &[installed]].concat()
    } else {
        [&[installed][..], &vec![installed; lost], &[new]].concat()
    };
    if !expected.starts_with(&versions) {
        return Verdict::Failed(format!("the guest booted the versions {versions:?}"));
    }
    let confirmed = boots.iter().any(|boot| boot.confirmed);
    if confirmed && scenario == Scenario::Rollback {
        return Verdict::Failed(format!("version {new} ended its trial without a shell"));
    }
    if versions != expected {
        return Verdict::Pending;
    }
    if scenario == Scenario::Rollback {
        let refused = boots.iter().filter(|boot| boot.refused).count();
        if refused != TRIAL_BOOTS {
            return Verdict::Failed(format!(
                "{refused} of {TRIAL_BOOTS} attempts ended with the failure of the shell"
            ));
        }
    } else if !confirmed {
        return Verdict::Pending;
    }
    let expected = if scenario == Scenario::Rollback {
        Trial::RolledBack
    } else {
        Trial::Updated
    };
    match boots.last().and_then(|boot| boot.told) {
        Some(told) if told == expected => Verdict::Passed,
        Some(told) => Verdict::Failed(format!("the shell told the player {told:?}")),
        None => Verdict::Pending,
    }
}

/// Decides the boots of the power cuts scenario: the installed version, as often as the
/// power is cut, then the new one, which ends its trial. Every boot reaches the session. The
/// player's data is written once, in the first boot, and must be intact in every other.
fn interrupted(observations: &Observations) -> Verdict {
    let boots = &observations.boots;
    for (index, boot) in boots.iter().enumerate() {
        if boot.emergency_mode || boot.damage_detected || boot.refused {
            return Verdict::Failed(format!("boot {} did not reach the session", index + 1));
        }
        let intact = match boot.data {
            Some(PlayerData::Written) => index == 0,
            Some(PlayerData::Intact) => index > 0,
            Some(PlayerData::Lost) => false,
            None => index + 1 == boots.len(),
        };
        if !intact {
            return Verdict::Failed(format!("the player's data was lost in boot {}", index + 1));
        }
    }
    let versions: Vec<&str> = boots
        .iter()
        .filter_map(|boot| boot.version.as_deref())
        .collect();
    let mut changes = versions.clone();
    changes.dedup();
    let last = match (changes.as_slice(), boots.last()) {
        ([] | [_], _) | (_, None) => return Verdict::Pending,
        ([_, new], Some(last))
            if versions.iter().filter(|version| version == &new).count() == 1 =>
        {
            last
        }
        _ => return Verdict::Failed(format!("the guest booted the versions {versions:?}")),
    };
    if !last.confirmed || last.data.is_none() {
        return Verdict::Pending;
    }
    let silent = observations.boot_ids.len() - boots.len();
    if silent > 0 {
        return Verdict::Failed(format!("{silent} boots did not reach the session"));
    }
    Verdict::Passed
}

/// Decides the boots of the scenarios that erase everything: the installed version twice, without the
/// player's data each time.
fn reset(observations: &Observations) -> Verdict {
    match observations.boots.as_slice() {
        _ if observations.boot_ids.len() > 2 => {
            Verdict::Failed("the guest booted more than twice".to_owned())
        }
        [.., boot] if boot.emergency_mode => {
            Verdict::Failed("a boot did not reach the session".to_owned())
        }
        [first, second] => match (&second.version, second.data) {
            (Some(version), _) if first.version.as_ref() != Some(version) => Verdict::Failed(
                format!("the guest booted the version {version} after the reset"),
            ),
            (_, Some(PlayerData::Intact | PlayerData::Lost)) => {
                Verdict::Failed("the player's data outlived the reset".to_owned())
            }
            (Some(_), Some(PlayerData::Written)) if first.data == Some(PlayerData::Written) => {
                Verdict::Passed
            }
            _ => Verdict::Pending,
        },
        _ => Verdict::Pending,
    }
}

/// Decides a session in which one compositor process showed every output, saw the
/// machine's own controllers and started once, and the shell started `shell_starts` times,
/// each start after the first following one failure and one restart, and the report on the
/// machine was written; nothing else may fail, restart or dump core. A session without the shell has `shell_starts` 0.
fn session(
    machine: Machine<'_>,
    observations: &Observations,
    complete: &[u32],
    shell_starts: u32,
) -> Verdict {
    if let Some(core_dump) = observations.core_dumps.first() {
        return Verdict::Failed(format!("compositor process {} dumped core", core_dump.pid));
    }
    let (compositor, shell) = (&observations.compositor_unit, &observations.shell_unit);
    for (unit, events, starts) in [
        (COMPOSITOR_UNIT, compositor, 1),
        (SHELL_UNIT, shell, shell_starts),
    ] {
        let allowed = starts.saturating_sub(1);
        if events.failures > allowed || events.restarts > allowed {
            return Verdict::Failed(format!("{unit} failed or restarted"));
        }
        if events.starts > starts {
            return Verdict::Failed(match starts {
                0 => format!("{unit} started"),
                _ => format!("{unit} started more than {}", times(starts)),
            });
        }
    }
    if observations.recovery_started {
        return Verdict::Failed(RECOVERY_STARTED.to_owned());
    }
    if observations.runs.len() > 1 {
        return Verdict::Failed("the compositor started more than once".to_owned());
    }
    if complete.is_empty()
        || compositor.starts == 0
        || shell.starts < shell_starts
        || observations.controllers_connected < machine.controllers
    {
        Verdict::Pending
    } else {
        reported(observations)
    }
}

/// Decides the report on the machine that follows the compositor's last start.
fn reported(observations: &Observations) -> Verdict {
    match observations.machine_report {
        None => Verdict::Pending,
        Some(true) => Verdict::Passed,
        Some(false) => Verdict::Failed(format!("{MACHINE_UNIT} failed")),
    }
}

/// Judges the boot in which the gamepad's drive closes the game, then restarts the guest: it
/// never passes, since the next boot decides.
fn closed_before_restart(
    machine: Machine<'_>,
    observations: &Observations,
    complete: &[u32],
    starts: usize,
) -> Verdict {
    let play = &observations.play;
    if play.game_unit_failed {
        return Verdict::Failed("a game unit failed".to_owned());
    }
    if play.games_launched > starts || play.engines.len() > starts {
        return Verdict::Failed(format!(
            "the game was launched more than {}",
            times(starts as u32)
        ));
    }
    match session(machine, observations, complete, 1) {
        Verdict::Passed => Verdict::Pending,
        other => other,
    }
}

const RECOVERY_STARTED: &str = "hearth-recovery.service started for a shell that restarts";

fn times(count: u32) -> String {
    match count {
        1 => "once".to_owned(),
        2 => "twice".to_owned(),
        _ => format!("{count} times"),
    }
}

/// Checks the first frames and the primary output of one compositor process against
/// the expected outputs, and reports whether every output was shown.
fn check_run(outputs: &[Output], run: &CompositorRun) -> Result<bool, String> {
    let frames = &run.first_frames;
    if let Some(phantom) = frames.iter().find(|frame| {
        !outputs
            .iter()
            .any(|output| output.connector == frame.output)
    }) {
        return Err(format!(
            "first frame on output {}, which the VM does not have",
            phantom.output
        ));
    }
    let mut shown = 0;
    for output in outputs {
        let expected = output.logical_size();
        let mut frames = frames
            .iter()
            .filter(|frame| frame.output == output.connector)
            .peekable();
        if frames.peek().is_some() {
            shown += 1;
        }
        if let Some(frame) = frames.find(|frame| (frame.width, frame.height) != expected) {
            return Err(format!(
                "output {} showed its first frame at {}x{}, expected {}x{}",
                output.connector, frame.width, frame.height, expected.0, expected.1
            ));
        }
    }
    let complete = shown == outputs.len();
    let primary = expected_primary(outputs).map(|output| &output.connector);
    if complete && run.primary.as_ref() != primary {
        if run.display_gone {
            return Ok(false);
        }
        return Err(format!(
            "the primary output is {:?}, expected {primary:?}",
            run.primary
        ));
    }
    Ok(complete)
}

/// The compositor process and first frame of an entry of the compositor unit whose whole
/// message is `first-frame output=<connector> <W>x<H>`.
fn first_frame(entry: &Entry) -> Option<(u32, FirstFrame)> {
    let message = compositor_message(entry)?.strip_prefix(FIRST_FRAME_PREFIX)?;
    let pid = entry.text("_PID")?.parse().ok()?;
    let (output, size) = message.split_once(' ')?;
    let (width, height) = size.split_once('x')?;
    if output.is_empty() || output.contains(char::is_whitespace) {
        return None;
    }
    let frame = FirstFrame {
        output: output.to_owned(),
        width: dimension(width)?,
        height: dimension(height)?,
    };
    Some((pid, frame))
}

/// The compositor process and connector of an entry of the compositor unit whose whole
/// message is `primary-output output=<connector>`.
fn primary_output(entry: &Entry) -> Option<(u32, String)> {
    let connector = compositor_message(entry)?.strip_prefix(PRIMARY_OUTPUT_PREFIX)?;
    let pid = entry.text("_PID")?.parse().ok()?;
    Some((pid, connector.to_owned()))
}

/// The compositor process of an entry of the compositor unit about a display that went.
fn display_disconnected(entry: &Entry) -> Option<u32> {
    if compositor_message(entry)? != DISPLAY_DISCONNECTED {
        return None;
    }
    entry.text("_PID")?.parse().ok()
}

/// Parses a size in pixels written as plain decimal digits.
fn dimension(digits: &str) -> Option<u32> {
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// The core dump reported by a systemd-coredump entry for the compositor executable.
///
/// systemd-coredump always sets `COREDUMP_PID`.
fn compositor_core_dump(entry: &Entry) -> Option<CoreDump> {
    if entry.text("MESSAGE_ID")? != COREDUMP_MESSAGE_ID
        || entry.text("COREDUMP_EXE")? != COMPOSITOR_EXE
    {
        return None;
    }
    Some(CoreDump {
        pid: entry.text("COREDUMP_PID")?.parse().ok()?,
        filename: entry.text("COREDUMP_FILENAME").map(str::to_owned),
    })
}

#[derive(Debug, PartialEq, Eq)]
enum SystemEvent<'a> {
    InjectedFailure,
    DamageDetected,
    EmergencyMode,
    RescueMode,
    Version(&'a str),
    Confirmed,
    Refused,
    Told(Trial),
    Data(PlayerData),
    MediumRefused(bool),
    Installed,
    LastResort,
}

/// The boot id and event of an entry in which the kernel reports a block that dm-verity
/// refused, the version unit logs the version, the shell tells how a trial ended, the data
/// unit reports on the data, the unit of the installation medium ended, or the system manager
/// reports that the injected unit failed, that emergency or rescue mode started, that the
/// system was installed, that a trial ended or its attempt failed, or that no session can run.
fn system_event(entry: &Entry) -> Option<(&str, SystemEvent<'_>)> {
    if entry.text("_SYSTEMD_UNIT") == Some(VERSION_UNIT)
        && entry.text("SYSLOG_IDENTIFIER") == Some(VERSION_IDENTIFIER)
    {
        let version = SystemEvent::Version(entry.text("MESSAGE")?);
        return Some((entry.text("_BOOT_ID")?, version));
    }
    if from_shell(entry) {
        let trial = match entry.text("MESSAGE")? {
            UPDATED => Trial::Updated,
            ROLLED_BACK => Trial::RolledBack,
            _ => return None,
        };
        return Some((entry.text("_BOOT_ID")?, SystemEvent::Told(trial)));
    }
    // journald cannot always tell the unit of a process that logs one line and exits.
    if entry.text("SYSLOG_IDENTIFIER") == Some(DATA_IDENTIFIER) {
        let data = match entry.text("MESSAGE")? {
            DATA_WRITTEN => PlayerData::Written,
            DATA_INTACT => PlayerData::Intact,
            DATA_LOST => PlayerData::Lost,
            _ => return None,
        };
        return Some((entry.text("_BOOT_ID")?, SystemEvent::Data(data)));
    }
    if entry.text("_TRANSPORT") == Some("kernel") {
        let message = entry.text("MESSAGE")?;
        return (message.starts_with(VERITY_PREFIX) && message.ends_with(VERITY_CORRUPTED))
            .then_some((entry.text("_BOOT_ID")?, SystemEvent::DamageDetected));
    }
    if let Some(refused) = unit_end(MEDIUM_UNIT, entry) {
        return Some((entry.text("_BOOT_ID")?, SystemEvent::MediumRefused(refused)));
    }
    if entry.text("_PID")? != "1" {
        return None;
    }
    let started = entry.text("MESSAGE_ID")? == UNIT_STARTED_MESSAGE_ID
        && entry.text("JOB_RESULT") == Some("done");
    let failed = entry.text("MESSAGE_ID")? == UNIT_FAILED_MESSAGE_ID;
    let event = match entry.text("UNIT")? {
        FAILURE_UNIT if failed => SystemEvent::InjectedFailure,
        EMERGENCY_UNIT if started => SystemEvent::EmergencyMode,
        RESCUE_UNIT if started => SystemEvent::RescueMode,
        INSTALLER_UNIT if started => SystemEvent::Installed,
        BLESS_UNIT if started => SystemEvent::Confirmed,
        LAST_RESORT_UNIT if started => SystemEvent::LastResort,
        CONFIRM_UNIT if failed => SystemEvent::Refused,
        _ => return None,
    };
    Some((entry.text("_BOOT_ID")?, event))
}

/// Whether `entry` reports that the shell starts to apply the update.
fn update_started(entry: &Entry) -> bool {
    from_shell(entry) && entry.text("MESSAGE") == Some(APPLYING_UPDATE)
}

fn from_shell(entry: &Entry) -> bool {
    entry.text("_SYSTEMD_USER_UNIT") == Some(SHELL_UNIT)
        && entry.text("SYSLOG_IDENTIFIER") == Some(SHELL_IDENTIFIER)
}

/// Whether `entry` is the system manager's about restarting the session's unit.
fn session_restarted(entry: &Entry) -> bool {
    entry.text("_PID") == Some("1")
        && entry.text("UNIT") == Some(SESSION_UNIT)
        && entry.text("MESSAGE_ID") == Some(UNIT_RESTART_MESSAGE_ID)
}

/// The message of an entry the compositor logged.
fn compositor_message(entry: &Entry) -> Option<&str> {
    if entry.text("_SYSTEMD_USER_UNIT")? != COMPOSITOR_UNIT
        || entry.text("SYSLOG_IDENTIFIER")? != COMPOSITOR_IDENTIFIER
    {
        return None;
    }
    entry.text("MESSAGE")
}

/// Whether the boot loader wrote to the console that the firmware refused a kernel image.
pub fn refuses_kernel(console: &str) -> bool {
    console
        .lines()
        .any(|line| line.contains(r"\EFI\Linux\hearth_") && line.contains("Access denied"))
}

/// Whether the compositor reports a keyboard in `entry`.
pub fn connects_keyboard(entry: &Entry) -> bool {
    entry.text("SYSLOG_IDENTIFIER") == Some(COMPOSITOR_IDENTIFIER)
        && entry.text("MESSAGE") == Some(KEYBOARD_CONNECTED)
}

/// What the virtual gamepad asks of the harness.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request<'a> {
    /// `capture <name>`: a picture of the screen, named so. The gamepad holds the screen until
    /// the harness has taken the picture.
    Capture(&'a str),
    /// `unplug the television`
    UnplugTelevision,
    /// `plug the television in`
    PlugTelevision,
    /// `unplug the drive for games`
    UnplugGamesDrive,
    /// `plug the drive for games in`
    PlugGamesDrive,
    /// `touch <row> <column>`: a finger on that key of the on-screen keyboard. The gamepad waits
    /// until the finger has left it.
    Touch { row: u8, column: u8 },
}

impl fmt::Display for Request<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Capture(name) => write!(f, "take the picture {name}"),
            Self::UnplugTelevision => f.write_str(UNPLUG_TELEVISION),
            Self::PlugTelevision => f.write_str(PLUG_TELEVISION),
            Self::UnplugGamesDrive => f.write_str(UNPLUG_GAMES_DRIVE),
            Self::PlugGamesDrive => f.write_str(PLUG_GAMES_DRIVE),
            Self::Touch { row, column } => write!(f, "{TOUCH_PREFIX}{row} {column}"),
        }
    }
}

/// The request in `entry`, if the virtual gamepad makes one.
pub fn request(entry: &Entry) -> Option<Request<'_>> {
    if entry.text("_SYSTEMD_UNIT")? != GAMEPAD_UNIT
        || entry.text("SYSLOG_IDENTIFIER")? != GAMEPAD_IDENTIFIER
    {
        return None;
    }
    match entry.text("MESSAGE")? {
        UNPLUG_TELEVISION => Some(Request::UnplugTelevision),
        PLUG_TELEVISION => Some(Request::PlugTelevision),
        UNPLUG_GAMES_DRIVE => Some(Request::UnplugGamesDrive),
        PLUG_GAMES_DRIVE => Some(Request::PlugGamesDrive),
        message if let Some(key) = message.strip_prefix(TOUCH_PREFIX) => {
            let (row, column) = key.split_once(' ')?;
            Some(Request::Touch {
                row: row.parse().ok()?,
                column: column.parse().ok()?,
            })
        }
        message => {
            let name = message.strip_prefix("capture ")?;
            name.bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte == b'-')
                .then_some(Request::Capture(name))
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum GamepadEvent {
    Done,
    Failed,
}

/// What an entry reports of the virtual gamepad's replay: its end, or the failure of
/// its unit.
fn gamepad_event(entry: &Entry) -> Option<GamepadEvent> {
    if entry.text("_SYSTEMD_UNIT") == Some(GAMEPAD_UNIT)
        && entry.text("SYSLOG_IDENTIFIER") == Some(GAMEPAD_IDENTIFIER)
        && entry.text("MESSAGE") == Some("done")
    {
        return Some(GamepadEvent::Done);
    }
    (entry.text("_PID")? == "1"
        && entry.text("UNIT")? == GAMEPAD_UNIT
        && entry.text("MESSAGE_ID")? == UNIT_FAILED_MESSAGE_ID)
        .then_some(GamepadEvent::Failed)
}

/// Whether an entry reports that the user manager finished the oneshot unit `unit` (`true`)
/// or that the unit failed (`false`).
fn unit_end(unit: &str, entry: &Entry) -> Option<bool> {
    if entry.text("USER_UNIT")? != unit {
        return None;
    }
    match entry.text("MESSAGE_ID")? {
        UNIT_STARTED_MESSAGE_ID => Some(entry.text("JOB_RESULT")? == "done"),
        UNIT_FAILED_MESSAGE_ID => Some(false),
        _ => None,
    }
}

/// The language an entry reports that the shell took from the system locale.
fn shell_language(entry: &Entry) -> Option<&str> {
    if shell_message(entry)? != SYSTEM_LOCALE {
        return None;
    }
    entry.text("LANGUAGE")
}

/// The message of an entry logged by the shell.
fn shell_message(entry: &Entry) -> Option<&str> {
    if entry.text("_SYSTEMD_USER_UNIT")? != SHELL_UNIT
        || entry.text("SYSLOG_IDENTIFIER")? != SHELL_IDENTIFIER
    {
        return None;
    }
    entry.text("MESSAGE")
}

/// The message of an entry logged by the game unit checks.
fn games_check_message(entry: &Entry) -> Option<&str> {
    if entry.text("_SYSTEMD_USER_UNIT")? != GAMES_CHECK_UNIT
        || entry.text("SYSLOG_IDENTIFIER")? != GAMES_CHECK_IDENTIFIER
    {
        return None;
    }
    entry.text("MESSAGE")
}

/// Whether `entry` is the user manager reporting that the checks' unit failed.
fn games_check_failed(entry: &Entry) -> bool {
    entry.text("USER_UNIT") == Some(GAMES_CHECK_UNIT)
        && entry.text("MESSAGE_ID") == Some(UNIT_FAILED_MESSAGE_ID)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm::journal::entry;
    use crate::vm::output::parse;
    use clap::builder::PossibleValue;

    const P1: &str = "812";
    const P2: &str = "990";

    fn compositor(pid: &str, message: &str) -> Entry {
        entry(&[
            ("_SYSTEMD_USER_UNIT", COMPOSITOR_UNIT),
            ("SYSLOG_IDENTIFIER", COMPOSITOR_IDENTIFIER),
            ("_PID", pid),
            ("MESSAGE", message),
        ])
    }

    fn frame_1(pid: &str) -> Entry {
        compositor(pid, "first-frame output=Virtual-1 1280x800")
    }

    fn frame_2(pid: &str) -> Entry {
        compositor(pid, "first-frame output=Virtual-2 1024x768")
    }

    fn core_dump(exe: &str, pid: &str) -> Entry {
        let message = format!("Process {pid} (hearth-composit) of user 1000 dumped core.");
        let filename = format!("/var/lib/systemd/coredump/core.hearth-composit.1000.b.{pid}.1.zst");
        entry(&[
            ("SYSLOG_IDENTIFIER", "systemd-coredump"),
            ("MESSAGE_ID", COREDUMP_MESSAGE_ID),
            ("MESSAGE", &message),
            ("COREDUMP_PID", pid),
            ("COREDUMP_EXE", exe),
            ("COREDUMP_FILENAME", &filename),
        ])
    }

    fn compositor_dump(pid: &str) -> Entry {
        core_dump(COMPOSITOR_EXE, pid)
    }

    fn unit_event(unit: &str, message_id: &str, job_result: &str) -> Entry {
        entry(&[
            ("_SYSTEMD_USER_UNIT", "init.scope"),
            ("USER_UNIT", unit),
            ("MESSAGE_ID", message_id),
            ("JOB_RESULT", job_result),
        ])
    }

    fn started() -> Entry {
        unit_event(COMPOSITOR_UNIT, UNIT_STARTED_MESSAGE_ID, "done")
    }

    fn failed() -> Entry {
        unit_event(COMPOSITOR_UNIT, UNIT_FAILED_MESSAGE_ID, "")
    }

    fn restarted() -> Entry {
        unit_event(COMPOSITOR_UNIT, UNIT_RESTART_MESSAGE_ID, "")
    }

    fn shell_started() -> Entry {
        unit_event(SHELL_UNIT, UNIT_STARTED_MESSAGE_ID, "done")
    }

    fn shell_failed() -> Entry {
        unit_event(SHELL_UNIT, UNIT_FAILED_MESSAGE_ID, "")
    }

    fn shell_restarted() -> Entry {
        unit_event(SHELL_UNIT, UNIT_RESTART_MESSAGE_ID, "")
    }

    fn boot(entries: &[Entry]) -> Verdict {
        evaluate(Scenario::Boot, machine(&outputs()), &observe(entries))
    }

    /// The observations of `entries`, in which every compositor process that logs no
    /// primary output has the first one, and the machine is reported on unless they say how
    /// that ended.
    fn observe(entries: &[Entry]) -> Observations {
        let mut observations = Observations::default();
        for entry in entries {
            observations.record(entry);
        }
        for run in &mut observations.runs {
            run.primary.get_or_insert_with(|| "Virtual-1".to_owned());
        }
        observations.machine_report.get_or_insert(true);
        observations
    }

    /// A machine without a controller of its own.
    fn machine(outputs: &[Output]) -> Machine<'_> {
        Machine {
            outputs,
            controllers: 0,
        }
    }

    fn outputs() -> [Output; 2] {
        [parse("Virtual-1=1280x800"), parse("Virtual-2=1024x768")]
    }

    fn crash(entries: &[Entry]) -> Verdict {
        evaluate(Scenario::Crash, machine(&outputs()), &observe(entries))
    }

    fn games(entries: &[Entry]) -> Verdict {
        evaluate(Scenario::Games, machine(&outputs()), &observe(entries))
    }

    fn check(message: &str) -> Entry {
        entry(&[
            ("_SYSTEMD_USER_UNIT", GAMES_CHECK_UNIT),
            ("SYSLOG_IDENTIFIER", GAMES_CHECK_IDENTIFIER),
            ("MESSAGE", message),
        ])
    }

    /// `entries` after a boot of the games scenario, whose shell is masked.
    fn booted_without_shell(entries: Vec<Entry>) -> Vec<Entry> {
        let mut booted = vec![frame_1(P1), frame_2(P1), started()];
        booted.extend(entries);
        booted
    }

    /// `entries` after a boot that passes.
    fn after_boot(entries: Vec<Entry>) -> Vec<Entry> {
        let mut booted = vec![frame_1(P1), frame_2(P1), started(), shell_started()];
        booted.extend(entries);
        booted
    }

    #[test]
    fn the_gamepad_s_drive_asks_for_every_picture_of_the_consoles() {
        let asked: Vec<String> = CONSOLES
            .iter()
            .flat_map(|console| {
                let first = console.first_picture;
                [first.to_owned(), format!("{first}-again")]
            })
            .collect();
        let named: Vec<_> = CONSOLES
            .iter()
            .flat_map(|console| [console.first_picture, console.again_picture])
            .collect();
        assert_eq!(named, asked);
        assert_eq!(SEVERAL_CONSOLES_PICTURES[1..], asked);
    }

    #[test]
    fn games_passes_once_booted_and_every_check_passed() {
        let checks = || {
            vec![
                check("check=start result=pass"),
                check("check=pause result=pass"),
                check("done passed=2 failed=0 blocked=0"),
            ]
        };
        assert_eq!(games(&checks()), Verdict::Pending);
        assert_eq!(games(&booted_without_shell(Vec::new())), Verdict::Pending);
        assert_eq!(games(&booted_without_shell(checks())), Verdict::Passed);
        let mut with_shell = checks();
        with_shell.push(shell_started());
        assert!(matches!(
            games(&booted_without_shell(with_shell)),
            Verdict::Failed(reason) if reason == "hearth-shell.service started"
        ));
    }

    #[test]
    fn games_fails_on_a_check_that_did_not_pass() {
        for line in [
            "check=pause result=fail detail=state running",
            "check=pause result=blocked",
        ] {
            assert!(matches!(
                games(&[check(line)]),
                Verdict::Failed(reason) if reason.contains(line)
            ));
        }
    }

    #[test]
    fn games_fails_on_counts_that_disagree_with_the_checks_logged() {
        for done in [
            "done passed=2 failed=0 blocked=0",
            "done passed=0 failed=0 blocked=0",
            "done passed=1 failed=1 blocked=0",
        ] {
            let entries = booted_without_shell(vec![check("check=start result=pass"), check(done)]);
            assert!(matches!(games(&entries), Verdict::Failed(_)), "{done}");
        }
        let entries = booted_without_shell(vec![check("done passed=1")]);
        assert!(matches!(
            games(&entries),
            Verdict::Failed(reason) if reason.contains("unreadable line")
        ));
    }

    #[test]
    fn games_fails_on_an_error_or_a_failed_checks_unit() {
        let unit_failed = entry(&[
            ("_SYSTEMD_USER_UNIT", "init.scope"),
            ("USER_UNIT", GAMES_CHECK_UNIT),
            ("MESSAGE_ID", UNIT_FAILED_MESSAGE_ID),
        ]);
        assert!(matches!(
            games(&[check("error detail=no compositor")]),
            Verdict::Failed(reason) if reason.contains("no compositor")
        ));
        assert!(matches!(
            games(&[unit_failed]),
            Verdict::Failed(reason) if reason.contains("hearth-vm-games.service failed")
        ));
    }

    #[test]
    fn games_ignores_lines_from_other_units() {
        let elsewhere = entry(&[
            ("_SYSTEMD_USER_UNIT", "hearth-game-1.service"),
            ("SYSLOG_IDENTIFIER", GAMES_CHECK_IDENTIFIER),
            ("MESSAGE", "check=start result=fail"),
        ]);
        assert_eq!(games(&[elsewhere]), Verdict::Pending);
    }

    #[test]
    fn parses_first_frame_messages() {
        assert_eq!(
            first_frame(&frame_1(P1)),
            Some((
                812,
                FirstFrame {
                    output: "Virtual-1".to_owned(),
                    width: 1280,
                    height: 800,
                }
            ))
        );
        for message in [
            "first-frame output=Virtual-1",
            "first-frame output=Virtual-1 1280x800 extra",
            "first-frame output=Virtual-1 1280x800\n",
            "first-frame output= 1280x800",
            "first-frame output=Virtual-1 +1280x800",
            "first-frame output=Virtual-1 1280x",
            "INFO first-frame output=Virtual-1 1280x800",
        ] {
            assert_eq!(first_frame(&compositor(P1, message)), None, "{message:?}");
        }
    }

    #[test]
    fn first_frames_come_from_a_compositor_process() {
        let message = "first-frame output=Virtual-1 1280x800";
        for fields in [
            [
                ("_SYSTEMD_USER_UNIT", COMPOSITOR_UNIT),
                ("SYSLOG_IDENTIFIER", "hearth-shell"),
                ("_PID", P1),
            ],
            [
                ("_SYSTEMD_USER_UNIT", "hearth-shell.service"),
                ("SYSLOG_IDENTIFIER", COMPOSITOR_IDENTIFIER),
                ("_PID", P1),
            ],
            [
                ("_SYSTEMD_USER_UNIT", COMPOSITOR_UNIT),
                ("SYSLOG_IDENTIFIER", COMPOSITOR_IDENTIFIER),
                ("_PID", "x"),
            ],
        ] {
            let entry = entry(&[fields[0], fields[1], fields[2], ("MESSAGE", message)]);
            assert_eq!(first_frame(&entry), None, "{fields:?}");
        }
    }

    /// Serializes runs as the summary does.
    struct SerializeRuns<'a>(&'a [CompositorRun]);

    impl Serialize for SerializeRuns<'_> {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            serialize_runs(self.0, serializer)
        }
    }

    #[test]
    fn groups_first_frames_by_process() {
        let observations = observe(&[frame_1(P2), frame_1(P1), frame_2(P2)]);
        let pids: Vec<u32> = observations.runs.iter().map(|run| run.pid).collect();
        assert_eq!(pids, [990, 812]);
        assert_eq!(observations.runs[0].first_frames.len(), 2);
        let json = serde_json::to_value(SerializeRuns(&observations.runs)).ok();
        assert_eq!(
            json,
            Some(serde_json::json!({
                "990": [
                    { "output": "Virtual-1", "width": 1280, "height": 800 },
                    { "output": "Virtual-2", "width": 1024, "height": 768 },
                ],
                "812": [{ "output": "Virtual-1", "width": 1280, "height": 800 }],
            }))
        );
    }

    #[test]
    fn boot_passes_once_every_output_is_shown_and_both_units_started() {
        assert_eq!(boot(&[frame_1(P1)]), Verdict::Pending);
        assert_eq!(
            boot(&[frame_1(P1), started(), shell_started()]),
            Verdict::Pending
        );
        assert_eq!(boot(&[frame_1(P1), frame_2(P1)]), Verdict::Pending);
        assert_eq!(
            boot(&[frame_1(P1), frame_2(P1), started()]),
            Verdict::Pending
        );
        assert_eq!(
            boot(&[frame_1(P1), frame_2(P1), started(), shell_started()]),
            Verdict::Passed
        );
    }

    #[test]
    fn the_machine_is_reported_on_after_each_start_of_the_compositor() {
        let reported = || unit_event(MACHINE_UNIT, UNIT_STARTED_MESSAGE_ID, "done");
        let failed_report = unit_event(MACHINE_UNIT, UNIT_FAILED_MESSAGE_ID, "");
        let report = |entries: Vec<Entry>| {
            let mut observations = Observations::default();
            for entry in &entries {
                observations.record(entry);
            }
            super::reported(&observations)
        };
        assert_eq!(report(vec![started()]), Verdict::Pending);
        assert_eq!(report(vec![started(), reported()]), Verdict::Passed);
        assert_eq!(
            report(vec![
                started(),
                reported(),
                failed(),
                restarted(),
                started()
            ]),
            Verdict::Pending
        );
        assert!(matches!(
            boot(&after_boot(vec![failed_report])),
            Verdict::Failed(reason) if reason == "hearth-machine.service failed"
        ));
    }

    #[test]
    fn boot_ignores_a_start_job_that_did_not_succeed() {
        let timed_out = unit_event(COMPOSITOR_UNIT, UNIT_STARTED_MESSAGE_ID, "timeout");
        assert_eq!(
            boot(&[frame_1(P1), frame_2(P1), timed_out]),
            Verdict::Pending
        );
    }

    #[test]
    fn boot_fails_on_a_second_compositor_process() {
        assert!(matches!(
            boot(&[frame_1(P1), frame_2(P2)]),
            Verdict::Failed(reason) if reason.contains("more than once")
        ));
        assert!(matches!(
            boot(&[frame_1(P1), frame_2(P1), started(), started()]),
            Verdict::Failed(reason) if reason.contains("more than once")
        ));
        assert!(matches!(
            boot(&[frame_1(P1), frame_2(P1), started(), shell_started(), shell_started()]),
            Verdict::Failed(reason) if reason == "hearth-shell.service started more than once"
        ));
    }

    #[test]
    fn boot_fails_on_a_unit_failure_or_restart() {
        for event in [failed(), restarted(), shell_failed(), shell_restarted()] {
            assert!(matches!(
                boot(&[frame_1(P1), frame_2(P1), started(), shell_started(), event]),
                Verdict::Failed(reason) if reason.contains("failed or restarted")
            ));
        }
    }

    #[test]
    fn boot_expects_logical_size() {
        let sideways = [parse("Virtual-1=800x1280:right_side_up")];
        assert_eq!(
            evaluate(
                Scenario::Boot,
                machine(&sideways),
                &observe(&[frame_1(P1), started(), shell_started()])
            ),
            Verdict::Passed
        );
        let wrong = [parse("Virtual-1=800x1280")];
        assert!(matches!(
            evaluate(Scenario::Boot, machine(&wrong), &observe(&[frame_1(P1)])),
            Verdict::Failed(reason) if reason.contains("1280x800, expected 800x1280")
        ));
    }

    #[test]
    fn boot_waits_for_the_controllers_built_into_the_machine() {
        let outputs = outputs();
        let handheld = Machine {
            outputs: &outputs,
            controllers: 1,
        };
        let boot = |extra| evaluate(Scenario::Boot, handheld, &observe(&after_boot(extra)));
        assert_eq!(boot(vec![]), Verdict::Pending);
        assert_eq!(
            boot(vec![compositor(P1, CONTROLLER_CONNECTED)]),
            Verdict::Passed
        );
    }

    #[test]
    fn a_restart_of_the_whole_session_fails() {
        let restart = |unit| {
            entry(&[
                ("_PID", "1"),
                ("UNIT", unit),
                ("MESSAGE_ID", UNIT_RESTART_MESSAGE_ID),
            ])
        };
        assert_eq!(
            boot(&after_boot(vec![restart("udisks2.service")])),
            Verdict::Passed
        );
        assert!(matches!(
            boot(&after_boot(vec![restart(SESSION_UNIT)])),
            Verdict::Failed(reason) if reason == "the whole session restarted"
        ));
    }

    #[test]
    fn an_external_display_beside_a_built_in_panel_is_primary() {
        let mut docked = outputs();
        docked[0].built_in = true;
        let evaluate =
            |entries: &[Entry]| evaluate(Scenario::Boot, machine(&docked), &observe(entries));
        let primary =
            |connector: &str| compositor(P1, &format!("primary-output output={connector}"));
        assert_eq!(
            evaluate(&[
                primary("Virtual-2"),
                frame_1(P1),
                frame_2(P1),
                started(),
                shell_started()
            ]),
            Verdict::Passed
        );
        assert!(matches!(
            evaluate(&[primary("Virtual-1"), frame_1(P1), frame_2(P1), started(), shell_started()]),
            Verdict::Failed(reason) if reason.contains("primary output is Some(\"Virtual-1\")")
        ));
        assert!(matches!(
            boot(&[primary("Virtual-2"), frame_1(P1), frame_2(P1), started(), shell_started()]),
            Verdict::Failed(reason) if reason.contains("primary output")
        ));
    }

    #[test]
    fn first_frame_on_a_phantom_output_fails() {
        let observations = observe(&[frame_1(P1), frame_2(P1)]);
        assert!(matches!(
            evaluate(Scenario::Boot, machine(&outputs()[..1]), &observations),
            Verdict::Failed(reason) if reason.contains("output Virtual-2")
        ));
        let restarted = observe(&[frame_1(P1), frame_2(P1), compositor_dump(P1), frame_2(P2)]);
        assert!(matches!(
            evaluate(Scenario::Crash, machine(&outputs()[..1]), &restarted),
            Verdict::Failed(reason) if reason.contains("output Virtual-2")
        ));
    }

    #[test]
    fn boot_fails_on_compositor_core_dump() {
        let observations = observe(&[frame_1(P1), frame_2(P1), compositor_dump(P1)]);
        assert_eq!(
            observations.core_dumps,
            [CoreDump {
                pid: 812,
                filename: Some(
                    "/var/lib/systemd/coredump/core.hearth-composit.1000.b.812.1.zst".to_owned()
                ),
            }]
        );
        assert!(matches!(
            evaluate(Scenario::Boot, machine(&outputs()), &observations),
            Verdict::Failed(reason) if reason.contains("812 dumped core")
        ));
    }

    #[test]
    fn other_core_dumps_are_ignored() {
        let other = core_dump("/usr/bin/pipewire", "500");
        let observations = observe(&[frame_1(P1), other, frame_2(P1), started(), shell_started()]);
        assert!(observations.core_dumps.is_empty());
        assert_eq!(
            evaluate(Scenario::Boot, machine(&outputs()), &observations),
            Verdict::Passed
        );
    }

    #[test]
    fn crash_requires_recovery_after_core_dump() {
        assert_eq!(crash(&[frame_1(P1), frame_2(P1)]), Verdict::Pending);
        assert_eq!(
            crash(&[frame_1(P1), frame_2(P1), compositor_dump(P1)]),
            Verdict::Pending
        );
        assert_eq!(
            crash(&[frame_1(P1), frame_2(P1), compositor_dump(P1), frame_1(P2)]),
            Verdict::Pending
        );
        assert_eq!(
            crash(&[
                frame_1(P1),
                frame_2(P1),
                started(),
                shell_started(),
                compositor_dump(P1),
                failed(),
                restarted(),
                frame_2(P2),
                frame_1(P2),
            ]),
            Verdict::Pending
        );
        assert_eq!(
            crash(&[
                frame_1(P1),
                frame_2(P1),
                started(),
                shell_started(),
                compositor_dump(P1),
                failed(),
                restarted(),
                frame_2(P2),
                frame_1(P2),
                started(),
                shell_started(),
            ]),
            Verdict::Passed
        );
    }

    #[test]
    fn crash_requires_the_shell_to_come_back() {
        assert_eq!(
            crash(&[
                frame_1(P1),
                frame_2(P1),
                started(),
                shell_started(),
                compositor_dump(P1),
                shell_failed(),
                shell_restarted(),
                frame_1(P2),
                frame_2(P2),
                started(),
            ]),
            Verdict::Pending
        );
        assert!(matches!(
            crash(&[shell_restarted(), shell_restarted()]),
            Verdict::Failed(reason) if reason.contains("hearth-shell.service failed or restarted")
        ));
    }

    #[test]
    fn scenarios_have_one_name() {
        for scenario in Scenario::value_variants() {
            let option = scenario.to_possible_value();
            assert_eq!(
                option.as_ref().map(PossibleValue::get_name),
                Some(scenario.to_string().as_str())
            );
        }
        assert_eq!(Scenario::EarlyCrash.to_string(), "early-crash");
    }

    #[test]
    fn early_crash_expects_the_shell_to_start_once() {
        let crashed = |extra: Vec<Entry>| {
            let mut entries = vec![
                frame_1(P1),
                frame_2(P1),
                started(),
                compositor_dump(P1),
                failed(),
                shell_failed(),
                restarted(),
                shell_restarted(),
                frame_1(P2),
                frame_2(P2),
                started(),
            ];
            entries.extend(extra);
            verdict(Scenario::EarlyCrash, &entries)
        };
        assert_eq!(crashed(vec![]), Verdict::Pending);
        assert_eq!(crashed(vec![shell_started()]), Verdict::Passed);
        assert!(matches!(
            crashed(vec![shell_started(), shell_started()]),
            Verdict::Failed(reason) if reason == "hearth-shell.service started more than once"
        ));
    }

    #[test]
    fn crash_accepts_a_core_dump_reported_after_the_restart() {
        assert_eq!(
            crash(&[frame_1(P1), frame_2(P1), frame_1(P2), frame_2(P2)]),
            Verdict::Pending
        );
        assert_eq!(
            crash(&[
                frame_1(P1),
                frame_2(P1),
                started(),
                shell_started(),
                frame_1(P2),
                frame_2(P2),
                started(),
                shell_started(),
                compositor_dump(P1),
            ]),
            Verdict::Passed
        );
        assert_eq!(
            crash(&[
                frame_1(P1),
                frame_2(P1),
                started(),
                shell_started(),
                frame_1(P2),
                compositor_dump(P1),
                frame_2(P2),
                started(),
                shell_started(),
            ]),
            Verdict::Passed
        );
    }

    #[test]
    fn crash_requires_the_dumped_process_to_be_replaced() {
        let wrong_process = [
            frame_1(P1),
            frame_2(P1),
            frame_1(P2),
            frame_2(P2),
            compositor_dump(P2),
        ];
        assert_eq!(crash(&wrong_process), Verdict::Pending);
    }

    fn speaks(language: &str) -> Entry {
        entry(&[
            ("_SYSTEMD_USER_UNIT", SHELL_UNIT),
            ("SYSLOG_IDENTIFIER", SHELL_IDENTIFIER),
            ("MESSAGE", SYSTEM_LOCALE),
            ("LANGUAGE", language),
        ])
    }

    fn gamepad_failed() -> Entry {
        entry(&[
            ("_PID", "1"),
            ("UNIT", GAMEPAD_UNIT),
            ("MESSAGE_ID", UNIT_FAILED_MESSAGE_ID),
        ])
    }

    fn gamepad_done() -> Entry {
        entry(&[
            ("_SYSTEMD_UNIT", GAMEPAD_UNIT),
            ("SYSLOG_IDENTIFIER", GAMEPAD_IDENTIFIER),
            ("MESSAGE", "done"),
        ])
    }

    #[test]
    fn controller_passes_once_the_compositor_saw_the_replayed_gamepad() {
        let controller = |entries: &[Entry]| {
            evaluate(Scenario::Controller, machine(&outputs()), &observe(entries))
        };
        let booted = |more: Vec<Entry>| -> Vec<Entry> {
            let mut entries = vec![frame_1(P1), frame_2(P1), started(), shell_started()];
            entries.extend(more);
            entries
        };
        let connected = || compositor(P1, CONTROLLER_CONNECTED);
        let labels = |labels| {
            entry(&[
                ("_SYSTEMD_USER_UNIT", COMPOSITOR_UNIT),
                ("SYSLOG_IDENTIFIER", COMPOSITOR_IDENTIFIER),
                ("_PID", P1),
                ("MESSAGE", CONTROLLER_LABELS),
                (LABELS_FIELD, labels),
            ])
        };
        assert_eq!(controller(&booted(vec![])), Verdict::Pending);
        assert_eq!(controller(&booted(vec![gamepad_done()])), Verdict::Pending);
        assert_eq!(
            controller(&booted(vec![connected(), gamepad_done()])),
            Verdict::Pending
        );
        assert_eq!(
            controller(&booted(vec![
                connected(),
                labels("Nintendo"),
                gamepad_done()
            ])),
            Verdict::Pending
        );
        assert_eq!(
            controller(&booted(vec![connected(), labels("Xbox"), gamepad_done()])),
            Verdict::Passed
        );
        assert!(matches!(
            controller(&booted(vec![
                connected(),
                compositor(P1, INTERCEPT_MODE_REFUSED),
                gamepad_done()
            ])),
            Verdict::Failed(reason) if reason.contains("intercept mode")
        ));
        assert!(matches!(
            controller(&[gamepad_failed()]),
            Verdict::Failed(reason) if reason.contains(GAMEPAD_UNIT)
        ));
    }

    #[test]
    fn only_the_gamepad_makes_requests() {
        let logged = |unit, message| {
            entry(&[
                ("_SYSTEMD_UNIT", unit),
                ("SYSLOG_IDENTIFIER", GAMEPAD_IDENTIFIER),
                ("MESSAGE", message),
            ])
        };
        for (unit, message, expected) in [
            (
                GAMEPAD_UNIT,
                "capture quick-access",
                Some(Request::Capture("quick-access")),
            ),
            (GAMEPAD_UNIT, "capture ../home", None),
            (
                GAMEPAD_UNIT,
                "unplug the television",
                Some(Request::UnplugTelevision),
            ),
            (
                GAMEPAD_UNIT,
                "plug the television in",
                Some(Request::PlugTelevision),
            ),
            (
                GAMEPAD_UNIT,
                "unplug the drive for games",
                Some(Request::UnplugGamesDrive),
            ),
            (
                GAMEPAD_UNIT,
                "plug the drive for games in",
                Some(Request::PlugGamesDrive),
            ),
            (
                GAMEPAD_UNIT,
                "touch 3 10",
                Some(Request::Touch { row: 3, column: 10 }),
            ),
            (GAMEPAD_UNIT, "touch 3", None),
            (GAMEPAD_UNIT, "done", None),
            ("other.service", "capture quick-access", None),
        ] {
            assert_eq!(request(&logged(unit, message)), expected);
        }
    }

    fn services_unit(message_id: &str, job_result: &str) -> Entry {
        entry(&[
            ("USER_UNIT", SERVICES_UNIT),
            ("MESSAGE_ID", message_id),
            ("JOB_RESULT", job_result),
        ])
    }

    #[test]
    fn services_passes_once_boot_passes_its_unit_finished_and_the_language_changed() {
        let services = |entries: &[Entry]| {
            evaluate(Scenario::Services, machine(&outputs()), &observe(entries))
        };
        let finished = || services_unit(UNIT_STARTED_MESSAGE_ID, "done");
        assert_eq!(services(&[finished()]), Verdict::Pending);
        assert_eq!(
            services(&[frame_1(P1), frame_2(P1), started()]),
            Verdict::Pending
        );
        for language in ["en_GB", CHOSEN_LANGUAGE] {
            assert_eq!(
                services(&[
                    frame_1(P1),
                    frame_2(P1),
                    started(),
                    shell_started(),
                    speaks(language),
                    finished()
                ]),
                Verdict::Pending
            );
        }
        assert_eq!(
            services(&[
                frame_1(P1),
                frame_2(P1),
                started(),
                shell_started(),
                speaks("en_GB"),
                finished(),
                speaks(CHOSEN_LANGUAGE)
            ]),
            Verdict::Passed
        );
        for failure in [
            services_unit(UNIT_STARTED_MESSAGE_ID, "failed"),
            services_unit(UNIT_FAILED_MESSAGE_ID, ""),
        ] {
            assert!(matches!(
                services(&[frame_1(P1), frame_2(P1), started(), failure]),
                Verdict::Failed(reason) if reason.contains(SERVICES_UNIT)
            ));
        }
    }

    #[test]
    fn factory_reset_is_decided_by_the_version_and_the_data_of_the_second_boot() {
        let version = |boot_id: &str, version: &str| {
            entry(&[
                ("_BOOT_ID", boot_id),
                ("_SYSTEMD_UNIT", VERSION_UNIT),
                ("SYSLOG_IDENTIFIER", VERSION_IDENTIFIER),
                ("MESSAGE", version),
            ])
        };
        let data = |boot_id: &str, data: &str| {
            entry(&[
                ("_BOOT_ID", boot_id),
                ("SYSLOG_IDENTIFIER", DATA_IDENTIFIER),
                ("MESSAGE", data),
            ])
        };
        let first = || vec![version("a", "1"), data("a", DATA_WRITTEN)];
        let decide = |last: Vec<Entry>| reset(&observe(&[first(), last].concat()));
        assert_eq!(decide(vec![]), Verdict::Pending);
        assert_eq!(decide(vec![version("b", "1")]), Verdict::Pending);
        assert_eq!(
            decide(vec![version("b", "1"), data("b", DATA_WRITTEN)]),
            Verdict::Passed
        );
        for last in [
            vec![version("b", "1"), data("b", DATA_INTACT)],
            vec![version("b", "2"), data("b", DATA_WRITTEN)],
            vec![version("b", "1"), version("c", "1")],
        ] {
            assert!(matches!(decide(last), Verdict::Failed(_)));
        }
    }

    #[test]
    fn factory_reset_passes_once_the_first_boot_is_done_again() {
        let boot = |boot_id: &str| {
            let version = entry(&[
                ("_BOOT_ID", boot_id),
                ("_SYSTEMD_UNIT", VERSION_UNIT),
                ("SYSLOG_IDENTIFIER", VERSION_IDENTIFIER),
                ("MESSAGE", "1"),
            ]);
            let data = entry(&[
                ("_BOOT_ID", boot_id),
                ("SYSLOG_IDENTIFIER", DATA_IDENTIFIER),
                ("MESSAGE", DATA_WRITTEN),
            ]);
            vec![
                version,
                data,
                frame_1(P1),
                frame_2(P1),
                started(),
                shell_started(),
            ]
        };
        let decide = |boots: Vec<Vec<Entry>>| {
            evaluate(
                Scenario::FactoryReset,
                machine(&outputs()),
                &observe(&boots.concat()),
            )
        };
        let first = || [boot("a"), vec![gamepad_done()]].concat();
        assert_eq!(decide(vec![first(), boot("b")]), Verdict::Pending);
        assert_eq!(
            decide(vec![first(), boot("b"), vec![gamepad_done()]]),
            Verdict::Passed
        );
    }

    #[test]
    fn install_passes_once_the_installed_system_has_a_session_and_its_state() {
        let boot_entry = |boot_id: &str| entry(&[("_BOOT_ID", boot_id), ("MESSAGE", "kernel")]);
        let written =
            |boot_id: &str| system_unit("1", boot_id, INSTALLER_UNIT, UNIT_STARTED_MESSAGE_ID);
        let ended = |boot_id: &str, unit: &str, message_id: &str| {
            entry(&[
                ("_BOOT_ID", boot_id),
                ("USER_UNIT", unit),
                ("MESSAGE_ID", message_id),
                ("JOB_RESULT", "done"),
            ])
        };
        let check = |message_id| ended("b", INSTALLED_UNIT, message_id);
        let up = || vec![frame_1(P1), frame_2(P1), started(), shell_started()];
        let install = |boots: Vec<Vec<Entry>>| {
            evaluate(
                Scenario::Install,
                machine(&outputs()),
                &observe(&boots.concat()),
            )
        };
        // Skipped by its condition, the unit of each system is logged as started on the other.
        let medium_with = |refusal: Option<&str>| {
            let mut units = vec![ended("a", INSTALLED_UNIT, UNIT_STARTED_MESSAGE_ID)];
            units.extend(refusal.map(|message_id| ended("a", MEDIUM_UNIT, message_id)));
            units.push(written("a"));
            [vec![boot_entry("a")], up(), units].concat()
        };
        let medium = || medium_with(Some(UNIT_STARTED_MESSAGE_ID));
        let disk_in = |language| {
            let skipped = ended("b", MEDIUM_UNIT, UNIT_STARTED_MESSAGE_ID);
            [vec![boot_entry("b")], up(), vec![skipped, speaks(language)]].concat()
        };
        let disk = || disk_in(CHOSEN_LANGUAGE);
        assert_eq!(install(vec![medium()]), Verdict::Pending);
        assert_eq!(install(vec![medium(), disk()]), Verdict::Pending);
        assert_eq!(
            install(vec![medium(), disk(), vec![check(UNIT_STARTED_MESSAGE_ID)]]),
            Verdict::Passed
        );
        assert!(matches!(
            install(vec![medium(), disk(), vec![check(UNIT_FAILED_MESSAGE_ID)]]),
            Verdict::Failed(reason) if reason.contains(INSTALLED_UNIT)
        ));
        assert_eq!(
            install(vec![
                medium(),
                disk_in("en_GB"),
                vec![check(UNIT_STARTED_MESSAGE_ID)]
            ]),
            Verdict::Pending
        );
        for boots in [
            vec![medium_with(None), disk()],
            vec![medium_with(Some(UNIT_FAILED_MESSAGE_ID)), disk()],
            vec![medium(), vec![gamepad_failed()]],
            vec![vec![boot_entry("a")], disk()],
            vec![medium(), vec![written("b")]],
            vec![medium(), disk(), vec![boot_entry("c")]],
        ] {
            assert!(matches!(install(boots), Verdict::Failed(_)));
        }
    }

    #[test]
    fn wireless_also_needs_the_shell_to_keep_the_gamepad_it_missed() {
        let wireless = |entries: &[Entry]| {
            evaluate(Scenario::Wireless, machine(&outputs()), &observe(entries))
        };
        let unit = |message_id: &str, job_result: &str| {
            entry(&[
                ("USER_UNIT", WIRELESS_UNIT),
                ("MESSAGE_ID", message_id),
                ("JOB_RESULT", job_result),
            ])
        };
        let session = || vec![frame_1(P1), frame_2(P1), started(), shell_started()];
        let mut entries = session();
        entries.push(unit(UNIT_STARTED_MESSAGE_ID, "done"));
        assert_eq!(wireless(&entries), Verdict::Pending);
        let shell = |message: &str| {
            entry(&[
                ("_SYSTEMD_USER_UNIT", SHELL_UNIT),
                ("SYSLOG_IDENTIFIER", SHELL_IDENTIFIER),
                ("MESSAGE", message),
            ])
        };
        entries.push(shell(GAMEPAD_KEPT));
        entries.push(shell(NO_CONTROLLER));
        entries.push(compositor(P1, CONTROLLER_CONNECTED));
        assert_eq!(wireless(&entries), Verdict::Pending);
        entries.push(shell(GAMEPAD_KEPT));
        assert_eq!(wireless(&entries), Verdict::Passed);

        let mut entries = session();
        entries.push(unit(UNIT_FAILED_MESSAGE_ID, ""));
        assert!(
            matches!(wireless(&entries), Verdict::Failed(reason) if reason.contains(WIRELESS_UNIT))
        );
    }

    fn system_unit(pid: &str, boot_id: &str, unit: &str, message_id: &str) -> Entry {
        entry(&[
            ("_PID", pid),
            ("_BOOT_ID", boot_id),
            ("UNIT", unit),
            ("MESSAGE_ID", message_id),
            ("JOB_RESULT", "done"),
        ])
    }

    fn emergency(boot_id: &str) -> Entry {
        system_unit("1", boot_id, EMERGENCY_UNIT, UNIT_STARTED_MESSAGE_ID)
    }

    fn injected_failure(boot_id: &str) -> Entry {
        system_unit("1", boot_id, FAILURE_UNIT, UNIT_FAILED_MESSAGE_ID)
    }

    fn rescue(boot_id: &str) -> Entry {
        system_unit("1", boot_id, RESCUE_UNIT, UNIT_STARTED_MESSAGE_ID)
    }

    #[test]
    fn no_session_is_told_after_the_last_restart() {
        let restart = || system_unit("1", "a", SESSION_UNIT, UNIT_RESTART_MESSAGE_ID);
        let told = || system_unit("1", "a", LAST_RESORT_UNIT, UNIT_STARTED_MESSAGE_ID);
        let decide = |entries: &[Entry]| {
            evaluate(Scenario::NoSession, machine(&outputs()), &observe(entries))
        };
        let restarts = [restart(), restart(), restart()];
        assert_eq!(decide(&restarts), Verdict::Pending);
        assert_eq!(
            decide(&[&restarts[..], &[told()]].concat()),
            Verdict::Passed
        );
        assert!(matches!(decide(&[restart(), told()]), Verdict::Failed(_)));
    }

    #[test]
    fn boot_failure_passes_once_two_boots_failed_and_entered_emergency_mode() {
        let failure = |entries: &[Entry]| {
            evaluate(
                Scenario::InitrdFailure,
                machine(&outputs()),
                &observe(entries),
            )
        };
        let failed_boots = |ids: &[&str]| -> Vec<Entry> {
            ids.iter()
                .flat_map(|id| [injected_failure(id), emergency(id)])
                .collect()
        };
        assert_eq!(failure(&failed_boots(&["a"])), Verdict::Pending);
        assert_eq!(failure(&failed_boots(&["a", "a"])), Verdict::Pending);
        assert_eq!(failure(&failed_boots(&["a", "b"])), Verdict::Passed);
        assert_eq!(
            failure(&[emergency("a"), emergency("b")]),
            Verdict::Pending,
            "emergency mode without the injected failure"
        );
        let mut session = failed_boots(&["a"]);
        session.push(frame_1(P1));
        assert!(matches!(
            failure(&session),
            Verdict::Failed(reason) if reason.contains("reached the session")
        ));
    }

    #[test]
    fn rescue_passes_once_two_boots_entered_rescue_mode() {
        let rescue_scenario =
            |entries: &[Entry]| evaluate(Scenario::Rescue, machine(&outputs()), &observe(entries));
        assert_eq!(rescue_scenario(&[rescue("a")]), Verdict::Pending);
        assert_eq!(
            rescue_scenario(&[emergency("a"), emergency("b")]),
            Verdict::Pending
        );
        assert_eq!(
            rescue_scenario(&[rescue("a"), rescue("b")]),
            Verdict::Passed
        );
    }

    #[test]
    fn damaged_system_passes_once_two_boots_refused_it() {
        let kernel = |boot_id: &str, message: &str| {
            entry(&[
                ("_TRANSPORT", "kernel"),
                ("_BOOT_ID", boot_id),
                ("MESSAGE", message),
            ])
        };
        let refused = |boot_id: &str| {
            kernel(
                boot_id,
                "device-mapper: verity: 254:3: data block 0 is corrupted",
            )
        };
        let damaged = |entries: &[Entry]| {
            evaluate(
                Scenario::DamagedSystem,
                machine(&outputs()),
                &observe(entries),
            )
        };
        assert_eq!(damaged(&[refused("a"), emergency("a")]), Verdict::Pending);
        assert_eq!(
            damaged(&[refused("a"), emergency("a"), refused("b"), emergency("b")]),
            Verdict::Passed
        );
        let other = "device-mapper: verity: sha256 using shash \"sha256-ni\"";
        assert_eq!(
            damaged(&[
                kernel("a", other),
                emergency("a"),
                kernel("b", other),
                emergency("b")
            ]),
            Verdict::Pending,
            "emergency mode for another reason"
        );
        assert!(matches!(
            damaged(&[refused("a"), frame_1(P1)]),
            Verdict::Failed(reason) if reason.contains("reached the session")
        ));
    }

    #[test]
    fn altered_kernel_passes_once_refused_unless_a_system_starts() {
        let altered = |console: &str, entries: &[Entry]| {
            let mut observations = observe(entries);
            observations.kernel_refused = refuses_kernel(console);
            evaluate(Scenario::AlteredKernel, machine(&outputs()), &observations)
        };
        let refusal = "Error loading EFI binary \\EFI\\Linux\\hearth_0.1.0.efi: Access denied\r\n";
        assert_eq!(altered(refusal, &[]), Verdict::Passed);
        assert_eq!(
            altered(&refusal.replace("Access denied", "Load error"), &[]),
            Verdict::Pending
        );
        assert_eq!(
            altered("BdsDxe: failed to start Boot0001: Access Denied\r\n", &[]),
            Verdict::Pending,
            "the boot loader was refused, not the kernel image"
        );
        assert!(matches!(
            altered(refusal, &[emergency("a")]),
            Verdict::Failed(reason) if reason.contains("started")
        ));
    }

    #[test]
    fn updates_are_decided_by_the_versions_booted_and_the_last_session() {
        let version = |boot_id: &str, version: &str| {
            entry(&[
                ("_SYSTEMD_UNIT", VERSION_UNIT),
                ("SYSLOG_IDENTIFIER", VERSION_IDENTIFIER),
                ("_BOOT_ID", boot_id),
                ("MESSAGE", version),
            ])
        };
        let confirmed =
            |boot_id: &str| system_unit("1", boot_id, BLESS_UNIT, UNIT_STARTED_MESSAGE_ID);
        let up = || vec![frame_1(P1), frame_2(P1), started(), shell_started()];
        let decide = |scenario, boots: Vec<Vec<Entry>>| {
            evaluate(scenario, machine(&outputs()), &observe(&boots.concat()))
        };
        let told = |boot_id: &str, message: &str| {
            entry(&[
                ("_SYSTEMD_USER_UNIT", SHELL_UNIT),
                ("SYSLOG_IDENTIFIER", SHELL_IDENTIFIER),
                ("_BOOT_ID", boot_id),
                ("MESSAGE", message),
            ])
        };
        let installed = [vec![version("a", "1")], up()].concat();
        let new = |boot_id: &str| vec![version(boot_id, "2")];

        let update = |last: Vec<Entry>| {
            let again = [vec![version("b", "1")], up()].concat();
            decide(Scenario::Update, vec![installed.clone(), again, last])
        };
        assert_eq!(update(vec![]), Verdict::Pending);
        assert_eq!(update([new("c"), up()].concat()), Verdict::Pending);
        assert_eq!(
            update([new("c"), vec![confirmed("c")]].concat()),
            Verdict::Pending,
            "the sessions of other boots do not count for the last"
        );
        let ended = [new("c"), up(), vec![confirmed("c")]].concat();
        assert_eq!(update(ended.clone()), Verdict::Pending, "nothing tells it");
        assert_eq!(
            update([ended.clone(), vec![told("c", UPDATED)]].concat()),
            Verdict::Passed
        );
        assert!(matches!(
            update(vec![version("c", "1")]),
            Verdict::Failed(reason) if reason.contains("never starts")
        ));
        assert!(
            matches!(
                decide(Scenario::Update, vec![installed.clone(), new("b")]),
                Verdict::Failed(reason) if reason.contains("booted the versions")
            ),
            "the first update was not lost"
        );
        let online =
            |last: Vec<Entry>| decide(Scenario::OnlineUpdate, vec![installed.clone(), last]);
        assert_eq!(online(ended.clone()), Verdict::Pending);
        assert_eq!(
            online([ended, vec![told("c", UPDATED)]].concat()),
            Verdict::Passed
        );
        assert!(matches!(
            online(vec![version("b", "1")]),
            Verdict::Failed(reason) if reason.contains("never starts")
        ));

        let refused = |boot_id: &str| {
            [
                new(boot_id),
                vec![system_unit(
                    "1",
                    boot_id,
                    CONFIRM_UNIT,
                    UNIT_FAILED_MESSAGE_ID,
                )],
            ]
            .concat()
        };
        let rollback = |trials: &[&str], last: Vec<Entry>| {
            let mut boots = vec![installed.clone()];
            boots.extend(trials.iter().map(|id| refused(id)));
            boots.push(last);
            decide(Scenario::Rollback, boots)
        };
        let back = [vec![version("e", "1")], up()].concat();
        assert_eq!(rollback(&["b", "c", "d"], vec![]), Verdict::Pending);
        assert_eq!(rollback(&["b", "c", "d"], back.clone()), Verdict::Pending);
        let back = [back, vec![told("e", ROLLED_BACK)]].concat();
        assert_eq!(rollback(&["b", "c", "d"], back.clone()), Verdict::Passed);
        assert!(matches!(
            rollback(&["b", "c"], back.clone()),
            Verdict::Failed(_)
        ));
        assert!(matches!(
            rollback(&[], back),
            Verdict::Failed(reason) if reason.contains("never starts")
        ));
        assert!(matches!(
            rollback(&["b"], vec![confirmed("b")]),
            Verdict::Failed(reason) if reason.contains("without a shell")
        ));
        let timed_out = [refused("b"), refused("c"), new("d")].concat();
        assert!(matches!(
            decide(
                Scenario::Rollback,
                vec![installed.clone(), timed_out, vec![version("e", "1")]]
            ),
            Verdict::Failed(reason) if reason.starts_with("2 of 3 attempts")
        ));
    }

    #[test]
    fn the_update_starts_when_the_shell_applies_it() {
        let started = |unit, message| {
            observe(&[logged(unit, SHELL_IDENTIFIER, "700", message)]).update_started
        };
        assert!(started(SHELL_UNIT, APPLYING_UPDATE));
        assert!(!started(SHELL_UNIT, GAME_LAUNCHED));
        assert!(!started(DATA_UNIT, APPLYING_UPDATE));
    }

    #[test]
    fn power_cuts_are_decided_by_the_versions_booted_and_the_data() {
        let boot = |id: &str, version: &str, data: Option<PlayerData>, confirmed: bool| Boot {
            id: id.to_owned(),
            injected_failure: false,
            damage_detected: false,
            emergency_mode: false,
            rescue_mode: false,
            version: Some(version.to_owned()),
            confirmed,
            refused: false,
            told: None,
            data,
            medium_refused: None,
            installed: false,
            last_resort: false,
        };
        let (written, intact) = (Some(PlayerData::Written), Some(PlayerData::Intact));
        let first = boot("a", "1", written, false);
        let cut = boot("b", "1", intact, false);
        let new = boot("c", "2", intact, true);
        let decide = |boots: &[&Boot]| {
            let boots: Vec<Boot> = boots
                .iter()
                .map(|boot| Boot {
                    id: boot.id.clone(),
                    version: boot.version.clone(),
                    ..**boot
                })
                .collect();
            let boot_ids = boots.iter().map(|boot| boot.id.clone()).collect();
            interrupted(&Observations {
                boots,
                boot_ids,
                ..Observations::default()
            })
        };
        assert_eq!(decide(&[]), Verdict::Pending);
        assert_eq!(decide(&[&first, &cut]), Verdict::Pending);
        assert_eq!(decide(&[&first, &cut, &new]), Verdict::Passed);
        assert_eq!(
            decide(&[&first, &boot("c", "2", None, true)]),
            Verdict::Pending
        );
        let lost = boot("b", "1", Some(PlayerData::Lost), false);
        let unknown = boot("b", "1", None, false);
        for boots in [
            vec![&first, &lost],
            vec![&first, &first],
            vec![&first, &unknown, &cut],
        ] {
            assert!(matches!(
                decide(&boots),
                Verdict::Failed(reason) if reason.contains("data was lost in boot 2")
            ));
        }
        let mut refused = boot("b", "2", None, false);
        refused.emergency_mode = true;
        assert!(matches!(
            decide(&[&first, &refused]),
            Verdict::Failed(reason) if reason.contains("boot 2 did not reach")
        ));
        let mut silent = observe(&[entry(&[("_BOOT_ID", "b"), ("MESSAGE", "Linux version")])]);
        silent.boots = vec![boot("a", "1", written, false), boot("c", "2", intact, true)];
        silent.boot_ids.extend(["a".to_owned(), "c".to_owned()]);
        assert!(matches!(
            interrupted(&silent),
            Verdict::Failed(reason) if reason.contains("1 boots did not reach")
        ));
        assert!(matches!(
            decide(&[&first, &new, &cut]),
            Verdict::Failed(reason) if reason.contains("booted the versions")
        ));
    }

    #[test]
    fn boot_modes_are_reported_by_the_system_manager() {
        let user_manager = system_unit("408", "a", EMERGENCY_UNIT, UNIT_STARTED_MESSAGE_ID);
        assert_eq!(system_event(&user_manager), None);
        assert_eq!(
            system_event(&emergency("a")),
            Some(("a", SystemEvent::EmergencyMode))
        );
        assert_eq!(
            system_event(&injected_failure("a")),
            Some(("a", SystemEvent::InjectedFailure))
        );
        let failure_started = system_unit("1", "a", FAILURE_UNIT, UNIT_STARTED_MESSAGE_ID);
        assert_eq!(system_event(&failure_started), None);
    }

    #[test]
    fn crash_fails_on_a_third_process_or_a_second_restart() {
        const P3: &str = "1100";
        assert!(matches!(
            crash(&[frame_1(P1), frame_1(P2), frame_1(P3)]),
            Verdict::Failed(reason) if reason.contains("more than twice")
        ));
        assert!(matches!(
            crash(&[restarted(), restarted()]),
            Verdict::Failed(reason) if reason.contains("more than once")
        ));
    }

    #[test]
    fn crash_fails_on_early_or_repeated_core_dumps() {
        assert!(matches!(
            crash(&[frame_1(P1), compositor_dump(P1)]),
            Verdict::Failed(reason) if reason.contains("before showing every output")
        ));
        assert!(matches!(
            crash(&[
                frame_1(P1),
                frame_2(P1),
                compositor_dump(P1),
                compositor_dump(P2)
            ]),
            Verdict::Failed(reason) if reason.contains("more than once")
        ));
    }

    const GAME_UNIT: &str = "hearth-game-0123456789abcdef0123456789abcdef.service";

    fn logged(unit: &str, identifier: &str, pid: &str, message: &str) -> Entry {
        entry(&[
            ("_SYSTEMD_USER_UNIT", unit),
            ("SYSLOG_IDENTIFIER", identifier),
            ("_PID", pid),
            ("MESSAGE", message),
        ])
    }

    const ENGINE: &str = "1200";

    fn launched() -> Entry {
        logged(SHELL_UNIT, SHELL_IDENTIFIER, "700", GAME_LAUNCHED)
    }

    fn resumed() -> Entry {
        logged(SHELL_UNIT, SHELL_IDENTIFIER, "700", GAME_RESUMED)
    }

    fn engine(message: &str) -> Entry {
        logged(GAME_UNIT, ENGINE_IDENTIFIER, ENGINE, message)
    }

    fn long_press() -> Entry {
        entry(&[("MESSAGE_ID", POWER_KEY_LONG_PRESS_MESSAGE_ID)])
    }

    /// A session that started the game and drove it to the end.
    fn played(extra: Vec<Entry>) -> Vec<Entry> {
        let mut entries = after_boot(vec![launched(), engine(ENGINE_STARTING)]);
        entries.extend(extra);
        entries
    }

    fn verdict(scenario: Scenario, entries: &[Entry]) -> Verdict {
        evaluate(scenario, machine(&outputs()), &observe(entries))
    }

    #[test]
    fn play_passes_once_the_driver_is_done_with_one_game_host() {
        assert_eq!(verdict(Scenario::Play, &played(vec![])), Verdict::Pending);
        assert_eq!(
            verdict(Scenario::Play, &played(vec![gamepad_done()])),
            Verdict::Passed
        );
        assert_eq!(
            verdict(Scenario::Play, &after_boot(vec![gamepad_done()])),
            Verdict::Pending
        );
    }

    #[test]
    fn play_fails_on_an_exit_a_second_game_host_or_a_failed_game_unit() {
        let second = logged(GAME_UNIT, ENGINE_IDENTIFIER, "1300", ENGINE_STARTING);
        let failed_unit = unit_event(GAME_UNIT, UNIT_FAILED_MESSAGE_ID, "");
        for (extra, reason) in [
            (engine(ENGINE_EXITING), "exited during play"),
            (second, "2 game host processes"),
            (failed_unit, "a game unit failed"),
            (launched(), "launched more than once"),
        ] {
            assert!(matches!(
                verdict(Scenario::Play, &played(vec![extra])),
                Verdict::Failed(failure) if failure.contains(reason)
            ));
        }
    }

    #[test]
    fn the_game_host_must_write_its_save_at_power_off() {
        let at_power_off = observe(&played(vec![
            gamepad_done(),
            long_press(),
            engine(ENGINE_EXITING),
        ]));
        assert_eq!(at_power_off.play.check_power_off(1), None);
        assert_eq!(
            verdict(
                Scenario::Play,
                &played(vec![gamepad_done(), long_press(), engine(ENGINE_EXITING)])
            ),
            Verdict::Passed
        );
        let never_exited = observe(&played(vec![gamepad_done(), long_press()]));
        assert!(never_exited.play.check_power_off(1).is_some());
        let no_long_press = observe(&played(vec![gamepad_done()]));
        assert!(no_long_press.play.check_power_off(1).is_some());
    }

    #[test]
    fn an_imported_game_is_closed_then_played_after_a_restart_until_power_off() {
        for (scenario, identifier, exiting) in [
            (Scenario::Import, ENGINE_IDENTIFIER, ENGINE_EXITING),
            (
                Scenario::WindowsGame,
                WINDOWS_ENGINE_IDENTIFIER,
                PROGRAM_EXITING,
            ),
        ] {
            let engine = |message| logged(GAME_UNIT, identifier, ENGINE, message);
            let starts = |id| entry(&[("_BOOT_ID", id), ("MESSAGE", "Linux version")]);
            let mut entries = vec![starts("a")];
            entries.extend(after_boot(vec![
                launched(),
                engine(ENGINE_STARTING),
                resumed(),
                engine(exiting),
                gamepad_done(),
            ]));
            assert_eq!(verdict(scenario, &entries), Verdict::Pending);
            for (extra, reason) in [
                (shell_failed(), "failed or restarted"),
                (core_dump(COMPOSITOR_EXE, P1), "dumped core"),
                (launched(), "launched more than once"),
            ] {
                let mut entries = entries.clone();
                entries.push(extra);
                assert!(matches!(
                    verdict(scenario, &entries),
                    Verdict::Failed(failure) if failure.contains(reason)
                ));
            }
            entries.push(starts("b"));
            entries.extend(after_boot(vec![
                launched(),
                engine(ENGINE_STARTING),
                gamepad_done(),
            ]));
            assert_eq!(verdict(scenario, &entries), Verdict::Passed);
            entries.extend([long_press(), engine(exiting)]);
            assert_eq!(observe(&entries).play.check_power_off(1), None);
        }
    }

    #[test]
    fn a_game_fits_the_machine_after_two_starts_a_restart_and_four_more() {
        let host = |pid, message| logged(GAME_UNIT, ENGINE_IDENTIFIER, pid, message);
        let boot = |id| entry(&[("_BOOT_ID", id), ("MESSAGE", "Linux version")]);
        let closed = |pid| {
            [
                launched(),
                host(pid, ENGINE_STARTING),
                host(pid, ENGINE_EXITING),
            ]
        };
        let too_many = |entries: &[Entry], reason: &str| {
            let mut entries = entries.to_vec();
            entries.push(launched());
            matches!(
                verdict(Scenario::MachineFit, &entries),
                Verdict::Failed(failure) if failure.contains(reason)
            )
        };
        let mut entries = vec![boot("a")];
        entries.extend(after_boot(
            ["1200", "1300"].into_iter().flat_map(closed).collect(),
        ));
        assert_eq!(verdict(Scenario::MachineFit, &entries), Verdict::Pending);
        assert!(too_many(&entries, "launched more than twice"));
        entries.push(boot("b"));
        entries.extend(after_boot(
            ["1200", "1300", "1400"]
                .into_iter()
                .flat_map(closed)
                .collect(),
        ));
        entries.push(gamepad_done());
        assert_eq!(verdict(Scenario::MachineFit, &entries), Verdict::Pending);
        entries.extend([launched(), host("1500", ENGINE_STARTING)]);
        assert_eq!(verdict(Scenario::MachineFit, &entries), Verdict::Passed);
        assert!(too_many(&entries, "launched more than 4 times"));
    }

    #[test]
    fn profiles_need_three_starts_of_the_game_and_its_save_after_each() {
        for (scenario, identifier, exiting) in [
            (Scenario::Profiles, ENGINE_IDENTIFIER, ENGINE_EXITING),
            (
                Scenario::NativeGame,
                NATIVE_ENGINE_IDENTIFIER,
                PROGRAM_EXITING,
            ),
        ] {
            let host = |pid, message| logged(GAME_UNIT, identifier, pid, message);
            let mut entries = after_boot(vec![]);
            for pid in ["1200", "1300"] {
                entries.extend([launched(), host(pid, ENGINE_STARTING), host(pid, exiting)]);
            }
            entries.push(gamepad_done());
            assert_eq!(verdict(scenario, &entries), Verdict::Pending);
            entries.extend([launched(), host("1400", ENGINE_STARTING)]);
            assert_eq!(verdict(scenario, &entries), Verdict::Passed);
            let mut exited = entries.clone();
            exited.push(host("1400", exiting));
            assert!(matches!(
                verdict(scenario, &exited),
                Verdict::Failed(reason) if reason.contains("1400 exited during play")
            ));
            entries.extend([long_press(), host("1400", exiting)]);
            assert_eq!(observe(&entries).play.check_power_off(3), None);
            let unsaved = entries.iter().filter(|entry| {
                entry.text("_PID") != Some("1200") || entry.text("MESSAGE") != Some(exiting)
            });
            let unsaved: Vec<Entry> = unsaved.cloned().collect();
            assert!(observe(&unsaved).play.check_power_off(3).is_some());
        }
    }

    #[test]
    fn round_trips_need_every_resume() {
        let trips = |resumes: u32| {
            let mut entries: Vec<Entry> = (0..resumes).map(|_| resumed()).collect();
            entries.push(gamepad_done());
            played(entries)
        };
        assert_eq!(
            verdict(Scenario::RoundTrips, &trips(ROUND_TRIPS - 1)),
            Verdict::Pending
        );
        assert_eq!(
            verdict(Scenario::RoundTrips, &trips(ROUND_TRIPS)),
            Verdict::Passed
        );
    }

    #[test]
    fn input_plumber_killed_needs_the_trip_home_and_the_same_shell() {
        let killed = |mut entries: Vec<Entry>| {
            entries.push(gamepad_done());
            verdict(Scenario::InputPlumberKilled, &played(entries))
        };
        assert_eq!(killed(vec![]), Verdict::Pending);
        assert_eq!(killed(vec![resumed()]), Verdict::Passed);
        assert!(matches!(
            killed(vec![resumed(), shell_failed()]),
            Verdict::Failed(reason) if reason.contains("hearth-shell.service failed or restarted")
        ));
    }

    #[test]
    fn shell_killed_needs_the_shell_back_once() {
        let killed = |extra: Vec<Entry>| {
            let mut entries = vec![shell_failed(), shell_restarted(), resumed(), gamepad_done()];
            entries.extend(extra);
            played(entries)
        };
        assert_eq!(
            verdict(Scenario::ShellKilled, &killed(vec![])),
            Verdict::Pending
        );
        assert_eq!(
            verdict(Scenario::ShellKilled, &killed(vec![shell_started()])),
            Verdict::Passed
        );
        assert!(matches!(
            verdict(
                Scenario::ShellKilled,
                &killed(vec![shell_started(), shell_failed(), shell_restarted()])
            ),
            Verdict::Failed(reason) if reason.contains("hearth-shell.service failed or restarted")
        ));
        let recovery = unit_event(RECOVERY_UNIT, UNIT_STARTED_MESSAGE_ID, "done");
        assert_eq!(
            verdict(
                Scenario::ShellKilled,
                &killed(vec![shell_started(), recovery])
            ),
            Verdict::Failed(RECOVERY_STARTED.to_owned())
        );
        assert!(matches!(
            verdict(Scenario::Play, &played(vec![shell_failed()])),
            Verdict::Failed(reason) if reason.contains("hearth-shell.service failed or restarted")
        ));
    }
}
