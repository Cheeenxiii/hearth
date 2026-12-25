//! The probe engine: a stand-in for `hearth-emu` that checks its own sandbox.
//!
//! It writes one line per check to `<save dir>/sandbox-report` before it reports ready, then
//! serves `org.hearth.Game1` on `$RUNTIME_DIRECTORY/game.sock` like a real engine.

use std::fs::{self, File};
use std::io::{ErrorKind, Write as _};
use std::net::UdpSocket;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use std::{env, process, thread};

use hearth_engine::unit::notify_stopping;
use signal_hook::consts::{SIGTERM, SIGUSR1};
use zbus::object_server::SignalEmitter;
use zbus::{Guid, interface};

pub const REPORT: &str = "sandbox-report";

/// Written to the save directory when `Pause` is received.
pub const PAUSE_RECEIVED: &str = "pause-received";
/// Holds the settings received last, in the save directory: the picture, the surround,
/// whether the picture fills the screen, the vibration, and whether the console works.
pub const SETTINGS_RECEIVED: &str = "settings-received";
/// What the file of the achievements must hold.
pub const ACHIEVEMENTS: &str = "format = 1\n";
/// The achievement unlocked since the probe started, and when.
pub const UNLOCKED: (u32, u64) = (7, 1_700_000_000);
/// How far the player is in another once the game was paused: its id, the count and the target.
pub const PROGRESS: (u32, u32, u32) = (8, 37, 100);
/// The file the probe writes in its cache directory.
pub const CACHE_FILE: &str = "cache-written";

#[derive(clap::Args, Debug)]
pub struct Options {
    /// Never answer `Pause`.
    #[arg(long)]
    ignore_pause: bool,
    /// Fail every save with this `SaveError` until the game is first resumed, as an engine
    /// whose storage is full until the player frees some.
    #[arg(long)]
    save_error: Option<String>,
    /// Ignore SIGTERM, and start a child that ignores it too.
    #[arg(long)]
    stubborn: bool,
    /// Take this long to write the save after SIGTERM, as on a storage that must first take a
    /// game being imported.
    #[arg(long, default_value_t = 0)]
    save_delay_ms: u64,
    /// Exit with this status before reporting ready.
    #[arg(long)]
    exit: Option<i32>,
    /// Wait this long before reporting ready, like an engine loading large content.
    #[arg(long, default_value_t = 0)]
    ready_delay_ms: u64,
    /// Ask systemd to watch the engine with this time, and never give a sign of life, like an
    /// engine whose game took it down.
    #[arg(long)]
    watchdog_ms: Option<u32>,
    /// A socket the sandbox must hide.
    #[arg(long)]
    forbid_socket: Vec<PathBuf>,
    /// A file the sandbox must hide.
    #[arg(long)]
    forbid_file: Vec<PathBuf>,
    /// A file the sandbox must not let the engine write.
    #[arg(long)]
    forbid_write: Vec<PathBuf>,
    /// A GPU's render node, which the sandbox must let the engine open.
    #[arg(long)]
    render_node: Vec<PathBuf>,
    /// The directory `$CACHE_DIRECTORY` must name.
    #[arg(long)]
    cache_dir: PathBuf,
    /// The file of the achievements to watch.
    #[arg(long)]
    achievements: PathBuf,
    #[arg(long)]
    system: String,
    #[arg(long)]
    save_dir: PathBuf,
    content: PathBuf,
}

/// A file of the probe's game, beside the one the engine is given.
pub const TRACK: &str = "tracks/01.bin";

