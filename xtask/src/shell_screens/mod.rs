//! `cargo xtask shell-screens`: the real shell under the real compositor's
//! headless backend, captured at the output sizes the design targets, with
//! geometric checks of home on the captures.
//!
//! A console that has no controller asks for one, until two are connected.
//! One without a controller, but with a touch screen, is used by finger.
//! One starts from the installation medium, and goes through the installer.
//! Another starts for the first time, and goes through its first boot. Then,
//! for each library (no game, 3 games, and more than the recent row holds)
//! and each size, a fresh compositor drives one virtual output, beside which
//! a display is connected for a while, and a fresh shell runs on it, against
//! the library imported by `hearth-library` and two controllers of a fake
//! InputPlumber on a private system bus, through which the buttons are
//! pressed, and the battery of a fake UPower there. It also gets a
//! notification socket, on which it must report readiness once, as
//! `hearth-shell.service` (`Type=notify`) expects, and its log must hold the
//! journal lines of the shell contract (`ARCHITECTURE.md`) and no warning of
//! the QML engine.
//!
//! The life of a console comes first, at each size: the boot scene while the
//! library opens, home, a shell that goes and the next one, between which
//! home stays, and the boot scene again at a shutdown, which waits for it. Then
//! comes that of a console whose shell went for good, where the recovery client
//! shows the failure screen.
//! Before it, a console with networks in range joins one.
//!
//! The libraries with games have three profiles, and the other one lets the
//! shell create its profile. With 3 games, the language of the system then
//! changes to French, which the shell follows at once, and the shell plays one
//! as another profile, chosen in "Who's playing?", so that quick access and
//! its dialogs show over a real game: `hearth-emu` with the test core of
//! its level 2 scenarios, in a game unit that `hearth-games` starts on the
//! systemd user manager of the session bus, as in the image. The manager
//! must be systemd 257 or later, for `PrivatePIDs=`, allow unprivileged user
//! namespaces and run a PipeWire server with a default sink, whose volume the
//! captures change, then restore.

mod devices;
mod engine;
mod first_boot;
mod fixture;
mod installer;
pub(crate) mod layout;
mod lifecycle;
mod logind;
mod lost_controllers;
mod network;
mod no_controller;
mod recovery;
mod sink;
mod touch;

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixDatagram, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

use hearth_test_inputplumber::{DisplayDevice, FakeInputPlumber, FakeUPower, SystemBus};
use hearth_test_localed::FakeLocaled;
use hearth_test_sysupdate::{DAMAGED, FakeSysupdate, Network, Updates, Writing};
use hearth_test_timedated::FakeTimedated;
use hearth_test_udisks::{FakeDrive, FakeUdisks};

use crate::cover;
use crate::shell_screens::engine::Engine;
use crate::shell_screens::layout::{
    CLOSE_GAME, FILL_ROW, Frame, Home, POWER, REGION_SECTION, ROW_SLOTS, SCREEN_OFF_ROW,
    SETTINGS_SECTIONS, STORAGE_SECTION, SUCCESS, WARNING,
};
use crate::shell_screens::sink::SinkVolume;
use crate::{recreate_dir, repo_root, run_command};

/// Output sizes: 16:10 handheld, 16:9, 21:9 and 4:3.
pub(crate) const SIZES: [(u32, u32); 4] = [(1280, 800), (1920, 1080), (2560, 1080), (1024, 768)];
pub(crate) const OUTPUT: &str = "eDP-1";
/// The display connected while home shows, which home moves to and back.
const DISPLAY: &str = "HDMI-A-1";
const DISPLAY_SIZE: &str = "1920x1080";
/// The Wayland socket the compositor creates in `XDG_RUNTIME_DIR`.
pub(crate) const SOCKET_NAME: &str = "wayland-hearth";
/// The system locales of the captures: English, then French once a game plays,
/// whose strings are longer.
const ENGLISH: &str = "en_GB.UTF-8";
const FRENCH: &str = "fr_FR.UTF-8";
/// The libraries captured, by their number of games: empty slots only, a
/// few games then empty slots, and the Library tile.
const LIBRARIES: [usize; 3] = [0, 3, fixture::TITLES.len()];
/// The library and the size at which the shell is left alone until its
/// display turns off: it takes a minute.
const LEFT_ALONE: (usize, &str) = (0, "1280x800");
/// The level of the dimmed picture, `idleDimLevel`.
const IDLE_DIM_LEVEL: f64 = 0.3;
/// The library a game is played from.
const PLAYED_LIBRARY: usize = 3;
/// The volume of the default sink, in percent, before the captures lower it,
/// and what one press of a volume key takes off it (feedback.md, "Volume").
const VOLUME: u32 = 50;
const VOLUME_STEP: u32 = 5;
/// The key's code in the kernel's `input-event-codes.h`.
const KEY_VOLUMEDOWN: u32 = 114;
/// The first city of its region, and the place of that region in the list.
const TIME_ZONE: &str = "Europe/Amsterdam";
const ZONE_REGION: usize = 6;
/// The library games are imported into, some of which it holds.
const IMPORT_LIBRARY: usize = fixture::TITLES.len();
/// The version of the update on a USB drive.
const NEXT_VERSION: &str = "0.2.0";
/// What a line of the shell's log holds when the QML engine warns.
const QML_WARNINGS: [&str; 4] = ["qrc:/", "TypeError", "ReferenceError", "Binding loop"];

/// Longer than the shell waits before it dims the picture, then turns the
/// display off, with "Screen off after" at one minute.
const TIMEOUT: Duration = Duration::from_secs(45);
const POLL: Duration = Duration::from_millis(200);
/// Identical captures in a row that make a still frame.
pub(crate) const STILL: usize = 3;
/// A frame of something that moves: any one capture.
const MOVING: usize = 1;
/// The controller that presses the buttons, of the fake's two.
pub(crate) const CONTROLLER: u32 = 0;
/// `InterceptMode` the compositor gives the controllers while the shell is
/// in front (ADR 0023): every gamepad event reaches the shell.
pub(crate) const SHELL_MODE: u32 = 3;
/// `InterceptMode` it gives them while a game is: only HOME and the
/// quick button reach the shell.
const GAME_MODE: u32 = 1;
/// The shell ignores A this soon after an event changed what it does, as the
/// end of an import or of a pairing (`ACCEPT_SWALLOW_MS`).
const ACCEPT_SWALLOW: Duration = Duration::from_millis(500);
/// The tabs of the pictures captured after the first, each by its distance
/// from the one before, with the name of the capture: one in the middle of
/// the bar, and the last.
const PICTURE_TABS: [(usize, &str); 2] = [
    (3, "profile-pictures-birds"),
    (3, "profile-pictures-prints"),
];
/// The console's battery, but while its notices are captured.
const BATTERY: DisplayDevice = DisplayDevice {
    present: true,
    percentage: 62.0,
    state: 2,
    warning_level: 1,
};
/// The battery at UPower's low level.
const LOW_BATTERY: DisplayDevice = DisplayDevice {
    percentage: 15.0,
    warning_level: 3,
    ..BATTERY
};
/// The charger connected at the low level.
const CHARGING_BATTERY: DisplayDevice = DisplayDevice {
    state: 1,
    warning_level: 1,
    ..LOW_BATTERY
};
/// The battery at UPower's critical level.
const CRITICAL_BATTERY: DisplayDevice = DisplayDevice {
    percentage: 5.0,
    warning_level: 4,
    ..BATTERY
};
/// Time between a press and its release.
pub(crate) const PRESS: Duration = Duration::from_millis(60);
/// How long HOME is held to open or close quick access, which takes 500 ms.
const HOLD: Duration = Duration::from_millis(700);

#[derive(clap::Args)]
pub struct Args {
    /// Directory for the captures and the logs.
    #[arg(long, default_value = "target/shell-screens")]
    out: PathBuf,
    /// An existing directory that game units can run an engine from, writable
    /// by the user: outside `/home`, `/tmp`, `/var` and `/run`, which their
    /// sandbox replaces.
    #[arg(long)]
    games_dir: PathBuf,
    /// Output size to capture, one of those the design targets; repeat for more
    /// [default: all of them].
    #[arg(long = "size", value_name = "WIDTHxHEIGHT", value_parser = parse_size)]
    sizes: Vec<(u32, u32)>,
}

