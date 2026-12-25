//! Starting, pausing, stopping and recovering game units.

use std::collections::HashSet;
use std::env;
use std::fs;
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_lock::OnceCell;
use futures_util::future::{self, Either};
use futures_util::stream::{self, BoxStream, SelectAll};
use futures_util::{FutureExt, Stream, StreamExt};
use zbus::proxy::CacheProperties;
use zbus::{Connection, OwnedObjectPath, Variant};

use crate::control::{AchievementProgress, DiscDrive, Game1Proxy, SaveError, Speed, Unlocked};
use crate::manifest::Placeholders;
use crate::security_context::{SecurityContext, SecurityContextError};
use crate::systemd::{ManagerProxy, ServiceProxy, UnitProxy};
use crate::unit::{
    ACHIEVEMENTS, ENV_ENGINE, ENV_GAME, ENV_PROFILE, INSTALLATION_PATTERN, PATTERN, RuntimePaths,
    UnitName, UnitPlan, is_apart,
};
use crate::unit_file::UnitFile;
use crate::{Engine, Exit, GameId, PictureSettings, ProfileId, ProgramSettings, SystemId};

/// Time a cooperative engine has to answer the shell.
const COOPERATION_BUDGET: Duration = Duration::from_secs(2);

/// `SIGKILL`, as `KillUnit` takes it.
const KILL_SIGNAL: i32 = 9;

/// D-Bus error systemd returns for a unit that is not loaded.
const NO_SUCH_UNIT: &str = "org.freedesktop.systemd1.NoSuchUnit";