pub fn run(options: Options) -> anyhow::Result<()> {
    write_report(&options)?;
    if let Some(status) = options.exit {
        process::exit(status);
    }

    let runtime_dir = env::var_os("RUNTIME_DIRECTORY")
        .ok_or_else(|| anyhow::anyhow!("RUNTIME_DIRECTORY unset"))?;
    let listener = UnixListener::bind(Path::new(&runtime_dir).join("game.sock"))?;
    let ignore_pause = options.ignore_pause;
    let save_dir = options.save_dir.clone();
    let save_delay = Duration::from_millis(options.save_delay_ms);
    let play = Arc::new(Mutex::new(Play {
        paused: false,
        failure: options.save_error.clone(),
        error: String::new(),
    }));
    let served = Arc::clone(&play);
    thread::spawn(move || serve(listener, ignore_pause, &save_dir, served));

    // SIGUSR1 stands for the loss of the Wayland connection: exit with status 6.
    let mut signals = signal_hook::iterator::Signals::new([SIGUSR1])?;
    if options.stubborn {
        signal_hook::flag::register(SIGTERM, Arc::new(AtomicBool::new(false)))?;
        Command::new(env::current_exe()?)
            .arg("stubborn-child")
            .spawn()?;
    } else {
        signals.add_signal(SIGTERM)?;
    }
    thread::spawn(move || {
        if let Some(signal) = signals.forever().next() {
            if signal == SIGTERM {
                notify_stopping();
                thread::sleep(save_delay);
                process::exit(if locked(&play).error.is_empty() { 0 } else { 7 });
            }
            process::exit(6);
        }
    });

    thread::sleep(Duration::from_millis(options.ready_delay_ms));
    let mut ready = vec![sd_notify::NotifyState::Ready];
    ready.extend(
        options
            .watchdog_ms
            .map(|time| sd_notify::NotifyState::WatchdogUsec(time * 1000)),
    );
    sd_notify::notify(&ready)?;
    loop {
        thread::park();
    }
}

/// A process that outlives SIGTERM: only the unit's final SIGKILL ends it.
pub fn stubborn_child() -> anyhow::Result<()> {
    signal_hook::flag::register(SIGTERM, Arc::new(AtomicBool::new(false)))?;
    loop {
        thread::park();
    }
}

fn write_report(options: &Options) -> anyhow::Result<()> {
    let mut checks: Vec<(String, Result<(), String>)> = Vec::new();
    let mut check = |name: String, outcome: Result<(), String>| checks.push((name, outcome));
    let hidden = |result: std::io::Result<()>| match result {
        Ok(()) => Err("reachable".to_owned()),
        Err(_) => Ok(()),
    };
    let reachable = |result: std::io::Result<()>| result.map_err(|error| error.to_string());

    for socket in &options.forbid_socket {
        check(
            format!("hidden:{}", socket.display()),
            hidden(UnixStream::connect(socket).map(drop)),
        );
    }
    for file in &options.forbid_file {
        check(
            format!("hidden:{}", file.display()),
            hidden(File::open(file).map(drop)),
        );
    }
    for file in &options.forbid_write {
        check(
            format!("read-only:{}", file.display()),
            hidden(File::options().write(true).open(file).map(drop)),
        );
    }
    for node in &options.render_node {
        check(
            format!("reachable:{}", node.display()),
            reachable(open_device(node).map(drop)),
        );
    }
    let own_cgroup = own_cgroup()?.join("cgroup.procs");
    check(
        "own-cgroup-read-only".to_owned(),
        match File::options().write(true).open(own_cgroup) {
            Err(error) if error.kind() == ErrorKind::ReadOnlyFilesystem => Ok(()),
            other => Err(format!("{other:?}")),
        },
    );
    // In a cgroup namespace of its own a game could mount its cgroup again, writable.
    check(
        "no-cgroup-namespace".to_owned(),
        hidden(unshare(&["--user", "--cgroup"])),
    );
    // The kernel refuses a new /proc while a part of the game's own is covered.
    check(
        "container-namespaces".to_owned(),
        reachable(unshare(&[
            "--user",
            "--mount",
            "--pid",
            "--fork",
            "--mount-proc",
        ])),
    );
    check(
        "no-ipv4".to_owned(),
        hidden(UdpSocket::bind("127.0.0.1:0").map(drop)),
    );
    check(
        "no-ipv6".to_owned(),
        hidden(UdpSocket::bind("[::1]:0").map(drop)),
    );
    check(
        "save-dir-writable".to_owned(),
        reachable(fs::write(options.save_dir.join("written"), b"save")),
    );
    let cache_dir = env::var_os("CACHE_DIRECTORY");
    check(
        "cache-directory".to_owned(),
        match &cache_dir {
            Some(dir) if Path::new(dir) == options.cache_dir => Ok(()),
            other => Err(format!("{other:?}")),
        },
    );
    check(
        "cache-writable".to_owned(),
        match &cache_dir {
            Some(dir) => reachable(fs::write(Path::new(dir).join(CACHE_FILE), b"cache")),
            None => Err("CACHE_DIRECTORY unset".to_owned()),
        },
    );
    check(
        "content-readable".to_owned(),
        reachable(fs::read(&options.content).map(drop)),
    );
    let content_dir = options.content.parent().unwrap_or(Path::new("/"));
    check(
        "content-files-readable".to_owned(),
        reachable(fs::read(content_dir.join(TRACK)).map(drop)),
    );
    check(
        "content-read-only".to_owned(),
        match File::create(content_dir.join("written")) {
            Ok(_) => Err("written".to_owned()),
            Err(_) => Ok(()),
        },
    );
    check(
        "achievements-readable".to_owned(),
        match fs::read_to_string(&options.achievements) {
            Ok(text) if text == ACHIEVEMENTS => Ok(()),
            other => Err(format!("{other:?}")),
        },
    );
    check(
        "achievements-read-only".to_owned(),
        hidden(
            File::options()
                .write(true)
                .open(&options.achievements)
                .map(drop),
        ),
    );
    check(
        "display-reachable".to_owned(),
        match env::var_os("WAYLAND_DISPLAY") {
            Some(display) => reachable(UnixStream::connect(display).map(drop)),
            None => Err("WAYLAND_DISPLAY unset".to_owned()),
        },
    );
    check(
        "system-argument".to_owned(),
        if options.system == "gba" {
            Ok(())
        } else {
            Err(options.system.clone())
        },
    );

    let mut report = File::create(options.save_dir.join(REPORT))?;
    for (name, outcome) in checks {
        match outcome {
            Ok(()) => writeln!(report, "{name} pass")?,
            Err(detail) => writeln!(report, "{name} fail {detail}")?,
        }
    }
    report.sync_all()?;
    Ok(())
}

