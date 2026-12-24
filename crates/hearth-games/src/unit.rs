//! Game units: names, the properties of `StartTransientUnit` and exit statuses.

use std::fmt;
use std::fs;
use std::path::Path;

use zbus::Variant;

use crate::manifest::Control;
use crate::{GameId, PlayerEngine, ProfileId, SystemId};

const PREFIX: &str = "hearth-game-";
const INSTALLATION_PREFIX: &str = "hearth-install-";
const SUFFIX: &str = ".service";

/// Pattern of every game unit, for `ListUnitsByPatterns`.
pub(crate) const PATTERN: &str = "hearth-game-*.service";

/// Pattern of every installation unit.
pub(crate) const INSTALLATION_PATTERN: &str = "hearth-install-*.service";

/// Slice of every game unit, and of the installations, which leave the game that is played
/// the processor it asks for.
const SLICE: &str = "hearth-games.slice";

/// The compositor's unit. Games stop before it, so that they write their saves and exit
/// with their display still there.
const COMPOSITOR_UNIT: &str = "hearth-compositor.service";

/// Time the engine has to load its content and report ready.
const START_TIMEOUT_USEC: u64 = 60_000_000;

/// Time the engine has to write its save after SIGTERM before systemd kills the unit.
const STOP_TIMEOUT_USEC: u64 = 5_000_000;

/// SIGKILL, for an engine that asks systemd to watch it (`WATCHDOG_USEC=`) and stops sending
/// signs of life. The default, SIGABRT, does nothing to PID 1 of a namespace.
const WATCHDOG_SIGNAL: i32 = 9;

/// `MS_REC`: bind mounts in the sandbox are recursive, like systemd's own `BindPaths=`.
const MS_REC: u64 = 1 << 14;

/// The `CLONE_NEW*` flags of the namespaces a game may create, which the container tools of
/// Wine and Proton need: time, mount, UTS, IPC, user, PID and network. It may not create a
/// cgroup namespace, in which it could mount its own cgroup again, writable.
const ALLOWED_NAMESPACES: u64 =
    0x80 | 0x0002_0000 | 0x0400_0000 | 0x0800_0000 | 0x1000_0000 | 0x2000_0000 | 0x4000_0000;

/// Name of a game unit, `hearth-game-<uuid>.service`, which is also the instance id of the
/// game's Wayland security context, or of an installation, `hearth-install-<uuid>.service`.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct UnitName(String);

impl UnitName {
    pub(crate) fn generate() -> Self {
        Self::with(PREFIX)
    }

    pub(crate) fn generate_installation() -> Self {
        Self::with(INSTALLATION_PREFIX)
    }

    fn with(prefix: &str) -> Self {
        Self(format!("{prefix}{}{SUFFIX}", uuid::Uuid::new_v4().simple()))
    }

    /// Accepts a name of the game unit form.
    pub(crate) fn parse(name: &str) -> Option<Self> {
        Self::parse_with(PREFIX, name)
    }

    /// Accepts a name of the installation unit form.
    pub(crate) fn parse_installation(name: &str) -> Option<Self> {
        Self::parse_with(INSTALLATION_PREFIX, name)
    }

