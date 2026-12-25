//! Harness for the level 2 and cores scenarios: the real `hearth-emu` binary,
//! with a core, on the real `hearth-compositor` headless engine and a private
//! PipeWire graph, all in one runtime directory.

use std::fs::{self, File};
use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::{UnixDatagram, UnixStream};
use std::os::unix::process::ExitStatusExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, bail, ensure};
use rustix::process::{Pid, Signal, kill_process};
use tempfile::TempDir;

use super::game_client::GameClient;
use super::shell::{GameSocket, Shell};
use hearth_test_pipewire::PipeWire;

/// Upper bound for anything the binaries are asked to do.
pub const TIMEOUT: Duration = Duration::from_secs(15);
/// What the console gives an engine to report ready (`hearth-games`): the first
/// one on a machine reads the GPU driver from the disk.
const START_TIMEOUT: Duration = Duration::from_secs(60);
const POLL: Duration = Duration::from_millis(20);

/// The output every scenario runs on: a Steam Deck LCD panel's size.
pub const OUTPUT: &str = "eDP-1";
pub const OUTPUT_SIZE: (u32, u32) = (1280, 800);

/// The output [`Session::connect_external`] adds.
pub const EXTERNAL: &str = "HDMI-A-1";
pub const EXTERNAL_SIZE: (u32, u32) = (1920, 960);

/// What `hearth-emu` is started with, as an engine manifest would: the core,
/// the system, the game file and the options.
pub struct Launch<'a> {
    pub core: &'a Path,
    pub system: &'a str,
    /// The game file's name; its extension tells a core what the file is.
    pub file_name: &'a str,
    pub content: &'a [u8],
    /// Command line arguments between the fixed ones and the game file.
    pub options: &'a [&'a str],
    /// The unit's `CACHE_DIRECTORY`, if it has one.
    pub cache: Option<&'a Path>,
}

/// `hearth-compositor`, built next to this test by `cargo test --workspace`,
/// or by `cargo build -p hearth-compositor`.
fn compositor_binary() -> anyhow::Result<PathBuf> {
    let test = std::env::current_exe()?;
    let profile = test
        .parent()
        .and_then(Path::parent)
        .context("the test binary is not in a Cargo target directory")?;
    let binary = profile.join("hearth-compositor");
    ensure!(
        binary.exists(),
        "{} is missing: build it with `cargo build -p hearth-compositor`",
        binary.display()
    );
    Ok(binary)
}

/// The compositor, the shell's connection to it and the audio graph a game
/// runs on.
pub struct Session {
    // Dropped first: the graph's daemons use the directory.
    audio: PipeWire,
    shell: Arc<Mutex<Shell>>,
    compositor: Child,
    dir: TempDir,
}

impl Session {
    pub fn start() -> anyhow::Result<Session> {
        // Short: socket paths in it must fit `sun_path`.
        let dir = tempfile::Builder::new().prefix("hl2").tempdir_in("/tmp")?;
        let audio = PipeWire::start(dir.path())?;
        let log = File::create(dir.path().join("compositor.log"))?;
        let mut compositor = Command::new(compositor_binary()?)
            .arg("--headless")
            .arg("--output")
            .arg(format!("{OUTPUT}:{}x{}", OUTPUT_SIZE.0, OUTPUT_SIZE.1))
            .arg("--control")
            .arg(dir.path().join("control"))
            .env("XDG_RUNTIME_DIR", dir.path())
            .env("RUST_LOG", "info")
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("NOTIFY_SOCKET")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
            .context("cannot start hearth-compositor")?;
        let socket = dir.path().join("wayland-hearth");
        let shell = match wait_until(|| socket.exists(), "the compositor")
            .and_then(|()| Shell::connect(&socket))
        {
            Ok(shell) => Arc::new(Mutex::new(shell)),
            Err(error) => {
                let _ = compositor.kill();
                let _ = compositor.wait();
                return Err(error);
            }
        };
        Ok(Session {
            audio,
            shell,
            compositor,
            dir,
        })
    }

    pub fn dir(&self) -> &Path {
        self.dir.path()
    }

    pub fn audio(&self) -> &PipeWire {
        &self.audio
    }

    /// Stops the compositor as a crash would.
    pub fn kill_compositor(&mut self) -> anyhow::Result<()> {
        self.compositor.kill()?;
        self.compositor.wait()?;
        Ok(())
    }

