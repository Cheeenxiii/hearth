//! Harness for the level 2 scenarios: runs the real `hearth-compositor`
//! binary on virtual outputs, drives its control socket and checks its
//! captures pixel by pixel against the expected scene.

use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixDatagram, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, bail, ensure};
use tempfile::TempDir;

use hearth_test_inputplumber::SystemBus;

/// Upper bound for anything the compositor is asked to do.
pub const TIMEOUT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(10);

/// Name of the Wayland socket the compositor creates in `XDG_RUNTIME_DIR`.
pub const SOCKET_NAME: &str = "wayland-hearth";
/// Name of the socket of the programs that capture the game.
pub const CAPTURE_SOCKET_NAME: &str = "wayland-hearth-capture";

/// A running headless compositor, killed when dropped.
pub struct Compositor {
    child: Child,
    dir: TempDir,
    /// The `NOTIFY_SOCKET` end, when the harness stands in for systemd.
    notify: Option<UnixDatagram>,
}

/// How the harness stands in for the service manager.
pub enum Supervision {
    /// No service manager: `NOTIFY_SOCKET` and `WATCHDOG_USEC` are unset.
    None,
    /// The harness receives sd_notify datagrams, and sets `WATCHDOG_USEC`
    /// when a watchdog timeout is given.
    Notify { watchdog: Option<Duration> },
}

impl Compositor {
    /// Starts the compositor with the given virtual outputs
    /// (`NAME:WIDTHxHEIGHT[:ORIENTATION]`) in a fresh runtime directory.
    pub fn start(outputs: &[&str]) -> anyhow::Result<Compositor> {
        Compositor::start_with(outputs, Supervision::None)
    }

    pub fn start_with(outputs: &[&str], supervision: Supervision) -> anyhow::Result<Compositor> {
        Compositor::launch(outputs, supervision, None)
    }

    /// Starts the compositor with `bus` as its system bus.
    pub fn start_with_bus(outputs: &[&str], bus: &SystemBus) -> anyhow::Result<Compositor> {
        Compositor::launch(outputs, Supervision::None, Some(bus))
    }