    fn parse_with(prefix: &str, name: &str) -> Option<Self> {
        let uuid = name.strip_prefix(prefix)?.strip_suffix(SUFFIX)?;
        uuid::Uuid::try_parse(uuid).ok()?;
        Some(Self(name.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for UnitName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Directory of the engines' caches under the user manager's cache root, the parent of
/// `CacheDirectory=`'s relative paths.
const ENGINES_CACHE: &str = "hearth/engines";

/// Paths a game unit is set up from: its own under the user's runtime directory, the cache
/// root of the user manager, and the player data it must not see. They are strings because
/// they go into unit properties, and all three directories are checked to be UTF-8.
#[derive(Clone, Debug)]
pub(crate) struct RuntimePaths {
    runtime_dir: String,
    cache_root: String,
    player_data: String,
}

impl RuntimePaths {
    /// All directories are absolute, without a trailing slash, and the cache root and the
    /// player data are apart from the runtime directory as [`is_apart`] checks.
    pub(crate) fn new(runtime_dir: String, cache_root: String, player_data: String) -> Self {
        Self {
            runtime_dir,
            cache_root,
            player_data,
        }
    }

    /// Directory of every engine's cache, which a game sees empty but for its own engine's.
    fn engines_cache_dir(&self) -> String {
        format!("{}/{ENGINES_CACHE}", self.cache_root)
    }

    /// The `CacheDirectory=` of the games of `engine`.
    pub(crate) fn engine_cache_dir(&self, engine: &str) -> String {
        format!("{}/{engine}", self.engines_cache_dir())
    }

    /// Directory of the security context sockets.
    pub(crate) fn wayland_dir(&self) -> String {
        format!("{}/hearth-games", self.runtime_dir)
    }

    /// Listening socket of the unit's Wayland security context.
    pub(crate) fn wayland_socket(&self, unit: &UnitName) -> String {
        format!("{}/{unit}.wayland", self.wayland_dir())
    }

    /// The unit's `RuntimeDirectory=`.
    pub(crate) fn unit_dir(&self, unit: &UnitName) -> String {
        format!("{}/{unit}", self.runtime_dir)
    }

    /// The engine's `org.hearth.Game1` socket.
    pub(crate) fn control_socket(&self, unit: &UnitName) -> String {
        format!("{}/game.sock", self.unit_dir(unit))
    }

    fn pipewire_socket(&self) -> String {
        format!("{}/pipewire-0", self.runtime_dir)
    }

    /// Directories a game sees empty: `/run`, which holds the runtime directory and every
    /// system socket; `/dev/shm`, which `PrivateDevices=` shares with the host; `/var`, which
    /// holds the journal and the core dumps, readable by the player's user; the player data,
    /// which holds other games' saves and the library; and the engines' caches, which hold
    /// every other engine's cache wherever the cache root lies. Only entries bound back in
    /// are visible.
    fn emptied(&self) -> impl Iterator<Item = String> {
        let outside_run = self.runtime_dir != "/run" && !self.runtime_dir.starts_with("/run/");
        ["/run".to_owned(), "/dev/shm".to_owned(), "/var".to_owned()]
            .into_iter()
            .chain(outside_run.then(|| self.runtime_dir.clone()))
            .chain([self.player_data.clone(), self.engines_cache_dir()])
    }

    /// The service manager's notification socket, which `Type=notify` needs.
    fn notify_socket(&self) -> String {
        format!("{}/systemd/notify", self.runtime_dir)
    }
}

/// journald's socket for structured entries, through which the engine logs once
/// `JOURNAL_STREAM` tells it that its output goes to the journal; `/run` is emptied.
const JOURNAL_SOCKET: &str = "/run/systemd/journal/socket";

/// Directory of the GPUs' device nodes.
const DRI_DIR: &str = "/dev/dri";

/// The render nodes in `dir`, sorted. The primary nodes next to them, `card*`, control the
/// displays: whoever opens one while the compositor is away takes the screen.
fn render_nodes(dir: &Path) -> Vec<String> {
    let mut nodes: Vec<String> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.path().into_os_string().into_string().ok())
        .filter(|path| {
            path.rsplit('/')
                .next()
                .is_some_and(|name| name.starts_with("renderD"))
        })
        .collect();
    nodes.sort();
    nodes
}

/// Directories the sandbox mounts its own file systems over.
const SANDBOX_MOUNTS: [&str; 4] = ["/run", "/dev", "/proc", "/sys"];

/// Whether `dir`, absolute and without a trailing slash, can be emptied or bound in a game
/// unit: it is not the root, and neither contains nor lies in the runtime directory or a
/// directory the sandbox mounts over.
pub(crate) fn is_apart(dir: &str, runtime_dir: &str) -> bool {
    let nested = |inner: &str, outer: &str| {
        inner
            .strip_prefix(outer)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    let apart = |other: &str| !nested(dir, other) && !nested(other, dir);
    !dir.is_empty() && apart(runtime_dir) && SANDBOX_MOUNTS.into_iter().all(apart)
}

/// The sockets a program may create, in a network of its own that leads nowhere, when it finds
/// its controllers by itself, as SDL does.
const PROGRAM_FAMILIES: &[&str] = &["AF_UNIX", "AF_NETLINK", "AF_INET", "AF_INET6"];

/// The sockets a game of `system` may create on an engine of Hearth, in the same network.
pub(crate) fn address_families(system: SystemId) -> &'static [&'static str] {
    match system {
        // Without netlink, the controllers a Windows program sees have no force feedback, and
        // Proton then sees none at all; Windows programs talk to each other through the local
        // address (ADR 0037). Native programs need netlink for their controllers too, and the
        // runtimes of some end when it is refused (ADR 0041).
        SystemId::Pc | SystemId::Native => PROGRAM_FAMILIES,
        _ => &["AF_UNIX"],
    }
}

/// Everything a game unit is started from.
pub(crate) struct UnitPlan<'a> {
    pub unit: &'a UnitName,
    pub system: SystemId,
    pub program: &'a str,
    /// The command line, program first.
    pub command: Vec<String>,
    pub game: GameId,
    pub profile: ProfileId,
    pub engine: &'a str,
    pub control: Control,
    /// The engine's own directories, if the player brought it.
    pub player: Option<&'a PlayerEngine>,
    /// The game's file, or the directory of its files.
    pub files: &'a str,
    pub save_dir: &'a str,
    /// Whether the unit has the USB drives.
    pub drives: bool,
    pub paths: &'a RuntimePaths,
}

pub(crate) const ENV_GAME: &str = "HEARTH_GAME";
pub(crate) const ENV_PROFILE: &str = "HEARTH_PROFILE";
pub(crate) const ENV_ENGINE: &str = "HEARTH_ENGINE";
/// Only in the units of the engines that nothing can be asked of, as `none`.
pub(crate) const ENV_CONTROL: &str = "HEARTH_CONTROL";
pub(crate) const NO_CONTROL: &str = "none";

/// PID 1 of the units whose program knows nothing of Hearth. It passes SIGTERM on, which the
/// kernel would keep from a program in its place, and reaps what the program leaves behind.
const INIT: &str = "/usr/bin/catatonit";

impl UnitPlan<'_> {
    /// Properties for `StartTransientUnit`, as `protocols/engine-manifest.md` lists them.
    pub(crate) fn properties(&self) -> Vec<(&'static str, Variant<'static>)> {
        let wayland_socket = self.paths.wayland_socket(self.unit);
        let render_nodes = render_nodes(Path::new(DRI_DIR));
        let mut environment = vec![
            format!("WAYLAND_DISPLAY={wayland_socket}"),
            format!("{ENV_GAME}={}", self.game),
            format!("{ENV_PROFILE}={}", self.profile),
            format!("{ENV_ENGINE}={}", self.engine),
        ];
        let mut written = vec![
            bind(self.save_dir),
            bind(&wayland_socket),
            bind_optional(JOURNAL_SOCKET),
            bind(&self.paths.unit_dir(self.unit)),
            bind(&self.paths.engine_cache_dir(self.engine)),
            bind_optional(&self.paths.pipewire_socket()),
            bind_optional("/dev/input"),
        ];
        written.extend(render_nodes.iter().map(|node| bind_optional(node)));
        let start = match self.control {
            Control::Game1 => {
                written.push(bind(&self.paths.notify_socket()));
                [
                    ("ExecStartEx", exec(self.program, &self.command)),
                    ("Type", Variant::from("notify")),
                    ("NotifyAccess", Variant::from("main")),
                ]
            }
            Control::None => {
                environment.push(format!("{ENV_CONTROL}={NO_CONTROL}"));
                let mut command = vec![INIT.to_owned(), "--".to_owned()];
                command.extend_from_slice(&self.command);
                [
                    ("ExecStartEx", exec(INIT, &command)),
                    ("Type", Variant::from("exec")),
                    ("NotifyAccess", Variant::from("none")),
                ]
            }
        };
        if let Some(player) = self.player {
            written.push(bind(player.data_dir()));
        }
        let read = [
            Some(bind(self.files)),
            self.player.map(|player| bind(player.dir())),
            self.drives.then(drives),
        ];
        let mut properties = vec![
            (
                "Description",
                Variant::from(format!("Hearth game {}", self.game)),
            ),
            ("KillMode", Variant::from("mixed")),
            ("TimeoutStartUSec", Variant::from(START_TIMEOUT_USEC)),
            ("TimeoutStopUSec", Variant::from(STOP_TIMEOUT_USEC)),
            ("WatchdogSignal", Variant::from(WATCHDOG_SIGNAL)),
            ("Slice", Variant::from(SLICE)),
            ("After", Variant::from(vec![COMPOSITOR_UNIT.to_owned()])),
            ("AddRef", Variant::from(true)),
            (
                "RuntimeDirectory",
                Variant::from(vec![self.unit.as_str().to_owned()]),
            ),
            (
                "CacheDirectory",
                Variant::from(vec![format!("{ENGINES_CACHE}/{}", self.engine)]),
            ),
            (
                "LogExtraFields",
                Variant::from(vec![format!("{ENV_ENGINE}={}", self.engine).into_bytes()]),
            ),
            ("Environment", Variant::from(environment)),
            (
                "BindReadOnlyPaths",
                Variant::from(read.into_iter().flatten().collect::<Vec<_>>()),
            ),
            ("BindPaths", Variant::from(written)),
            (
                "DeviceAllow",
                Variant::from(
                    [("char-input".to_owned(), "rw".to_owned())]
                        .into_iter()
                        .chain(render_nodes.into_iter().map(|node| (node, "rw".to_owned())))
                        .collect::<Vec<_>>(),
                ),
            ),
        ];
        properties.extend(start);
        let families = match self.player {
            Some(_) => PROGRAM_FAMILIES,
            None => address_families(self.system),
        };
        properties.extend(confinement(families, self.paths));
        properties
    }
}

/// Where udisks2 mounts the drives; the image creates it.
const MOUNTS_DIR: &str = "/run/media";

/// Where a program that reads the USB drives sees them. One plugged in later comes there too.
pub const DRIVES_DIR: &str = "/run/hearth/drives";

fn drives() -> Bind {
    (MOUNTS_DIR.to_owned(), DRIVES_DIR.to_owned(), false, MS_REC)
}

/// An entry of `BindPaths=`: its source, its place in the unit, whether it may be missing,
/// and its flags.
type Bind = (String, String, bool, u64);

fn bind(path: &str) -> Bind {
    (path.to_owned(), path.to_owned(), false, MS_REC)
}

/// Absent on a machine without a GPU, controllers, sound server or journal: the engine
/// reports what it cannot run without through its exit status, instead of the unit failing
/// to set up.
fn bind_optional(path: &str) -> Bind {
    (path.to_owned(), path.to_owned(), true, MS_REC)
}

/// `ExecStartEx=` for one command line. Arguments are content paths: systemd must not expand
/// `$` in them.
fn exec(program: &str, command: &[String]) -> Variant<'static> {
    Variant::from(vec![(
        program.to_owned(),
        command.to_vec(),
        vec!["no-env-expand".to_owned()],
    )])
}

