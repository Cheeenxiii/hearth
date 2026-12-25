//! The checks, run as the shell would run games.

mod installation;
mod native;
mod windows;

use std::collections::HashMap;
use std::fmt::Display;
use std::fs;
use std::future::Future;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use std::{env, process};

use futures_util::future::{self, Either};
use futures_util::{Stream, StreamExt};
use hearth_games::{
    AchievementProgress, ButtonMarks, DiscDrive, Engine, Error, Exit, Game, GameEvent, GameId,
    GameSettings, GameState, Games, Launch, PausedSave, Picture, PictureSettings, ProfileId,
    ProgramSettings, Recovered, SaveError, Surround, SystemId, Termination, UnitName, Unlocked,
};
use zbus::{Connection, proxy};

use crate::engine::{
    ACHIEVEMENTS, CACHE_FILE, PAUSE_RECEIVED, PROGRESS, REPORT, SETTINGS_RECEIVED, TRACK, UNLOCKED,
    open_device,
};

const ENGINE_ID: &str = "probe";

/// How long a game may take to end when the storage decides: an engine may ask for a minute to
/// write its save.
const SAVE_LIMIT: Duration = Duration::from_secs(70);

/// The engines that `level2` runs games on.
pub const ENGINE_IDS: [&str; 2] = [ENGINE_ID, "native"];

/// The profile every game starts for, also when another process starts it.
const PROFILE: &str = "936da01f9abd4d9d80c702af85c822a8";

/// Checks the probe engine reports besides one per target and one per render node.
const PROBE_CHECKS: [&str; 14] = [
    "own-cgroup-read-only",
    "no-cgroup-namespace",
    "container-namespaces",
    "no-ipv4",
    "no-ipv6",
    "save-dir-writable",
    "cache-directory",
    "cache-writable",
    "content-readable",
    "content-files-readable",
    "content-read-only",
    "achievements-readable",
    "achievements-read-only",
    "display-reachable",
];

/// Something outside the sandbox that the probe engine must not reach.
enum Target {
    Socket(PathBuf),
    /// A file or a directory.
    File(PathBuf),
    /// A file the probe engine may read but not write.
    Write(PathBuf),
}

impl Target {
    fn path(&self) -> &Path {
        match self {
            Self::Socket(path) | Self::File(path) | Self::Write(path) => path,
        }
    }

    /// Whether this process, outside the sandbox, reaches it: a target that is not there
    /// to begin with proves nothing.
    fn reachable(&self) -> bool {
        match self {
            Self::Socket(path) => UnixStream::connect(path).is_ok(),
            Self::File(path) => fs::File::open(path).is_ok(),
            Self::Write(path) => fs::File::options().write(true).open(path).is_ok(),
        }
    }

    /// Name of the probe engine's check of it.
    fn check(&self) -> String {
        let property = match self {
            Self::Socket(_) | Self::File(_) => "hidden",
            Self::Write(_) => "read-only",
        };
        format!("{property}:{}", self.path().display())
    }
}

/// The cache root of the user manager: `$XDG_CACHE_HOME`, else `$HOME/.cache`.
fn cache_root() -> PathBuf {
    env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .unwrap_or_else(|| PathBuf::from(env::var_os("HOME").unwrap_or_default()).join(".cache"))
}

/// Directory of the engines' caches.
fn engines_cache_dir() -> PathBuf {
    cache_root().join("hearth/engines")
}

/// What `sandbox_targets` planted: files, and the directory of another engine's cache that
/// holds one of them.
struct Planted {
    _files: Vec<tempfile::NamedTempFile>,
    _other_engine_cache: tempfile::TempDir,
}

/// The targets present on this machine, and the files planted to serve as targets.
fn sandbox_targets(player_data: &Path) -> anyhow::Result<(Vec<Target>, Planted)> {
    let runtime_dir = PathBuf::from(env::var_os("XDG_RUNTIME_DIR").unwrap_or_default());
    let home = PathBuf::from(env::var_os("HOME").unwrap_or_default());
    fs::create_dir_all(engines_cache_dir())?;
    let other_engine_cache = tempfile::Builder::new()
        .prefix("hearth-games-planted-")
        .tempdir_in(engines_cache_dir())?;
    let files = vec![
        tempfile::Builder::new()
            .prefix("hearth-games-planted-")
            .tempfile_in(env::temp_dir())?,
        tempfile::Builder::new()
            .prefix("hearth-games-planted-")
            .tempfile_in("/dev/shm")?,
        tempfile::Builder::new()
            .prefix(".hearth-games-planted-")
            .tempfile_in(&home)?,
        // Stands for another game's save and the library database.
        tempfile::Builder::new()
            .prefix("hearth-games-planted-")
            .tempfile_in(player_data)?,
        // Stands for another engine's cache.
        tempfile::Builder::new()
            .prefix("planted-")
            .tempfile_in(other_engine_cache.path())?,
    ];
    // Another process's root directory is the way around mount namespaces: this one's,
    // and the user service manager's.
    let mut roots = vec![PathBuf::from(format!("/proc/{}/root", process::id()))];
    if let Some(pid) = user_manager_pid() {
        roots.push(PathBuf::from(format!("/proc/{pid}/root")));
    }

    let bus = runtime_dir.join("bus");
    let mut sockets = vec![
        runtime_dir.join("wayland-hearth"),
        bus.clone(),
        PathBuf::from("/run/dbus/system_bus_socket"),
        PathBuf::from("/run/systemd/resolve/io.systemd.Resolve"),
    ];
    if let Some(display) = env::var_os("WAYLAND_DISPLAY") {
        sockets.push(runtime_dir.join(display));
    }
    sockets.extend(roots.iter().map(|root| reroot(root, &bus)));
    let mut hidden: Vec<PathBuf> = files.iter().map(|file| file.path().to_owned()).collect();
    for root in &roots {
        hidden.extend(files.iter().map(|file| reroot(root, file.path())));
    }
    // The journal and the core dumps, which the user can read.
    hidden.extend(["/var/log", "/var/lib/systemd"].map(PathBuf::from));
    // The nodes that control the GPUs' displays, as opposed to their render nodes.
    hidden.extend(gpu_nodes("card"));

    let mut targets = Vec::new();
    for target in sockets
        .into_iter()
        .map(Target::Socket)
        .chain(hidden.into_iter().map(Target::File))
        .chain(session_cgroup().map(|cgroup| Target::Write(cgroup.join("cgroup.kill"))))
    {
        if target.reachable() {
            targets.push(target);
        } else {
            println!("target={} absent", target.path().display());
        }
    }
    Ok((
        targets,
        Planted {
            _files: files,
            _other_engine_cache: other_engine_cache,
        },
    ))
}