pub(crate) fn parse_size(text: &str) -> Result<(u32, u32), String> {
    let known = SIZES.map(|(width, height)| format!("{width}x{height}"));
    match known.iter().position(|name| name == text) {
        Some(index) => Ok(SIZES[index]),
        None => Err(format!("the sizes are {}", known.join(", "))),
    }
}

pub fn run(args: &Args) -> Result<()> {
    let root = repo_root();
    run_command(Command::new(env!("CARGO")).current_dir(&root).args([
        "build",
        "--locked",
        "-p",
        "hearth-compositor",
        "-p",
        "hearth-shell",
        "-p",
        "hearth-recovery",
        "-p",
        "hearth-emu",
        "-p",
        "hearth-native",
    ]))?;
    let bin = build_dir(&root);
    let out = root.join(&args.out);
    recreate_dir(&out)?;

    let work = tempfile::tempdir()?;
    let games_dir = tempfile::tempdir_in(&args.games_dir)
        .with_context(|| format!("cannot create a directory in {}", args.games_dir.display()))?;
    let engine = Engine::install(&root, &bin, games_dir.path())?;

    let bus = SystemBus::start(work.path())?;
    let udisks = FakeUdisks::start(bus.address())?;
    let localed = FakeLocaled::start(bus.address())?;
    let timedated = FakeTimedated::start(bus.address())?;
    let upower = FakeUPower::start(&bus, BATTERY)?;
    let sysupdate = FakeSysupdate::start(
        bus.address(),
        Updates {
            current: running_version()?,
            newer: Some(NEXT_VERSION),
            online: Network::Holds(NEXT_VERSION),
            writing: Writing::Waits(42),
            ..Updates::default()
        },
    )?;

    let sizes = if args.sizes.is_empty() {
        &SIZES[..]
    } else {
        &args.sizes
    };
    let sink = SinkVolume::take()?;
    let mut failures = Vec::new();
    // A run of the shell at each size, each on a new console of `games` games, its
    // captures under `name`.
    let mut at_each_size = |name: &str, games: usize, visit: Visit| -> Result<()> {
        let console = games_dir.path().join(name);
        let catalog = console.join("catalog");
        let out = out.join(name);
        fs::create_dir_all(&out)?;
        for &(width, height) in sizes {
            let size = format!("{width}x{height}");
            let data = console.join(&size).join("data");
            fixture::create(&data, &catalog, games)?;
            let runtime = work.path().join(format!("run-{name}-{size}"));
            fs::create_dir(&runtime)?;
            fs::set_permissions(&runtime, fs::Permissions::from_mode(0o700))?;
            let session = Session {
                bin: &bin,
                runtime: &runtime,
                out: &out,
                name: &size,
                bus: &bus,
                sysupdate: &sysupdate,
                sink: &sink,
                localed: &localed,
                timedated: &timedated,
            };
            fs::write(session.kernel_command_line(), "quiet\n")?;
            let found =
                visit(&session, &data, &catalog).with_context(|| format!("{name} at {size}"))?;
            failures.extend(
                found
                    .into_iter()
                    .map(|failure| format!("{name} at {size}: {failure}")),
            );
        }
        Ok(())
    };

    at_each_size(
        "no-controller",
        PLAYED_LIBRARY,
        &|session, data, catalog| {
            no_controller::capture_all(session, &upower, data, catalog, engine.manifests())
        },
    )?;
    at_each_size(
        "lost-controllers",
        PLAYED_LIBRARY,
        &|session, data, catalog| {
            lost_controllers::capture_all(session, data, catalog, engine.manifests())
        },
    )?;
    at_each_size("touch", touch::GAMES, &|session, data, catalog| {
        touch::capture_all(session, data, catalog, engine.manifests())
    })?;
    let mut plumber = FakeInputPlumber::start(&bus)?;
    plumber.add_device()?;
    plumber.add_device()?;
    at_each_size("network", PLAYED_LIBRARY, &|session, data, catalog| {
        network::capture_all(session, &plumber, data, catalog, engine.manifests())
    })?;
    at_each_size("devices", PLAYED_LIBRARY, &|session, data, catalog| {
        devices::capture_all(session, &plumber, data, catalog, engine.manifests())
    })?;
    let stand_ins = StandIns {
        plumber: &plumber,
        udisks: &udisks,
        upower: &upower,
    };
    at_each_size("lifecycle", lifecycle::GAMES, &|session, data, catalog| {
        first_boot::complete(data)?;
        lifecycle::capture(session, &engine, data, catalog)
    })?;
    at_each_size("recovery", recovery::GAMES, &|session, data, catalog| {
        first_boot::complete(data)?;
        recovery::capture_all(session, &plumber, data, catalog, engine.manifests())
    })?;
    at_each_size("installer", 0, &|session, data, catalog| {
        installer::capture_all(
            session,
            &plumber,
            &udisks,
            &upower,
            data,
            catalog,
            engine.manifests(),
        )
    })?;
    at_each_size("first-boot", 0, &|session, data, catalog| {
        first_boot::capture_all(
            session,
            &plumber,
            &udisks,
            data,
            catalog,
            engine.manifests(),
        )
    })?;
    for games in LIBRARIES {
        at_each_size(
            &format!("{games}-games"),
            games,
            &|session, data, catalog| {
                first_boot::complete(data)?;
                session.capture_all(&stand_ins, data, catalog, engine.manifests(), games)
            },
        )?;
    }
    println!("captures in {}", out.display());
    if !failures.is_empty() {
        bail!("layout checks failed:\n{}", failures.join("\n"));
    }
    Ok(())
}

/// Where cargo puts what it builds in the development profile.
pub(crate) fn build_dir(root: &Path) -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR")
        .map_or_else(|| root.join("target"), PathBuf::from)
        .join("debug")
}

/// Goes through a session on the data and the catalog of a console, and
/// returns what its checks found.
type Visit<'a> = &'a dyn Fn(&Session, &Path, &Path) -> Result<Vec<String>>;

/// The services of the console that the captures drive.
struct StandIns<'a> {
    plumber: &'a FakeInputPlumber,
    udisks: &'a FakeUdisks,
    upower: &'a FakeUPower,
}

/// One output size: its compositor, its shell and their files.
struct Session<'a> {
    bin: &'a Path,
    /// The session's own sockets: control and notifications.
    runtime: &'a Path,
    out: &'a Path,
    name: &'a str,
    bus: &'a SystemBus,
    sysupdate: &'a FakeSysupdate,
    localed: &'a FakeLocaled,
    timedated: &'a FakeTimedated,
    sink: &'a SinkVolume,
}