/// D-Bus error systemd returns to `Unref` from a client that holds no reference.
const NOT_REFERENCED: &str = "org.freedesktop.systemd1.NotReferenced";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("XDG_RUNTIME_DIR is not set to an absolute UTF-8 path")]
    NoRuntimeDir,
    #[error(
        "neither XDG_CACHE_HOME nor HOME is set to an absolute UTF-8 path, so there is no cache root"
    )]
    NoCacheRoot,
    #[error(
        "the cache root {0} is not a normalized absolute UTF-8 path apart from the runtime directory, /run, /dev, /proc and /sys"
    )]
    InvalidCacheRoot(PathBuf),
    #[error("D-Bus: {0}")]
    Bus(#[from] zbus::Error),
    #[error("the service manager closed the connection")]
    ManagerGone,
    #[error("game unit {0} is still loaded")]
    Busy(UnitName),
    #[error("engine {engine} does not run system {system}")]
    UnsupportedSystem { engine: String, system: SystemId },
    #[error("{0} is not an absolute UTF-8 path")]
    InvalidPath(PathBuf),
    #[error(transparent)]
    SecurityContext(#[from] SecurityContextError),
    #[error("I/O: {0}")]
    Io(#[from] io::Error),
    #[error("cancelled")]
    Cancelled,
    #[error("engine {0} installs no games")]
    InstallsNothing(String),
    #[error("the installer failed, or asked for something")]
    InstallerRefused,
    #[error("the installation failed: {0:?}")]
    InstallationFailed(Exit),
    #[error("the game ended before it was ready: {0:?}")]
    StartFailed(Exit),
    /// Its engine may still write the save.
    #[error("the game is ending")]
    Ending,
    #[error("the game ended: {0:?}")]
    Ended(Exit),
    #[error("game unit {0} lacks {ENV_GAME}, {ENV_PROFILE} or {ENV_ENGINE}")]
    ForeignUnit(UnitName),
    #[error("the engine of {0} did not accept a control connection within {COOPERATION_BUDGET:?}")]
    ControlTimeout(UnitName),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// What to start.
#[derive(Clone, Copy, Debug)]
pub struct Launch<'a> {
    pub engine: &'a Engine,
    pub system: SystemId,
    pub game: GameId,
    /// The profile that plays, which the unit belongs to.
    pub profile: ProfileId,
    /// Absolute path of the content file.
    pub content: &'a Path,
    /// Absolute directory of the files of a game of several, `content` among them. The game
    /// sees all of it, and nothing of the console beside `content` when there is none.
    pub content_dir: Option<&'a Path>,
    /// Whether an installer wrote that directory.
    pub installed: bool,
    /// Absolute directory for the profile's saves of the game, which must exist.
    pub save_dir: &'a Path,
    /// The shell's picture settings, which the engine starts with.
    pub picture: PictureSettings,
    /// Whether the game may make controllers vibrate.
    pub vibration: bool,
    /// The raw power of the GPU in billions of operations a second, if known.
    pub gpu_power: Option<u32>,
    /// What the GPU and its driver call themselves, if it is known.
    pub gpu: Option<&'a str>,
    /// Whether a driver offers Vulkan 1.1, if it is known.
    pub vulkan: Option<bool>,
    /// What a native program can be told besides.
    pub program: &'a ProgramSettings,
    /// The file of the achievements to watch (`protocols/achievements.md`), if there are any.
    /// An engine that watches none does without.
    pub achievements: Option<&'a str>,
}

/// A game unit found by [`Games::recover`].
#[derive(Debug)]
pub enum Recovered {
    /// The game runs.
    Running(Game),
    /// The game was paused: frozen, or paused by its engine in a unit left thawed. It has
    /// been paused again, and frozen.
    Paused(Game, PausedSave),
    /// The unit ended while no shell watched it.
    Exited {
        game: GameId,
        profile: ProfileId,
        engine: String,
        exit: Exit,
    },
}

/// The user's service manager, through which games start. Clones share one connection;
/// `start` and `recover` run one at a time.
#[derive(Clone, Debug)]
pub struct Games(Arc<Shared>);

#[derive(Debug)]
struct Shared {
    manager: ManagerProxy<'static>,
    paths: RuntimePaths,
    exclusive: async_lock::Mutex<()>,
}

impl Games {
    /// Connects to the user's service manager on the session bus. `player_data` is the
    /// directory of the player's data (`/var/lib/hearth` on the console): every game unit sees
    /// it empty but for its own content and save directory, bound back in. It must be a
    /// normalized absolute UTF-8 path other than `/`, apart from the runtime directory,
    /// `/run`, `/dev`, `/proc` and `/sys`; otherwise [`Error::InvalidPath`]. The cache root
    /// (`$XDG_CACHE_HOME`, else `$HOME/.cache`) must be apart in the same way, otherwise
    /// [`Error::InvalidCacheRoot`], and [`Error::NoCacheRoot`] if it cannot be resolved. The
    /// shell resolves it from its own `XDG_CACHE_HOME` and `HOME`, which are the user
    /// manager's because the shell runs under it; where they differ, the manager creates
    /// `CacheDirectory=` elsewhere than the unit binds, and a game unit fails to start.
    pub async fn connect(player_data: &Path) -> Result<Self> {
        let runtime_dir = env::var_os("XDG_RUNTIME_DIR")
            .and_then(|dir| dir.into_string().ok())
            .filter(|dir| Path::new(dir).is_absolute())
            .ok_or(Error::NoRuntimeDir)?;
        let runtime_dir = runtime_dir.trim_end_matches('/').to_owned();
        let cache_root = cache_root().ok_or(Error::NoCacheRoot)?;
        if !is_apart(&cache_root, &runtime_dir) {
            return Err(Error::InvalidCacheRoot(cache_root.into()));
        }
        let player_data = absolute_utf8(player_data)?.trim_end_matches('/').to_owned();
        if !is_apart(&player_data, &runtime_dir) {
            return Err(Error::InvalidPath(player_data.into()));
        }
        let bus = Connection::session().await?;
        let manager = ManagerProxy::new(&bus).await?;
        manager.subscribe().await?;
        Ok(Self(Arc::new(Shared {
            manager,
            paths: RuntimePaths::new(runtime_dir, cache_root, player_data),
            exclusive: async_lock::Mutex::new(()),
        })))
    }

    /// Starts a game. Returns once the engine is ready and its control socket connected.
    /// Refused while another game unit is loaded. A unit whose start fails is stopped
    /// before this returns, and so is one whose start is `cancelled` before it is ready,
    /// which fails with [`Error::Cancelled`]; if the future is dropped, the unit is stopped in the
    /// background, and `start` answers `Busy` until it has ended.
    pub async fn start(
        &self,
        launch: Launch<'_>,
        cancelled: impl Future<Output = ()>,
    ) -> Result<Game> {
        let Launch {
            engine,
            system,
            game,
            profile,
            content,
            content_dir,
            installed,
            save_dir,
            picture,
            vibration,
            gpu,
            gpu_power,
            vulkan,
            program,
            achievements,
        } = launch;
        if !engine.systems().contains(&system) {
            return Err(Error::UnsupportedSystem {
                engine: engine.id().to_owned(),
                system,
            });
        }
        let files = content_dir.unwrap_or(content);
        if !content.starts_with(files) {
            return Err(Error::InvalidPath(content.to_owned()));
        }
        let files = absolute_utf8(files)?;
        let content = absolute_utf8(content)?;
        let save_dir = absolute_utf8(save_dir)?;

        let _exclusive = self.0.exclusive.lock().await;
        if let Some((loaded, _)) = self.loaded_units().await?.into_iter().next() {
            return Err(Error::Busy(loaded));
        }

        let unit = UnitName::generate();
        let paths = &self.0.paths;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(paths.wayland_dir())?;
        let security_context = {
            let socket = paths.wayland_socket(&unit);
            let app_id = engine.id().to_owned();
            let instance_id = unit.as_str().to_owned();
            blocking::unblock(move || {
                SecurityContext::create(Path::new(&socket), &app_id, &instance_id)
            })
            .await?
        };
        let achievements_file = paths.achievements_file(&unit);
        let achievements = achievements
            .filter(|_| engine.watches_achievements())
            .and_then(|text| {
                UnitFile::write(achievements_file.clone().into(), text)
                    .inspect_err(|error| {
                        tracing::error!(%unit, "the game starts without achievements: {error}");
                    })
                    .ok()
            });
        let watched = achievements.is_some();
        let files_of_unit = UnitFiles {
            _security_context: security_context,
            _achievements: achievements,
        };
        let properties = UnitPlan {
            unit: &unit,
            system,
            program: engine.program(),
            command: engine.command(&Placeholders {
                system,
                content,
                files,
                installed,
                save_dir,
                picture,
                vibration,
                gpu,
                gpu_power,
                vulkan,
                program,
                achievements: watched.then_some(ACHIEVEMENTS),
            }),
            game,
            profile,
            engine: engine.id(),
            files,
            save_dir,
            achievements: watched.then_some(achievements_file.as_str()),
            paths,
        }
        .properties();

        let mut abandoned = AbandonedUnit::new(self, &unit);
        let start = async {
            let handle = self
                .start_unit(&unit, &properties, Some(files_of_unit))
                .await?;
            match handle.settle().await? {
                Settled::Active => {
                    let identity = Identity {
                        game,
                        profile,
                        engine: engine.id().to_owned(),
                    };
                    Game::attach(handle, identity, paths).await
                }
                Settled::Exited(exit) => Err(Error::StartFailed(exit)),
            }
        };
        let started = match future::select(pin!(start), pin!(cancelled)).await {
            Either::Left((started, _)) => started,
            Either::Right(_) => Err(Error::Cancelled),
        };
        match &started {
            Ok(_) => tracing::info!(%unit, %game, %profile, engine = engine.id(), "game started"),
            Err(Error::StartFailed(_)) => {}
            Err(Error::Cancelled) => {
                tracing::info!(%unit, "game start cancelled, stopping its unit");
                self.end_unit(&unit).await;
            }
            Err(error) => {
                tracing::error!(%unit, "game start failed, stopping its unit: {error}");
                self.end_unit(&unit).await;
            }
        }
        abandoned.unit = None;
        started
    }

    /// Starts `unit` and waits until its start job is done, whether or not it succeeded.
    pub(crate) async fn start_unit(
        &self,
        unit: &UnitName,
        properties: &[(&str, Variant<'_>)],
        files: Option<UnitFiles>,
    ) -> Result<UnitHandle> {
        let manager = &self.0.manager;
        let mut jobs = manager.receive_job_removed().await?;
        let job = manager
            .start_transient_unit(unit.as_str(), "fail", properties, &[])
            .await?;
        loop {
            let signal = jobs.next().await.ok_or(Error::ManagerGone)?;
            if signal.args()?.job == job {
                break;
            }
        }
        let path = manager.load_unit(unit.as_str()).await?;
        UnitHandle::open(manager, unit.clone(), path, files).await
    }

    /// Gives the units started from now on the locale `locale`: the service manager read the
    /// one of the system when it started.
    pub async fn set_locale(&self, locale: &str) -> Result<()> {
        let assignment = format!("LANG={locale}");
        self.0.manager.set_environment(&[&assignment]).await?;
        Ok(())
    }

    /// Finds the game units left by a previous shell, then ends the installations it left, so
    /// that they write no more. Units that are starting or stopping are waited for; ended
    /// units are read, then released. A frozen game is thawed for as long as it takes to
    /// connect to it and ask it to pause, then frozen again. A running game whose engine
    /// reports itself paused, or does not answer, is paused again and frozen. Each step has
    /// the 2 s cooperation budget, so one unit can take about 6 s, or as long as its engine
    /// takes to write its save if it is stopping. A unit that cannot be recovered is stopped.
    pub async fn recover(&self) -> Result<Vec<Recovered>> {
        let _exclusive = self.0.exclusive.lock().await;
        let recovered = self.recover_games().await;
        if let Err(error) = self.end_installations().await {
            tracing::error!("cannot end the installations of a previous shell: {error}");
        }
        recovered
    }

    async fn recover_games(&self) -> Result<Vec<Recovered>> {
        let paths = &self.0.paths;
        let mut recovered = Vec::new();
        let mut live = HashSet::new();
        for (unit, path) in self.loaded_units().await? {
            live.insert(unit.clone());
            match self.recover_one(unit.clone(), path).await {
                Ok(Some(game)) => recovered.push(game),
                Ok(None) => {}
                Err(error) => {
                    tracing::error!(%unit, "cannot recover a game unit, stopping it: {error}");
                    if let Err(error) = self.stop_and_release(&unit).await {
                        tracing::error!(%unit, "cannot stop the unit: {error}");
                    }
                }
            }
        }
        if let Err(error) = remove_stale_files(Path::new(&paths.wayland_dir()), &live) {
            tracing::warn!("cannot remove the files of ended games: {error}");
        }
        Ok(recovered)
    }

    async fn end_installations(&self) -> Result<()> {
        let units = self.units(INSTALLATION_PATTERN).await?;
        for (name, _) in units {
            let Some(unit) = UnitName::parse_installation(&name) else {
                continue;
            };
            tracing::info!(%unit, "ending the installation of a previous shell");
            self.end_unit(&unit).await;
        }
        Ok(())
    }

    /// Recovers one listed unit; `None` if it was collected after it was listed.
    async fn recover_one(
        &self,
        unit: UnitName,
        path: OwnedObjectPath,
    ) -> Result<Option<Recovered>> {
        let manager = &self.0.manager;
        let paths = &self.0.paths;
        let files = UnitFiles::adopt(paths, &unit);
        let handle = UnitHandle::open(manager, unit, path, Some(files)).await?;
        handle.unit.add_ref().await?;
        if handle.unit.load_state().await? == "not-found" {
            handle.release().await?;
            return Ok(None);
        }
        let identity = handle.identity().await?;
        Ok(Some(match handle.settle().await? {
            Settled::Exited(exit) => identity.exited(exit),
            Settled::Active => {
                // A frozen engine cannot accept the control connection.
                let frozen = handle.frozen().await?;
                if frozen {
                    manager.thaw_unit(handle.name.as_str()).await?;
                }
                let game = Game::attach(handle, identity, paths).await?;
                // A shell that ended between `Pause` and the freeze left the engine paused
                // in a thawed unit: that game is paused too, as is one whose engine does
                // not say, which `pause` then freezes whatever the engine does.
                let paused = frozen || game.engine_paused().await != Some(false);
                if !paused {
                    return Ok(Some(Recovered::Running(game)));
                }
                match game.pause().await {
                    Ok(save) => Recovered::Paused(game, save),
                    Err(Error::Ended(exit)) => game.0.identity.clone().exited(exit),
                    Err(error) => return Err(error),
                }
            }
        }))
    }

    /// Game units that are not inactive, with their object paths.
    async fn loaded_units(&self) -> Result<Vec<(UnitName, OwnedObjectPath)>> {
        Ok(self
            .units(PATTERN)
            .await?
            .into_iter()
            .filter_map(|(name, path)| Some((UnitName::parse(&name)?, path)))
            .collect())
    }

    /// The names and object paths of the units of `pattern` that are not inactive.
    async fn units(&self, pattern: &str) -> Result<Vec<(String, OwnedObjectPath)>> {
        Ok(self
            .0
            .manager
            .list_units_by_patterns(&[], &[pattern])
            .await?
            .into_iter()
            .filter(|unit| unit.3 != "inactive")
            .map(|unit| (unit.0, unit.6))
            .collect())
    }

    pub(crate) fn paths(&self) -> &RuntimePaths {
        &self.0.paths
    }

    /// Stops a unit that is of no use, or has it killed if it cannot be.
    pub(crate) async fn end_unit(&self, unit: &UnitName) {
        let Err(error) = self.stop_and_release(unit).await else {
            return;
        };
        tracing::error!(%unit, "cannot stop the unit, killing it: {error}");
        let ended = async {
            let killed = self.0.manager.kill_unit(unit.as_str(), "all", KILL_SIGNAL);
            ignore_unloaded(killed.await)?;
            self.stop_and_release(unit).await
        };
        if let Err(error) = ended.await {
            tracing::error!(%unit, "cannot end the unit: {error}");
        }
    }

    /// Stops a unit no [`Game`] owns, waits until it has ended and releases it.
    async fn stop_and_release(&self, unit: &UnitName) -> Result<()> {
        let manager = &self.0.manager;
        let path = manager.load_unit(unit.as_str()).await?;
        let handle = UnitHandle::open(manager, unit.clone(), path, None).await?;
        if handle.frozen().await? {
            ignore_unloaded(manager.thaw_unit(unit.as_str()).await)?;
        }
        ignore_unloaded(manager.stop_unit(unit.as_str(), "replace").await)?;
        handle.ended().await?;
        Ok(())
    }
}

/// Stops the unit of a `start` or an `install` whose future was dropped before it returned.
/// The library has no executor of its own, so the stop runs on a blocking thread.
pub(crate) struct AbandonedUnit {
    games: Games,
    /// Cleared once the unit is another's to end, or has ended.
    pub(crate) unit: Option<UnitName>,
}

impl AbandonedUnit {
    pub(crate) fn new(games: &Games, unit: &UnitName) -> Self {
        Self {
            games: games.clone(),
            unit: Some(unit.clone()),
        }
    }
}

impl Drop for AbandonedUnit {
    fn drop(&mut self) {
        if let Some(unit) = self.unit.take() {
            tracing::warn!(%unit, "abandoned, stopping the unit");
            let games = self.games.clone();
            blocking::unblock(move || {
                if let Err(error) = zbus::block_on(games.stop_and_release(&unit)) {
                    tracing::error!(%unit, "cannot stop an abandoned unit: {error}");
                }
            })
            .detach();
        }
    }
}

/// The cache root of the user manager, where it creates `CacheDirectory=`: `$XDG_CACHE_HOME`,
/// else `$HOME/.cache`. Absolute UTF-8, without a trailing slash.
fn cache_root() -> Option<String> {
    let absolute_var = |name: &str| {
        env::var_os(name)
            .and_then(|dir| dir.into_string().ok())
            .filter(|dir| Path::new(dir).is_absolute())
    };
    let root = absolute_var("XDG_CACHE_HOME").or_else(|| {
        absolute_var("HOME").map(|home| format!("{}/.cache", home.trim_end_matches('/')))
    })?;
    Some(root.trim_end_matches('/').to_owned())
}

/// Accepts normalized absolute UTF-8 paths: systemd refuses bind mounts of others.
pub(crate) fn absolute_utf8(path: &Path) -> Result<&str> {
    path.to_str()
        .filter(|text| {
            text.starts_with('/')
                && !text.contains("//")
                && !text
                    .split('/')
                    .any(|component| component == "." || component == "..")
        })
        .ok_or_else(|| Error::InvalidPath(path.to_owned()))
}

/// What the shell keeps beside a game unit until it has ended.
#[derive(Debug)]
pub(crate) struct UnitFiles {
    _security_context: SecurityContext,
    _achievements: Option<UnitFile>,
}

impl UnitFiles {
    /// Takes over those of a unit that a previous shell started.
    fn adopt(paths: &RuntimePaths, unit: &UnitName) -> Self {
        let socket = UnitFile::adopt(paths.wayland_socket(unit).into());
        let achievements = UnitFile::adopt(paths.achievements_file(unit).into());
        Self {
            _security_context: SecurityContext::adopt(socket),
            _achievements: Some(achievements),
        }
    }
}

/// Removes the files left by games that ended while no shell ran: their security context
/// sockets and achievements.
fn remove_stale_files(dir: &Path, live: &HashSet<UnitName>) -> io::Result<()> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let path = entry?.path();
        let unit = path
            .file_name()
            .and_then(|name| {
                let name = name.to_str()?;
                name.strip_suffix(".wayland")
                    .or_else(|| name.strip_suffix(".achievements"))
            })
            .and_then(UnitName::parse);
        if unit.is_some_and(|unit| !live.contains(&unit)) {
            match fs::remove_file(&path) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
    }
    Ok(())
}

/// Where a unit came to rest.
enum Settled {
    Active,
    Exited(Exit),
}

/// What a unit was started with, which its environment records.
#[derive(Clone, Debug)]
struct Identity {
    game: GameId,
    profile: ProfileId,
    engine: String,
}

impl Identity {
    fn exited(self, exit: Exit) -> Recovered {
        Recovered::Exited {
            game: self.game,
            profile: self.profile,
            engine: self.engine,
            exit,
        }
    }
}

/// A loaded game unit, kept loaded by a reference of this client until its exit is read.
#[derive(Debug)]
pub(crate) struct UnitHandle {
    name: UnitName,
    manager: ManagerProxy<'static>,
    /// Cached: its property streams wake the waits below.
    watch: UnitProxy<'static>,
    /// Uncached: decisions read the service manager's current state, not a cache that a
    /// `PropertiesChanged` signal may not have updated yet.
    unit: UnitProxy<'static>,
    service: ServiceProxy<'static>,
    files: Mutex<Option<UnitFiles>>,
    exit: OnceCell<Exit>,
    released: OnceCell<()>,
}

impl UnitHandle {
    async fn open(
        manager: &ManagerProxy<'static>,
        name: UnitName,
        path: OwnedObjectPath,
        files: Option<UnitFiles>,
    ) -> Result<Self> {
        let bus = manager.inner().connection();
        let watch = UnitProxy::builder(bus)
            .path(path.clone())
            .cache_properties(CacheProperties::Yes)
            .build()
            .await?;
        let unit = UnitProxy::builder(bus)
            .path(path.clone())
            .cache_properties(CacheProperties::No)
            .build()
            .await?;
        let service = ServiceProxy::builder(bus)
            .path(path)
            .cache_properties(CacheProperties::No)
            .build()
            .await?;
        Ok(Self {
            name,
            manager: manager.clone(),
            watch,
            unit,
            service,
            files: Mutex::new(files),
            exit: OnceCell::new(),
            released: OnceCell::new(),
        })
    }

    /// What the main process says with `STATUS=`, from now on.
    pub(crate) async fn status_texts(&self) -> Result<impl Stream<Item = String> + use<>> {
        let service = ServiceProxy::builder(self.manager.inner().connection())
            .path(self.service.inner().path().to_owned())
            .cache_properties(CacheProperties::Yes)
            .build()
            .await?;
        Ok(service
            .receive_status_text_changed()
            .await
            .filter_map(async |change| change.get().await.ok()))
    }

    async fn identity(&self) -> Result<Identity> {
        let environment = self.service.environment().await?;
        let value = |key: &str| {
            environment
                .iter()
                .find_map(|entry| entry.strip_prefix(key)?.strip_prefix('='))
        };
        let game = value(ENV_GAME).and_then(|game| game.parse().ok());
        let profile = value(ENV_PROFILE).and_then(|profile| profile.parse().ok());
        let engine = value(ENV_ENGINE);
        match (game, profile, engine) {
            (Some(game), Some(profile), Some(engine)) => Ok(Identity {
                game,
                profile,
                engine: engine.to_owned(),
            }),
            _ => Err(Error::ForeignUnit(self.name.clone())),
        }
    }

    /// Waits until the unit's active state satisfies `done`, and returns it.
    async fn wait_active_state(&self, done: impl Fn(&str) -> bool) -> Result<String> {
        let mut changes = self.watch.receive_active_state_changed().await;
        loop {
            let state = self.unit.active_state().await?;
            if done(&state) {
                return Ok(state);
            }
            changes.next().await.ok_or(Error::ManagerGone)?;
        }
    }

    /// Waits until the unit is active, or has ended.
    async fn settle(&self) -> Result<Settled> {
        let state = self
            .wait_active_state(|state| !matches!(state, "activating" | "deactivating"))
            .await?;
        match state.as_str() {
            "inactive" | "failed" => Ok(Settled::Exited(self.exit().await?)),
            _ => Ok(Settled::Active),
        }
    }

    /// Waits until the unit has begun to end.
    async fn ending(&self) -> Result<()> {
        self.wait_active_state(|state| matches!(state, "deactivating" | "inactive" | "failed"))
            .await?;
        Ok(())
    }

    /// Waits until the unit has ended.
    pub(crate) async fn ended(&self) -> Result<Exit> {
        if self.exit.get().is_some() {
            return self.exit().await;
        }
        self.wait_active_state(|state| matches!(state, "inactive" | "failed"))
            .await?;
        self.exit().await
    }

    /// How the ended unit's main process terminated, read once, then the unit is released.
    async fn exit(&self) -> Result<Exit> {
        let exit = *self
            .exit
            .get_or_try_init(|| async {
                let exit = Exit::of_main_process(
                    self.service.exec_main_code().await?,
                    self.service.exec_main_status().await?,
                );
                tracing::info!(unit = %self.name, ?exit, "game ended");
                Ok::<_, Error>(exit)
            })
            .await?;
        self.release().await?;
        Ok(exit)
    }

    /// Drops this client's reference on the ended unit, resets it if it failed, and removes
    /// its files. Idempotent.
    async fn release(&self) -> Result<()> {
        self.released
            .get_or_try_init(|| async {
                if self.unit.active_state().await? == "failed" {
                    ignore_unloaded(self.manager.reset_failed_unit(self.name.as_str()).await)?;
                }
                match self.unit.remove_ref().await {
                    Err(zbus::Error::MethodError(name, _, _))
                        if name.as_str() == NOT_REFERENCED => {}
                    result => ignore_unloaded(result)?,
                }
                self.files
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .take();
                Ok::<_, Error>(())
            })
            .await
            .copied()
    }

    async fn frozen(&self) -> Result<bool> {
        Ok(is_frozen(&self.unit.freezer_state().await?))
    }

    /// What the engine answers to `call` within the cooperation budget, if it does.
    /// [`Error::Ended`] if the game ended instead.
    async fn obeyed<T>(
        &self,
        method: &str,
        call: impl Future<Output = zbus::Result<T>>,
    ) -> Result<Option<T>> {
        // A failed call still waits out the budget: an engine that is exiting answers
        // nothing, and its exit status says more than the error.
        let answer = pin!(async {
            match call.await {
                Ok(answer) => answer,
                Err(error) => {
                    tracing::warn!(unit = %self.name, "{method} failed: {error}");
                    future::pending().await
                }
            }
        });
        let budget = async_io::Timer::after(COOPERATION_BUDGET);
        let ended = pin!(self.ended());
        match future::select(future::select(answer, budget), ended).await {
            Either::Left((Either::Left((answer, _)), _)) => Ok(Some(answer)),
            Either::Left((Either::Right(_), _)) => {
                tracing::warn!(unit = %self.name, "{method} not acknowledged within {COOPERATION_BUDGET:?}");
                Ok(None)
            }
            Either::Right((exit, _)) => Err(Error::Ended(exit?)),
        }
    }

    async fn thaw(&self) -> Result<()> {
        match self.manager.thaw_unit(self.name.as_str()).await {
            Ok(()) => Ok(()),
            Err(error) => Err(self.refused(error).await?),
        }
    }

    async fn freeze(&self) -> Result<()> {
        match self.manager.freeze_unit(self.name.as_str()).await {
            Ok(()) => Ok(()),
            Err(error) => Err(self.refused(error).await?),
        }
    }

    /// Why systemd refused to freeze or thaw the unit: its end, when it is ending or has just
    /// ended.
    async fn refused(&self, error: zbus::Error) -> Result<Error> {
        Ok(match self.unit.active_state().await?.as_str() {
            "deactivating" => Error::Ending,
            "inactive" | "failed" => Error::Ended(self.exit().await?),
            _ => error.into(),
        })
    }
}

/// Freezer states that mean the unit's processes do not run, including the
/// `*-by-parent` states of systemd 256 and later.
fn is_frozen(freezer_state: &str) -> bool {
    freezer_state.starts_with("frozen") || freezer_state.starts_with("freezing")
}

/// Treats "the unit is not loaded" as success: the unit already ended.
fn ignore_unloaded(result: zbus::Result<impl Sized>) -> zbus::Result<()> {
    match result {
        Ok(_) => Ok(()),
        Err(zbus::Error::MethodError(name, _, _)) if name.as_str() == NO_SUCH_UNIT => Ok(()),
        Err(error) => Err(error),
    }
}

/// Whether a game's processes run.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GameState {
    Running,
    /// Paused: the unit's cgroup is frozen.
    Frozen,
}

impl GameState {
    fn of(freezer_state: &str) -> Self {
        if is_frozen(freezer_state) {
            Self::Frozen
        } else {
            Self::Running
        }
    }
}

/// What [`Game::pause`] learned of the game's save.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PausedSave {
    /// The engine made the save durable before the unit froze.
    Written,
    /// The engine paused without making the save durable.
    Unwritten(SaveError),
    /// The engine did not answer `Pause` and report its save within the budget.
    Unanswered,
    /// The unit was frozen already: it was left as it is, and its engine was not asked.
    AlreadyPaused,
}

/// A change reported by [`Game::events`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GameEvent {
    State(GameState),
    /// Seconds of emulation, pauses excluded; updated on every pause.
    PlayTime(u64),
    /// Why the engine's last save failed, or `None` while saves reach the storage.
    Save(Option<SaveError>),
    /// The unit ended; the stream ends after this event.
    Exited(Exit),
}