/// Opens a device node as a graphics driver does.
pub fn open_device(node: &Path) -> std::io::Result<File> {
    File::options().read(true).write(true).open(node)
}

/// Directory of the unit's cgroup.
fn own_cgroup() -> anyhow::Result<PathBuf> {
    let cgroups = fs::read_to_string("/proc/self/cgroup")?;
    let path = cgroups
        .lines()
        .find_map(|line| line.strip_prefix("0::/"))
        .ok_or_else(|| anyhow::anyhow!("no cgroup in {cgroups:?}"))?;
    Ok(Path::new("/sys/fs/cgroup").join(path))
}

/// Runs `true` in new namespaces, given as options of `unshare(1)`.
fn unshare(namespaces: &[&str]) -> std::io::Result<()> {
    let output = Command::new("unshare")
        .args(namespaces)
        .arg("true")
        .output()?;
    if output.status.success() {
        Ok(())
    } else {
        let detail = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        Err(std::io::Error::other(detail))
    }
}

/// The probe's game state, shared by every control connection: the shell may pause the
/// game on one connection and read its state on another. The probe writes its save only
/// on `Pause`, so SIGTERM gives status 7 only once a pause has failed to write it.
struct Play {
    /// The `State` property: whether the game is paused.
    paused: bool,
    /// The `SaveError` every save fails with until the game is first resumed.
    failure: Option<String>,
    /// The `SaveError` property.
    error: String,
}

impl Play {
    /// Writes the save; returns whether `SaveError` changed.
    fn write(&mut self) -> bool {
        let error = self.failure.clone().unwrap_or_default();
        let changed = self.error != error;
        self.error = error;
        changed
    }
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn serve(listener: UnixListener, ignore_pause: bool, save_dir: &Path, play: Arc<Mutex<Play>>) {
    let started = Instant::now();
    let mut connections = Vec::new();
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let game = Game1 {
            ignore_pause,
            started,
            pause_received: save_dir.join(PAUSE_RECEIVED),
            settings: Settings {
                file: save_dir.join(SETTINGS_RECEIVED),
                picture: String::new(),
                surround: String::new(),
                fill_screen: false,
                vibration: false,
                console_busy: false,
            },
            play: Arc::clone(&play),
            disc: 1,
            progress: Vec::new(),
        };
        let connection = zbus::block_on(
            zbus::connection::Builder::unix_stream(stream)
                .server(Guid::generate())
                .p2p()
                .serve_at("/org/hearth/Game1", game)
                .build(),
        );
        match connection {
            Ok(connection) => connections.push(connection),
            Err(error) => eprintln!("control connection refused: {error}"),
        }
    }
}