impl Session<'_> {
    /// The kernel command line that the shell reads.
    fn kernel_command_line(&self) -> PathBuf {
        self.runtime.join("cmdline")
    }

    /// What the installer shares with the unit that installs the system.
    fn installation(&self) -> PathBuf {
        self.runtime.join("installation")
    }

    /// Starts a compositor with one output, and the shell on it.
    fn start(&self, data: &Path, catalog: &Path, engines: &Path) -> Result<Console> {
        let shell_log = self.log_path("shell");
        Ok(Console {
            compositor: self.start_compositor()?,
            notify: self.notification_socket()?,
            shell: self.start_shell(data, catalog, engines, &shell_log)?,
            control: self.control(),
            shell_log,
        })
    }

    /// Captures home, the choice of screens in quick access and the companion
    /// while a display is connected, quick access over home, a game with a
    /// cover, the system row and Settings, for `LEFT_ALONE` its picture dimmed
    /// and off, the profile button and Profiles with a name to type and the
    /// pictures, one of them for a profile added to a console without games,
    /// the notices and the dialog of the battery, the recent row scrolled to
    /// its end, then, past the row's slots, the library and quick access over
    /// it, and from `PLAYED_LIBRARY` "Who's playing?" from a tile and from the
    /// options of a game, the level indicator over home and over a game
    /// played, moved to the display and back, and closed, with its options
    /// before it is played and while it is paused,
    /// the dialog of the battery over it, and a slow launch cancelled, or
    /// into `IMPORT_LIBRARY` an import from a USB drive, the recipe of another
    /// one, whose download is damaged, then an update of the system; returns what the checks found.
    fn capture_all(
        &self,
        &StandIns {
            plumber,
            udisks,
            upower,
        }: &StandIns,
        data: &Path,
        catalog: &Path,
        engines: &Path,
        games: usize,
    ) -> Result<Vec<String>> {
        self.localed.set_locale(ENGLISH)?;
        self.sink.set(VOLUME)?;
        let library_tile = games > ROW_SLOTS;
        let tiles = ROW_SLOTS + usize::from(library_tile);
        let in_row = games.min(ROW_SLOTS);
        let Console {
            compositor,
            mut shell,
            control,
            notify,
            shell_log,
        } = self.start(data, catalog, engines)?;
        let mut captures = Captures {
            session: self,
            shell: &mut shell,
            control: &control,
            last: None,
        };
        let mut capture =
            |screen: &str, still: usize, shows: &dyn Fn(&Frame) -> bool, what: &str| {
                captures.take(screen, still, shows, what)
            };
        let mut failures = Vec::new();

        let home = capture(
            "home",
            STILL,
            &|frame| Home::new(frame).shows_home(frame),
            "home",
        )?;
        let layout = Home::new(&home);
        failures.extend(layout.check_row(&home, 0, tiles));
        failures.extend(layout.check_slots(&home, 0, tiles, in_row, library_tile));
        failures.extend(layout.check_title(&home, 0, tiles, false));
        failures.extend(layout.check_system_row(&home, None));
        failures.extend(layout.check_controllers(&home));
        failures.extend(layout.check_profile_button(&home, false));
        failures.extend(layout.check_time(&home, true));
        let mut contract = ServiceContract::default();
        contract.read(&notify, &shell_log)?;
        failures.extend(contract.check());
        let at_home = contract;

        command(&control, &format!("connect {DISPLAY}:{DISPLAY_SIZE}"))?;
        let path = self.out.join(format!("{}-home-display.png", self.name));
        let shows_home = |frame: &Frame| {
            let layout = Home::new(frame);
            layout.shows_home(frame) && layout.check_row(frame, 0, tiles).is_empty()
        };
        await_capture(&control, DISPLAY, &path, STILL, &shows_home)
            .context("waiting for home on the display")?;
        plumber.wait_mode(CONTROLLER, SHELL_MODE)?;
        press(plumber, "ui_quick")?;
        press(plumber, "ui_down")?;
        // The Screen row, under Volume, goes from External to This screen and
        // back, then on to Both. The compositor alone would leave both on. The
        // shell stores each choice.
        let settings = data.join("settings.toml");
        for (output, off, mode, screen, button) in [
            (DISPLAY, OUTPUT, "\"external\"", "display-menu", "ui_right"),
            (
                OUTPUT,
                DISPLAY,
                "\"this-screen\"",
                "display-menu-panel",
                "ui_left",
            ),
            (
                DISPLAY,
                OUTPUT,
                "\"external\"",
                "display-menu-back",
                "ui_left",
            ),
        ] {
            let path = self.out.join(format!("{}-{screen}.png", self.name));
            let shows_menu = |frame: &Frame| Home::new(frame).shows_menu(frame);
            await_capture(&control, output, &path, STILL, &shows_menu)
                .with_context(|| format!("waiting for quick access on {output}"))?;
            let unused = self.runtime.join("off.png");
            wait_until(
                || Ok(is_off(&reply(&control, &capture_line(off, &unused))?)),
                &format!("{off} to be off"),
            )?;
            wait_until(
                || Ok(fs::read_to_string(&settings).is_ok_and(|text| text.contains(mode))),
                &format!("the mode {mode} to be stored"),
            )?;
            press(plumber, button)?;
        }
        wait_until(
            || Ok(fs::read_to_string(&settings).is_ok_and(|text| text.contains("\"both\""))),
            "the mode Both to be stored",
        )?;
        press(plumber, "ui_quick")?;
        let path = self.out.join(format!("{}-display-both.png", self.name));
        await_capture(&control, DISPLAY, &path, STILL, &shows_home)
            .context("waiting for home on the display beside the panel")?;
        let path = self.out.join(format!("{}-companion.png", self.name));
        let companion = await_capture(&control, OUTPUT, &path, STILL, &|frame| {
            if games == 0 {
                layout.shows_companion_clock(frame)
            } else {
                layout.shows_companion_game(frame)
            }
        })
        .context("waiting for the companion on the panel")?;
        failures.extend(layout.check_companion_margins(&companion));
        command(&control, &format!("disconnect {DISPLAY}"))?;
        let path = self.out.join(format!("{}-home-back.png", self.name));
        await_capture(&control, OUTPUT, &path, STILL, &shows_home)
            .context("waiting for home back on the panel")?;

        hold_home(plumber)?;
        let under_menu = capture(
            "quick-access",
            STILL,
            &|frame| layout.shows_menu(frame) && !layout.shows_home(frame),
            "quick access over home",
        )?;
        failures.extend(layout.check_unfocused(&under_menu, 0, tiles));
        hold_home(plumber)?;
        capture(
            "home-again",
            STILL,
            &|frame| layout.check_row(frame, 0, tiles).is_empty(),
            "home after quick access",
        )?;

        if games == PLAYED_LIBRARY {
            press(plumber, "ui_right")?;
            let covered = capture(
                "home-cover",
                STILL,
                &|frame| layout.check_row(frame, fixture::COVERED, tiles).is_empty(),
                "focus on the game with a cover",
            )?;
            failures.extend(layout.check_title(&covered, fixture::COVERED, tiles, true));
            failures.extend(layout.check_cover(&covered, fixture::COVERED, cover::HALVES));
            press(plumber, "ui_left")?;
        }

        press(plumber, "ui_down")?;
        let system = capture(
            "home-system",
            STILL,
            &|frame| layout.check_system_row(frame, Some(0)).is_empty(),
            "the system row",
        )?;
        failures.extend(layout.check_title(&system, 0, tiles, false));
        press(plumber, "ui_right")?;
        capture(
            "home-system-settings",
            STILL,
            &|frame| layout.check_system_row(frame, Some(1)).is_empty(),
            "the Settings button",
        )?;
        press(plumber, "ui_accept")?;
        let sections = capture(
            "settings",
            STILL,
            &|frame| layout.shows_settings(frame),
            "Settings",
        )?;
        failures.extend(layout.check_sections(&sections, 0, true));
        failures.extend(layout.check_display_rows(&sections, None));
        failures.extend(layout.check_time(&sections, false));
        press(plumber, "ui_accept")?;
        let rows = capture(
            "settings-rows",
            STILL,
            &|frame| layout.check_sections(frame, 0, false).is_empty(),
            "the rows of Display",
        )?;
        failures.extend(layout.check_display_rows(&rows, Some(0)));
        if (games, self.name) == LEFT_ALONE {
            for _ in 0..SCREEN_OFF_ROW {
                press(plumber, "ui_down")?;
            }
            for _ in ["2 min", "1 min"] {
                press(plumber, "ui_left")?;
            }
            let lit = capture(
                "idle-lit",
                STILL,
                &|frame| {
                    layout
                        .check_display_rows(frame, Some(SCREEN_OFF_ROW))
                        .is_empty()
                },
                "the Screen off after row",
            )?;
            capture(
                "idle-dimmed",
                STILL,
                &|frame| frame.is_at_level(&lit, IDLE_DIM_LEVEL),
                "the dimmed picture",
            )?;
            capture(
                "idle-off",
                STILL,
                &|frame| frame.is_at_level(&lit, 0.0),
                "the picture to go black",
            )?;
            wait_until(
                || Ok(read_log(&self.log_path("compositor"))?.contains("output off")),
                "the display to turn off",
            )?;
            // It only wakes the display: the value stays, which the next two
            // presses bring to 5 min.
            press(plumber, "ui_right")?;
            capture(
                "idle-woken",
                STILL,
                &|frame| frame.is_at_level(&lit, 1.0),
                "the picture as it was",
            )?;
            for _ in ["2 min", "5 min"] {
                press(plumber, "ui_right")?;
            }
            for _ in 0..SCREEN_OFF_ROW {
                press(plumber, "ui_up")?;
            }
        }
        // The largest interface size, at which the rows may scroll.
        press(plumber, "ui_left")?;
        for _ in 0..FILL_ROW {
            press(plumber, "ui_down")?;
        }
        press(plumber, "ui_accept")?;
        wait_until(
            || {
                Ok(fs::read_to_string(&settings).is_ok_and(|text| {
                    text.contains("interface-size = \"larger\"")
                        && text.contains("screen-off-after = \"five-minutes\"")
                        && text.contains("fill-the-screen = true")
                }))
            },
            "the settings to be stored",
        )?;
        capture(
            "settings-larger",
            STILL,
            &|frame| {
                let layout = Home::larger(frame);
                layout.shows_settings(frame) && layout.check_last_row(frame).is_empty()
            },
            "the last row of Display, at the largest interface size",
        )?;
        press(plumber, "ui_accept")?;
        for _ in 0..FILL_ROW {
            press(plumber, "ui_up")?;
        }
        press(plumber, "ui_right")?;
        press(plumber, "ui_back")?;
        self.timedated.set_time_zone(TIME_ZONE)?;
        for _ in 0..STORAGE_SECTION {
            press(plumber, "ui_down")?;
        }
        capture(
            "settings-storage",
            STILL,
            &|frame| {
                layout
                    .check_sections(frame, STORAGE_SECTION, true)
                    .is_empty()
            },
            "the Storage section",
        )?;
        if games > 0 {
            press(plumber, "ui_right")?;
            press(plumber, "ui_accept")?;
            capture(
                "settings-storage-games",
                STILL,
                &|frame| layout.shows_settings_list(frame, 0),
                "the games that fill the storage",
            )?;
            press(plumber, "ui_accept")?;
            capture(
                "settings-storage-remove",
                STILL,
                &|frame| layout.check_dialog(frame, 0).is_empty(),
                "the dialog that removes a game",
            )?;
            for _ in ["the games", "the row", "the section"] {
                press(plumber, "ui_back")?;
            }
        }
        for _ in STORAGE_SECTION..REGION_SECTION {
            press(plumber, "ui_down")?;
        }
        capture(
            "settings-region",
            STILL,
            &|frame| {
                layout
                    .check_sections(frame, REGION_SECTION, true)
                    .is_empty()
            },
            "the Language and region section",
        )?;
        press(plumber, "ui_right")?;
        press(plumber, "ui_accept")?;
        let shows_list = |frame: &Frame| layout.shows_settings_list(frame, 0);
        capture("settings-language", STILL, &shows_list, "the languages")?;
        press(plumber, "ui_back")?;
        press(plumber, "ui_down")?;
        capture(
            "settings-keyboard",
            STILL,
            &|frame| layout.check_region_rows(frame, Some(1)).is_empty(),
            "the row of the keyboard layout",
        )?;
        press(plumber, "ui_down")?;
        press(plumber, "ui_accept")?;
        capture(
            "settings-zone-regions",
            STILL,
            &|frame| layout.shows_settings_list(frame, ZONE_REGION),
            "the regions of the time zones",
        )?;
        press(plumber, "ui_accept")?;
        press(plumber, "ui_down")?;
        capture(
            "settings-zone-cities",
            STILL,
            &|frame| layout.shows_settings_list(frame, 1),
            "the second city of a region",
        )?;
        for _ in ["the regions", "the row"] {
            press(plumber, "ui_back")?;
        }
        press(plumber, "ui_down")?;
        press(plumber, "ui_accept")?;
        capture("settings-clock", STILL, &shows_list, "the date and time")?;
        press(plumber, "ui_accept")?;
        capture(
            "settings-clock-edited",
            STILL,
            &|frame| layout.edits_settings_list(frame),
            "the date being edited",
        )?;
        for _ in ["the date", "the row", "the section"] {
            press(plumber, "ui_back")?;
        }
        for _ in REGION_SECTION + 1..SETTINGS_SECTIONS {
            press(plumber, "ui_down")?;
        }
        capture(
            "settings-system",
            STILL,
            &|frame| {
                layout
                    .check_sections(frame, SETTINGS_SECTIONS - 1, true)
                    .is_empty()
            },
            "the System section",
        )?;
        press(plumber, "ui_right")?;
        press(plumber, "ui_down")?;
        press(plumber, "ui_accept")?;
        let about = capture(
            "settings-about",
            STILL,
            &|frame| layout.shows_about(frame),
            "About",
        )?;
        failures.extend(layout.check_sections(&about, SETTINGS_SECTIONS - 1, false));
        press(plumber, "ui_back")?;
        press(plumber, "ui_down")?;
        press(plumber, "ui_accept")?;
        capture(
            "factory-reset",
            STILL,
            &|frame| layout.check_stage(frame, 0).is_empty(),
            "the factory reset",
        )?;
        press(plumber, "ui_down")?;
        press(plumber, "ui_accept")?;
        capture(
            "factory-reset-confirm",
            STILL,
            &|frame| layout.check_dialog(frame, 0).is_empty(),
            "the dialog that confirms the factory reset",
        )?;
        press(plumber, "ui_back")?;
        for _ in ["the row", "the section", "home"] {
            press(plumber, "ui_back")?;
        }
        press(plumber, "ui_up")?;
        capture(
            "home-from-settings",
            STILL,
            &|frame| layout.check_row(frame, 0, tiles).is_empty(),
            "home after Settings",
        )?;

        let profiles = if games == 0 {
            1
        } else {
            fixture::PROFILES.len()
        };
        press(plumber, "ui_up")?;
        capture(
            "home-profile",
            STILL,
            &|frame| layout.check_profile_button(frame, true).is_empty(),
            "the profile button",
        )?;
        press(plumber, "ui_accept")?;
        capture(
            "profiles",
            STILL,
            &|frame| layout.check_profiles(frame, profiles, 0).is_empty(),
            "Profiles",
        )?;
        press(plumber, "ui_action")?;
        capture(
            "profile-page",
            STILL,
            &|frame| layout.check_profile_page(frame).is_empty(),
            "the profile's page",
        )?;
        press(plumber, "ui_accept")?;
        capture(
            "profile-name",
            STILL,
            &|frame| layout.shows_text_entry(frame),
            "the name of the profile, to type over",
        )?;
        press(plumber, "ui_back")?;
        if profiles > 1 {
            for _ in ["Picture", "Delete profile"] {
                press(plumber, "ui_down")?;
            }
            press(plumber, "ui_accept")?;
            capture(
                "profile-remove",
                STILL,
                &|frame| layout.shows_dialog(frame),
                "the dialog that removes a profile",
            )?;
            press(plumber, "ui_back")?;
        }
        press(plumber, "ui_back")?;
        for _ in 0..profiles {
            press(plumber, "ui_right")?;
        }
        capture(
            "profiles-add",
            STILL,
            &|frame| layout.check_profiles(frame, profiles, profiles).is_empty(),
            "Add a profile",
        )?;
        press(plumber, "ui_accept")?;
        capture(
            "profile-pictures",
            STILL,
            &|frame| layout.check_pictures(frame, true).is_empty(),
            "the pictures",
        )?;
        for (tab, name) in PICTURE_TABS {
            for _ in 0..tab {
                press(plumber, "ui_r1")?;
            }
            capture(
                name,
                STILL,
                &|frame| layout.check_pictures(frame, false).is_empty(),
                "another tab of the pictures",
            )?;
        }
        if games == 0 {
            press(plumber, "ui_accept")?;
            capture(
                "profile-added-name",
                STILL,
                &|frame| layout.shows_text_entry(frame),
                "the name of the profile added",
            )?;
            press(plumber, "ui_option")?;
            capture(
                "profiles-added",
                STILL,
                &|frame| {
                    layout
                        .check_profiles(frame, profiles + 1, profiles)
                        .is_empty()
                },
                "the profile added, focused",
            )?;
        } else {
            press(plumber, "ui_back")?;
        }
        press(plumber, "ui_back")?;
        press(plumber, "ui_down")?;
        capture(
            "home-from-profiles",
            STILL,
            &|frame| layout.check_row(frame, 0, tiles).is_empty(),
            "home after Profiles",
        )?;

        upower.set(LOW_BATTERY)?;
        capture(
            "battery-low",
            STILL,
            &|frame| layout.shows_notice(frame, WARNING),
            "the notice of a low battery",
        )?;
        upower.set(CRITICAL_BATTERY)?;
        capture(
            "battery-critical",
            MOVING,
            &|frame| layout.shows_dialog(frame),
            "the dialog of a critical battery",
        )?;
        press(plumber, "ui_back")?;
        upower.set(CHARGING_BATTERY)?;
        capture(
            "battery-charging",
            STILL,
            &|frame| layout.shows_notice(frame, SUCCESS),
            "the notice of a connected charger",
        )?;
        let charging = capture(
            "battery-status",
            STILL,
            &|frame| !layout.shows_a_notice(frame),
            "the status bar after the notices",
        )?;
        failures.extend(layout.check_status(&charging));
        upower.set(BATTERY)?;

        for _ in 1..tiles {
            press(plumber, "ui_right")?;
        }
        let scrolled = capture(
            "home-scrolled",
            STILL,
            &|frame| layout.check_row(frame, tiles - 1, tiles).is_empty(),
            "the recent row scrolled to its last tile",
        )?;
        failures.extend(layout.check_row(&scrolled, tiles - 1, tiles));
        failures.extend(layout.check_slots(&scrolled, tiles - 1, tiles, in_row, library_tile));
        failures.extend(layout.check_title(&scrolled, tiles - 1, tiles, library_tile));

        if library_tile {
            press(plumber, "ui_accept")?;
            let library = capture(
                "library",
                STILL,
                &|frame| layout.shows_library(frame),
                "the library grid",
            )?;
            failures.extend(layout.check_time(&library, false));
            failures.extend(layout.check_library_title(&library));
            press(plumber, "ui_quick")?;
            let menu = capture(
                "menu",
                STILL,
                &|frame| layout.shows_menu(frame),
                "quick access",
            )?;
            failures.extend(layout.check_library_unfocused(&menu));
            failures.extend(layout.check_menu_time(&menu));
            press(plumber, "ui_quick")?;
            capture(
                "library-again",
                STILL,
                &|frame| layout.shows_library(frame) && !layout.shows_menu(frame),
                "the library after quick access",
            )?;
            for _ in 1..layout.library_columns() {
                press(plumber, "ui_right")?;
            }
            capture(
                "library-row-end",
                STILL,
                &|frame| layout.library_row_end_ringed(frame),
                "focus at the end of the library's first row",
            )?;
        }

        contract.read(&notify, &shell_log)?;
        if contract != at_home {
            failures.push(format!(
                "the shell reported readiness or home again after home showed: {contract:?}"
            ));
        }

        if games == PLAYED_LIBRARY {
            for _ in 1..tiles {
                press(plumber, "ui_left")?;
            }
            press_key(&control, KEY_VOLUMEDOWN)?;
            capture(
                "level-indicator",
                MOVING,
                &|frame| layout.shows_level_indicator(frame),
                "the level indicator",
            )?;
            self.wait_volume(VOLUME - VOLUME_STEP)?;
            capture(
                "home-from-level",
                STILL,
                &|frame| {
                    layout.check_row(frame, 0, tiles).is_empty()
                        && !layout.shows_level_indicator(frame)
                },
                "home after the level indicator",
            )?;
            press(plumber, "ui_option")?;
            let options = capture(
                "options",
                STILL,
                &|frame| layout.shows_options(frame),
                "the options of a game",
            )?;
            failures.extend(layout.check_option_entries(&options, 0));
            press(plumber, "ui_option")?;
            capture(
                "home-english",
                STILL,
                &|frame| layout.check_row(frame, 0, tiles).is_empty(),
                "home back on its first game, after its options",
            )?;
            self.localed.set_locale(FRENCH)?;
            wait_until(
                || {
                    Ok(read_log(&shell_log)?.lines().any(|line| {
                        line.contains("system locale") && line.contains("language=\"fr_FR\"")
                    }))
                },
                "the shell to take the French locale",
            )?;
            capture(
                "home-french",
                STILL,
                &|frame| layout.check_row(frame, 0, tiles).is_empty(),
                "home in French",
            )?;
            press(plumber, "ui_option")?;
            press(plumber, "ui_accept")?;
            capture(
                "options-who-plays",
                STILL,
                &|frame| {
                    layout
                        .check_who_plays_beside_options(frame, profiles, 0)
                        .is_empty()
                },
                "Who's playing? over the options of a game",
            )?;
            press(plumber, "ui_back")?;
            let options = capture(
                "options-french",
                STILL,
                &|frame| layout.shows_options(frame),
                "the options of a game after Who's playing?",
            )?;
            failures.extend(layout.check_option_entries(&options, 0));
            press(plumber, "ui_back")?;
            press(plumber, "ui_accept")?;
            capture(
                "who-plays",
                STILL,
                &|frame| layout.check_who_plays(frame, profiles, 0).is_empty(),
                "Who's playing?",
            )?;
            for _ in 0..fixture::PLAYER {
                press(plumber, "ui_right")?;
            }
            capture(
                "who-plays-other",
                STILL,
                &|frame| {
                    layout
                        .check_who_plays(frame, profiles, fixture::PLAYER)
                        .is_empty()
                },
                "another profile in Who's playing?",
            )?;
            press(plumber, "ui_accept")?;
            capture(
                "game",
                MOVING,
                &|frame| layout.shows_the_game(frame),
                "the game",
            )?;
            press_key(&control, KEY_VOLUMEDOWN)?;
            capture(
                "game-level-indicator",
                MOVING,
                &|frame| layout.shows_level_indicator(frame),
                "the level indicator over the game",
            )?;
            self.wait_volume(VOLUME - 2 * VOLUME_STEP)?;
            upower.set(CRITICAL_BATTERY)?;
            capture(
                "game-battery-critical",
                MOVING,
                &|frame| layout.shows_dialog(frame),
                "the dialog of a critical battery over the game",
            )?;
            plumber.wait_mode(CONTROLLER, SHELL_MODE)?;
            press(plumber, "ui_back")?;
            plumber.wait_mode(CONTROLLER, GAME_MODE)?;
            upower.set(BATTERY)?;
            capture(
                "game-after-battery",
                MOVING,
                &|frame| layout.shows_the_game(frame),
                "the game after the dialog",
            )?;
            // The display comes back in the mode Both, and takes the game.
            command(&control, &format!("connect {DISPLAY}:{DISPLAY_SIZE}"))?;
            let path = self.out.join(format!("{}-game-display.png", self.name));
            await_capture(&control, DISPLAY, &path, MOVING, &|frame| {
                Home::new(frame).shows_the_game(frame)
            })
            .context("waiting for the game on the display")?;
            let path = self.out.join(format!("{}-companion-game.png", self.name));
            await_capture(&control, OUTPUT, &path, STILL, &|frame| {
                layout.shows_companion_playing(frame)
            })
            .context("waiting for the companion beside the game")?;
            command(&control, &format!("disconnect {DISPLAY}"))?;
            let path = self.out.join(format!("{}-game-back.png", self.name));
            await_capture(&control, OUTPUT, &path, MOVING, &|frame| {
                layout.shows_the_game(frame)
            })
            .context("waiting for the game back on the panel")?;
            hold_home(plumber)?;
            let menu = capture(
                "game-menu",
                MOVING,
                &|frame| layout.shows_menu_entry(frame, 0),
                "quick access over the game",
            )?;
            failures.extend(layout.check_menu_time(&menu));
            plumber.wait_mode(CONTROLLER, SHELL_MODE)?;
            capture(
                "game-menu-later",
                MOVING,
                &|frame| layout.shows_menu_over_running_game(frame, &menu),
                "the game to go on under quick access",
            )?;
            press(plumber, "ui_quick")?;
            plumber.wait_mode(CONTROLLER, GAME_MODE)?;
            hold_home(plumber)?;
            plumber.wait_mode(CONTROLLER, SHELL_MODE)?;
            // A setting changed while the game is paused shows on its return.
            press(plumber, "ui_guide")?;
            capture(
                "home-paused",
                STILL,
                &|frame| layout.check_row(frame, 0, tiles).is_empty(),
                "home with the game paused",
            )?;
            press(plumber, "ui_option")?;
            press(plumber, "ui_down")?;
            press(plumber, "ui_accept")?;
            let details = capture(
                "details",
                STILL,
                &|frame| layout.shows_details(frame),
                "the details of the paused game",
            )?;
            failures.extend(layout.check_time(&details, false));
            press(plumber, "ui_back")?;
            press(plumber, "ui_down")?;
            press(plumber, "ui_accept")?;
            capture(
                "buttons",
                STILL,
                &|frame| layout.shows_buttons(frame),
                "the buttons of the paused game",
            )?;
            press(plumber, "ui_down")?;
            press(plumber, "ui_accept")?;
            capture(
                "buttons-choice",
                STILL,
                &|frame| layout.shows_button_choice(frame),
                "the choice of a button",
            )?;
            press(plumber, "ui_down")?;
            press(plumber, "ui_accept")?;
            capture(
                "buttons-custom",
                STILL,
                &|frame| layout.shows_first_button_focused(frame),
                "the buttons after a choice",
            )?;
            press(plumber, "ui_back")?;
            press(plumber, "ui_down")?;
            let options = capture(
                "options-paused",
                STILL,
                &|frame| layout.shows_options(frame),
                "the options of the paused game",
            )?;
            failures.extend(layout.check_option_entries(&options, 3));
            press(plumber, "ui_accept")?;
            capture(
                "options-close",
                STILL,
                &|frame| layout.shows_options_dialog(frame),
                "the close dialog over the options",
            )?;
            for _ in ["the dialog", "the options"] {
                press(plumber, "ui_back")?;
            }
            press(plumber, "ui_up")?;
            press(plumber, "ui_accept")?;
            press(plumber, "ui_right")?;
            press(plumber, "ui_accept")?;
            capture(
                "profile-switch",
                STILL,
                &|frame| layout.shows_dialog(frame),
                "the dialog that closes the game for another profile",
            )?;
            for _ in ["Profiles", "home", "the game"] {
                press(plumber, "ui_back")?;
            }
            press(plumber, "ui_down")?;
            press(plumber, "ui_accept")?;
            press(plumber, "ui_accept")?;
            for _ in 0..FILL_ROW {
                press(plumber, "ui_down")?;
            }
            press(plumber, "ui_accept")?;
            for _ in ["the section", "the system row", "the game"] {
                press(plumber, "ui_back")?;
            }
            // The game has the controller again before the button is released.
            plumber.emit_intercepted(CONTROLLER, "ui_accept", 1.0)?;
            capture(
                "game-stretched",
                MOVING,
                &|frame| layout.shows_the_game_stretched(frame),
                "the game stretched to the whole screen",
            )?;
            press(plumber, "ui_guide")?;
            capture(
                "home-from-game",
                STILL,
                &|frame| layout.check_row(frame, 0, tiles).is_empty(),
                "home after HOME in the game",
            )?;
            plumber.wait_mode(CONTROLLER, SHELL_MODE)?;
            // The game may be in front before the button is released, and then
            // the release goes to the game.
            plumber.emit_intercepted(CONTROLLER, "ui_accept", 1.0)?;
            thread::sleep(PRESS);
            plumber.emit(CONTROLLER, "ui_accept", 0.0)?;
            capture(
                "game-from-home",
                MOVING,
                &|frame| layout.shows_the_game_stretched(frame),
                "the game back from home",
            )?;
            hold_home(plumber)?;
            capture(
                "game-menu-again",
                MOVING,
                &|frame| layout.shows_menu_entry(frame, 0),
                "quick access over the stretched game",
            )?;
            plumber.wait_mode(CONTROLLER, SHELL_MODE)?;
            for _ in 0..POWER {
                press(plumber, "ui_down")?;
            }
            capture(
                "game-menu-last",
                MOVING,
                &|frame| layout.shows_menu_entry(frame, POWER),
                "the last entry of quick access",
            )?;
            press(plumber, "ui_accept")?;
            capture(
                "game-power",
                MOVING,
                &|frame| layout.shows_menu_dialog(frame),
                "the power menu",
            )?;
            press(plumber, "ui_back")?;
            for _ in CLOSE_GAME..POWER {
                press(plumber, "ui_up")?;
            }
            capture(
                "game-menu-close",
                MOVING,
                &|frame| layout.shows_menu_entry(frame, CLOSE_GAME),
                "Close game in quick access",
            )?;
            press(plumber, "ui_accept")?;
            capture(
                "game-close",
                MOVING,
                &|frame| layout.shows_menu_dialog(frame),
                "the close dialog",
            )?;
            press(plumber, "ui_right")?;
            press(plumber, "ui_accept")?;
            capture(
                "game-closed",
                STILL,
                &|frame| layout.check_row(frame, 0, tiles).is_empty(),
                "home after the game",
            )?;
            wait_until(
                || {
                    Ok(read_log(&shell_log)?
                        .lines()
                        .any(|line| line.contains("game ended") && line.contains("exit=Normal")))
                },
                "the end of the game's unit",
            )?;

            for _ in 0..fixture::SLOW {
                press(plumber, "ui_right")?;
            }
            for _ in ["the tile", "the profile"] {
                press(plumber, "ui_accept")?;
            }
            let slow = capture(
                "launch-slow",
                MOVING,
                &|frame| layout.shows_spinner(frame, &home, fixture::SLOW),
                "the spinner of a slow launch",
            )?;
            if !layout.shows_hint(&slow) {
                failures.push("no hint shows with the spinner".to_owned());
            }
            press(plumber, "ui_back")?;
            capture(
                "launch-cancelled",
                STILL,
                &|frame| {
                    layout.check_row(frame, fixture::SLOW, tiles).is_empty()
                        && !layout.shows_spinner(frame, &home, fixture::SLOW)
                },
                "home after a launch cancelled",
            )?;
            wait_until(
                || {
                    let log = read_log(&shell_log)?;
                    Ok(log
                        .lines()
                        .filter(|line| line.contains("game ended"))
                        .count()
                        == 2)
                },
                "the end of the cancelled game's unit",
            )?;
        }

        if games == IMPORT_LIBRARY {
            press(plumber, "ui_back")?;
            press(plumber, "ui_down")?;
            press(plumber, "ui_left")?;
            press(plumber, "ui_accept")?;
            let of_import = |frame: &Frame| !layout.shows_system_row(frame);
            capture("add", STILL, &of_import, "the origins of games")?;
            press(plumber, "ui_accept")?;
            capture("import", STILL, &of_import, "Import without a drive")?;
            press(plumber, "ui_accept")?;
            capture("import-help", STILL, &of_import, "the help of Import")?;
            press(plumber, "ui_back")?;
            let drive = fixture::usb_drive(data)?;
            udisks.plug(&FakeDrive {
                name: "sda",
                bus: "usb",
                label: "GAMES",
                size: 64_000_000_000,
                mounts_at: Some(&drive),
                for_games: None,
            })?;
            let layout = &layout;
            let step = |step| move |frame: &Frame| layout.shows_import_step(frame, step);
            capture("import-choose", STILL, &step(0), "the games of the drive")?;
            for _ in 0..fixture::USB_GAMES {
                press(plumber, "ui_down")?;
            }
            capture("import-last", STILL, &step(0), "the last game of the drive")?;
            for _ in 0..fixture::USB_GAMES {
                press(plumber, "ui_up")?;
            }
            press(plumber, "ui_accept")?;
            let copies = |frame: &Frame| {
                layout.shows_import_step(frame, 1)
                    && layout.shows_imported_cover(frame, cover::HALVES)
            };
            capture("import-copy", MOVING, &copies, "the copy, with a cover")?;
            capture("import-done", STILL, &step(2), "the end of the import")?;
            thread::sleep(ACCEPT_SWALLOW);
            udisks.unplug("sda")?;
            press(plumber, "ui_accept")?;
            press(plumber, "ui_back")?;
            capture(
                "home-imported",
                STILL,
                &|frame| layout.check_row(frame, 0, tiles).is_empty(),
                "home after the import",
            )?;

            udisks.plug(&FakeDrive {
                name: "sdc",
                bus: "usb",
                label: "RECIPES",
                size: 32_000_000_000,
                mounts_at: Some(&fixture::recipe_drive(data)?),
                for_games: None,
            })?;
            press(plumber, "ui_down")?;
            press(plumber, "ui_accept")?;
            capture("add-recipe", STILL, &of_import, "a drive with a recipe")?;
            press(plumber, "ui_accept")?;
            let lists_recipe = |frame: &Frame| layout.shows_recipe_cover(frame, cover::HALVES);
            capture("recipes", STILL, &lists_recipe, "the recipes of the drive")?;
            press(plumber, "ui_accept")?;
            capture("recipe", STILL, &of_import, "the page of a recipe")?;
            press(plumber, "ui_accept")?;
            capture(
                "recipe-asked",
                STILL,
                &of_import,
                "the drive after an install",
            )?;
            for button in ["ui_back", "ui_up", "ui_accept"] {
                press(plumber, button)?;
            }
            capture(
                "transfers",
                STILL,
                &of_import,
                "a transfer that needs its drive",
            )?;
            udisks.unplug("sdc")?;
            press(plumber, "ui_back")?;
            press(plumber, "ui_back")?;

            for button in ["ui_down", "ui_right", "ui_accept"] {
                press(plumber, button)?;
            }
            for _ in 1..SETTINGS_SECTIONS {
                press(plumber, "ui_down")?;
            }
            press(plumber, "ui_right")?;
            press(plumber, "ui_accept")?;
            let step = |frame: &Frame| layout.shows_stage(frame);
            capture("update", STILL, &step, "System update without a drive")?;
            udisks.plug(&FakeDrive {
                name: "sdb",
                bus: "usb",
                label: "HEARTH",
                size: 32_000_000_000,
                mounts_at: Some(&fixture::update_drive(data)?),
                for_games: None,
            })?;
            let choice = |frame: &Frame| layout.check_stage(frame, 0).is_empty();
            capture("update-found", STILL, &choice, "the update of the drive")?;
            press(plumber, "ui_accept")?;
            capture("update-applying", STILL, &step, "the update being applied")?;
            self.sysupdate.end(DAMAGED)?;
            capture("update-stopped", STILL, &step, "the update that stopped")?;
            for _ in ["OK", "System update", "Update"] {
                press(plumber, "ui_accept")?;
            }
            capture("update-again", STILL, &step, "the update applied again")?;
            self.sysupdate.end(0)?;
            capture("update-ready", STILL, &choice, "the restart")?;
            udisks.unplug("sdb")?;
        }

        if let Some(status) = shell.0.try_wait()? {
            bail!("the shell exited with {status}; see its log");
        }
        drop(shell);
        drop(compositor);
        failures.extend(qml_warnings(&read_log(&shell_log)?));
        if games == PLAYED_LIBRARY {
            failures.extend(fixture::check_player(data, catalog)?);
        }
        Ok(failures)
    }

    /// The compositor's control socket.
    fn control(&self) -> PathBuf {
        self.runtime.join("control")
    }

    fn start_compositor(&self) -> Result<Guard> {
        start_compositor(
            self.bin,
            Path::new(&user_runtime()?),
            &self.control(),
            self.name,
            self.bus,
            &self.log_path("compositor"),
        )
    }

    fn notify_path(&self) -> PathBuf {
        self.runtime.join("notify")
    }

    /// The socket on which the shells report readiness.
    fn notification_socket(&self) -> Result<UnixDatagram> {
        let path = self.notify_path();
        let notify =
            UnixDatagram::bind(&path).with_context(|| format!("cannot bind {}", path.display()))?;
        notify.set_nonblocking(true)?;
        Ok(notify)
    }

    /// Starts a shell on the compositor, logging to `log`.
    fn start_shell(
        &self,
        data: &Path,
        catalog: &Path,
        engines: &Path,
        log: &Path,
    ) -> Result<Guard> {
        let mut shell = self.client("hearth-shell", log)?;
        shell
            .arg("--data-dir")
            .arg(data)
            .arg("--catalog")
            .arg(catalog)
            .arg("--avatars")
            .arg(repo_root().join("crates/hearth-design/assets/avatars"))
            .arg("--engines")
            .arg(engines)
            .arg("--updates")
            .arg(self.runtime.join("updates"))
            .arg("--kernel-command-line")
            .arg(self.kernel_command_line())
            .arg("--installation")
            .arg(self.installation());
        Ok(Guard(shell.spawn().context("cannot start hearth-shell")?))
    }

    /// Starts the recovery client on the compositor, logging to `log`.
    fn start_recovery(&self, data: &Path, log: &Path) -> Result<Guard> {
        let mut recovery = self.client("hearth-recovery", log)?;
        recovery.arg("--data-dir").arg(data);
        Ok(Guard(
            recovery.spawn().context("cannot start hearth-recovery")?,
        ))
    }

    /// A program that draws the interface, as its unit starts it.
    fn client(&self, program: &str, log: &Path) -> Result<Command> {
        let mut command = Command::new(self.bin.join(program));
        command
            .env("XDG_RUNTIME_DIR", user_runtime()?)
            .env("WAYLAND_DISPLAY", SOCKET_NAME)
            .env("QT_QPA_PLATFORM", "wayland")
            .env("DBUS_SYSTEM_BUS_ADDRESS", self.bus.address())
            .env("NOTIFY_SOCKET", self.notify_path())
            // Qt may log to the journal when its output is not a terminal.
            .env("QT_FORCE_STDERR_LOGGING", "1")
            .env_remove("JOURNAL_STREAM")
            .env_remove("WATCHDOG_USEC")
            .env_remove("WATCHDOG_PID")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(create(log)?);
        Ok(command)
    }

    /// Waits for the sink to be at `percent`.
    fn wait_volume(&self, percent: u32) -> Result<()> {
        wait_until(
            || Ok(self.sink.read()? == percent),
            &format!("the sink to be at {percent} %"),
        )
    }

    fn log_path(&self, program: &str) -> PathBuf {
        self.out.join(format!("{}-{program}.log", self.name))
    }
}