/// The settings that an open game takes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct GameSettings {
    pub picture: PictureSettings,
    /// Whether the game may make controllers vibrate.
    pub vibration: bool,
    /// Whether the console does work of its own, during which nothing is measured of the game.
    pub console_busy: bool,
}

/// A game unit and the engine's control connection. Clones share the unit.
#[derive(Clone, Debug)]
pub struct Game(Arc<GameInner>);

#[derive(Debug)]
struct GameInner {
    unit: UnitHandle,
    identity: Identity,
    /// Cached from the moment it connects: its property streams feed [`Game::events`],
    /// [`Game::save_errors`], [`Game::speed`], [`Game::disc_drive`], [`Game::unlocked`] and
    /// [`Game::progress`], also while the engine is frozen and cannot be asked.
    watch: Game1Proxy<'static>,
    /// Uncached: `SaveError` is read as the engine holds it when `Pause` returns, which a
    /// cache, updated from signals on another task, does not guarantee.
    control: Game1Proxy<'static>,
    /// Pause, resume, configure, change of disc and stop each read the freezer state, then act
    /// on it.
    operation: async_lock::Mutex<()>,
}

impl Game {
    /// Connects to the engine of a running, thawed unit, within the cooperation budget.
    async fn attach(unit: UnitHandle, identity: Identity, paths: &RuntimePaths) -> Result<Self> {
        let socket = paths.control_socket(&unit.name);
        let connect = async {
            let stream = blocking::unblock(move || UnixStream::connect(socket)).await?;
            let connection = zbus::connection::Builder::unix_stream(stream)
                .p2p()
                .build()
                .await?;
            let watch = Game1Proxy::builder(&connection)
                .cache_properties(CacheProperties::Yes)
                .build()
                .await?;
            let control = Game1Proxy::builder(&connection)
                .cache_properties(CacheProperties::No)
                .build()
                .await?;
            Ok::<_, Error>((watch, control))
        };
        let budget = async_io::Timer::after(COOPERATION_BUDGET);
        let (watch, control) = match future::select(pin!(connect), budget).await {
            Either::Left((proxies, _)) => proxies?,
            Either::Right(_) => return Err(Error::ControlTimeout(unit.name.clone())),
        };
        Ok(Self(Arc::new(GameInner {
            unit,
            identity,
            watch,
            control,
            operation: async_lock::Mutex::new(()),
        })))
    }

