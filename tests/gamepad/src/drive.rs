//! Drives the console with the gamepad alone, as a player would, waiting
//! for what the shell and the game host log before each next press.

use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};
use std::{fs, io, thread};

use anyhow::{Context, Result, bail};

use crate::controller::{Controller, Press};
use crate::journal::{Event, Journal};
use crate::recording::Recording;

const HOME_SHOWN: Event = shell("home shown");
const GAME_LAUNCHED: Event = shell("game launched");
/// The unit of the game is gone.
const GAME_ENDED: Event = shell("game ended");
const GAME_RESUMED: Event = shell("game resumed");
const SHELL_READY: Event = shell("ready");
/// The disks that may be erased, when the shell starts and each time one comes or goes.
const DISKS_LISTED: Event = shell("disks");
const GAMES_DRIVE_CONNECTED: Event = shell("drive for games connected");
const DRIVE_READ: Event = shell("USB drive read");
const IMPORT_FINISHED: Event = shell("import finished");
const DAMAGED_GAME_REFUSED: Event = Event {
    fields: &[("REASON", "Damaged")],
    ..shell("a game was not imported")
};
const TWO_OF_THREE_IMPORTED: Event = Event {
    fields: &[("IMPORTED", "2"), ("FAILED", "1")],
    ..IMPORT_FINISHED
};
const GAME_REMOVED: Event = shell("game removed");
/// The other game is already there, and the package is as damaged as before.
const REMOVED_GAME_IMPORTED: Event = Event {
    fields: &[("IMPORTED", "1"), ("FAILED", "1")],
    ..IMPORT_FINISHED
};
const ONE_GAME_WAITS: Event = Event {
    fields: &[("IMPORTED", "1"), ("UPDATED", "1"), ("FAILED", "0")],
    ..IMPORT_FINISHED
};
const INSTALLER_WAITS: Event = shell("an installer waits for an answer");
const INSTALLER_SHOWN: Event = shell("installer shown");
const GAME_INSTALLED: Event = shell("game installed");
const PROGRAM_INSTALLED: Event = shell("a program is installed");
const UPDATE_FOUND: Event = shell("an update is on the USB drive");
const UPDATE_ONLINE: Event = shell("an update is online");
const UPDATE_READY: Event = shell("the update is ready");
const INSTALLED: Event = shell("installed");
const ENVIRONMENT_PREPARED: Event = Engine::Windows.event("preparing the environment");
const DISC_CHANGED: Event = Engine::GameHost.event("disc changed");

const UPDATE_BEING_WRITTEN: Event = Event {
    identifier: "hearth-vm-write-update",
    message: "update being written",
    fields: &[],
};

/// The unit of InputPlumber.
pub const INPUT_PLUMBER: &str = "inputplumber.service";

/// The options of systemctl that select the player's service manager.
const PLAYER: [&str; 2] = ["--user", "--machine=hearth@.host"];

const INPUT_PLUMBER_GONE: Event =
    compositor("InputPlumber went away; controllers wait for it", &[]);
const GAMEPAD_REGISTERED: Event = compositor("controller registered", &[GAMEPAD_NAME]);

const DISPLAY_CONNECTED: Event = compositor("display connected", &[]);
const DISPLAY_DISCONNECTED: Event = compositor("display disconnected", &[]);

/// The gamepad's input goes to the shell, or to the game. A press made earlier goes where
/// input went before.
const INPUT_TO_GAME: Event = compositor("intercept mode set", &[GAMEPAD_NAME, ("F_MODE", "1")]);
const INPUT_TO_SHELL: Event = compositor("intercept mode set", &[GAMEPAD_NAME, ("F_MODE", "3")]);

/// The compositor logs the name InputPlumber gives each controller; another one, such as a
/// handheld's own, may be there at the same time.
const GAMEPAD_NAME: (&str, &str) = ("F_NAME", "Microsoft X-Box 360 pad");

/// InputPlumber creates the controllers again in player order; presses made meanwhile are
/// lost.
const CONTROLLERS_REORDERED: Event = Event {
    identifier: "inputplumber",
    message: "Finished reordering target devices",
    fields: &[],
};

const FAILURE_SHOWN: Event = Event {
    identifier: "hearth-recovery",
    message: "failure screen shown",
    fields: &[],
};

/// The shell names its fields without the `F_` that the other programs put before theirs.
const fn shell(message: &'static str) -> Event {
    Event {
        identifier: "hearth-shell",
        message,
        fields: &[],
    }
}

const fn first_boot_step(fields: &'static [(&'static str, &'static str)]) -> Event {
    Event {
        fields,
        ..shell("first boot step")
    }
}

/// What runs the game.
#[derive(Clone, Copy)]
enum Engine {
    GameHost,
    Windows,
    Native,
}