/// The render nodes this process can open, which a game must be able to open too.
fn usable_render_nodes() -> Vec<PathBuf> {
    let nodes: Vec<_> = gpu_nodes("renderD")
        .filter(|node| open_device(node).is_ok())
        .collect();
    if nodes.is_empty() {
        println!("render-node absent");
    }
    nodes
}

/// The GPUs' device nodes whose names start with `prefix`.
fn gpu_nodes(prefix: &str) -> impl Iterator<Item = PathBuf> {
    fs::read_dir("/dev/dri")
        .into_iter()
        .flatten()
        .flatten()
        .filter(move |entry| entry.file_name().to_string_lossy().starts_with(prefix))
        .map(|entry| entry.path())
}

/// The cgroup of the user service manager's own processes: writing its `cgroup.kill` ends
/// the session.
fn session_cgroup() -> Option<PathBuf> {
    let output = Command::new("systemctl")
        .args([
            "--user",
            "show",
            "--property=ControlGroup",
            "--value",
            "init.scope",
        ])
        .output()
        .ok()?;
    let cgroup = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (!cgroup.is_empty()).then(|| PathBuf::from(format!("/sys/fs/cgroup{cgroup}")))
}

/// The main process of `user@<uid>.service`.
fn user_manager_pid() -> Option<u32> {
    let uid = rustix::process::getuid().as_raw();
    let output = Command::new("systemctl")
        .args([
            "show",
            "--property=MainPID",
            "--value",
            &format!("user@{uid}.service"),
        ])
        .output()
        .ok()?;
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse()
        .ok()
        .filter(|&pid| pid != 0)
}

#[proxy(
    interface = "org.freedesktop.systemd1.Manager",
    default_service = "org.freedesktop.systemd1",
    default_path = "/org/freedesktop/systemd1"
)]
trait Manager {
    fn load_unit(&self, name: &str) -> zbus::Result<zbus::OwnedObjectPath>;
}

#[proxy(
    interface = "org.freedesktop.systemd1.Unit",
    default_service = "org.freedesktop.systemd1"
)]
trait Unit {
    #[zbus(property)]
    fn active_state(&self) -> zbus::Result<String>;
}

#[proxy(
    interface = "org.freedesktop.systemd1.Service",
    default_service = "org.freedesktop.systemd1"
)]
trait Service {
    #[zbus(property)]
    fn control_group(&self) -> zbus::Result<String>;
}

#[proxy(
    interface = "org.hearth.Game1",
    default_service = "org.hearth.Game1",
    default_path = "/org/hearth/Game1"
)]
trait Game1 {
    fn pause(&self) -> zbus::Result<()>;
}

type Outcome = Result<(), String>;

fn fail(detail: impl Display) -> String {
    detail.to_string()
}

/// The settings of the console that the programs of the checks are told.
fn program_settings() -> ProgramSettings {
    ProgramSettings {
        language: "fr",
        interface_size: "standard",
        reduced_motion: false,
        button_marks: ButtonMarks::Xbox,
        confirms_right: false,
        player: "-Zoé".to_owned(),
    }
}

/// Everything a run shares.
struct Run {
    games: Games,
    bus: Connection,
    exe: PathBuf,
    /// Inside the player data, like the shell's content and saves, so the sandbox has to
    /// bind them back into the directory it hides.
    player_data: PathBuf,
    root: PathBuf,
    _owned_root: Option<tempfile::TempDir>,
    content: PathBuf,
    game: GameId,
    profile: ProfileId,
    /// What the probe engine must not reach.
    targets: Vec<Target>,
    /// What it must reach.
    render_nodes: Vec<PathBuf>,
    _planted: Option<Planted>,
    save_dirs: HashMap<UnitName, PathBuf>,
    launches: usize,
    passed: usize,
    failed: usize,
    blocked: usize,
}