    /// The unit's name, also the instance id of the game's Wayland security context.
    pub fn unit(&self) -> &UnitName {
        &self.0.unit.name
    }

    pub fn id(&self) -> GameId {
        self.0.identity.game
    }

    /// The profile that started the game.
    pub fn profile(&self) -> ProfileId {
        self.0.identity.profile
    }

    pub fn engine(&self) -> &str {
        &self.0.identity.engine
    }

    /// Whether the engine reports itself paused, read within the cooperation budget; `None`
    /// if it did not answer.
    async fn engine_paused(&self) -> Option<bool> {
        let budget = async_io::Timer::after(COOPERATION_BUDGET);
        match future::select(pin!(self.0.control.state()), budget).await {
            Either::Left((Ok(state), _)) => Some(state == "paused"),
            Either::Left((Err(error), _)) => {
                tracing::warn!(unit = %self.0.unit.name, "State failed: {error}");
                None
            }
            Either::Right(_) => {
                tracing::warn!(unit = %self.0.unit.name, "State not read within {COOPERATION_BUDGET:?}");
                None
            }
        }
    }

    pub async fn state(&self) -> Result<GameState> {
        Ok(GameState::of(&self.0.unit.unit.freezer_state().await?))
    }

    /// Pauses in two phases: `Pause` within 2 s if the engine cooperates, then the unit's
    /// cgroup is frozen whatever the engine did. Returns what the engine says of the save
    /// once `Pause` returns. An already frozen unit is left as it is. Fails with
    /// [`Error::Ended`] if the game ended instead.
    pub async fn pause(&self) -> Result<PausedSave> {
        let _operation = self.0.operation.lock().await;
        let unit = &self.0.unit;
        if unit.frozen().await? {
            return Ok(PausedSave::AlreadyPaused);
        }
        let control = &self.0.control;
        let save = async {
            control.pause().await?;
            control.save_error().await
        };
        let save = match unit.obeyed("Pause", save).await? {
            Some(error) => match SaveError::from_property(&error) {
                None => PausedSave::Written,
                Some(error) => PausedSave::Unwritten(error),
            },
            None => PausedSave::Unanswered,
        };
        unit.freeze().await?;
        Ok(save)
    }