/// The user manager's: game units reach the compositor's sockets and the
/// manager's own there.
fn user_runtime() -> Result<OsString> {
    std::env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR is not set")
}

/// A running compositor and shell.
struct Console {
    compositor: Guard,
    shell: Guard,
    /// The compositor's control socket.
    control: PathBuf,
    /// The shell's notification socket.
    notify: UnixDatagram,
    shell_log: PathBuf,
}

/// The captures of a session's output, one screen after the other.
struct Captures<'a> {
    session: &'a Session<'a>,
    shell: &'a mut Guard,
    control: &'a Path,
    last: Option<Frame>,
}

impl Captures<'_> {
    /// Waits until the output `shows` another screen than the last one, and
    /// captures it.
    fn take(
        &mut self,
        screen: &str,
        still: usize,
        shows: &dyn Fn(&Frame) -> bool,
        what: &str,
    ) -> Result<Frame> {
        if let Some(status) = self.shell.0.try_wait()? {
            bail!("the shell exited with {status}; see its log");
        }
        let Session { out, name, .. } = self.session;
        let path = out.join(format!("{name}-{screen}.png"));
        let before = self.last.take();
        let ready = |frame: &Frame| before.as_ref() != Some(frame) && shows(frame);
        let frame = await_capture(self.control, OUTPUT, &path, still, &ready)
            .with_context(|| format!("waiting for {what}"))?;
        self.last = Some(frame.clone());
        Ok(frame)
    }
}