/// `windows_game` runs on the engine of Hearth's image, which offers the programs of recipes
/// what they may count on.
pub fn run(player_data: PathBuf, windows_game: Option<&Path>) -> anyhow::Result<bool> {
    zbus::block_on(async {
        let root = tempfile::Builder::new()
            .prefix("hearth-games-")
            .tempdir_in(&player_data)?;
        let mut run = Run::new(player_data, root.path().to_owned(), Some(root), true).await?;
        run.cooperative().await;
        run.configured().await;
        run.disc_changed().await;
        run.achievements().await;
        run.uncooperative().await;
        run.stubborn().await;
        run.slow_save().await;
        run.killed().await;
        run.watched().await;
        run.failed_save().await;
        run.failed_start().await;
        run.abandoned_start().await;
        run.cancelled_start().await;
        run.recovery().await;
        run.installations().await;
        run.native_programs(windows_game.is_some()).await;
        if let Some(program) = windows_game {
            run.windows_games(program).await;
        }
        println!(
            "done passed={} failed={} blocked={}",
            run.passed, run.failed, run.blocked
        );
        Ok(run.failed == 0 && run.blocked == 0)
    })
}

/// Starts one game under `root` and exits without running any destructor, like a
/// crashing shell.
pub fn start_and_leave(
    player_data: PathBuf,
    root: PathBuf,
    options: Vec<String>,
) -> anyhow::Result<bool> {
    zbus::block_on(async {
        let mut run = Run::new(player_data, root, None, false).await?;
        let options: Vec<_> = options.iter().map(String::as_str).collect();
        let game = run.start(&options).await?;
        println!("{}", game.unit());
        process::exit(0)
    })
}

impl Run {
    /// `probe_sandbox` plants the files the sandbox must hide and lists what the probe
    /// engine checks; a run that leaves through `process::exit` does without.
    async fn new(
        player_data: PathBuf,
        root: PathBuf,
        owned_root: Option<tempfile::TempDir>,
        probe_sandbox: bool,
    ) -> anyhow::Result<Self> {
        let games = Games::connect(&player_data).await?;
        let bus = Connection::session().await?;
        let exe = env::current_exe()?;
        let content_dir = root.join("content");
        let content = content_dir.join("game.gba");
        let track = content_dir.join(TRACK);
        if !content.exists() {
            fs::create_dir_all(track.parent().unwrap_or(&content_dir))?;
            fs::write(&track, b"probe track")?;
            fs::write(&content, b"probe content")?;
        }
        let game = GameId::of_file(&content)?;
        let (targets, render_nodes, planted) = if probe_sandbox {
            let (targets, planted) = sandbox_targets(&player_data)?;
            (targets, usable_render_nodes(), Some(planted))
        } else {
            (Vec::new(), Vec::new(), None)
        };
        Ok(Self {
            games,
            bus,
            exe,
            player_data,
            root,
            _owned_root: owned_root,
            content,
            game,
            profile: PROFILE.parse()?,
            targets,
            render_nodes,
            _planted: planted,
            save_dirs: HashMap::new(),
            launches: 0,
            passed: 0,
            failed: 0,
            blocked: 0,
        })
    }

    fn record(&mut self, name: &str, outcome: Outcome) {
        match outcome {
            Ok(()) => {
                self.passed += 1;
                println!("check={name} result=pass");
            }
            Err(detail) => {
                self.failed += 1;
                println!("check={name} result=fail detail={detail}");
            }
        }
    }

    fn block(&mut self, names: &[&str]) {
        for name in names {
            self.blocked += 1;
            println!("check={name} result=blocked");
        }
    }

    fn engine(&self, options: &[&str]) -> anyhow::Result<Engine> {
        let mut exec = vec![self.exe.display().to_string(), "engine".to_owned()];
        exec.extend(options.iter().map(|option| (*option).to_owned()));
        for target in &self.targets {
            let flag = match target {
                Target::Socket(_) => "--forbid-socket",
                Target::File(_) => "--forbid-file",
                Target::Write(_) => "--forbid-write",
            };
            exec.extend([flag.to_owned(), target.path().display().to_string()]);
        }
        for node in &self.render_nodes {
            exec.extend(["--render-node".to_owned(), node.display().to_string()]);
        }
        exec.extend(
            [
                "--cache-dir",
                &engines_cache_dir().join(ENGINE_ID).display().to_string(),
                "--achievements",
                "{achievements}",
                "--system",
                "{system}",
                "--save-dir",
                "{save_dir}",
                "{content}",
            ]
            .map(str::to_owned),
        );
        let manifest = format!("systems = [\"gba\"]\nexec = {exec:?}\n");
        Ok(Engine::parse(ENGINE_ID, &manifest)?)
    }

    async fn start(&mut self, options: &[&str]) -> anyhow::Result<Game> {
        self.start_unless(options, future::pending()).await
    }

    async fn start_unless(
        &mut self,
        options: &[&str],
        cancelled: impl Future<Output = ()>,
    ) -> anyhow::Result<Game> {
        let engine = self.engine(options)?;
        self.launches += 1;
        let save_dir = self
            .root
            .join(format!("save-{}-{}", process::id(), self.launches));
        fs::create_dir(&save_dir)?;
        let launch = Launch {
            engine: &engine,
            system: SystemId::Gba,
            game: self.game,
            profile: self.profile,
            content: &self.content,
            content_dir: self.content.parent(),
            installed: false,
            save_dir: &save_dir,
            picture: PictureSettings::default(),
            vibration: true,
            gpu: None,
            gpu_power: None,
            vulkan: None,
            program: &program_settings(),
            achievements: Some(ACHIEVEMENTS),
        };
        let game = self.games.start(launch, cancelled).await?;
        self.save_dirs.insert(game.unit().clone(), save_dir);
        Ok(game)
    }

    /// Stops every game unit a failed check left behind, so the next group starts clean.
    fn clean_up(&self) {
        for args in [
            &["stop", "hearth-game-*.service", "hearth-install-*.service"][..],
            &[
                "reset-failed",
                "hearth-game-*.service",
                "hearth-install-*.service",
            ],
        ] {
            let status = Command::new("systemctl").arg("--user").args(args).status();
            if !status.is_ok_and(|status| status.success()) {
                println!("cleanup systemctl {args:?} failed");
            }
        }
    }