    /// Thaws the unit, then asks the engine to take the settings it is `owed`, if any, and
    /// to resume, each within 2 s. Returns whether it took them. [`Error::Ended`] if the game
    /// ended instead.
    pub async fn resume(&self, owed: Option<GameSettings>) -> Result<bool> {
        let _operation = self.0.operation.lock().await;
        let unit = &self.0.unit;
        if unit.frozen().await? {
            unit.thaw().await?;
        }
        let taken = match owed {
            Some(settings) => self.write(settings).await?,
            None => true,
        };
        unit.obeyed("Resume", self.0.control.resume()).await?;
        Ok(taken)
    }

    /// Gives the open game its settings within 2 s, and returns whether its engine took them.
    /// A frozen unit is thawed for that time: a paused engine stays paused, and draws the
    /// picture the game comes back with. [`Error::Ended`] if the game ended instead.
    pub async fn configure(&self, settings: GameSettings) -> Result<bool> {
        self.thawed(self.write(settings)).await
    }

    /// Asks the engine within 2 s for `disc`, from 1, in the drive of the game's console, and
    /// returns whether it took the request; [`Game::disc_drive`] tells what comes of it. A
    /// paused game changes it once resumed. [`Error::Ended`] if the game ended instead.
    pub async fn change_disc(&self, disc: u32) -> Result<bool> {
        let write = self.0.control.set_disc(disc);
        let write = self.0.unit.obeyed("Setting the disc", write);
        Ok(self.thawed(write).await?.is_some())
    }