/// Starts the compositor on one virtual output of `size`, `WIDTHxHEIGHT`,
/// and waits until it takes commands on `control`.
pub(crate) fn start_compositor(
    bin: &Path,
    runtime: &Path,
    control: &Path,
    size: &str,
    bus: &SystemBus,
    log: &Path,
) -> Result<Guard> {
    let mut compositor = Guard(
        Command::new(bin.join("hearth-compositor"))
            .arg("--headless")
            .arg("--output")
            .arg(format!("{OUTPUT}:{size}"))
            .arg("--control")
            .arg(control)
            .env("XDG_RUNTIME_DIR", runtime)
            .env("DBUS_SYSTEM_BUS_ADDRESS", bus.address())
            .env("RUST_LOG", "info")
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("NOTIFY_SOCKET")
            .env_remove("JOURNAL_STREAM")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(create(log)?)
            .spawn()
            .context("cannot start hearth-compositor")?,
    );
    wait_until(
        || {
            if let Some(status) = compositor.0.try_wait()? {
                bail!("the compositor exited with {status}; see its log");
            }
            Ok(control.exists())
        },
        "the control socket",
    )?;
    Ok(compositor)
}

/// Presses and releases a button of the controller, by the name of its
/// `InputEvent` (`ui_accept`, `ui_guide`, ...).
pub(crate) fn press(plumber: &FakeInputPlumber, event: &str) -> Result<()> {
    press_on(plumber, CONTROLLER, event)
}