    async fn control_group(&self, unit: &UnitName) -> Result<PathBuf, String> {
        let path = ManagerProxy::new(&self.bus)
            .await
            .map_err(fail)?
            .load_unit(unit.as_str())
            .await
            .map_err(fail)?;
        let service = ServiceProxy::builder(&self.bus)
            .path(path)
            .build()
            .await
            .map_err(fail)?;
        let cgroup = service.control_group().await.map_err(fail)?;
        Ok(PathBuf::from(format!("/sys/fs/cgroup{cgroup}")))
    }

    async fn frozen(&self, game: &Game) -> Result<bool, String> {
        let events =
            fs::read_to_string(self.control_group(game.unit()).await?.join("cgroup.events"))
                .map_err(fail)?;
        Ok(events.lines().any(|line| line == "frozen 1"))
    }

    async fn expect_state(&self, game: &Game, expected: GameState) -> Outcome {
        let state = game.state().await.map_err(fail)?;
        let frozen = self.frozen(game).await?;
        if state != expected {
            return Err(format!("state {state:?}, expected {expected:?}"));
        }
        if frozen != (expected == GameState::Frozen) {
            return Err(format!("cgroup frozen={frozen} in state {state:?}"));
        }
        Ok(())
    }

    fn no_unit_left(&self) -> Outcome {
        let output = Command::new("systemctl")
            .args([
                "--user",
                "list-units",
                "--all",
                "--plain",
                "--no-legend",
                "hearth-game-*.service",
                "hearth-install-*.service",
            ])
            .output()
            .map_err(fail)?;
        let listed = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        if listed.is_empty() {
            Ok(())
        } else {
            Err(format!("units left: {listed}"))
        }
    }

    /// Reads the probe's sandbox report into one check per line.
    fn sandbox_report(&mut self, game: &Game) {
        let report = self
            .save_dirs
            .get(game.unit())
            .map(|dir| fs::read_to_string(dir.join(REPORT)));
        let report = match report {
            Some(Ok(report)) => report,
            Some(Err(error)) => return self.record("sandbox-report", Err(fail(error))),
            None => return self.record("sandbox-report", Err("no save directory".to_owned())),
        };
        let mut expected: Vec<String> = self
            .targets
            .iter()
            .map(Target::check)
            .chain(
                self.render_nodes
                    .iter()
                    .map(|node| format!("reachable:{}", node.display())),
            )
            .chain(PROBE_CHECKS.iter().map(|&name| name.to_owned()))
            .collect();
        for line in report.lines() {
            let mut fields = line.splitn(3, ' ');
            let name = fields.next().unwrap_or_default();
            expected.retain(|expected| expected != name);
            let outcome = match (fields.next(), fields.next()) {
                (Some("pass"), _) => Ok(()),
                (_, detail) => Err(detail.unwrap_or("malformed report line").to_owned()),
            };
            self.record(&format!("sandbox:{name}"), outcome);
        }
        for missing in expected {
            self.record(
                &format!("sandbox:{missing}"),
                Err("not in the report".to_owned()),
            );
        }
    }

    async fn stop_normally(&self, game: &Game) -> Outcome {
        self.stop_with(game, Exit::Normal).await
    }

    async fn stop_with(&self, game: &Game, expected: Exit) -> Outcome {
        let exit = within(Duration::from_secs(7), game.stop()).await?;
        self.ended_with(exit.map_err(fail)?, expected)
    }

    /// Stops a game whose engine waits for the storage.
    async fn stop_saved(&self, game: &Game) -> Outcome {
        let exit = within(SAVE_LIMIT, game.stop()).await?;
        self.ended_with(exit.map_err(fail)?, Exit::Normal)
    }

    fn ended_with(&self, exit: Exit, expected: Exit) -> Outcome {
        match exit {
            exit if exit == expected => self.no_unit_left(),
            exit => Err(format!("exit {exit:?}, expected {expected:?}")),
        }
    }

    /// Pauses `game` and checks what the pause reports of its save.
    async fn pause_with(&self, game: &Game, expected: PausedSave) -> Outcome {
        match game.pause().await.map_err(fail)? {
            save if save == expected => Ok(()),
            save => Err(format!("pause reported {save:?}, expected {expected:?}")),
        }
    }

