//! `cargo xtask shell-screens`: the real shell under the real compositor's
//! headless backend, captured at the output sizes the design targets, with
//! geometric checks of home on the captures.
//!
//! For each size, a fresh compositor drives one virtual output and a fresh
//! shell runs on it, against a library imported by `hearth-library` and two
//! controllers of a stand-in InputPlumber on a private system bus, through
//! which the buttons are pressed. The shell connects to the systemd user
//! manager of the session bus, as it does in the image: the session bus
//! must have one.

mod fixture;
mod inputplumber;
mod layout;

use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

use crate::shell_screens::inputplumber::{InputPlumber, SystemBus};
use crate::shell_screens::layout::{Frame, Home};
use crate::{recreate_dir, repo_root, run_command};

/// Output sizes: 16:10 handheld, 16:9, 21:9 and 4:3.
const SIZES: [(u32, u32); 4] = [(1280, 800), (1920, 1080), (2560, 1080), (1024, 768)];
const OUTPUT: &str = "HDMI-A-1";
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
    let plumber = InputPlumber::start(&bus)?;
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
    /// Captures home, the scrolled recent row, the system row, the library
    /// and the HOME menu, and returns what the layout checks found.
    fn capture_all(
        &self,
        plumber: &InputPlumber,
        data: &Path,
        catalog: &Path,
        engines: &Path,
        tiles: usize,
    ) -> Result<Vec<String>> {
        let (width, height) = self.name.split_once('x').context("size name")?;
        let control = self.runtime.join("control");
        let compositor = Guard(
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
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(self.log("compositor")?)
                .spawn()
                .context("cannot start hearth-compositor")?,
        );
        wait_until(|| Ok(control.exists()), "the control socket")?;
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
                .env("LC_ALL", LOCALE)
                .env("LANG", LOCALE)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(self.log("shell")?)
                .spawn()
                .context("cannot start hearth-shell")?,
        );

        let mut capture = |screen: &str, ready: &dyn Fn(&Frame) -> bool| -> Result<Frame> {
            if let Some(status) = shell.0.try_wait()? {
                bail!("the shell exited with {status}; see its log");
            }
            let path = self.out.join(format!("{}-{screen}.png", self.name));
            still_capture(&control, &path, ready)
        };
        let any = |_: &Frame| true;
        let mut failures = Vec::new();

        let home = capture("home", &|frame| Home::new(frame).shows_home(frame))?;
        let layout = Home::new(&home);
        failures.extend(layout.check_row(&home, 0, tiles));
        failures.extend(layout.check_system_label(&home, false));
        failures.extend(layout.check_controllers(&home));

        for _ in 1..tiles {
            plumber.press("ui_right")?;
        }
        let scrolled = capture("home-scrolled", &any)?;
        failures.extend(layout.check_row(&scrolled, tiles - 1, tiles));

        plumber.press("ui_down")?;
        let system = capture("home-system", &any)?;
        failures.extend(layout.check_system_label(&system, true));

        plumber.press("ui_accept")?;
        capture("library", &any)?;
        plumber.press("ui_guide")?;
        capture("menu", &any)?;

        if let Some(status) = shell.0.try_wait()? {
            bail!("the shell exited with {status}; see its log");
        }
        drop(shell);
        drop(compositor);
        Ok(failures)
    }

    fn log(&self, program: &str) -> Result<File> {
        let path = self.out.join(format!("{}-{program}.log", self.name));
        File::create(&path).with_context(|| format!("cannot create {}", path.display()))
    }
}

/// A child process, killed when dropped.
struct Guard(Child);

impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Captures the output into `path` until `ready` holds and the frame stays
/// the same for `STILL` captures in a row, so that animations have ended.
fn still_capture(control: &Path, path: &Path, ready: &dyn Fn(&Frame) -> bool) -> Result<Frame> {
    let deadline = Instant::now() + TIMEOUT;
    let mut previous: Option<Vec<u8>> = None;
    let mut same = 0;
    loop {
        thread::sleep(POLL);
        command(control, &format!("capture {OUTPUT} {}", path.display()))?;
        let bytes = fs::read(path)?;
        let frame = Frame::read(path)?;
        if ready(&frame) && previous.as_ref() == Some(&bytes) {
            same += 1;
            if same + 1 >= STILL {
                return Ok(frame);
            }
        } else {
            same = 0;
        }
        previous = Some(bytes);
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

fn wait_until(condition: impl Fn() -> Result<bool>, what: &str) -> Result<()> {
    let deadline = Instant::now() + TIMEOUT;
    while !condition()? {
        if Instant::now() > deadline {
            bail!("timed out waiting for {what}");
        }
        thread::sleep(POLL);
    }
    Ok(())
}