fn press_on(plumber: &FakeInputPlumber, controller: u32, event: &str) -> Result<()> {
    for value in [1.0, 0.0] {
        plumber.emit_intercepted(controller, event, value)?;
        thread::sleep(PRESS);
    }
    Ok(())
}

/// Presses and releases a key of the console, by its evdev code.
fn press_key(control: &Path, key: u32) -> Result<()> {
    for action in ["down", "up"] {
        command(control, &format!("key {key} {action}"))?;
        thread::sleep(PRESS);
    }
    Ok(())
}

/// Holds HOME until quick access opens or closes, then releases it.
fn hold_home(plumber: &FakeInputPlumber) -> Result<()> {
    for (value, pause) in [(1.0, HOLD), (0.0, PRESS)] {
        plumber.emit_intercepted(CONTROLLER, "ui_guide", value)?;
        thread::sleep(pause);
    }
    Ok(())
}

/// What the shell told the service manager and logged, as
/// `hearth-shell.service` and the level 3 scenarios rely on.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct ServiceContract {
    /// `READY=1` notifications received.
    ready_notifications: usize,
    /// `ready` lines in the log.
    ready_lines: usize,
    /// `home shown` lines in the log.
    home_shown_lines: usize,
}

impl ServiceContract {
    /// Takes the notifications sent since the last read, and counts the
    /// lines of the whole log.
    fn read(&mut self, notify: &UnixDatagram, log: &Path) -> Result<()> {
        let mut buffer = [0; 4096];
        loop {
            match notify.recv(&mut buffer) {
                Ok(length) => {
                    let message = String::from_utf8_lossy(&buffer[..length]);
                    if message.lines().any(|line| line == "READY=1") {
                        self.ready_notifications += 1;
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(error) => return Err(error).context("cannot read the notification socket"),
            }
        }
        let log = read_log(log)?;
        self.ready_lines = logged(&log, "ready");
        self.home_shown_lines = logged(&log, "home shown");
        Ok(())
    }

    fn check(&self) -> Vec<String> {
        [
            (self.ready_notifications, "READY=1 notifications"),
            (self.ready_lines, "`ready` lines"),
            (self.home_shown_lines, "`home shown` lines"),
        ]
        .into_iter()
        .filter(|&(count, _)| count != 1)
        .map(|(count, what)| format!("{count} {what}, expected 1"))
        .collect()
    }
}

/// How many lines of a log written to stderr carry exactly `message`, with
/// no field: the text after the target, `<target>: <message>`.
fn logged(log: &str, message: &str) -> usize {
    log.lines()
        .filter(|line| line.split_once(": ").map(|(_, text)| text) == Some(message))
        .count()
}

/// The lines in which the QML engine warns, each once.
pub(crate) fn qml_warnings(log: &str) -> Vec<String> {
    let mut warnings: Vec<String> = log
        .lines()
        .filter(|line| QML_WARNINGS.iter().any(|warning| line.contains(warning)))
        .map(|line| format!("logged: {line}"))
        .collect();
    warnings.sort();
    warnings.dedup();
    warnings
}

pub(crate) fn read_log(path: &Path) -> Result<String> {
    fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))
}