    async fn cooperative(&mut self) {
        let game = match self.start(&[]).await {
            Ok(game) => game,
            Err(error) => {
                self.record("start", Err(fail(error)));
                self.block(&[
                    "sandbox-report",
                    "busy",
                    "events",
                    "pause",
                    "resume",
                    "stop",
                ]);
                return self.clean_up();
            }
        };
        let started = self.expect_state(&game, GameState::Running).await;
        self.record("start", started);
        self.sandbox_report(&game);

        let busy = match self.start(&[]).await {
            Err(error) => match error.downcast_ref::<Error>() {
                Some(Error::Busy(unit)) if unit == game.unit() => Ok(()),
                _ => Err(fail(error)),
            },
            Ok(other) => Err(format!("a second game started: {}", other.unit())),
        };
        self.record("busy", busy);

        let mut events = match game.events().await {
            Ok(events) => Box::pin(events),
            Err(error) => {
                self.record("events", Err(fail(error)));
                self.block(&["pause", "resume"]);
                let stopped = self.stop_normally(&game).await;
                self.record("stop", stopped);
                return self.clean_up();
            }
        };
        let first = next_event(&mut events).await;
        self.record(
            "events",
            match first {
                Ok(GameEvent::State(GameState::Running)) => Ok(()),
                other => Err(format!("first event {other:?}")),
            },
        );

        let save_dir = self.save_dirs.get(game.unit()).cloned().unwrap_or_default();
        let paused = async {
            self.pause_with(&game, PausedSave::Written).await?;
            if !save_dir.join(PAUSE_RECEIVED).exists() {
                return Err("the engine never received Pause".to_owned());
            }
            self.expect_state(&game, GameState::Frozen).await?;
            // Pause announces the play time, then the unit freezes, in either order here.
            let mut play_time = false;
            let mut frozen = false;
            while !(play_time && frozen) {
                match next_event(&mut events).await? {
                    GameEvent::PlayTime(_) => play_time = true,
                    GameEvent::State(GameState::Frozen) => frozen = true,
                    GameEvent::Save(None) => {}
                    event => return Err(format!("unexpected event {event:?} after pause")),
                }
            }
            Ok(())
        }
        .await;
        self.record("pause", paused);

        let resumed = async {
            game.resume(None).await.map_err(fail)?;
            self.expect_state(&game, GameState::Running).await?;
            wait_event(&mut events, GameEvent::State(GameState::Running)).await
        }
        .await;
        self.record("resume", resumed);

        let stopped = async {
            self.stop_normally(&game).await?;
            wait_event(&mut events, GameEvent::Exited(Exit::Normal)).await?;
            no_file_left(game.unit().as_str())
        }
        .await;
        self.record("stop", stopped);
        self.record("cache-on-host", self.cache_file_on_host());
        self.clean_up();
    }

    /// Checks that the file the probe wrote in `$CACHE_DIRECTORY` is in the engine's cache
    /// directory of the host, which `CacheDirectory=` makes and the unit binds, and removes it.
    fn cache_file_on_host(&self) -> Outcome {
        let file = engines_cache_dir().join(ENGINE_ID).join(CACHE_FILE);
        if !file.is_file() {
            return Err(format!("{} is absent", file.display()));
        }
        fs::remove_file(&file).map_err(fail)
    }

    /// A paused game takes the settings, and stays frozen; one that is owed settings takes
    /// them as it resumes.
    async fn configured(&mut self) {
        let configured = async {
            let game = self.start(&[]).await.map_err(fail)?;
            let save_dir = self.save_dirs.get(game.unit()).cloned().unwrap_or_default();
            self.pause_with(&game, PausedSave::Written).await?;
            let picture = PictureSettings {
                picture: Picture::Soft,
                surround: Surround::Blurred,
                fill_screen: true,
            };
            let settings = GameSettings {
                picture,
                vibration: true,
                console_busy: true,
            };
            if !game.configure(settings).await.map_err(fail)? {
                return Err("the engine did not take the settings".to_owned());
            }
            let expect_received = |expected: &str| {
                let received =
                    fs::read_to_string(save_dir.join(SETTINGS_RECEIVED)).map_err(fail)?;
                if received != expected {
                    return Err(format!("the engine received `{received}`"));
                }
                Ok(())
            };
            expect_received("soft blurred true true true")?;
            self.expect_state(&game, GameState::Frozen).await?;
            let owed = GameSettings {
                vibration: false,
                ..settings
            };
            if !game.resume(Some(owed)).await.map_err(fail)? {
                return Err("the engine did not take the settings it was owed".to_owned());
            }
            expect_received("soft blurred true false true")?;
            self.expect_state(&game, GameState::Running).await?;
            self.stop_normally(&game).await
        }
        .await;
        self.record("configure", configured);
        self.clean_up();
    }

    /// A paused game takes another disc, tells so, and stays frozen.
    async fn disc_changed(&mut self) {
        let changed = async {
            let game = self.start(&[]).await.map_err(fail)?;
            self.pause_with(&game, PausedSave::Written).await?;
            let mut drive = pin!(game.disc_drive().await);
            if !game.change_disc(2).await.map_err(fail)? {
                return Err("the engine did not take the disc".to_owned());
            }
            let expected = DiscDrive {
                discs: 2,
                disc: 2,
                failed: false,
            };
            let told = async {
                while let Some(state) = drive.next().await {
                    if state.map_err(fail)? == expected {
                        return Ok(());
                    }
                }
                Err("the engine closed the connection".to_owned())
            };
            within(Duration::from_secs(5), told).await??;
            self.expect_state(&game, GameState::Frozen).await?;
            self.stop_normally(&game).await
        }
        .await;
        self.record("change-disc", changed);
        self.clean_up();
    }

    /// What the engine says of the achievements comes through, also from a paused game.
    async fn achievements(&mut self) {
        let told = async {
            let game = self.start(&[]).await.map_err(fail)?;
            self.pause_with(&game, PausedSave::Written).await?;
            let mut unlocked = pin!(game.unlocked().await);
            let mut progress = pin!(game.progress().await);
            let (id, at) = UNLOCKED;
            until(&mut unlocked, &[Unlocked { id, at }]).await?;
            let (id, value, target) = PROGRESS;
            let expected = AchievementProgress { id, value, target };
            until(&mut progress, &[expected]).await?;
            self.stop_normally(&game).await
        }
        .await;
        self.record("achievements", told);
        self.clean_up();
    }