    /// What `request` answers, a frozen unit being thawed for that time.
    async fn thawed<T>(&self, request: impl Future<Output = Result<T>>) -> Result<T> {
        let _operation = self.0.operation.lock().await;
        let unit = &self.0.unit;
        let frozen = unit.frozen().await?;
        if frozen {
            unit.thaw().await?;
        }
        let answer = request.await?;
        if frozen {
            unit.freeze().await?;
        }
        Ok(answer)
    }

    /// Writes the settings to the engine's properties; returns whether it took them all.
    async fn write(&self, settings: GameSettings) -> Result<bool> {
        let GameSettings {
            picture,
            vibration,
            console_busy,
        } = settings;
        let control = &self.0.control;
        let writes = async {
            control.set_picture(picture.picture.as_str()).await?;
            control.set_surround(picture.surround.as_str()).await?;
            control.set_fill_screen(picture.fill_screen).await?;
            control.set_vibration(vibration).await?;
            control.set_console_busy(console_busy).await
        };
        let taken = self.0.unit.obeyed("Setting the properties", writes).await?;
        Ok(taken.is_some())
    }

    /// Stops the unit and waits until it has ended. The engine gets SIGTERM and 5 s, or
    /// the time it asks for to write its save; systemd then kills every process left in the unit.
    pub async fn stop(&self) -> Result<Exit> {
        let _operation = self.0.operation.lock().await;
        let unit = &self.0.unit;
        if unit.frozen().await? {
            ignore_unloaded(unit.manager.thaw_unit(unit.name.as_str()).await)?;
        }
        ignore_unloaded(unit.manager.stop_unit(unit.name.as_str(), "replace").await)?;
        unit.ended().await
    }