/// The part of the sandbox that every unit has: what it sees of the console is what other
/// properties bind back.
fn confinement(
    address_families: &[&str],
    paths: &RuntimePaths,
) -> Vec<(&'static str, Variant<'static>)> {
    vec![
        ("PrivateUsers", Variant::from(true)),
        ("PrivateIPC", Variant::from(true)),
        ("PrivatePIDs", Variant::from("yes")),
        ("PrivateTmp", Variant::from(true)),
        ("ProtectSystem", Variant::from("strict")),
        ("ProtectHome", Variant::from("tmpfs")),
        ("PrivateDevices", Variant::from(true)),
        ("PrivateNetwork", Variant::from(true)),
        ("ProtectControlGroups", Variant::from(true)),
        ("RestrictNamespaces", Variant::from(ALLOWED_NAMESPACES)),
        (
            "RestrictAddressFamilies",
            Variant::from((
                true,
                address_families
                    .iter()
                    .map(|&family| family.to_owned())
                    .collect::<Vec<_>>(),
            )),
        ),
        (
            "TemporaryFileSystem",
            Variant::from(
                paths
                    .emptied()
                    .map(|path| (path, String::new()))
                    .collect::<Vec<_>>(),
            ),
        ),
    ]
}

/// Where an installation sees the files it reads, and nothing else.
const INSTALLER_DIR: &str = "/run/hearth-installer";