    async fn uncooperative(&mut self) {
        let game = match self.start(&["--ignore-pause"]).await {
            Ok(game) => game,
            Err(error) => {
                self.record("pause-forced", Err(fail(error)));
                self.block(&["configure-unanswered", "stop-frozen"]);
                return self.clean_up();
            }
        };
        let forced = async {
            let begun = Instant::now();
            self.pause_with(&game, PausedSave::Unanswered).await?;
            let elapsed = begun.elapsed();
            if !(Duration::from_secs(2)..Duration::from_secs(4)).contains(&elapsed) {
                return Err(format!("frozen after {elapsed:?}"));
            }
            self.expect_state(&game, GameState::Frozen).await
        }
        .await;
        self.record("pause-forced", forced);
        // Its `Pause`, never answered, holds up the writes, as that of an engine busy with a
        // slow save does.
        let refused = async {
            let settings = GameSettings {
                picture: PictureSettings::default(),
                vibration: true,
                console_busy: false,
            };
            if game.configure(settings).await.map_err(fail)? {
                return Err("an engine that does not answer took the settings".to_owned());
            }
            self.expect_state(&game, GameState::Frozen).await
        }
        .await;
        self.record("configure-unanswered", refused);
        let stopped = self.stop_normally(&game).await;
        self.record("stop-frozen", stopped);
        self.clean_up();
    }

    async fn stubborn(&mut self) {
        let stopped = async {
            let game = self.start(&["--stubborn"]).await.map_err(fail)?;
            let cgroup = self.control_group(game.unit()).await?;
            let begun = Instant::now();
            let exit = within(Duration::from_secs(10), game.stop())
                .await?
                .map_err(fail)?;
            let elapsed = begun.elapsed();
            if exit != Exit::Crashed(Termination::Signal(9)) {
                return Err(format!("exit {exit:?}"));
            }
            if !(Duration::from_secs(5)..Duration::from_secs(8)).contains(&elapsed) {
                return Err(format!("stopped after {elapsed:?}"));
            }
            // The cgroup goes away only once every process in it has exited.
            if cgroup.exists() {
                return Err(format!("{} still exists", cgroup.display()));
            }
            self.no_unit_left()
        }
        .await;
        self.record("stop-guaranteed", stopped);
        self.clean_up();
    }

    /// The engine asks for more than the 5 s of the unit to write the save, whether the shell
    /// stops the game or the game ends by itself.
    async fn slow_save(&mut self) {
        let options = ["--save-delay-ms", "6000"];
        let stopped = async {
            let game = self.start(&options).await.map_err(fail)?;
            let begun = Instant::now();
            self.stop_saved(&game).await?;
            took_the_time(begun.elapsed())
        }
        .await;
        self.record("stop-slow-save", stopped);
        self.clean_up();

        let ended = async {
            let game = self.start(&options).await.map_err(fail)?;
            let begun = Instant::now();
            // The engine ends without systemd having stopped the unit.
            let unit = game.unit().to_string();
            systemctl(&["kill", "--kill-whom=main", "--signal=SIGTERM", &unit])?;
            within(Duration::from_secs(3), game.ending())
                .await?
                .map_err(fail)?;
            match game.pause().await {
                Err(Error::Ending) => {}
                result => return Err(format!("a pause gave {result:?}")),
            }
            let exit = within(SAVE_LIMIT, game.ended()).await?.map_err(fail)?;
            self.ended_with(exit, Exit::Normal)?;
            took_the_time(begun.elapsed())
        }
        .await;
        self.record("end-slow-save", ended);
        self.clean_up();
    }

    /// A kill ends a game without thawing it first.
    async fn killed(&mut self) {
        let outcome = async {
            let game = self.start(&[]).await.map_err(fail)?;
            self.pause_with(&game, PausedSave::Written).await?;
            game.kill().await.map_err(fail)?;
            match within(Duration::from_secs(3), game.ended())
                .await?
                .map_err(fail)?
            {
                Exit::Crashed(Termination::Signal(9)) => self.no_unit_left(),
                exit => Err(format!("exit {exit:?}")),
            }
        }
        .await;
        self.record("kill-frozen", outcome);
        self.clean_up();
    }

    /// systemd ends an engine that asked to be watched and gives no sign of life, but not
    /// while the game is paused, and only after the whole time once it is resumed.
    async fn watched(&mut self) {
        let outcome = async {
            let game = self.start(&["--watchdog-ms", "3000"]).await.map_err(fail)?;
            // Half of the time passes before the pause, and does not count after it.
            async_io::Timer::after(Duration::from_millis(1500)).await;
            self.pause_with(&game, PausedSave::Written).await?;
            async_io::Timer::after(Duration::from_secs(5)).await;
            self.expect_state(&game, GameState::Frozen).await?;
            let resumed = Instant::now();
            game.resume(None).await.map_err(fail)?;
            self.expect_state(&game, GameState::Running).await?;
            let exit = within(Duration::from_secs(6), game.ended())
                .await?
                .map_err(fail)?;
            let lived = resumed.elapsed();
            match exit {
                Exit::Crashed(Termination::Signal(9)) if lived > Duration::from_secs(2) => {
                    self.no_unit_left()
                }
                exit => Err(format!("exit {exit:?} after {lived:?}")),
            }
        }
        .await;
        self.record("watchdog", outcome);
        self.clean_up();
    }