    /// Without a bus, the system bus address points to nothing, so that no
    /// scenario reaches the host's bus.
    fn launch(
        outputs: &[&str],
        supervision: Supervision,
        bus: Option<&SystemBus>,
    ) -> anyhow::Result<Compositor> {
        let dir = tempfile::tempdir()?;
        let bus_address = match bus {
            Some(bus) => bus.address().to_owned(),
            None => format!("unix:path={}", dir.path().join("absent").display()),
        };
        let log = File::create(dir.path().join("compositor.log"))?;
        let mut command = Command::new(env!("CARGO_BIN_EXE_hearth-compositor"));
        command
            .arg("--headless")
            .arg("--control")
            .arg(dir.path().join("control"))
            .env("XDG_RUNTIME_DIR", dir.path())
            .env("RUST_LOG", "info")
            .env("DBUS_SYSTEM_BUS_ADDRESS", bus_address)
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("NOTIFY_SOCKET")
            .env_remove("WATCHDOG_USEC")
            .env_remove("JOURNAL_STREAM")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log);
        for output in outputs {
            command.arg("--output").arg(output);
        }
        let notify = match supervision {
            Supervision::None => None,
            Supervision::Notify { watchdog } => {
                let path = dir.path().join("notify");
                let socket = UnixDatagram::bind(&path)
                    .with_context(|| format!("cannot bind {}", path.display()))?;
                command.env("NOTIFY_SOCKET", &path);
                if let Some(timeout) = watchdog {
                    command.env("WATCHDOG_USEC", timeout.as_micros().to_string());
                }
                Some(socket)
            }
        };
        let child = command.spawn().context("cannot start hearth-compositor")?;
        let compositor = Compositor { child, dir, notify };
        for socket in ["control", SOCKET_NAME, CAPTURE_SOCKET_NAME] {
            let path = compositor.dir.path().join(socket);
            compositor.wait_until(|| path.exists(), &format!("the socket {socket}"))?;
        }
        Ok(compositor)
    }

    pub fn runtime_dir(&self) -> &Path {
        self.dir.path()
    }

    /// Everything the compositor has logged so far.
    pub fn log(&self) -> anyhow::Result<String> {
        Ok(fs::read_to_string(self.dir.path().join("compositor.log"))?)
    }

    /// Waits until the compositor logs `first-frame output=NAME WxH` and
    /// returns the logged size.
    pub fn wait_first_frame(&self, name: &str) -> anyhow::Result<(u32, u32)> {
        self.wait_nth_first_frame(name, 1)
    }

    /// Waits for the `n`-th `first-frame` line of `name`: an output plugged
    /// again logs one per connection.
    pub fn wait_nth_first_frame(&self, name: &str, n: usize) -> anyhow::Result<(u32, u32)> {
        let prefix = format!("first-frame output={name} ");
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let log = self.log()?;
            if let Some(size) = log
                .lines()
                .filter_map(|line| line.split_once(&prefix).map(|(_, size)| size))
                .nth(n - 1)
            {
                return parse_size(size.trim());
            }
            self.check_alive()?;
            if Instant::now() > deadline {
                bail!("no first frame #{n} on {name} within {TIMEOUT:?}; log:\n{log}");
            }
            thread::sleep(POLL);
        }
    }

    /// Waits until the compositor has logged a line containing `needle`.
    pub fn wait_log(&self, needle: &str) -> anyhow::Result<()> {
        self.wait_until(
            || self.log().is_ok_and(|log| log.contains(needle)),
            &format!("the log line `{needle}`"),
        )
    }

    /// Waits for an sd_notify datagram carrying the assignment `state`
    /// (such as `READY=1`), skipping other datagrams.
    pub fn wait_notification(&self, state: &str) -> anyhow::Result<()> {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            ensure!(!remaining.is_zero(), "no {state} within {TIMEOUT:?}");
            if let Some(message) = self.next_notification(remaining)?
                && message.lines().any(|line| line == state)
            {
                return Ok(());
            }
        }
    }

    /// The longest time without a datagram carrying `state` during `window`,
    /// its start and its end included.
    pub fn longest_silence(&self, state: &str, window: Duration) -> anyhow::Result<Duration> {
        let deadline = Instant::now() + window;
        let mut last = Instant::now();
        let mut longest = Duration::ZERO;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(longest.max(last.elapsed()));
            }
            if let Some(message) = self.next_notification(remaining)?
                && message.lines().any(|line| line == state)
            {
                longest = longest.max(last.elapsed());
                last = Instant::now();
            }
        }
    }

    /// Receives one datagram, or `None` if `timeout` elapses first.
    fn next_notification(&self, timeout: Duration) -> anyhow::Result<Option<String>> {
        let socket = self
            .notify
            .as_ref()
            .context("the compositor was started without NOTIFY_SOCKET")?;
        socket.set_read_timeout(Some(timeout))?;
        let mut buffer = [0u8; 4096];
        match socket.recv(&mut buffer) {
            Ok(n) => Ok(Some(String::from_utf8_lossy(&buffer[..n]).into_owned())),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                Ok(None)
            }
            Err(e) => Err(e.into()),
        }
    }

    /// Sends one control command and returns the reply line.
    pub fn control(&self, command: &str) -> anyhow::Result<String> {
        let stream = UnixStream::connect(self.dir.path().join("control"))?;
        stream.set_read_timeout(Some(TIMEOUT))?;
        stream.set_write_timeout(Some(TIMEOUT))?;
        (&stream).write_all(format!("{command}\n").as_bytes())?;
        let mut reply = String::new();
        BufReader::new(&stream)
            .read_line(&mut reply)
            .with_context(|| format!("no reply to `{command}`"))?;
        Ok(reply.trim_end().to_owned())
    }

    /// Sends a control command that must succeed.
    pub fn control_ok(&self, command: &str) -> anyhow::Result<()> {
        let reply = self.control(command)?;
        ensure!(reply == "ok", "`{command}` replied `{reply}`");
        Ok(())
    }

    /// Captures the framebuffer of `output`.
    pub fn capture(&self, output: &str) -> anyhow::Result<Frame> {
        let path = self.capture_path(output);
        self.control_ok(&format!("capture {output} {}", path.display()))?;
        Frame::read(&path)
    }

    /// Captures `output` until `accept` holds, for content that appears
    /// after a client commit.
    pub fn capture_until(
        &self,
        output: &str,
        accept: impl Fn(&Frame) -> bool,
    ) -> anyhow::Result<Frame> {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let frame = self.capture(output)?;
            if accept(&frame) {
                return Ok(frame);
            }
            if Instant::now() > deadline {
                bail!(
                    "{output} did not show the expected frame within {TIMEOUT:?}; centre pixel {:?}; log:\n{}",
                    frame.centre_pixel(),
                    self.log().unwrap_or_else(|e| format!("<no log: {e:#}>"))
                );
            }
            thread::sleep(POLL);
        }
    }

    pub fn signal(&self, signal: rustix::process::Signal) -> anyhow::Result<()> {
        let pid = rustix::process::Pid::from_raw(self.child.id() as i32)
            .context("the compositor has no valid pid")?;
        rustix::process::kill_process(pid, signal)?;
        Ok(())
    }

    /// Waits for the compositor to exit.
    pub fn wait_exit(&mut self) -> anyhow::Result<ExitStatus> {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            if let Some(status) = self.child.try_wait()? {
                return Ok(status);
            }
            if Instant::now() > deadline {
                bail!("the compositor did not exit within {TIMEOUT:?}");
            }
            thread::sleep(POLL);
        }
    }

    /// Fails if the compositor has exited (a dead child stays a zombie
    /// until it is waited for).
    pub fn check_alive(&self) -> anyhow::Result<()> {
        let stat =
            fs::read_to_string(format!("/proc/{}/stat", self.child.id())).unwrap_or_default();
        let state = stat
            .rsplit_once(") ")
            .and_then(|(_, rest)| rest.split_whitespace().next());
        ensure!(
            matches!(state, Some(state) if state != "Z" && state != "X"),
            "the compositor exited; log:\n{}",
            self.log()?
        );
        Ok(())
    }

    fn capture_path(&self, output: &str) -> PathBuf {
        let mut index = 0;
        loop {
            let path = self.dir.path().join(format!("{output}-{index}.png"));
            if !path.exists() {
                return path;
            }
            index += 1;
        }
    }

    fn wait_until(&self, condition: impl Fn() -> bool, what: &str) -> anyhow::Result<()> {
        let deadline = Instant::now() + TIMEOUT;
        while !condition() {
            self.check_alive()?;
            if Instant::now() > deadline {
                bail!("{what} did not appear within {TIMEOUT:?}");
            }
            thread::sleep(POLL);
        }
        Ok(())
    }
}