/// Where an installation sees the file `path`.
pub(crate) fn installer_path(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    format!("{INSTALLER_DIR}/{name}")
}

/// `IOPRIO_CLASS_IDLE`: the storage serves everything else first.
const IO_CLASS_IDLE: i32 = 3;

/// `CPUWeight=idle`: the unit has the processor when nothing else of its slice wants it.
const CPU_WEIGHT_IDLE: u64 = 0;

/// The kernel takes an installation before a game when the memory is full.
const INSTALLATION_OOM_SCORE: i32 = 1000;

/// SIGKILL: what an installation has written is thrown away, and SIGTERM does nothing to
/// PID 1 of a namespace that does not handle it.
const INSTALLATION_KILL_SIGNAL: i32 = 9;

/// Everything an installation unit is started from.
pub(crate) struct InstallationPlan<'a> {
    pub unit: &'a UnitName,
    pub program: &'a str,
    /// The command line, program first.
    pub command: Vec<String>,
    /// The engine that installs, whose cache the unit has.
    pub engine: Option<&'a str>,
    /// The files it reads.
    pub files: &'a [&'a str],
    /// The directory it reads, at its own place, where the one it writes in can be.
    pub content_dir: Option<&'a str>,
    /// The directory it writes in.
    pub staging_dir: &'a str,
    /// The sockets it may create.
    pub address_families: &'a [&'a str],
    pub paths: &'a RuntimePaths,
}

impl InstallationPlan<'_> {
    /// Properties for `StartTransientUnit`: the sandbox of a game, without the display, the
    /// sound, the controllers and the GPU.
    pub(crate) fn properties(&self) -> Vec<(&'static str, Variant<'static>)> {
        let files: Vec<Bind> = self
            .files
            .iter()
            .map(|file| ((*file).to_owned(), installer_path(file), false, MS_REC))
            .chain(self.content_dir.map(bind))
            .collect();
        let mut properties = vec![
            ("Description", Variant::from("Hearth installation")),
            ("ExecStartEx", exec(self.program, &self.command)),
            ("Type", Variant::from("exec")),
            ("NotifyAccess", Variant::from("main")),
            ("KillSignal", Variant::from(INSTALLATION_KILL_SIGNAL)),
            ("TimeoutStopUSec", Variant::from(STOP_TIMEOUT_USEC)),
            ("Slice", Variant::from(SLICE)),
            ("CPUWeight", Variant::from(CPU_WEIGHT_IDLE)),
            ("IOSchedulingClass", Variant::from(IO_CLASS_IDLE)),
            ("OOMScoreAdjust", Variant::from(INSTALLATION_OOM_SCORE)),
            ("AddRef", Variant::from(true)),
            (
                "RuntimeDirectory",
                Variant::from(vec![self.unit.as_str().to_owned()]),
            ),
            ("BindReadOnlyPaths", Variant::from(files)),
        ];
        let mut written = vec![
            bind(self.staging_dir),
            bind(&self.paths.notify_socket()),
            bind_optional(JOURNAL_SOCKET),
            bind(&self.paths.unit_dir(self.unit)),
        ];
        if let Some(engine) = self.engine {
            properties.push((
                "CacheDirectory",
                Variant::from(vec![format!("{ENGINES_CACHE}/{engine}")]),
            ));
            written.push(bind(&self.paths.engine_cache_dir(engine)));
        }
        properties.push(("BindPaths", Variant::from(written)));
        properties.extend(confinement(self.address_families, self.paths));
        properties
    }
}

/// How a game unit ended, from its main process.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Exit {
    /// Status 0: normal exit, save written.
    Normal,
    /// Status 2: content unreadable or not recognized.
    ContentUnreadable,
    /// Status 4: GPU or EGL failed.
    GpuFailed,
    /// Status 6: Wayland connection lost, save written.
    DisplayLost,
    /// Status 7: the game ended with its save unwritten.
    SaveFailed,
    /// Any other status, or a signal.
    Crashed(Termination),
}