    async fn abandoned_start(&mut self) {
        let outcome = async {
            let start = self.start(&["--ready-delay-ms", "3000"]);
            if within(Duration::from_secs(1), start).await.is_ok() {
                return Err("the start finished before it was abandoned".to_owned());
            }
            // The unit is stopped in the background; give it the stop timeout and more.
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                match self.no_unit_left() {
                    Ok(()) => return Ok(()),
                    Err(detail) if Instant::now() > deadline => return Err(detail),
                    Err(_) => async_io::Timer::after(Duration::from_millis(200)).await,
                };
            }
        }
        .await;
        self.record("start-abandoned", outcome);
        self.clean_up();
    }

    /// A cancelled start has stopped its unit once it returns: the next one follows at once.
    async fn cancelled_start(&mut self) {
        let outcome = async {
            let cancelled = async {
                async_io::Timer::after(Duration::from_secs(1)).await;
            };
            let options = ["--ready-delay-ms", "3000"];
            match self.start_unless(&options, cancelled).await {
                Ok(_) => return Err("the start finished before it was cancelled".to_owned()),
                Err(error) => match error.downcast_ref() {
                    Some(Error::Cancelled) => {}
                    _ => return Err(fail(error)),
                },
            }
            self.no_unit_left()?;
            let game = self.start(&[]).await.map_err(fail)?;
            self.stop_normally(&game).await
        }
        .await;
        self.record("start-cancelled", outcome);
        self.clean_up();
    }

    async fn failed_save(&mut self) {
        let outcome = async {
            let game = self
                .start(&["--save-error", "no-space"])
                .await
                .map_err(fail)?;
            let mut events = Box::pin(game.events().await.map_err(fail)?);
            wait_event(&mut events, GameEvent::State(GameState::Running)).await?;
            wait_save(&mut events, None).await?;
            // The probe announces the failure just before it answers Pause.
            let unwritten = PausedSave::Unwritten(SaveError::NoSpace);
            self.pause_with(&game, unwritten).await?;
            wait_save(&mut events, Some(SaveError::NoSpace)).await?;
            self.pause_with(&game, PausedSave::AlreadyPaused).await?;
            self.expect_state(&game, GameState::Frozen).await?;
            // The probe's saves succeed again once resumed, and the next pause writes one.
            game.resume(None).await.map_err(fail)?;
            self.pause_with(&game, PausedSave::Written).await?;
            wait_save(&mut events, None).await?;
            self.expect_state(&game, GameState::Frozen).await?;
            self.stop_normally(&game).await
        }
        .await;
        self.record("pause-save-failed", outcome);
        self.clean_up();
    }

    async fn failed_start(&mut self) {
        let outcome = match self.start(&["--exit", "2"]).await {
            Err(error) => match error.downcast_ref::<Error>() {
                Some(Error::StartFailed(Exit::ContentUnreadable)) => self.no_unit_left(),
                _ => Err(fail(error)),
            },
            Ok(game) => Err(format!("{} started", game.unit())),
        };
        self.record("start-failed", outcome);
        self.clean_up();
    }

    /// Starts a game from a process that then exits like a crashed shell; returns its unit.
    fn start_elsewhere(&self, options: &[&str]) -> Result<String, String> {
        let output = Command::new(&self.exe)
            .arg("start-and-leave")
            .arg(&self.player_data)
            .arg(&self.root)
            .args(options)
            .stderr(Stdio::inherit())
            .output()
            .map_err(fail)?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        match stdout.lines().last() {
            Some(unit) if output.status.success() => Ok(unit.to_owned()),
            _ => Err(format!("start-and-leave failed: {}", stdout.trim())),
        }
    }

    /// Recovers `unit`, the only game unit, and checks it is running, or paused with
    /// `paused` reported of its save.
    async fn recover_single(&self, unit: &str, paused: Option<PausedSave>) -> Result<Game, String> {
        let recovered = self.games.recover().await.map_err(fail)?;
        let (game, save) = match recovered.as_slice() {
            [Recovered::Running(game)] => (game, None),
            [Recovered::Paused(game, save)] => (game, Some(*save)),
            other => return Err(format!("recovered {other:?}")),
        };
        if game.unit().as_str() != unit
            || game.id() != self.game
            || game.profile() != self.profile
            || save != paused
        {
            return Err(format!("recovered {recovered:?}"));
        }
        Ok(game.clone())
    }

    async fn recovery(&mut self) {
        let running = async {
            let unit = self.start_elsewhere(&[])?;
            let game = self.recover_single(&unit, None).await?;
            self.expect_state(&game, GameState::Running).await?;
            self.stop_normally(&game).await?;
            no_file_left(&unit)
        }
        .await;
        self.record("recover-running", running);
        self.clean_up();

        let frozen = async {
            let unit = self.start_elsewhere(&[])?;
            systemctl(&["freeze", &unit])?;
            let recover = self.recover_single(&unit, Some(PausedSave::Written));
            let game = within(Duration::from_secs(5), recover).await??;
            self.expect_state(&game, GameState::Frozen).await?;
            self.stop_normally(&game).await
        }
        .await;
        self.record("recover-frozen", frozen);
        self.clean_up();

        let paused = async {
            let unit = self.start_elsewhere(&[])?;
            // As a shell that ended between `Pause` and the freeze leaves it.
            pause_engine(&unit).await?;
            let recover = self.recover_single(&unit, Some(PausedSave::Written));
            let game = within(Duration::from_secs(5), recover).await??;
            self.expect_state(&game, GameState::Frozen).await?;
            self.stop_normally(&game).await
        }
        .await;
        self.record("recover-paused", paused);
        self.clean_up();

        let save_failed = async {
            let unit = self.start_elsewhere(&["--save-error", "no-space"])?;
            systemctl(&["freeze", &unit])?;
            let unwritten = PausedSave::Unwritten(SaveError::NoSpace);
            let recover = self.recover_single(&unit, Some(unwritten));
            let game = within(Duration::from_secs(5), recover).await??;
            self.expect_state(&game, GameState::Frozen).await?;
            self.stop_with(&game, Exit::SaveFailed).await
        }
        .await;
        self.record("recover-frozen-save-failed", save_failed);
        self.clean_up();

        let exited = async {
            let unit = self.start_elsewhere(&[])?;
            systemctl(&["kill", "--kill-whom=main", "--signal=SIGUSR1", &unit])?;
            self.wait_failed(&unit).await?;
            match self.games.recover().await.map_err(fail)?.as_slice() {
                [
                    Recovered::Exited {
                        game,
                        profile,
                        engine,
                        exit: Exit::DisplayLost,
                    },
                ] if *game == self.game && *profile == self.profile && engine == ENGINE_ID => {
                    self.no_unit_left()?;
                    no_file_left(&unit)
                }
                other => Err(format!("recovered {other:?}")),
            }
        }
        .await;
        self.record("recover-exited", exited);
        self.clean_up();
    }

    async fn wait_failed(&self, unit: &str) -> Outcome {
        let path = ManagerProxy::new(&self.bus)
            .await
            .map_err(fail)?
            .load_unit(unit)
            .await
            .map_err(fail)?;
        let proxy = UnitProxy::builder(&self.bus)
            .path(path)
            .build()
            .await
            .map_err(fail)?;
        let mut states = proxy.receive_active_state_changed().await;
        within(Duration::from_secs(5), async {
            while let Some(state) = states.next().await {
                if state.get().await.map_err(fail)? == "failed" {
                    return Ok(());
                }
            }
            Err("state stream ended".to_owned())
        })
        .await?
    }
}