impl Drop for Compositor {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn parse_size(size: &str) -> anyhow::Result<(u32, u32)> {
    let (w, h) = size
        .split_once('x')
        .with_context(|| format!("malformed size `{size}`"))?;
    Ok((w.parse()?, h.parse()?))
}

/// A captured framebuffer or picture of the game, 8-bit RGBA.
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pixels: Vec<u8>,
}

impl Frame {
    pub fn new(width: u32, height: u32, pixels: Vec<u8>) -> Frame {
        Frame {
            width,
            height,
            pixels,
        }
    }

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

    /// The pixel at the centre, if the frame has any.
    pub fn centre_pixel(&self) -> Option<[u8; 4]> {
        (self.width > 0 && self.height > 0).then(|| self.pixel(self.width / 2, self.height / 2))
    }

    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.width + x) * 4) as usize;
        [
            self.pixels[i],
            self.pixels[i + 1],
            self.pixels[i + 2],
            self.pixels[i + 3],
        ]
    }

    /// Checks every pixel: `expected(x, y)` gives the colour of the
    /// physical pixel at (x, y).
    pub fn check(&self, expected: impl Fn(u32, u32) -> [u8; 4]) -> anyhow::Result<()> {
        let mut mismatches = 0u64;
        let mut first = None;
        for y in 0..self.height {
            for x in 0..self.width {
                let (got, want) = (self.pixel(x, y), expected(x, y));
                if got != want {
                    mismatches += 1;
                    first.get_or_insert((x, y, got, want));
                }
            }
        }
        match first {
            None => Ok(()),
            Some((x, y, got, want)) => bail!(
                "{mismatches} of {} pixels differ; first at ({x}, {y}): got {got:?}, expected {want:?}",
                u64::from(self.width) * u64::from(self.height)
            ),
        }
    }
}
