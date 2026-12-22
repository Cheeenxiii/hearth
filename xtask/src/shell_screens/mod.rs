//! `cargo xtask shell-screens`: the real shell under the real compositor's
//! headless backend, captured at the output sizes the design targets, with
//! geometric checks of home on the captures.
//!
//! For each size, a fresh compositor drives one virtual output, beside which
//! a display is connected for a while, and a fresh shell runs on it, against
//! a library imported by `hearth-library` and two controllers of a fake
//! InputPlumber on a private system bus, through which the buttons are
//! pressed. The shell connects to the systemd user
//! manager of the session bus, as it does in the image: the session bus
//! must have one. It also gets a notification socket, on which it must
//! report readiness once, as `hearth-shell.service` (`Type=notify`)
//! expects, and its log must hold the journal lines of the shell contract
//! (`ARCHITECTURE.md`).

mod fixture;
mod layout;

use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixDatagram, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

use hearth_test_inputplumber::{FakeInputPlumber, SystemBus};

use crate::shell_screens::layout::{Frame, Home};
use crate::{recreate_dir, repo_root, run_command};

/// Output sizes: 16:10 handheld, 16:9, 21:9 and 4:3.
const SIZES: [(u32, u32); 4] = [(1280, 800), (1920, 1080), (2560, 1080), (1024, 768)];
const OUTPUT: &str = "eDP-1";
/// The display connected while home shows, which home moves to and back.
const DISPLAY: &str = "HDMI-A-1";
const DISPLAY_SIZE: &str = "1920x1080";
/// The Wayland socket the compositor creates in `XDG_RUNTIME_DIR`.
const SOCKET_NAME: &str = "wayland-hearth";
/// The interface language of the captures; its date is the design's.
const LOCALE: &str = "en_GB.UTF-8";
/// Engine manifest of the fixture's games.
const ENGINE: &str = "cores/mgba/engine.toml";
/// Games in the recent row; the Library tile follows them.
const RECENT_GAMES: usize = 11;

const TIMEOUT: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(200);
/// Identical captures in a row that make a still frame.
const STILL: usize = 3;
/// The controller that presses the buttons, of the fake's two.
const CONTROLLER: u32 = 0;
/// `InterceptMode` the compositor gives the controllers while the shell is
/// in front (ADR 0023): every gamepad event reaches the shell.
const SHELL_MODE: u32 = 3;
/// Time between a press and its release.
const PRESS: Duration = Duration::from_millis(60);

#[derive(clap::Args)]
pub struct Args {
    /// Directory for the captures and the logs.
    #[arg(long, default_value = "target/shell-screens")]
    out: PathBuf,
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
    ]))?;
    let bin = std::env::var_os("CARGO_TARGET_DIR")
        .map_or_else(|| root.join("target"), PathBuf::from)
        .join("debug");
    let out = root.join(&args.out);
    recreate_dir(&out)?;

    let work = tempfile::tempdir()?;
    let data = work.path().join("data");
    let catalog = work.path().join("catalog");
    let engines = work.path().join("engines");
    fixture::create(&data, &catalog)?;
    fs::create_dir_all(&engines)?;
    fs::copy(root.join(ENGINE), engines.join("mgba.toml"))?;

    let bus = SystemBus::start(work.path())?;
    let mut plumber = FakeInputPlumber::start(&bus)?;
    plumber.add_device()?;
    plumber.add_device()?;
    let tiles = fixture::PLAYED.min(RECENT_GAMES) + 1;

    let mut failures = Vec::new();
    for (width, height) in SIZES {
        let name = format!("{width}x{height}");
        let runtime = work.path().join(format!("run-{name}"));
        fs::create_dir(&runtime)?;
        fs::set_permissions(&runtime, fs::Permissions::from_mode(0o700))?;
        let session = Session {
            bin: &bin,
            runtime: &runtime,
            out: &out,
            name: &name,
            bus: &bus,
        };
        let mut found = session
            .capture_all(&plumber, &data, &catalog, &engines, tiles)
            .with_context(|| format!("at {name}"))?;
        failures.extend(found.drain(..).map(|failure| format!("{name}: {failure}")));
    }
    println!("captures in {}", out.display());
    if !failures.is_empty() {
        bail!("layout checks failed:\n{}", failures.join("\n"));
    }
    Ok(())
}