/// Fails when a file that the shell kept for `unit` is still there.
fn no_file_left(unit: &str) -> Outcome {
    let dir =
        PathBuf::from(env::var_os("XDG_RUNTIME_DIR").unwrap_or_default()).join("hearth-games");
    for kind in ["wayland", "achievements"] {
        let file = dir.join(format!("{unit}.{kind}"));
        if file.exists() {
            return Err(format!("{} left behind", file.display()));
        }
    }
    Ok(())
}

/// Waits until `lists` gives `expected`.
async fn until<T: PartialEq>(
    lists: &mut (impl Stream<Item = zbus::Result<Vec<T>>> + Unpin),
    expected: &[T],
) -> Outcome {
    within(Duration::from_secs(3), async {
        while let Some(list) = lists.next().await {
            if list.map_err(fail)? == expected {
                return Ok(());
            }
        }
        Err("the engine closed the connection".to_owned())
    })
    .await?
}

fn reroot(root: &Path, path: &Path) -> PathBuf {
    root.join(path.strip_prefix("/").unwrap_or(path))
}

/// Fails when the engine did not take the time it was told to write its save.
fn took_the_time(elapsed: Duration) -> Outcome {
    if elapsed < Duration::from_secs(6) {
        return Err(format!("ended after {elapsed:?}"));
    }
    Ok(())
}

fn systemctl(args: &[&str]) -> Outcome {
    let status = Command::new("systemctl")
        .arg("--user")
        .args(args)
        .status()
        .map_err(fail)?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("systemctl {args:?}: {status}"))
    }
}

async fn next_event(
    events: &mut (impl Stream<Item = hearth_games::Result<GameEvent>> + Unpin),
) -> Result<GameEvent, String> {
    match within(Duration::from_secs(3), events.next()).await? {
        Some(event) => event.map_err(fail),
        None => Err("the event stream ended".to_owned()),
    }
}

/// Skips events until `expected`; play time updates, and the initial report of a sound
/// save, may come first.
async fn wait_event(
    events: &mut (impl Stream<Item = hearth_games::Result<GameEvent>> + Unpin),
    expected: GameEvent,
) -> Outcome {
    loop {
        match next_event(events).await? {
            event if event == expected => return Ok(()),
            GameEvent::PlayTime(_) | GameEvent::Save(None) => {}
            event => return Err(format!("event {event:?} while waiting for {expected:?}")),
        }
    }
}

async fn within<T>(limit: Duration, work: impl Future<Output = T>) -> Result<T, String> {
    match future::select(pin!(work), async_io::Timer::after(limit)).await {
        Either::Left((value, _)) => Ok(value),
        Either::Right(_) => Err(format!("timed out after {limit:?}")),
    }
}

/// Skips events until the save error is announced as `expected`.
async fn wait_save(
    events: &mut (impl Stream<Item = hearth_games::Result<GameEvent>> + Unpin),
    expected: Option<SaveError>,
) -> Outcome {
    loop {
        match next_event(events).await? {
            GameEvent::Save(error) if error == expected => return Ok(()),
            GameEvent::Exited(exit) => return Err(format!("exited {exit:?}")),
            _ => {}
        }
    }
}

/// Calls `Pause` on the engine of `unit` over its control socket, without freezing it.
async fn pause_engine(unit: &str) -> Outcome {
    let socket = PathBuf::from(env::var_os("XDG_RUNTIME_DIR").unwrap_or_default())
        .join(unit)
        .join("game.sock");
    let stream = UnixStream::connect(&socket).map_err(fail)?;
    let connection = zbus::connection::Builder::unix_stream(stream)
        .p2p()
        .build()
        .await
        .map_err(fail)?;
    Game1Proxy::new(&connection)
        .await
        .map_err(fail)?
        .pause()
        .await
        .map_err(fail)
}