impl Engine {
    const fn event(self, message: &'static str) -> Event {
        Event {
            identifier: match self {
                Self::GameHost => "hearth-emu",
                Self::Windows => "hearth-pc",
                Self::Native => "hearth-native",
            },
            message,
            fields: &[],
        }
    }

    const fn paused(self) -> Event {
        self.event("paused")
    }

    const fn resumed(self) -> Event {
        self.event("resumed")
    }

    /// The game ended as the player asked, its save written.
    const fn closed(self) -> Event {
        match self {
            Self::GameHost => Event {
                fields: &[("F_EXIT", "Stopped")],
                ..self.event("save written; exiting")
            },
            Self::Windows | Self::Native => Event {
                fields: &[("F_EXIT", "Ended")],
                ..self.event("exiting")
            },
        }
    }
}

const fn compositor(
    message: &'static str,
    fields: &'static [(&'static str, &'static str)],
) -> Event {
    Event {
        identifier: "hearth-compositor",
        message,
        fields,
    }
}

/// The steps of a new console's first boot, by the name the shell records each under once
/// it is done.
const FIRST_BOOT: [(&str, Event); 6] = [
    ("language", first_boot_step(&[("COMPLETED", "Language")])),
    (
        "controller",
        first_boot_step(&[("COMPLETED", "Controller")]),
    ),
    (
        "date-and-time",
        first_boot_step(&[("COMPLETED", "DateAndTime")]),
    ),
    (
        "interface-size",
        first_boot_step(&[("COMPLETED", "InterfaceSize")]),
    ),
    ("profile", first_boot_step(&[("COMPLETED", "Profile")])),
    ("games", first_boot_step(&[("COMPLETED", "Games")])),
];