/// One output size: its compositor, its shell and their files.
struct Session<'a> {
    bin: &'a Path,
    runtime: &'a Path,
    out: &'a Path,
    name: &'a str,
    bus: &'a SystemBus,
}

impl Session<'_> {
    /// Captures home, home on a display while one is connected, the scrolled
    /// recent row, the system row, the library and the HOME menu, and returns
    /// what the layout checks found.
    fn capture_all(
        &self,
        plumber: &FakeInputPlumber,
        data: &Path,
        catalog: &Path,
        engines: &Path,
        tiles: usize,
    ) -> Result<Vec<String>> {
        let (width, height) = self.name.split_once('x').context("size name")?;
        let control = self.runtime.join("control");
        let mut compositor = Guard(
            Command::new(self.bin.join("hearth-compositor"))
                .arg("--headless")
                .arg("--output")
                .arg(format!("{OUTPUT}:{width}x{height}"))
                .arg("--control")
                .arg(&control)
                .env("XDG_RUNTIME_DIR", self.runtime)
                .env("DBUS_SYSTEM_BUS_ADDRESS", self.bus.address())
                .env("RUST_LOG", "info")
                .env_remove("WAYLAND_DISPLAY")
                .env_remove("NOTIFY_SOCKET")
                .env_remove("JOURNAL_STREAM")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(create(&self.log_path("compositor"))?)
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
        let notify_path = self.runtime.join("notify");
        let notify = UnixDatagram::bind(&notify_path)
            .with_context(|| format!("cannot bind {}", notify_path.display()))?;
        notify.set_nonblocking(true)?;
        let shell_log = self.log_path("shell");
        let mut shell = Guard(
            Command::new(self.bin.join("hearth-shell"))
                .arg("--data-dir")
                .arg(data)
                .arg("--catalog")
                .arg(catalog)
                .arg("--engines")
                .arg(engines)
                .env("XDG_RUNTIME_DIR", self.runtime)
                .env("WAYLAND_DISPLAY", SOCKET_NAME)
                .env("QT_QPA_PLATFORM", "wayland")
                .env("DBUS_SYSTEM_BUS_ADDRESS", self.bus.address())
                .env("NOTIFY_SOCKET", &notify_path)
                .env("LC_ALL", LOCALE)
                .env("LANG", LOCALE)
                .env_remove("JOURNAL_STREAM")
                .env_remove("WATCHDOG_USEC")
                .env_remove("WATCHDOG_PID")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(create(&shell_log)?)
                .spawn()
                .context("cannot start hearth-shell")?,
        );

        let mut last: Option<Frame> = None;
        let mut capture =
            |screen: &str, shows: &dyn Fn(&Frame) -> bool, what: &str| -> Result<Frame> {
                if let Some(status) = shell.0.try_wait()? {
                    bail!("the shell exited with {status}; see its log");
                }
                let path = self.out.join(format!("{}-{screen}.png", self.name));
                let before = last.take();
                let ready = |frame: &Frame| before.as_ref() != Some(frame) && shows(frame);
                let frame = still_capture(&control, OUTPUT, &path, &ready)
                    .with_context(|| format!("waiting for {what}"))?;
                last = Some(frame.clone());
                Ok(frame)
            };
        let mut failures = Vec::new();

        let home = capture("home", &|frame| Home::new(frame).shows_home(frame), "home")?;
        let layout = Home::new(&home);
        failures.extend(layout.check_row(&home, 0, tiles));
        failures.extend(layout.check_system_label(&home, false));
        failures.extend(layout.check_controllers(&home));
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
        still_capture(&control, DISPLAY, &path, &shows_home)
            .context("waiting for home on the display")?;
        command(&control, &format!("disconnect {DISPLAY}"))?;
        let path = self.out.join(format!("{}-home-back.png", self.name));
        still_capture(&control, OUTPUT, &path, &shows_home)
            .context("waiting for home back on the panel")?;

        plumber.wait_mode(CONTROLLER, SHELL_MODE)?;
        for _ in 1..tiles {
            press(plumber, "ui_right")?;
        }
        let scrolled = capture(
            "home-scrolled",
            &|frame| layout.check_row(frame, tiles - 1, tiles).is_empty(),
            "the recent row scrolled to its last tile",
        )?;
        failures.extend(layout.check_row(&scrolled, tiles - 1, tiles));

        press(plumber, "ui_down")?;
        let system = capture(
            "home-system",
            &|frame| layout.check_system_label(frame, true).is_empty(),
            "the label of the focused system button",
        )?;
        failures.extend(layout.check_system_label(&system, true));

        press(plumber, "ui_accept")?;
        capture(
            "library",
            &|frame| layout.shows_library(frame),
            "the library grid",
        )?;
        press(plumber, "ui_guide")?;
        capture("menu", &|frame| layout.shows_menu(frame), "the HOME menu")?;

        if let Some(status) = shell.0.try_wait()? {
            bail!("the shell exited with {status}; see its log");
        }
        contract.read(&notify, &shell_log)?;
        if contract != at_home {
            failures.push(format!(
                "the shell reported readiness or home again after home showed: {contract:?}"
            ));
        }
        drop(shell);
        drop(compositor);
        Ok(failures)
    }

    fn log_path(&self, program: &str) -> PathBuf {
        self.out.join(format!("{}-{program}.log", self.name))
    }
}