/// How the main process of a crashed unit terminated.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Termination {
    Status(i32),
    Signal(i32),
    /// No main process status was recorded.
    Unknown,
}

/// `si_code` values systemd reports in `ExecMainCode`.
const CLD_EXITED: i32 = 1;
const CLD_KILLED: i32 = 2;
const CLD_DUMPED: i32 = 3;

/// What `catatonit` makes of SIGTERM, 15, when it ends the program: 128 and its number.
const TERMINATED: i32 = 128 + 15;

impl Exit {
    /// Classifies a failed unit from its `ExecMainCode` and `ExecMainStatus`.
    pub(crate) fn of_main_process(code: i32, status: i32) -> Self {
        match (code, status) {
            (CLD_EXITED, 0) => Self::Normal,
            (CLD_EXITED, 2) => Self::ContentUnreadable,
            (CLD_EXITED, 4) => Self::GpuFailed,
            (CLD_EXITED, 6) => Self::DisplayLost,
            (CLD_EXITED, 7) => Self::SaveFailed,
            (CLD_EXITED, status) => Self::Crashed(Termination::Status(status)),
            (CLD_KILLED | CLD_DUMPED, signal) => Self::Crashed(Termination::Signal(signal)),
            _ => Self::Crashed(Termination::Unknown),
        }
    }

    /// Classifies the end of a program that knows nothing of the statuses above, and may end
    /// with any after a stop that was `asked` of it. One that SIGTERM ended was asked too,
    /// maybe by a shell that is gone.
    pub(crate) fn of_program(code: i32, status: i32, asked: bool) -> Self {
        match (code, status) {
            _ if asked => Self::Normal,
            (CLD_EXITED, 0 | TERMINATED) => Self::Normal,
            (CLD_EXITED, status) => Self::Crashed(Termination::Status(status)),
            _ => Self::of_main_process(code, status),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::{Engine, PlayerEngineDirs};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const PROFILE: &str = "936da01f9abd4d9d80c702af85c822a8";
    const GAME: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    #[test]
    fn generated_names_have_the_unit_form() {
        let unit = UnitName::generate();
        let name = unit.as_str();
        assert!(name.starts_with("hearth-game-"));
        assert!(name.ends_with(".service"));
        assert_eq!(name.len(), "hearth-game-".len() + 32 + ".service".len());
        assert_eq!(unit.to_string(), name);
        assert_eq!(UnitName::parse(name), Some(unit));
        assert_ne!(UnitName::generate(), UnitName::generate());
    }

    #[test]
    fn parse_rejects_other_names() {
        let uuid = "0123456789abcdef0123456789abcdef";
        for name in [
            "",
            "dbus.service",
            "hearth-game-.service",
            "hearth-game-nope.service",
            &format!("hearth-game-{uuid}"),
            &format!("{uuid}.service"),
            &format!("other-{uuid}.service"),
            &format!("hearth-game-{uuid}.socket"),
        ] {
            assert_eq!(UnitName::parse(name), None, "{name:?}");
        }
    }

    #[test]
    fn exit_statuses_are_classified() {
        assert_eq!(Exit::of_main_process(CLD_EXITED, 0), Exit::Normal);
        assert_eq!(
            Exit::of_main_process(CLD_EXITED, 2),
            Exit::ContentUnreadable
        );
        assert_eq!(Exit::of_main_process(CLD_EXITED, 4), Exit::GpuFailed);
        assert_eq!(Exit::of_main_process(CLD_EXITED, 6), Exit::DisplayLost);
        assert_eq!(Exit::of_main_process(CLD_EXITED, 7), Exit::SaveFailed);
    }

    #[test]
    fn other_statuses_are_crashes() {
        for status in [1, 3, 5, 8, 127, 255] {
            assert_eq!(
                Exit::of_main_process(CLD_EXITED, status),
                Exit::Crashed(Termination::Status(status))
            );
        }
    }

    #[test]
    fn signals_are_crashes_whatever_the_number() {
        for code in [CLD_KILLED, CLD_DUMPED] {
            for signal in [2, 4, 6, 9, 11] {
                assert_eq!(
                    Exit::of_main_process(code, signal),
                    Exit::Crashed(Termination::Signal(signal)),
                    "code {code}, signal {signal}"
                );
            }
        }
    }

    #[test]
    fn an_unknown_code_is_a_crash_without_cause() {
        for code in [0, 4, 5, 6, -1] {
            assert_eq!(
                Exit::of_main_process(code, 0),
                Exit::Crashed(Termination::Unknown),
                "code {code}"
            );
        }
    }

    struct Fixture {
        unit: UnitName,
        system: SystemId,
        paths: RuntimePaths,
        content: String,
        save_dir: String,
        drives: bool,
        control: Control,
        player: Option<PlayerEngine>,
    }

    impl Fixture {
        fn new() -> Self {
            Self {
                unit: UnitName::generate(),
                system: SystemId::Gba,
                paths: RuntimePaths::new(
                    "/run/user/1000".into(),
                    "/var/lib/hearth/.cache".into(),
                    "/var/lib/hearth".into(),
                ),
                content: "/games/a.gba".into(),
                save_dir: "/saves/a".into(),
                drives: false,
                control: Control::Game1,
                player: None,
            }
        }

        fn properties(
            &self,
        ) -> Result<Vec<(&'static str, Variant<'static>)>, Box<dyn std::error::Error>> {
            let plan = UnitPlan {
                unit: &self.unit,
                system: self.system,
                program: "/usr/bin/hearth-emu",
                command: vec!["/usr/bin/hearth-emu".to_owned(), "/games/a.gba".to_owned()],
                game: GAME.parse()?,
                profile: PROFILE.parse()?,
                engine: "hearth-emu",
                control: self.control,
                player: self.player.as_ref(),
                files: &self.content,
                save_dir: &self.save_dir,
                drives: self.drives,
                paths: &self.paths,
            };
            Ok(plan.properties())
        }
    }

    fn find<'a>(
        properties: &'a [(&'static str, Variant<'static>)],
        name: &str,
    ) -> Result<&'a Variant<'static>, String> {
        properties
            .iter()
            .find(|(property, _)| *property == name)
            .map(|(_, value)| value)
            .ok_or_else(|| format!("missing property {name}"))
    }

    #[test]
    fn property_names_are_unique() -> TestResult {
        let properties = Fixture::new().properties()?;
        let names: HashSet<_> = properties.iter().map(|(name, _)| *name).collect();
        assert_eq!(names.len(), properties.len());
        Ok(())
    }

    #[test]
    fn property_signatures_match_systemd() -> TestResult {
        let properties = Fixture::new().properties()?;
        let expected = [
            ("Description", "s"),
            ("ExecStartEx", "a(sasas)"),
            ("Type", "s"),
            ("NotifyAccess", "s"),
            ("KillMode", "s"),
            ("TimeoutStartUSec", "t"),
            ("TimeoutStopUSec", "t"),
            ("WatchdogSignal", "i"),
            ("Slice", "s"),
            ("After", "as"),
            ("AddRef", "b"),
            ("RuntimeDirectory", "as"),
            ("CacheDirectory", "as"),
            ("LogExtraFields", "aay"),
            ("Environment", "as"),
            ("PrivateUsers", "b"),
            ("PrivatePIDs", "s"),
            ("PrivateIPC", "b"),
            ("PrivateTmp", "b"),
            ("ProtectSystem", "s"),
            ("ProtectHome", "s"),
            ("PrivateDevices", "b"),
            ("PrivateNetwork", "b"),
            ("ProtectControlGroups", "b"),
            ("RestrictNamespaces", "t"),
            ("RestrictAddressFamilies", "(bas)"),
            ("TemporaryFileSystem", "a(ss)"),
            ("BindReadOnlyPaths", "a(ssbt)"),
            ("BindPaths", "a(ssbt)"),
            ("DeviceAllow", "a(ss)"),
        ];
        for (name, signature) in expected {
            let value = find(&properties, name)?;
            assert_eq!(value.value_signature().to_string(), signature, "{name}");
        }
        assert_eq!(properties.len(), expected.len());
        Ok(())
    }

    fn bind(path: &str) -> Variant<'static> {
        Variant::from((path.to_owned(), path.to_owned(), false, MS_REC))
    }