    /// Has systemd kill every process of the unit, without the time [`Game::stop`] gives the
    /// engine; [`Game::ended`] then tells when it has ended.
    pub async fn kill(&self) -> Result<()> {
        let unit = &self.0.unit;
        ignore_unloaded(
            unit.manager
                .kill_unit(unit.name.as_str(), "all", KILL_SIGNAL)
                .await,
        )?;
        Ok(())
    }

    /// Waits until the unit begins to end: its engine may still write the save.
    pub async fn ending(&self) -> Result<()> {
        self.0.unit.ending().await
    }

    /// Waits until the unit ends by itself.
    pub async fn ended(&self) -> Result<Exit> {
        self.0.unit.ended().await
    }

    /// Why the engine's last save failed, or `None` while saves reach the storage: as it
    /// stands when the stream starts, then at each change.
    pub async fn save_errors(
        &self,
    ) -> impl Stream<Item = zbus::Result<Option<SaveError>>> + Send + use<> {
        let changes = self.0.watch.receive_save_error_changed().await;
        changes.then(|change| async move { Ok(SaveError::from_property(&change.get().await?)) })
    }

    /// Whether the console keeps up with the game, or `None` while its engine cannot tell: as
    /// it stands when the stream starts, then at each change.
    pub async fn speed(&self) -> impl Stream<Item = zbus::Result<Option<Speed>>> + Send + use<> {
        let changes = self.0.watch.receive_speed_changed().await;
        changes.then(|change| async move { Ok(Speed::from_property(&change.get().await?)) })
    }