/// Presses and releases a button of the controller, by the name of its
/// `InputEvent` (`ui_accept`, `ui_guide`, ...).
fn press(plumber: &FakeInputPlumber, event: &str) -> Result<()> {
    for value in [1.0, 0.0] {
        plumber.emit_intercepted(CONTROLLER, event, value)?;
        thread::sleep(PRESS);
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
        let log =
            fs::read_to_string(log).with_context(|| format!("cannot read {}", log.display()))?;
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

fn create(path: &Path) -> Result<File> {
    File::create(path).with_context(|| format!("cannot create {}", path.display()))
}

/// A child process, killed when dropped.
struct Guard(Child);

impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Captures `output` into `path` until `ready` holds and the frame stays
/// the same for `STILL` captures in a row, so that animations have ended.
fn still_capture(
    control: &Path,
    output: &str,
    path: &Path,
    ready: &dyn Fn(&Frame) -> bool,
) -> Result<Frame> {
    let deadline = Instant::now() + TIMEOUT;
    let mut previous: Option<Frame> = None;
    let mut same = 0;
    loop {
        thread::sleep(POLL);
        command(control, &format!("capture {output} {}", path.display()))?;
        let frame = Frame::read(path)?;
        if ready(&frame) && previous.as_ref() == Some(&frame) {
            same += 1;
            if same + 1 >= STILL {
                return Ok(frame);
            }
        } else {
            same = 0;
        }
        previous = Some(frame);
        if Instant::now() > deadline {
            bail!("{} never settled", path.display());
        }
    }
}

/// Sends one command to the compositor's control socket.
fn command(control: &Path, line: &str) -> Result<()> {
    let mut stream = UnixStream::connect(control)
        .with_context(|| format!("cannot connect to {}", control.display()))?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    writeln!(stream, "{line}")?;
    let mut reply = String::new();
    BufReader::new(&stream).read_line(&mut reply)?;
    if reply.trim() != "ok" {
        bail!("`{line}`: {}", reply.trim());
    }
    Ok(())
}

fn wait_until(mut condition: impl FnMut() -> Result<bool>, what: &str) -> Result<()> {
    let deadline = Instant::now() + TIMEOUT;
    while !condition()? {
        if Instant::now() > deadline {
            bail!("timed out waiting for {what}");
        }
        thread::sleep(POLL);
    }
    Ok(())
}