/// What takes a player through each step.
type FirstBootPresses = [&'static [Press]; FIRST_BOOT.len()];

/// Changes nothing, from the focus each step starts with: A on the language, A twice to check
/// the controller and go on, down to Next under the clock's rows, A on the size, A on Next
/// under the profile, and A on Go to home, or on Import with games on a drive.
const KEEP_EVERYTHING: FirstBootPresses = [
    &[Press::A],
    &[Press::A, Press::A],
    &[Press::Down, Press::Down, Press::Down, Press::Down, Press::A],
    &[Press::A],
    &[Press::A],
    &[Press::A],
];

/// As `KEEP_EVERYTHING`, but chooses French, which comes after English, then the time of
/// Paris, whose region and city the lists start on in French, and hours counted to twelve.
const CHOOSE_FRENCH_AND_PARIS: FirstBootPresses = [
    &[Press::Down, Press::A],
    &[Press::A, Press::A],
    &[
        Press::A,
        Press::A,
        Press::A,
        Press::Down,
        Press::Down,
        Press::Down,
        Press::Right,
        Press::Down,
        Press::A,
    ],
    &[Press::A],
    &[Press::A],
    &[Press::A],
];

/// Where the system and the shell keep these choices.
const LOCALE: &str = "/etc/locale.conf";
const TIME_ZONE: &str = "/etc/localtime";
const SETTINGS: &str = "/var/lib/hearth/settings.toml";

/// The shell's record of the first boot.
const FIRST_BOOT_RECORD: &str = "/var/lib/hearth/first-boot.toml";

/// Waits from power on, on an emulated machine without hardware acceleration.
const BOOT_TIMEOUT: Duration = Duration::from_secs(180);
/// Waits for a step the shell or the game host takes on a press.
const STEP_TIMEOUT: Duration = Duration::from_secs(60);
/// Waits until the games of a drive are imported, the installer of one run to its end.
const IMPORT_TIMEOUT: Duration = Duration::from_secs(300);
/// Waits until the first Windows game of a console is in front.
const WINDOWS_START_TIMEOUT: Duration = Duration::from_secs(300);
/// Waits until an update is written to the disk.
const UPDATE_TIMEOUT: Duration = Duration::from_secs(180);
/// Waits until the system is copied to a disk.
const INSTALLATION_TIMEOUT: Duration = Duration::from_secs(300);

/// Longer than any transition of the shell, so that a picture shows a screen at rest.
const REST_TIME: Duration = Duration::from_secs(2);
/// The drive of a PlayStation takes some six seconds to start and to read what the game of two
/// discs shows; this leaves room for a slow machine.
const DISC_READ_TIME: Duration = Duration::from_secs(15);
/// Characters of the name a profile starts with, "Profile <n>".
const DEFAULT_NAME_LENGTH: usize = 9;
/// Keys of the on-screen keyboard in QWERTY, by row and column from its top left corner.
const BACKSPACE: Key = (0, 10);
const E: Key = (1, 2);
const O: Key = (1, 8);
const Z: Key = (3, 2);
const DONE: Key = (4, 10);

/// Takes the pointer from the middle of the screen onto the button of `tests/windows/question.c`,
/// which starts at a fifteenth of the height of the screen from there and is ten times as wide:
/// the pointer crosses a little more than that height in a second.
const PUSH_TO_BUTTON: Duration = Duration::from_millis(250);

/// More than a list of the settings holds, so that Down as many times ends on its last item.
const LIST_END: usize = 10;
const POLL_INTERVAL: Duration = Duration::from_millis(100);

/// Directory shared with the harness, which creates `captured-<name>` there once it has
/// taken the picture that `capture <name>` asked for.
const RESULTS_DIR: &str = "/run/hearthvm";
/// File that it creates there once a finger has pressed the key that `touch <row> <column>`
/// asked for.
const TOUCHED: &str = "touched";

type Key = (u8, u8);

pub struct Driver {
    controller: Controller,
    journal: Journal,
    engine: Engine,
}

impl Driver {
    /// Waits for the shell, plugs the gamepad in and waits until the shell can be driven
    /// with it, then goes through what is left of the first boot, to home. On a `handheld`,
    /// the gamepad must first have become the first player, before the built-in controller.
    pub fn start(handheld: bool) -> Result<Self> {
        Self::start_after(&[HOME_SHOWN], handheld)
    }

    /// As `start`, with a USB drive in the console, which the shell has read for games: the
    /// first boot leads to Import.
    pub fn start_with_drive(handheld: bool) -> Result<Self> {
        Self::start_after(&[HOME_SHOWN, DRIVE_READ], handheld)
    }

    /// As `start_with_drive`, for a player who chooses another language, time zone and time
    /// format than those of a new console.
    pub fn start_with_drive_and_choices(handheld: bool) -> Result<Self> {
        let mut driver = Self::plug_in_after(&[HOME_SHOWN, DRIVE_READ], handheld)?;
        driver.complete_first_boot(CHOOSE_FRENCH_AND_PARIS)?;
        Ok(driver)
    }

    /// The choices of `start_with_drive_and_choices` outlived the restart of the console.
    pub fn check_choices() -> Result<()> {
        for (file, line) in [
            (LOCALE, "LANG=fr_FR.UTF-8"),
            (SETTINGS, "time-format = \"twelve\""),
        ] {
            let content = fs::read_to_string(file).with_context(|| format!("reading {file}"))?;
            if !content.lines().any(|other| other == line) {
                bail!("{file} does not hold `{line}`");
            }
        }
        let zone = fs::read_link(TIME_ZONE).with_context(|| format!("reading {TIME_ZONE}"))?;
        if !zone.ends_with("Europe/Paris") {
            bail!("the time zone is {}", zone.display());
        }
        Ok(())
    }

    /// As `start`, with a USB drive in the console, on which the shell has found an update.
    pub fn start_with_update(handheld: bool) -> Result<Self> {
        Self::start_after(&[HOME_SHOWN, UPDATE_FOUND], handheld)
    }

    fn start_after(events: &[Event], handheld: bool) -> Result<Self> {
        let mut driver = Self::plug_in_after(events, handheld)?;
        driver.complete_first_boot(KEEP_EVERYTHING)?;
        Ok(driver)
    }

    /// As `start`, on the installation medium, up to its choice of the language, once the
    /// shell has found the disk of the console.
    pub fn start_installer(handheld: bool) -> Result<Self> {
        Self::plug_in_after(&[HOME_SHOWN, DISKS_LISTED], handheld)
    }

    /// As `start`, on a console whose shell cannot start, up to the failure screen.
    pub fn start_on_failure(handheld: bool) -> Result<Self> {
        Self::plug_in_after(&[FAILURE_SHOWN], handheld)
    }

    fn plug_in_after(events: &[Event], handheld: bool) -> Result<Self> {
        let mut journal = Journal::follow()?;
        journal.wait(events, BOOT_TIMEOUT)?;
        let mut driver = Self {
            controller: Controller::connect()?,
            journal,
            engine: Engine::GameHost,
        };
        driver.wait(&[GAMEPAD_REGISTERED, INPUT_TO_SHELL])?;
        if handheld {
            driver.wait(&[CONTROLLERS_REORDERED])?;
        }
        Ok(driver)
    }

    /// The gamepad, still plugged in.
    pub fn into_controller(self) -> Controller {
        self.controller
    }

    /// Whether an earlier boot went through the first steps of a new console.
    pub fn is_set_up() -> bool {
        Path::new(FIRST_BOOT_RECORD).exists()
    }

    fn complete_first_boot(&mut self, presses: FirstBootPresses) -> Result<()> {
        let record = match fs::read_to_string(FIRST_BOOT_RECORD) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => String::new(),
            record => record.with_context(|| format!("reading {FIRST_BOOT_RECORD}"))?,
        };
        let done = FIRST_BOOT
            .iter()
            .position(|(name, _)| record.contains(&format!("\"{name}\"")))
            .map_or(0, |last| last + 1);
        for ((_, step), presses) in FIRST_BOOT.into_iter().zip(presses).skip(done) {
            self.press_all(presses)?;
            self.wait(&[step])?;
        }
        Ok(())
    }

    /// From the choice of the language, installs the system in French on the only disk of the
    /// console, with a picture of each screen on the way.
    pub fn install(&mut self) -> Result<()> {
        // The languages are in the order of their names: French is last.
        self.press_all(&[Press::Down; LIST_END])?;
        self.capture("installer-language")?;
        self.controller.press(Press::A)?;
        self.wait(&[first_boot_step(&[("COMPLETED", "Language")])])?;
        self.capture("installer-disk")?;
        // Install, which has the focus, then the button of the dialog that erases.
        self.press_all(&[Press::A, Press::Right])?;
        self.capture("installer-dialog")?;
        self.controller.press(Press::A)?;
        self.capture("installer-writing")?;
        println!("waiting for: {}", INSTALLED.message);
        self.journal.wait(&[INSTALLED], INSTALLATION_TIMEOUT)?;
        self.capture("installer-done")
    }

    /// Restarts the console, as turning it off, then on again would.
    pub fn restart(&self) -> Result<()> {
        systemctl(&[], &["reboot"])
    }

    /// A on the first game of home's row, which has the focus when home first shows.
    pub fn launch_first_game(&mut self) -> Result<()> {
        self.controller.press(Press::A)?;
        self.wait(&[GAME_LAUNCHED, INPUT_TO_GAME])?;
        println!("game launched");
        Ok(())
    }

    /// As `launch_first_game`, for a Windows game, the first of the console: the environment
    /// it needs is prepared first.
    pub fn launch_first_windows_game(&mut self) -> Result<()> {
        self.engine = Engine::Windows;
        self.controller.press(Press::A)?;
        self.journal
            .wait(&[GAME_LAUNCHED, INPUT_TO_GAME], WINDOWS_START_TIMEOUT)?;
        println!("Windows game launched");
        Ok(())
    }

    /// As `launch_first_game`, for a Windows game, whose environment is there from an earlier
    /// start.
    pub fn launch_windows_game_again(&mut self) -> Result<()> {
        self.engine = Engine::Windows;
        self.controller.press(Press::A)?;
        self.wait_without(&[GAME_LAUNCHED, INPUT_TO_GAME], &[ENVIRONMENT_PREPARED])?;
        println!("Windows game launched again");
        Ok(())
    }

    /// From Import, which the first boot opens when a USB drive holds games, imports every
    /// one of them, with a picture of each screen on the way, and goes to home, where the
    /// first of them has the focus.
    pub fn import_games(&mut self) -> Result<()> {
        self.import(&[IMPORT_FINISHED])?;
        self.capture("home-imported")
    }

    /// As `import_games`, with two games on the drive and a package that proves damaged once it is
    /// copied, which the console refuses.
    pub fn import_beside_a_damaged_game(&mut self) -> Result<()> {
        self.import(&[DAMAGED_GAME_REFUSED, TWO_OF_THREE_IMPORTED])?;
        self.capture("home-imported")
    }

    /// As `import_games`, from the page "Add", which Import goes back to.
    pub fn import_games_from_add(&mut self) -> Result<()> {
        self.import(&[IMPORT_FINISHED])?;
        self.controller.press(Press::Home)?;
        self.capture("home-imported")
    }

    /// From home, removes the game in focus, then imports it again from the USB drive, which
    /// stayed plugged in and is read again.
    pub fn remove_and_import_again(&mut self) -> Result<()> {
        // Remove game is the last of the options, and the dialog has the focus on Cancel.
        self.controller.press(Press::Menu)?;
        self.press_all(&[Press::Down; LIST_END])?;
        self.press_all(&[Press::A, Press::Right])?;
        self.capture("game-to-remove")?;
        self.controller.press(Press::A)?;
        self.wait(&[GAME_REMOVED, DRIVE_READ])?;
        // Add is under the recent row, and its page has the focus on the USB drive.
        self.press_all(&[Press::Down, Press::A, Press::A])?;
        self.capture("import-again")?;
        self.controller.press(Press::A)?;
        println!("waiting for: {}", REMOVED_GAME_IMPORTED.message);
        self.journal
            .wait(&[REMOVED_GAME_IMPORTED], IMPORT_TIMEOUT)?;
        self.press_all(&[Press::A, Press::Home])
    }

    /// As `import_games`, with two games and a patch of the first on the drive. The patch goes
    /// into its game, and the other game, which asks a question before it installs, waits for
    /// the player in the transfers.
    pub fn import_beside_a_game_that_asks(&mut self) -> Result<()> {
        self.import(&[INSTALLER_WAITS, ONE_GAME_WAITS])?;
        self.capture("home-imported")
    }

    /// From home, opens what the game that waits in the transfers asks, types the word it wants
    /// with the on-screen keyboard and clicks its button with the pointer, which installs it.
    /// The first game imported keeps the focus, behind it.
    pub fn answer_the_game_that_asks(&mut self) -> Result<()> {
        // Add is under the recent row, and Transfers over the drive, its first row.
        self.press_all(&[Press::Down, Press::A, Press::Up, Press::A])?;
        self.capture("transfers")?;
        // Answer is the first option of the one transfer; its dialog has the focus on Cancel.
        self.press_all(&[Press::A, Press::A])?;
        self.capture("question-offered")?;
        self.press_all(&[Press::Right, Press::A])?;
        println!("waiting for: {}", INSTALLER_SHOWN.message);
        self.journal
            .wait(&[INSTALLER_SHOWN, INPUT_TO_GAME], WINDOWS_START_TIMEOUT)?;
        self.capture("question")?;
        self.open_keyboard()?;
        self.capture("question-keyboard")?;
        // From G, on the row of A and S: G, A, S.
        self.controller.press(Press::A)?;
        self.press_all(&[Press::Left; 4])?;
        self.press_all(&[Press::A, Press::Right, Press::A, Press::B])?;
        self.wait(&[INPUT_TO_GAME])?;
        self.capture("question-answered")?;
        self.controller.push_right(PUSH_TO_BUTTON)?;
        self.controller.press(Press::A)?;
        println!("waiting for: {}", GAME_INSTALLED.message);
        self.journal
            .wait(&[GAME_INSTALLED, INPUT_TO_SHELL], IMPORT_TIMEOUT)?;
        self.capture("home-answered")
    }

    fn import(&mut self, finished: &[Event]) -> Result<()> {
        self.capture("import")?;
        // Every new game is chosen, and the button that imports them has the focus.
        self.controller.press(Press::A)?;
        let messages: Vec<&str> = finished.iter().map(|event| event.message).collect();
        println!("waiting for: {}", messages.join(", "));
        self.journal.wait(finished, IMPORT_TIMEOUT)?;
        self.capture("import-done")?;
        // OK.
        self.controller.press(Press::A)
    }

    /// From Import, which the first boot opens, has the harness plug a second drive in, has the
    /// console prepare it for games from Settings, and opens Import from the page "Add".
    pub fn prepare_games_drive(&mut self) -> Result<()> {
        println!("plug the drive for games in");
        self.wait(&[DISKS_LISTED])?;
        self.controller.press(Press::Home)?;
        self.open_settings()?;
        // Storage is over Region and System; the disks are its last rows, the new one the last.
        self.press_all(&[Press::Up, Press::Up, Press::Right])?;
        self.press_all(&[Press::Down; LIST_END])?;
        // The dialog has the focus on Cancel.
        self.press_all(&[Press::A, Press::Right])?;
        self.capture("drive-to-erase")?;
        self.controller.press(Press::A)?;
        self.wait(&[GAMES_DRIVE_CONNECTED])?;
        self.capture("drive-ready")?;
        // Add is left of Settings, which has the focus again under the recent row, and its page
        // has the focus on the USB drive.
        self.press_all(&[Press::Home, Press::Down, Press::Left, Press::A, Press::A])
    }

    /// Has the harness unplug the drive of the game being played, and waits for home.
    pub fn unplug_games_drive(&mut self) -> Result<()> {
        println!("unplug the drive for games");
        self.wait(&[GAME_ENDED, HOME_SHOWN, INPUT_TO_SHELL])?;
        self.capture("home-without-drive")
    }

    /// A on the first game of home's row, whose drive is away: the console asks for it.
    pub fn choose_game_without_its_drive(&mut self) -> Result<()> {
        self.controller.press(Press::A)?;
        self.capture("drive-asked-for")
    }

    /// Has the harness plug the drive for games in, and waits until its games can be played.
    pub fn plug_games_drive_in(&mut self) -> Result<()> {
        println!("plug the drive for games in");
        self.wait(&[GAMES_DRIVE_CONNECTED])
    }

    /// From the home of a console without games, installs the program of the one recipe of the
    /// USB drive, with a picture of each screen on the way, and goes back to home, where it has
    /// the focus.
    pub fn install_program(&mut self) -> Result<()> {
        self.engine = Engine::Native;
        // Add is under the recent row, the drive is its one row, and the recipe that of Import.
        self.press_all(&[Press::Down, Press::A, Press::A])?;
        self.capture("recipes")?;
        self.controller.press(Press::A)?;
        self.capture("recipe")?;
        // Install has the focus, with the one file of the drive that can be the player's.
        self.controller.press(Press::A)?;
        println!("waiting for: {}", PROGRAM_INSTALLED.message);
        self.journal.wait(&[PROGRAM_INSTALLED], IMPORT_TIMEOUT)?;
        self.press_all(&[Press::B, Press::B, Press::Up])?;
        self.capture("home-installed")
    }

    /// Replays `recording` over and over for `length`, then to its end.
    pub fn play(&mut self, recording: &Recording, length: Duration) -> Result<()> {
        let end = Instant::now() + length;
        while Instant::now() < end {
            self.controller.replay(recording)?;
        }
        println!("played for {}s", length.as_secs());
        Ok(())
    }

    /// From the game to home with a press of HOME, and back with A on its tile.
    pub fn round_trip(&mut self) -> Result<()> {
        self.controller.press(Press::Home)?;
        self.wait(&[self.engine.paused(), HOME_SHOWN, INPUT_TO_SHELL])
            .context("a press of HOME did not show home; a slow machine can make it a hold")?;
        self.controller.press(Press::A)?;
        self.wait_for_the_game()?;
        println!("HOME left the game and A came back to it");
        Ok(())
    }

    /// From the game to the menu, which a hold of HOME opens over it, to home with a press of
    /// HOME, and back with A, with a picture of each screen on the way.
    pub fn round_trip_with_pictures(&mut self) -> Result<()> {
        self.capture("game")?;
        self.controller.hold(Press::Home)?;
        self.wait_without(&[INPUT_TO_SHELL], &[self.engine.paused()])
            .context("the menu did not open over the running game")?;
        self.capture("quick-access")?;
        self.journal
            .refuse(&[self.engine.paused()])
            .context("the game stopped under the menu")?;
        self.controller.press(Press::Home)?;
        self.wait(&[self.engine.paused(), HOME_SHOWN])?;
        self.capture("home")?;
        // The suspended game has the focus when home shows.
        self.controller.press(Press::A)?;
        self.wait_for_the_game()
    }

    /// From the game to home, with Close game of quick access, whose dialog has the focus on
    /// Cancel.
    pub fn close_game(&mut self) -> Result<()> {
        self.controller.hold(Press::Home)?;
        self.wait(&[INPUT_TO_SHELL])?;
        // Over Sleep and Power, the last two entries.
        self.press_all(&[Press::Down; LIST_END])?;
        self.press_all(&[Press::Up, Press::Up, Press::A, Press::Right, Press::A])?;
        self.wait(&[self.engine.closed(), HOME_SHOWN])?;
        println!("game closed");
        Ok(())
    }

    /// From the program, types the letter that has the focus, G, and Enter with the on-screen
    /// keyboard of quick access, and closes the keyboard.
    pub fn type_into_the_program(&mut self) -> Result<()> {
        self.open_keyboard()?;
        self.capture("program-keyboard")?;
        self.press_all(&[Press::A, Press::Menu, Press::B])?;
        self.wait(&[INPUT_TO_GAME])
    }

    /// From the program in front, opens the on-screen keyboard of quick access over it.
    fn open_keyboard(&mut self) -> Result<()> {
        self.controller.hold(Press::Home)?;
        self.wait(&[INPUT_TO_SHELL])?;
        // Over the entry that ends the program, Sleep and Power, the last three.
        self.press_all(&[Press::Down; LIST_END])?;
        self.press_all(&[Press::Up, Press::Up, Press::Up, Press::A])
    }

    /// From a game on the television, chooses Both in the menu's Screen row, which is under
    /// the volume, and goes back to the game, which applies the choice.
    pub fn use_both_displays(&mut self) -> Result<()> {
        self.controller.hold(Press::Home)?;
        self.wait(&[INPUT_TO_SHELL])?;
        // From External, past This screen.
        self.press_all(&[Press::Down, Press::Right, Press::Right])?;
        self.controller.hold(Press::Home)?;
        self.wait(&[INPUT_TO_GAME])
    }

    /// From the game of two discs on its first one, puts the second in the drive, from
    /// Change disc of quick access, which is under the volume.
    pub fn change_to_second_disc(&mut self) -> Result<()> {
        self.controller.hold(Press::Home)?;
        self.wait(&[INPUT_TO_SHELL])?;
        // The disc in the drive has the focus.
        self.press_all(&[Press::Down, Press::A, Press::Down])?;
        self.capture("disc-menu")?;
        self.controller.press(Press::A)?;
        self.wait(&[INPUT_TO_GAME, DISC_CHANGED])
    }

    /// From home, calls the current profile "Ada", with the gamepad alone.
    pub fn name_the_first_player(&mut self) -> Result<()> {
        // The profile button is over the recent row, and the name is the first row of the page.
        self.press_all(&[Press::Up, Press::A, Press::Y, Press::A])?;
        self.capture("name-to-change")?;
        self.press_all(&[Press::X; DEFAULT_NAME_LENGTH])?;
        // From G, along its row: A, D and A.
        self.press_all(&[Press::Left; 4])?;
        self.press_all(&[Press::A, Press::Right, Press::Right, Press::A])?;
        self.press_all(&[Press::Left, Press::Left, Press::A])?;
        self.capture("name-by-controller")?;
        // To Profiles, then to home.
        self.press_all(&[Press::Menu, Press::B, Press::B, Press::Down])
    }

    /// From home, adds a second profile with the second picture, and calls it "Zoe" with a
    /// finger.
    pub fn add_a_player_by_touch(&mut self) -> Result<()> {
        self.press_all(&[Press::Up, Press::A, Press::Right, Press::A])?;
        self.capture("profile-pictures")?;
        self.press_all(&[Press::Right, Press::A])?;
        self.capture("profile-added")?;
        for _ in 0..DEFAULT_NAME_LENGTH {
            self.touch(BACKSPACE)?;
        }
        for key in [Z, O, E] {
            self.touch(key)?;
        }
        self.capture("name-by-touch")?;
        self.touch(DONE)?;
        self.capture("profiles")?;
        self.press_all(&[Press::B, Press::Down])
    }

    /// As `launch_first_game`, on a console with several profiles, which asks who plays: the
    /// current one has the focus. `picture` names the picture of the question.
    pub fn launch_as_current_player(&mut self, picture: &str) -> Result<()> {
        self.controller.press(Press::A)?;
        self.capture(picture)?;
        self.launch_first_game()
    }

    /// From the game to the home of the profile that is beside the current one on Profiles,
    /// which closes the game.
    pub fn change_player(&mut self, side: Press) -> Result<()> {
        self.controller.press(Press::Home)?;
        self.wait(&[self.engine.paused(), HOME_SHOWN, INPUT_TO_SHELL])?;
        // On the dialog that asks to close the game, Cancel has the focus.
        self.press_all(&[Press::Up, Press::A, side, Press::A, Press::Right, Press::A])?;
        self.wait(&[GAME_ENDED])?;
        // The shell then stores the time played and the profile, and home shows.
        thread::sleep(REST_TIME);
        Ok(())
    }

    /// Has the harness press `key` of the on-screen keyboard with a finger.
    fn touch(&mut self, (row, column): Key) -> Result<()> {
        self.ask(&format!("touch {row} {column}"), TOUCHED)
    }

    /// As `capture`, once the game has read the disc in the drive.
    pub fn capture_disc(&mut self, name: &str) -> Result<()> {
        thread::sleep(DISC_READ_TIME);
        self.capture(name)
    }

    /// As `capture`, with A held, which the game shows.
    pub fn capture_play(&mut self, name: &str) -> Result<()> {
        self.controller.set(Press::A, true)?;
        self.capture(name)?;
        self.controller.set(Press::A, false)
    }

    /// Has the harness unplug the television, and waits until the console has seen it.
    pub fn unplug_television(&mut self) -> Result<()> {
        println!("unplug the television");
        self.wait(&[DISPLAY_DISCONNECTED])
    }

    /// Has the harness plug the television in again, and waits until the console has seen it.
    pub fn plug_television_in(&mut self) -> Result<()> {
        println!("plug the television in");
        self.wait(&[DISPLAY_CONNECTED])
    }

    /// Waits until the suspended game is back in front and running.
    fn wait_for_the_game(&mut self) -> Result<()> {
        self.wait(&[GAME_RESUMED, self.engine.resumed(), INPUT_TO_GAME])
    }

    /// Starts writing the update on the USB drive to the slot that is not running.
    pub fn write_update(&mut self) -> Result<()> {
        systemctl(
            &PLAYER,
            &["start", "--no-block", "hearth-vm-write-update.service"],
        )?;
        self.wait(&[UPDATE_BEING_WRITTEN])
    }

    /// From home, applies the update on the USB drive from Settings.
    pub fn apply_update(&mut self) -> Result<()> {
        self.open_update()?;
        self.accept_update()
    }

    /// From home, once the console told of an update online, has Settings find it, and
    /// applies it.
    pub fn apply_update_online(&mut self) -> Result<()> {
        self.wait(&[UPDATE_ONLINE])?;
        self.capture("update-online-notice")?;
        self.open_update()?;
        self.wait(&[UPDATE_ONLINE])?;
        self.capture("update-online")?;
        self.accept_update()
    }

    /// From home: System update in Settings, the first row of its section.
    fn open_update(&mut self) -> Result<()> {
        self.open_system_settings()?;
        self.controller.press(Press::A)
    }

    /// Update on its stage, until it is ready.
    fn accept_update(&mut self) -> Result<()> {
        self.controller.press(Press::A)?;
        println!("waiting for: {}", UPDATE_READY.message);
        self.journal.wait(&[UPDATE_READY], UPDATE_TIMEOUT)
    }

    /// A on Restart, which has the focus once the update is ready, after a picture of it if
    /// `pictured`.
    pub fn restart_updated(&mut self, pictured: bool) -> Result<()> {
        if pictured {
            self.capture("update-ready")?;
        } else {
            thread::sleep(REST_TIME);
        }
        self.controller.press(Press::A)
    }

    /// From home: Settings, on its last section.
    fn open_settings(&mut self) -> Result<()> {
        // Settings is under the recent row, right of Add.
        self.press_all(&[Press::Down, Press::Right, Press::A])?;
        self.press_all(&[Press::Down; LIST_END])
    }

    /// From home: Settings, its last section, the first row of it.
    fn open_system_settings(&mut self) -> Result<()> {
        self.open_settings()?;
        self.controller.press(Press::Right)
    }

    /// From home: the last row of Settings, Factory reset, the button that erases, then the
    /// same one in the dialog, which takes the focus.
    pub fn open_reset_dialog(&mut self) -> Result<()> {
        self.open_system_settings()?;
        self.press_all(&[Press::Down; LIST_END])?;
        self.press_all(&[Press::A, Press::Down, Press::A, Press::Right])
    }

    /// A on the button of the dialog that erases.
    pub fn erase(&mut self) -> Result<()> {
        self.controller.press(Press::A)
    }

    /// From the failure screen, whose first row has the focus, has the console erase
    /// everything.
    pub fn erase_after_failure(&mut self) -> Result<()> {
        self.capture("failure")?;
        self.press_all(&[Press::Down, Press::A, Press::Right])?;
        self.capture("failure-dialog")?;
        self.controller.press(Press::A)
    }

    fn press_all(&mut self, presses: &[Press]) -> Result<()> {
        presses
            .iter()
            .try_for_each(|&press| self.controller.press(press))
    }

    /// Has the harness take a picture of the screen, once at rest, under `name`.
    fn capture(&mut self, name: &str) -> Result<()> {
        thread::sleep(REST_TIME);
        self.ask(&format!("capture {name}"), &format!("captured-{name}"))
    }

    /// Asks the harness for `request`, and waits until it creates the file `answer`.
    fn ask(&self, request: &str, answer: &str) -> Result<()> {
        let answer = Path::new(RESULTS_DIR).join(answer);
        // The answer to an earlier request.
        match fs::remove_file(&answer) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => {
                return Err(err).with_context(|| format!("removing {}", answer.display()));
            }
            _ => {}
        }
        println!("{request}");
        let deadline = Instant::now() + STEP_TIMEOUT;
        while !answer.exists() {
            if Instant::now() >= deadline {
                bail!("the harness did not answer `{request}` within {STEP_TIMEOUT:?}");
            }
            thread::sleep(POLL_INTERVAL);
        }
        Ok(())
    }

    /// Replays `recording` once.
    pub fn replay(&mut self, recording: &Recording) -> Result<()> {
        self.controller.replay(recording)
    }

    /// Waits for `events`, saying so first, so that the journal shows where a failed drive
    /// stopped.
    fn wait(&mut self, events: &[Event]) -> Result<()> {
        self.wait_without(events, &[])
    }

    /// Waits as [`Self::wait`] does, and fails if any of `refused` is logged first.
    fn wait_without(&mut self, events: &[Event], refused: &[Event]) -> Result<()> {
        let messages: Vec<&str> = events.iter().map(|event| event.message).collect();
        println!("waiting for: {}", messages.join(", "));
        self.journal.wait_without(events, refused, STEP_TIMEOUT)
    }

    /// Kills the shell as a crash would, and waits for its replacement.
    pub fn kill_shell(&mut self) -> Result<()> {
        systemctl(
            &PLAYER,
            &["kill", "--signal=SIGKILL", "hearth-shell.service"],
        )?;
        println!("shell killed");
        self.wait(&[SHELL_READY])
    }

    /// Kills InputPlumber as a crash would, and waits until the game can be played with the
    /// gamepad again.
    pub fn kill_input_plumber(&mut self) -> Result<()> {
        systemctl(&[], &["kill", "--signal=SIGKILL", INPUT_PLUMBER])?;
        println!("InputPlumber killed");
        self.wait(&[INPUT_PLUMBER_GONE])?;
        self.wait(&[GAMEPAD_REGISTERED, INPUT_TO_GAME])
    }
}

/// Has the service manager that `manager`, options of systemctl, selects do `command`.
pub fn systemctl(manager: &[&str], command: &[&str]) -> Result<()> {
    let status = Command::new("systemctl")
        .args(manager)
        .args(command)
        .status()
        .context("running systemctl")?;
    if !status.success() {
        bail!("systemctl {} failed with {status}", command.join(" "));
    }
    Ok(())
}