pub(crate) fn create(path: &Path) -> Result<File> {
    File::create(path).with_context(|| format!("cannot create {}", path.display()))
}

/// A child process, killed when dropped.
pub(crate) struct Guard(pub(crate) Child);

impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The version that the shell takes for the one that runs: that of this
/// machine's system, empty if it has none.
fn running_version() -> Result<String> {
    let release = fs::read_to_string("/etc/os-release").context("cannot read /etc/os-release")?;
    let version = release
        .lines()
        .find_map(|line| line.strip_prefix("IMAGE_VERSION="));
    Ok(version.unwrap_or_default().trim_matches('"').to_owned())
}

/// Captures `output` into `path` until `ready` holds and the frame stays
/// the same for `still` captures in a row: `STILL` once animations have
/// ended.
pub(crate) fn await_capture(
    control: &Path,
    output: &str,
    path: &Path,
    still: usize,
    ready: &dyn Fn(&Frame) -> bool,
) -> Result<Frame> {
    let deadline = Instant::now() + TIMEOUT;
    let mut previous: Option<Frame> = None;
    let mut same = 0;
    loop {
        thread::sleep(POLL);
        let capture = capture_line(output, path);
        let answer = reply(control, &capture)?;
        if answer != "ok" {
            // An output exists, then has a frame, once the shell has turned
            // its display on.
            let dark = is_off(&answer) || answer.contains("has not shown a frame");
            if !dark || Instant::now() > deadline {
                bail!("`{capture}`: {answer}");
            }
            continue;
        }
        let frame = Frame::read(path)?;
        same = match (ready(&frame), previous.as_ref() == Some(&frame)) {
            (true, true) => same + 1,
            (true, false) => 1,
            (false, _) => 0,
        };
        if same >= still {
            return Ok(frame);
        }
        previous = Some(frame);
        if Instant::now() > deadline {
            bail!("{} never settled", path.display());
        }
    }
}