struct Game1 {
    ignore_pause: bool,
    started: Instant,
    pause_received: PathBuf,
    settings: Settings,
    play: Arc<Mutex<Play>>,
    /// The disc in the drive.
    disc: u32,
    /// The `Progress` property.
    progress: Vec<(u32, u32, u32)>,
}

/// The settings the shell wrote, copied to `file` at every write.
struct Settings {
    file: PathBuf,
    picture: String,
    surround: String,
    fill_screen: bool,
    vibration: bool,
    console_busy: bool,
}

impl Settings {
    fn write(&self) -> zbus::fdo::Result<()> {
        let Self {
            file,
            picture,
            surround,
            fill_screen,
            vibration,
            console_busy,
        } = self;
        fs::write(
            file,
            format!("{picture} {surround} {fill_screen} {vibration} {console_busy}"),
        )
        .map_err(|error| zbus::fdo::Error::IOError(error.to_string()))
    }
}

#[interface(name = "org.hearth.Game1")]
impl Game1 {
    async fn pause(
        &mut self,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> zbus::fdo::Result<()> {
        fs::write(&self.pause_received, b"")
            .map_err(|error| zbus::fdo::Error::IOError(error.to_string()))?;
        if self.ignore_pause {
            std::future::pending::<()>().await
        }
        let changed = {
            let mut play = locked(&self.play);
            play.paused = true;
            play.write()
        };
        if changed {
            self.save_error_changed(&emitter).await?;
        }
        self.state_changed(&emitter).await?;
        self.play_time_changed(&emitter).await?;
        self.progress = vec![PROGRESS];
        self.progress_changed(&emitter).await?;
        Ok(())
    }

    async fn resume(
        &mut self,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> zbus::fdo::Result<()> {
        {
            let mut play = locked(&self.play);
            play.paused = false;
            play.failure = None;
        }
        self.state_changed(&emitter).await?;
        Ok(())
    }

    #[zbus(property)]
    fn state(&self) -> &str {
        if locked(&self.play).paused {
            "paused"
        } else {
            "running"
        }
    }

    #[zbus(property)]
    fn play_time(&self) -> u64 {
        self.started.elapsed().as_secs()
    }

    #[zbus(property)]
    fn save_error(&self) -> String {
        locked(&self.play).error.clone()
    }

    #[zbus(property)]
    fn picture(&self) -> &str {
        &self.settings.picture
    }

    #[zbus(property)]
    fn set_picture(&mut self, value: String) -> zbus::fdo::Result<()> {
        self.settings.picture = value;
        self.settings.write()
    }

    #[zbus(property)]
    fn surround(&self) -> &str {
        &self.settings.surround
    }

    #[zbus(property)]
    fn set_surround(&mut self, value: String) -> zbus::fdo::Result<()> {
        self.settings.surround = value;
        self.settings.write()
    }

    #[zbus(property)]
    fn fill_screen(&self) -> bool {
        self.settings.fill_screen
    }

    #[zbus(property)]
    fn set_fill_screen(&mut self, value: bool) -> zbus::fdo::Result<()> {
        self.settings.fill_screen = value;
        self.settings.write()
    }

    #[zbus(property)]
    fn vibration(&self) -> bool {
        self.settings.vibration
    }

    #[zbus(property)]
    fn set_vibration(&mut self, value: bool) -> zbus::fdo::Result<()> {
        self.settings.vibration = value;
        self.settings.write()
    }

    #[zbus(property)]
    fn console_busy(&self) -> bool {
        self.settings.console_busy
    }

    #[zbus(property)]
    fn set_console_busy(&mut self, value: bool) -> zbus::fdo::Result<()> {
        self.settings.console_busy = value;
        self.settings.write()
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn discs(&self) -> u32 {
        2
    }

    #[zbus(property)]
    fn disc(&self) -> u32 {
        self.disc
    }

    #[zbus(property)]
    fn set_disc(&mut self, value: u32) {
        self.disc = value;
    }

    #[zbus(property)]
    fn disc_error(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn speed(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn unlocked(&self) -> Vec<(u32, u64)> {
        vec![UNLOCKED]
    }

    #[zbus(property)]
    fn progress(&self) -> Vec<(u32, u32, u32)> {
        self.progress.clone()
    }
}