    /// The achievements unlocked since the game started, oldest first: all of them when the
    /// stream starts, then at each change; nothing from an engine that has none.
    pub async fn unlocked(&self) -> impl Stream<Item = zbus::Result<Vec<Unlocked>>> + Send + use<> {
        let changes = self.0.watch.receive_unlocked_changed().await;
        changes.then(|change| async move {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            Ok(Unlocked::from_property(&change.get().await?, now))
        })
    }

    /// How far the player was at the last pause in the achievements that count something: as
    /// it stands when the stream starts, then at each change; nothing from an engine that has
    /// none.
    pub async fn progress(
        &self,
    ) -> impl Stream<Item = zbus::Result<Vec<AchievementProgress>>> + Send + use<> {
        let changes = self.0.watch.receive_progress_changed().await;
        changes.then(|change| async move {
            Ok(AchievementProgress::from_property(&change.get().await?))
        })
    }

    /// The disc drive of the game's console, as it stands when the stream starts, then at each
    /// change; nothing from an engine that has none.
    pub async fn disc_drive(&self) -> impl Stream<Item = zbus::Result<DiscDrive>> + Send + use<> {
        let watch = self.0.watch.clone();
        let disc = watch.receive_disc_changed().await.map(drop);
        let error = watch.receive_disc_error_changed().await.map(drop);
        stream::select(disc, error).then(move |()| {
            let watch = watch.clone();
            async move {
                Ok(DiscDrive {
                    discs: watch.discs().await?,
                    disc: watch.disc().await?,
                    failed: watch.disc_error().await?,
                })
            }
        })
    }

    /// The current state first, then changes of state, play time and save errors, then the
    /// exit. Play time and the save error are each reported once as they stand when the
    /// stream starts.
    pub async fn events(&self) -> Result<impl Stream<Item = Result<GameEvent>> + Send + use<>> {
        enum Change {
            Freezer,
            PlayTime(u64),
            Save(Option<SaveError>),
        }

        let mut changes: SelectAll<BoxStream<'static, zbus::Result<Change>>> = SelectAll::new();
        changes.push(
            self.0
                .unit
                .watch
                .receive_freezer_state_changed()
                .await
                .map(|_| Ok(Change::Freezer))
                .boxed(),
        );
        changes.push(
            self.0
                .watch
                .receive_play_time_changed()
                .await
                .then(|change| async move { change.get().await.map(Change::PlayTime) })
                .boxed(),
        );
        changes.push(
            self.save_errors()
                .await
                .map(|error| error.map(Change::Save))
                .boxed(),
        );
        let state = self.state().await?;
        let game = self.clone();
        let ended = async move { game.ended().await }.boxed();

        struct Events {
            game: Game,
            changes: SelectAll<BoxStream<'static, zbus::Result<Change>>>,
            ended: Option<future::BoxFuture<'static, Result<Exit>>>,
            state: GameState,
        }

        let events = stream::unfold(
            Events {
                game: self.clone(),
                changes,
                ended: Some(ended),
                state,
            },
            |mut events| async move {
                loop {
                    let ended = events.ended.as_mut()?;
                    let change = if events.changes.is_empty() {
                        Either::Left(ended.await)
                    } else {
                        match future::select(ended, pin!(events.changes.next())).await {
                            Either::Left((exit, _)) => Either::Left(exit),
                            Either::Right((change, _)) => Either::Right(change),
                        }
                    };
                    let change = match change {
                        Either::Left(exit) => {
                            events.ended = None;
                            return Some((exit.map(GameEvent::Exited), events));
                        }
                        Either::Right(None) => continue,
                        Either::Right(Some(Err(error))) => {
                            return Some((Err(error.into()), events));
                        }
                        Either::Right(Some(Ok(change))) => change,
                    };
                    match change {
                        Change::PlayTime(seconds) => {
                            return Some((Ok(GameEvent::PlayTime(seconds)), events));
                        }
                        Change::Save(error) => {
                            return Some((Ok(GameEvent::Save(error)), events));
                        }
                        Change::Freezer => match events.game.state().await {
                            Ok(state) if state == events.state => {}
                            Ok(state) => {
                                events.state = state;
                                return Some((Ok(GameEvent::State(state)), events));
                            }
                            Err(error) => return Some((Err(error), events)),
                        },
                    }
                }
            },
        );
        Ok(stream::once(future::ready(Ok(GameEvent::State(state)))).chain(events))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_files_of_ended_games_are_removed() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let live = UnitName::generate();
        let ended = UnitName::generate();
        let names = |unit: &UnitName| [format!("{unit}.wayland"), format!("{unit}.achievements")];
        let other = "other.achievements".to_owned();
        for name in names(&live).iter().chain(&names(&ended)).chain([&other]) {
            fs::write(dir.path().join(name), b"")?;
        }
        remove_stale_files(dir.path(), &HashSet::from([live.clone()]))?;
        for kept in names(&live).iter().chain([&other]) {
            assert!(dir.path().join(kept).exists(), "{kept}");
        }
        for removed in names(&ended) {
            assert!(!dir.path().join(&removed).exists(), "{removed}");
        }
        remove_stale_files(&dir.path().join("absent"), &HashSet::new())
    }

    #[test]
    fn only_normalized_absolute_paths_are_accepted() {
        for accepted in ["/games/a.gba", "/home/player/Saves/$Money", "/a b/c"] {
            assert!(absolute_utf8(Path::new(accepted)).is_ok(), "{accepted}");
        }
        for refused in [
            "games/a.gba",
            "/a/./b",
            "/a/.",
            "/a/../b",
            "//a",
            "/a//b",
            "",
        ] {
            assert!(absolute_utf8(Path::new(refused)).is_err(), "{refused}");
        }
    }
}