fn capture_line(output: &str, path: &Path) -> String {
    format!("capture {output} {}", path.display())
}

/// Whether the reply to a capture says that the display is off, so that it
/// has no output.
fn is_off(reply: &str) -> bool {
    reply.contains("no output named")
}

/// Sends one command, which must succeed, to the compositor's control
/// socket.
pub(crate) fn command(control: &Path, line: &str) -> Result<()> {
    match reply(control, line)?.as_str() {
        "ok" => Ok(()),
        error => bail!("`{line}`: {error}"),
    }
}

/// Sends one command to the compositor's control socket; returns its reply.
fn reply(control: &Path, line: &str) -> Result<String> {
    let mut stream = UnixStream::connect(control)
        .with_context(|| format!("cannot connect to {}", control.display()))?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    writeln!(stream, "{line}")?;
    let mut reply = String::new();
    BufReader::new(&stream).read_line(&mut reply)?;
    Ok(reply.trim().to_owned())
}

pub(crate) fn wait_until(mut condition: impl FnMut() -> Result<bool>, what: &str) -> Result<()> {
    let deadline = Instant::now() + TIMEOUT;
    while !condition()? {
        if Instant::now() > deadline {
            bail!("timed out waiting for {what}");
        }
        thread::sleep(POLL);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warnings_of_the_qml_engine_are_found_once_each() {
        let log = "\
2026-12-21T20:00:00Z  INFO hearth_shell: ready
qrc:/qt/qml/Hearth/Shell/QuickAccess.qml:146: TypeError: Cannot read property 'width' of null
qrc:/qt/qml/Hearth/Shell/QuickAccess.qml:146: TypeError: Cannot read property 'width' of null
2026-12-21T20:00:01Z  WARN hearth_shell: a warning of another kind
QML Row: Binding loop detected for property \"width\"
";
        assert_eq!(
            qml_warnings(log),
            [
                "logged: QML Row: Binding loop detected for property \"width\"",
                "logged: qrc:/qt/qml/Hearth/Shell/QuickAccess.qml:146: TypeError: Cannot read property 'width' of null",
            ]
        );
    }
}