    fn elements<'a>(
        properties: &'a [(&'static str, Variant<'static>)],
        name: &str,
    ) -> Result<&'a [Variant<'static>], String> {
        match find(properties, name)? {
            Variant::Array(array) => Ok(array.inner()),
            other => Err(format!("{name} is not an array: {other:?}")),
        }
    }

    #[test]
    fn only_games_for_computers_create_other_sockets_than_local_ones() -> TestResult {
        for (system, families) in [
            (SystemId::Gba, &["AF_UNIX"][..]),
            (
                SystemId::Pc,
                &["AF_UNIX", "AF_NETLINK", "AF_INET", "AF_INET6"],
            ),
            (
                SystemId::Native,
                &["AF_UNIX", "AF_NETLINK", "AF_INET", "AF_INET6"],
            ),
        ] {
            let fixture = Fixture {
                system,
                ..Fixture::new()
            };
            let properties = fixture.properties()?;
            let families: Vec<_> = families.iter().map(|&family| family.to_owned()).collect();
            assert_eq!(
                find(&properties, "RestrictAddressFamilies")?,
                &Variant::from((true, families)),
                "{system}"
            );
            assert_eq!(find(&properties, "PrivateNetwork")?, &Variant::from(true));
        }
        Ok(())
    }

    #[test]
    fn exec_start_runs_the_command() -> TestResult {
        let properties = Fixture::new().properties()?;
        let command = vec!["/usr/bin/hearth-emu".to_owned(), "/games/a.gba".to_owned()];
        let expected = Variant::from(vec![(
            "/usr/bin/hearth-emu".to_owned(),
            command,
            vec!["no-env-expand".to_owned()],
        )]);
        assert_eq!(find(&properties, "ExecStartEx")?, &expected);
        Ok(())
    }

    #[test]
    fn environment_names_the_game_profile_engine_and_display() -> TestResult {
        let fixture = Fixture::new();
        let properties = fixture.properties()?;
        let expected = Variant::from(vec![
            format!(
                "WAYLAND_DISPLAY=/run/user/1000/hearth-games/{}.wayland",
                fixture.unit
            ),
            format!("HEARTH_GAME={GAME}"),
            format!("HEARTH_PROFILE={PROFILE}"),
            "HEARTH_ENGINE=hearth-emu".to_owned(),
        ]);
        assert_eq!(find(&properties, "Environment")?, &expected);
        Ok(())
    }

    #[test]
    fn bind_paths_hold_the_unit_sockets_and_directories() -> TestResult {
        let fixture = Fixture::new();
        let properties = fixture.properties()?;
        let binds = elements(&properties, "BindPaths")?;
        for expected in [
            format!("/run/user/1000/{}", fixture.unit),
            format!("/run/user/1000/hearth-games/{}.wayland", fixture.unit),
            "/saves/a".to_owned(),
            "/run/user/1000/systemd/notify".to_owned(),
            "/var/lib/hearth/.cache/hearth/engines/hearth-emu".to_owned(),
        ] {
            assert!(binds.contains(&bind(&expected)), "{expected} not bound");
        }
        let journal = Variant::from((
            JOURNAL_SOCKET.to_owned(),
            JOURNAL_SOCKET.to_owned(),
            true,
            MS_REC,
        ));
        assert!(binds.contains(&journal), "the journal socket is not bound");
        Ok(())
    }

    #[test]
    fn a_program_that_knows_nothing_of_hearth_has_an_init_and_no_way_to_answer() -> TestResult {
        let mut fixture = Fixture::new();
        fixture.control = Control::None;
        let properties = fixture.properties()?;
        let command = [
            "/usr/bin/catatonit",
            "--",
            "/usr/bin/hearth-emu",
            "/games/a.gba",
        ];
        let expected = Variant::from(vec![(
            "/usr/bin/catatonit".to_owned(),
            command.map(str::to_owned).to_vec(),
            vec!["no-env-expand".to_owned()],
        )]);
        assert_eq!(find(&properties, "ExecStartEx")?, &expected);
        assert_eq!(find(&properties, "Type")?, &Variant::from("exec"));
        assert_eq!(find(&properties, "NotifyAccess")?, &Variant::from("none"));
        let control = Variant::from("HEARTH_CONTROL=none");
        assert!(elements(&properties, "Environment")?.contains(&control));
        let notify = bind("/run/user/1000/systemd/notify");
        assert!(!elements(&properties, "BindPaths")?.contains(&notify));
        Ok(())
    }

    #[test]
    fn an_engine_of_the_player_reads_its_files_and_writes_its_data() -> TestResult {
        let dirs = PlayerEngineDirs {
            engines: "/var/lib/hearth/engines".into(),
            data: "/var/lib/hearth/engine-data".into(),
        };
        let manifest = "format = 1\nid = \"runner\"\nname = \"Runner\"\nsystems = [\"gba\"]\n\
                        exec = [\"{engine_dir}/run\"]\n";
        let engine = Engine::parse_player(manifest, &dirs, &[])?;
        let mut fixture = Fixture::new();
        fixture.player = engine.player().cloned();
        let properties = fixture.properties()?;
        assert_eq!(
            elements(&properties, "BindReadOnlyPaths")?,
            [bind("/games/a.gba"), bind("/var/lib/hearth/engines/runner")]
        );
        let data = bind("/var/lib/hearth/engine-data/runner");
        assert!(elements(&properties, "BindPaths")?.contains(&data));
        let families = PROGRAM_FAMILIES.iter().map(|&family| family.to_owned());
        assert_eq!(
            find(&properties, "RestrictAddressFamilies")?,
            &Variant::from((true, families.collect::<Vec<_>>()))
        );
        assert_eq!(find(&properties, "PrivateNetwork")?, &Variant::from(true));
        Ok(())
    }

    #[test]
    fn a_program_may_end_with_any_status_once_it_was_asked_to() {
        assert_eq!(Exit::of_program(CLD_EXITED, 143, true), Exit::Normal);
        assert_eq!(Exit::of_program(CLD_KILLED, 9, true), Exit::Normal);
        assert_eq!(Exit::of_program(CLD_EXITED, 0, false), Exit::Normal);
        assert_eq!(Exit::of_program(CLD_EXITED, 143, false), Exit::Normal);
        for status in [2, 4, 6, 7, 139] {
            assert_eq!(
                Exit::of_program(CLD_EXITED, status, false),
                Exit::Crashed(Termination::Status(status))
            );
        }
        assert_eq!(
            Exit::of_program(CLD_KILLED, 9, false),
            Exit::Crashed(Termination::Signal(9))
        );
    }

    #[test]
    fn content_is_bound_read_only_and_not_writable() -> TestResult {
        let properties = Fixture::new().properties()?;
        assert_eq!(
            elements(&properties, "BindReadOnlyPaths")?,
            [bind("/games/a.gba")]
        );
        assert!(!elements(&properties, "BindPaths")?.contains(&bind("/games/a.gba")));
        Ok(())
    }

    #[test]
    fn a_program_that_reads_the_drives_sees_them_where_recipes_say() -> TestResult {
        let mut fixture = Fixture::new();
        fixture.drives = true;
        let drives = (
            "/run/media".to_owned(),
            "/run/hearth/drives".to_owned(),
            false,
            MS_REC,
        );
        assert_eq!(
            elements(&fixture.properties()?, "BindReadOnlyPaths")?,
            [bind("/games/a.gba"), drives.into()]
        );
        Ok(())
    }

    #[test]
    fn runtime_directory_and_player_data_are_emptied_and_the_unit_owns_its_own() -> TestResult {
        let fixture = Fixture::new();
        let properties = fixture.properties()?;
        assert_eq!(
            find(&properties, "TemporaryFileSystem")?,
            &Variant::from(vec![
                ("/run".to_owned(), String::new()),
                ("/dev/shm".to_owned(), String::new()),
                ("/var".to_owned(), String::new()),
                ("/var/lib/hearth".to_owned(), String::new()),
                (
                    "/var/lib/hearth/.cache/hearth/engines".to_owned(),
                    String::new()
                ),
            ])
        );
        assert_eq!(
            find(&properties, "RuntimeDirectory")?,
            &Variant::from(vec![fixture.unit.to_string()])
        );
        Ok(())
    }

    #[test]
    fn cgroups_are_read_only_and_cannot_be_mounted_again() -> TestResult {
        const CLONE_NEWCGROUP: u64 = 0x0200_0000;
        let properties = Fixture::new().properties()?;
        assert_eq!(
            find(&properties, "ProtectControlGroups")?,
            &Variant::from(true)
        );
        let Variant::U64(allowed) = find(&properties, "RestrictNamespaces")? else {
            return Err("RestrictNamespaces is not a u64".into());
        };
        assert_eq!(allowed & CLONE_NEWCGROUP, 0);
        Ok(())
    }

    #[test]
    fn only_render_nodes_are_taken_from_the_gpu_directory() -> TestResult {
        let dir = tempfile::tempdir()?;
        for name in ["card0", "renderD129", "renderD128", "controlD64"] {
            fs::write(dir.path().join(name), b"")?;
        }
        fs::create_dir(dir.path().join("by-path"))?;
        let expected =
            ["renderD128", "renderD129"].map(|name| dir.path().join(name).display().to_string());
        assert_eq!(render_nodes(dir.path()), expected);
        assert!(render_nodes(&dir.path().join("absent")).is_empty());
        Ok(())
    }

    #[test]
    fn the_gpu_directory_is_not_bound_whole() -> TestResult {
        let properties = Fixture::new().properties()?;
        let whole = Variant::from((DRI_DIR.to_owned(), DRI_DIR.to_owned(), true, MS_REC));
        assert!(!elements(&properties, "BindPaths")?.contains(&whole));
        Ok(())
    }

    #[test]
    fn the_engine_cache_is_asked_of_systemd_by_a_relative_path() -> TestResult {
        let properties = Fixture::new().properties()?;
        assert_eq!(
            find(&properties, "CacheDirectory")?,
            &Variant::from(vec!["hearth/engines/hearth-emu".to_owned()])
        );
        Ok(())
    }

    #[test]
    fn the_engines_caches_are_emptied_wherever_the_cache_root_lies() -> TestResult {
        let mut fixture = Fixture::new();
        fixture.paths = RuntimePaths::new(
            "/run/user/1000".into(),
            "/srv/cache".into(),
            "/var/lib/hearth".into(),
        );
        let properties = fixture.properties()?;
        assert_eq!(
            find(&properties, "TemporaryFileSystem")?,
            &Variant::from(vec![
                ("/run".to_owned(), String::new()),
                ("/dev/shm".to_owned(), String::new()),
                ("/var".to_owned(), String::new()),
                ("/var/lib/hearth".to_owned(), String::new()),
                ("/srv/cache/hearth/engines".to_owned(), String::new()),
            ])
        );
        assert!(
            elements(&properties, "BindPaths")?
                .contains(&bind("/srv/cache/hearth/engines/hearth-emu"))
        );
        Ok(())
    }

    #[test]
    fn directories_must_lie_apart_from_the_sandbox_mounts() {
        let runtime_dir = "/run/user/1000";
        for apart in ["/var/lib/hearth", "/srv/hearth", "/runner", "/devices"] {
            assert!(is_apart(apart, runtime_dir), "{apart}");
        }
        for overlapping in [
            "",
            "/run",
            "/run/hearth",
            "/dev",
            "/dev/shm/x",
            "/proc",
            "/sys/fs",
        ] {
            assert!(!is_apart(overlapping, runtime_dir), "{overlapping}");
        }
        assert!(!is_apart("/home/player", "/home/player/run"));
        assert!(!is_apart("/home/player/run/x", "/home/player/run"));
    }

    #[test]
    fn runtime_paths_nest_under_the_runtime_directory() {
        let paths = RuntimePaths::new(
            "/run/user/1000".into(),
            "/var/lib/hearth/.cache".into(),
            "/var/lib/hearth".into(),
        );
        let unit = UnitName::generate();
        assert_eq!(paths.wayland_dir(), "/run/user/1000/hearth-games");
        assert_eq!(
            paths.control_socket(&unit),
            format!("/run/user/1000/{unit}/game.sock")
        );
    }
}