    /// A fresh save directory, kept across launches of a scenario.
    pub fn save_dir(&self) -> anyhow::Result<PathBuf> {
        let dir = self.dir.path().join("saves");
        fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    /// Starts the game host as its unit would.
    pub fn start_game(&self, launch: &Launch<'_>) -> anyhow::Result<Game> {
        self.start_game_with(launch, &[])
    }

    /// Starts the game host on a game of several files: `companions`, by
    /// name, are put beside the game file, which refers to them.
    pub fn start_game_with(
        &self,
        launch: &Launch<'_>,
        companions: &[(&str, &[u8])],
    ) -> anyhow::Result<Game> {
        let dir = tempfile::Builder::new()
            .prefix("unit")
            .tempdir_in(self.dir.path())?;
        let game = dir.path().join(launch.file_name);
        fs::write(&game, launch.content)?;
        for (name, content) in companions {
            fs::write(dir.path().join(name), content)?;
        }
        let runtime = dir.path().join("run");
        fs::create_dir(&runtime)?;
        let instance_id = dir
            .path()
            .file_name()
            .and_then(|name| name.to_str())
            .context("unit directory name")?
            .to_owned();
        let wayland =
            lock(&self.shell).create_game_socket(&dir.path().join("wayland"), &instance_id)?;
        let notify = UnixDatagram::bind(dir.path().join("notify"))?;
        let log = dir.path().join("game.log");
        let child = Command::new(env!("CARGO_BIN_EXE_hearth-emu"))
            .arg("--core")
            .arg(launch.core)
            .args(["--system", launch.system, "--save-dir"])
            .arg(self.save_dir()?)
            .args(launch.options)
            .arg(&game)
            .env("XDG_RUNTIME_DIR", self.dir.path())
            .env("WAYLAND_DISPLAY", wayland.path())
            .env("RUNTIME_DIRECTORY", &runtime)
            .env("NOTIFY_SOCKET", dir.path().join("notify"))
            .env("HEARTH_ENGINE", "hearth-emu")
            .env("HEARTH_GAME", launch.file_name)
            .env("RUST_LOG", "info")
            .env_remove("JOURNAL_STREAM")
            .env_remove("CACHE_DIRECTORY")
            .envs(launch.cache.map(|cache| ("CACHE_DIRECTORY", cache)))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(File::create(&log)?)
            .spawn()
            .context("cannot start hearth-emu")?;
        Ok(Game {
            child,
            notifications: listen(notify),
            shell: Arc::clone(&self.shell),
            instance_id,
            _wayland: wayland,
            dir,
            log,
            socket: runtime.join("game.sock"),
        })
    }

    pub fn control(&self, command: &str) -> anyhow::Result<()> {
        let stream = UnixStream::connect(self.dir.path().join("control"))?;
        stream.set_read_timeout(Some(TIMEOUT))?;
        (&stream).write_all(format!("{command}\n").as_bytes())?;
        let mut reply = String::new();
        BufReader::new(&stream).read_line(&mut reply)?;
        ensure!(
            reply.trim_end() == "ok",
            "`{command}` replied `{}`",
            reply.trim_end()
        );
        Ok(())
    }

    pub fn connect_external(&self) -> anyhow::Result<()> {
        let (width, height) = EXTERNAL_SIZE;
        self.control(&format!("connect {EXTERNAL}:{width}x{height}"))
    }

    pub fn capture(&self) -> anyhow::Result<Frame> {
        self.capture_output(OUTPUT)
    }

    /// What the output `output` last showed.
    pub fn capture_output(&self, output: &str) -> anyhow::Result<Frame> {
        let path = self.dir.path().join("capture.png");
        self.control(&format!("capture {output} {}", path.display()))?;
        Frame::read(&path)
    }

    /// Captures until `accept` holds.
    pub fn capture_until(&self, accept: impl Fn(&Frame) -> bool) -> anyhow::Result<Frame> {
        self.capture_output_until(OUTPUT, accept)
    }

    /// Captures `output` until `accept` holds.
    pub fn capture_output_until(
        &self,
        output: &str,
        accept: impl Fn(&Frame) -> bool,
    ) -> anyhow::Result<Frame> {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let frame = self.capture_output(output)?;
            if accept(&frame) {
                return Ok(frame);
            }
            ensure!(
                Instant::now() < deadline,
                "the expected picture did not appear"
            );
            thread::sleep(POLL);
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.compositor.kill();
        let _ = self.compositor.wait();
    }
}

/// A running game host.
pub struct Game {
    child: Child,
    /// The lines of the service manager notifications, in order.
    notifications: Receiver<String>,
    shell: Arc<Mutex<Shell>>,
    instance_id: String,
    _wayland: GameSocket,
    dir: TempDir,
    log: PathBuf,
    socket: PathBuf,
}

impl Game {
    /// Waits for the service manager notification `state` (`READY=1`).
    pub fn wait_notification(&self, state: &str) -> anyhow::Result<()> {
        self.notifications_until(state).map(drop)
    }

    /// Waits for the notification `state` and returns every notification
    /// received so far, in order, `state` last.
    pub fn notifications_until(&self, state: &str) -> anyhow::Result<Vec<String>> {
        let mut received = Vec::new();
        let deadline = Instant::now() + START_TIMEOUT;
        loop {
            let line = self.notification(deadline)?.with_context(|| {
                format!(
                    "hearth-emu sent no {state} within {START_TIMEOUT:?}; its log:\n{}",
                    self.log()
                )
            })?;
            received.push(line);
            if received.last().is_some_and(|line| line == state) {
                return Ok(received);
            }
        }
    }

    /// The next notification, or `None` if there is none by `deadline`.
    pub fn notification(&self, deadline: Instant) -> anyhow::Result<Option<String>> {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match self.notifications.recv_timeout(remaining) {
            Ok(line) => Ok(Some(line)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(error) => {
                Err(error).with_context(|| format!("no notifications; log:\n{}", self.log()))
            }
        }
    }

    /// Waits for readiness, makes the game the foreground and connects to
    /// it, as the shell does.
    pub fn connect(&self) -> anyhow::Result<GameClient> {
        self.wait_notification("READY=1")?;
        self.show()?;
        GameClient::connect(&self.socket)
    }

    /// Has the shell make `connector`'s output the primary one, which is
    /// where the game is shown.
    pub fn move_to(&self, connector: &str) -> anyhow::Result<()> {
        lock(&self.shell).set_primary_output(connector)
    }

    /// Has the shell turn on the outputs on `primary` and `second`, which is
    /// where the two screens of a game are shown.
    pub fn spread_over(&self, primary: &str, second: &str) -> anyhow::Result<()> {
        let mut shell = lock(&self.shell);
        shell.wait_display(second)?;
        shell.set_primary_output(primary)
    }

    /// Has the shell show the game, as it does once the game is ready.
    pub fn show(&self) -> anyhow::Result<()> {
        lock(&self.shell).show_game(&self.instance_id)
    }

    pub fn log(&self) -> String {
        fs::read_to_string(&self.log).unwrap_or_default()
    }

    pub fn signal(&self, signal: Signal) -> anyhow::Result<()> {
        let pid = Pid::from_raw(i32::try_from(self.child.id())?).context("invalid pid")?;
        kill_process(pid, signal)?;
        Ok(())
    }

    pub fn wait_exit(&mut self) -> anyhow::Result<ExitStatus> {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            if let Some(status) = self.child.try_wait()? {
                return Ok(status);
            }
            if Instant::now() > deadline {
                bail!("the game did not exit; log:\n{}", self.log());
            }
            thread::sleep(POLL);
        }
    }

    /// Waits for the end of a game that ends by itself, showing it once it is
    /// ready: the end may come before or after.
    pub fn wait_own_exit(&mut self) -> anyhow::Result<ExitStatus> {
        let deadline = Instant::now() + START_TIMEOUT;
        while Instant::now() < deadline {
            if let Some(status) = self.child.try_wait()? {
                return Ok(status);
            }
            let notification = self.notification(Instant::now() + POLL)?;
            if notification.as_deref() == Some("READY=1") {
                lock(&self.shell).ask_to_show_game(&self.instance_id)?;
            }
        }
        bail!("the game did not end; log:\n{}", self.log())
    }

    /// The exit status, which must be a normal exit.
    pub fn exit_code(&mut self) -> anyhow::Result<i32> {
        let status = self.wait_exit()?;
        status.code().with_context(|| {
            format!(
                "killed by signal {:?}; log:\n{}",
                status.signal(),
                self.log()
            )
        })
    }

    /// The game's control socket.
    pub fn control_socket(&self) -> &Path {
        &self.socket
    }

    pub fn unit_dir(&self) -> &Path {
        self.dir.path()
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Reads the notifications sent to `socket` as they come, as the service manager
/// does: a socket nobody reads holds a few, then blocks who sends one. The
/// thread ends with the first one nobody waits for any more, or with the tests.
fn listen(socket: UnixDatagram) -> Receiver<String> {
    let (sender, notifications) = mpsc::channel();
    thread::spawn(move || {
        let mut buffer = [0; 4096];
        while let Ok(len) = socket.recv(&mut buffer) {
            for line in String::from_utf8_lossy(&buffer[..len]).lines() {
                if sender.send(line.to_owned()).is_err() {
                    return;
                }
            }
        }
    });
    notifications
}

fn lock(shell: &Mutex<Shell>) -> MutexGuard<'_, Shell> {
    shell
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn wait_until(mut condition: impl FnMut() -> bool, what: &str) -> anyhow::Result<()> {
    let deadline = Instant::now() + TIMEOUT;
    while !condition() {
        ensure!(
            Instant::now() < deadline,
            "{what} did not happen within {TIMEOUT:?}"
        );
        thread::sleep(POLL);
    }
    Ok(())
}

/// A captured framebuffer, 8-bit RGBA.
#[derive(PartialEq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pixels: Vec<u8>,
}

impl Frame {
    pub fn read(path: &Path) -> anyhow::Result<Frame> {
        let decoder = png::Decoder::new(BufReader::new(File::open(path)?));
        let mut reader = decoder.read_info()?;
        let mut pixels = vec![0; reader.output_buffer_size().context("capture too large")?];
        let info = reader.next_frame(&mut pixels)?;
        ensure!(
            info.color_type == png::ColorType::Rgba && info.bit_depth == png::BitDepth::Eight,
            "capture is {:?} {:?}, expected 8-bit RGBA",
            info.color_type,
            info.bit_depth
        );
        pixels.truncate(info.buffer_size());
        Ok(Frame {
            width: info.width,
            height: info.height,
            pixels,
        })
    }

    pub fn pixel(&self, x: u32, y: u32) -> [u8; 3] {
        let i = ((y * self.width + x) * 4) as usize;
        [self.pixels[i], self.pixels[i + 1], self.pixels[i + 2]]
    }
}
