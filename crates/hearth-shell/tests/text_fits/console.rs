//! A console without a screen: the real state and its controller, driven by the
//! inputs of a player and of the system.

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use cxx::UniquePtr;
use hearth_design::avatars;
use hearth_games::{ButtonMarks, Engines, SystemId};
use hearth_library::{
    DriveContents, FoundRecipe, Game, GameFiles, Interrupt, Parts, Place, Play, Profile,
    ProfileName, Save, Usage,
};
use hearth_recipe::{Kind, Recipe};
use hearth_shell::audio;
use hearth_shell::clock::{self, Date, Time};
use hearth_shell::controller::{Services, ShellController};
use hearth_shell::drives::{Drive, DriveId};
use hearth_shell::first_boot::Step;
use hearth_shell::importer::{Found, Report};
use hearth_shell::installation::Found as Installation;
use hearth_shell::language::Language;
use hearth_shell::library::Library;
use hearth_shell::settings::{Settings, UiScale};
use hearth_shell::sounds;
use hearth_shell::state::{
    Action, Configuration, Connection, ControllerBattery, ControllerEvent, Display, DisplayEvent,
    Identity, Input, ScanId, Shell, Volume,
};
use hearth_shell::storage;
use hearth_wireless::bluetooth::{self, Device};
use hearth_wireless::network::{
    Event, InvalidSsid, Network, NetworkId, Security, Signal, Ssid, State, Wifi, Wired, WiredLink,
};

/// The names the console is given, as long as they come.
pub const GAME: &str = "The Extraordinary Voyage of the Lantern Bearers: Return to the Drowned Kingdom of Aldermoor – Definitive Edition";
pub const OTHER_GAME: &str =
    "Rowan Court and the Seventeen Clockmakers of the Old Harbour District";
pub const CONTROLLER: &str = "Sony Interactive Entertainment DualSense Edge Wireless Controller";
pub const HEADPHONES: &str = "Bang & Olufsen Beoplay H100 Wireless Noise Cancelling Headphones";
pub const DISPLAY: &str = "Goldstar Company Ltd OLED65C3PLA Television in the Living Room";
pub const DRIVE: &str = "HOLIDAY BACKUP DRIVE OF THE WHOLE FAMILY 2027";
pub const ARCHIVE: &str = "every game of the attic, sorted and checked twice.hearth";
/// What a recipe calls a file of the player's.
pub const FILE: &str = "The main data file of your own copy, original edition";
/// As wide as 16 letters come.
pub const PROFILE: &str = "WWWWWWWWWWWWWWWW";

/// The `index`th profile: every other one has a name of its own.
pub fn profile(index: usize) -> Result<Profile, Box<dyn Error>> {
    Ok(Profile {
        id: format!("0000000000004000{:016x}", (8 << 60) | index).parse()?,
        name: if index.is_multiple_of(2) {
            ProfileName::Default(u32::try_from(index + 1)?)
        } else {
            ProfileName::Chosen(PROFILE.to_owned())
        },
        avatar: avatars::DEFAULT.to_owned(),
        created: SystemTime::UNIX_EPOCH,
    })
}

pub const NETWORK: &str = "The Old Harbour District Library";

/// A network of this kind, under [`NETWORK`].
pub fn network(
    security: Security,
    signal: Option<Signal>,
    known: bool,
) -> Result<Network, InvalidSsid> {
    let ssid = Ssid::new(NETWORK)?;
    Ok(Network {
        id: NetworkId { ssid, security },
        signal,
        known,
    })
}

/// Wi-Fi turned on, not connected.
pub fn wifi(networks: Vec<Network>) -> Wifi {
    Wifi {
        enabled: true,
        hardware_blocked: false,
        networks,
        connection: None,
        failure: None,
    }
}

/// Every engine manifest of `cores/`, and those of native programs and Windows games.
fn engines() -> Result<Engines, Box<dyn Error>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dir = tempfile::tempdir()?;
    for engine in ["native", "proton"] {
        fs::copy(
            root.join("image").join(engine).join("engine.toml"),
            dir.path().join(engine).with_extension("toml"),
        )?;
    }
    for entry in fs::read_dir(root.join("cores"))? {
        let core = entry?;
        let manifest = core.path().join("engine.toml");
        if manifest.exists() {
            let name = dir.path().join(core.file_name()).with_extension("toml");
            fs::copy(manifest, name)?;
        }
    }
    Ok(Engines::load(dir.path())?)
}

/// Game `index` of the console: long names, then short ones.
pub fn game(index: usize) -> Result<Game, Box<dyn Error>> {
    let title = match index {
        0 => GAME.to_owned(),
        1 => OTHER_GAME.to_owned(),
        _ => format!("Copper Tide {index}"),
    };
    Ok(Game {
        id: format!("{index:064x}").parse()?,
        // The console whose controller has the most buttons.
        system: SystemId::Ps1,
        title,
        place: Place::Console,
        files: Some(GameFiles {
            content: PathBuf::from(format!("/library/games/{index}/game.chd")),
            content_dir: None,
        }),
        installed: false,
        program: None,
        cover: None,
        size: 734_003_200 - index as u64,
        added: SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000),
        slow: index == 0,
    })
}

/// The same as [`game`], an app.
fn app(index: usize) -> Result<Game, Box<dyn Error>> {
    Ok(Game {
        system: SystemId::Native,
        program: Some(Kind::App),
        ..game(index)?
    })
}

/// The same as [`game`], a folder of a Windows game.
pub fn windows_game(index: usize) -> Result<Game, Box<dyn Error>> {
    Ok(Game {
        system: SystemId::Pc,
        ..game(index)?
    })
}

/// What the console holds: apps, then games.
fn titles(games: usize, apps: usize) -> Result<Vec<Game>, Box<dyn Error>> {
    let apps_first = (0..apps).map(app).chain((apps..apps + games).map(game));
    apps_first.collect()
}

/// The history of game `index`: the first two were played.
fn play(index: usize) -> Play {
    Play {
        favourite: false,
        play_time: Duration::from_secs(1234 * 3600 + 56 * 60),
        last_played: (index < 2)
            .then(|| SystemTime::UNIX_EPOCH + Duration::from_secs(1_726_000_000 - index as u64)),
    }
}

/// What the scan of a drive with long file names finds: games, one of them on the
/// console already, then files that are none.
pub fn found(scan: ScanId) -> Result<Arc<Found>, Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let (library, drive) = (dir.path().join("library"), dir.path().join("drive"));
    let library = hearth_library::Library::open(
        &library,
        &dir.path().join("catalog"),
        Path::new(hearth_library::DISC_READER),
    )?;
    fs::create_dir(&drive)?;
    let drive = [drive];
    let read = || -> Result<DriveContents, Box<dyn Error>> {
        let contents = library.scan(&drive, &[SystemId::Gba], &Interrupt::new(), |_| {})?;
        Ok(contents.ok_or("the scan was interrupted")?)
    };
    fs::write(drive[0].join(format!("{OTHER_GAME}.gba")), "known")?;
    library.import(&read()?.games, Place::Console, &Interrupt::new(), |_| {});
    for title in [GAME, "Copper Tide", "Moss Hollow", "Opal Ridge", "Quartz"] {
        fs::write(drive[0].join(format!("{title}.gba")), title)?;
    }
    for index in 0..9 {
        let name = format!("{index} {ARCHIVE}");
        fs::write(drive[0].join(name), "not a package")?;
    }
    Ok(Arc::new(Found {
        scan,
        contents: read()?,
    }))
}

/// What the scan of a drive finds that holds the folders of Windows games with long
/// names, those after the first for the first game of the console.
pub fn folders(scan: ScanId) -> Result<Arc<Found>, Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let library = hearth_library::Library::open(
        &dir.path().join("library"),
        &dir.path().join("catalog"),
        Path::new(hearth_library::DISC_READER),
    )?;
    // The least of a program with windows.
    let mut program = vec![0; 0x100];
    program[..2].copy_from_slice(b"MZ");
    program[0x3c] = 0x40;
    program[0x40..0x46].copy_from_slice(b"PE\0\0\x64\x86");
    program[0x40 + 92] = 2;
    let drive = dir.path().join("drive");
    for name in [OTHER_GAME, GAME] {
        let folder = drive.join(name);
        fs::create_dir_all(&folder)?;
        fs::write(folder.join("game.exe"), &program)?;
        fs::write(folder.join("data"), name)?;
    }
    let contents = library.scan(&[drive], &[SystemId::Pc], &Interrupt::new(), |_| {})?;
    let mut contents = contents.ok_or("the scan was interrupted")?;
    for find in contents.games.iter_mut().skip(1) {
        find.send_to(Some(windows_game(0)?.id));
    }
    Ok(Arc::new(Found { scan, contents }))
}

/// What the scan of a drive finds that holds a recipe alone, with long words: it
/// needs one file, which the drive has twice, and can do without another.
pub fn with_recipe(scan: ScanId) -> Result<Arc<Found>, Box<dyn Error>> {
    let recipe = format!(
        r#"
format = 1
id = "example-quest"
revision = 2
type = "app"
title = "{GAME}"
version = "2027.01.15-preview"
licence = "GPL-3.0-or-later"
sources = "https://quest.example/sources"
build = "modified"
builder = "{PROFILE}"
network = true
drives = true
exec = ["{{program}}/quest", "--name={{player}}", "{{file:original}}", "{{file:patch}}"]

[[download]]
url = "https://quest.example/quest.tar"
size = 98765432100
sha256 = "0000000000000000000000000000000000000000000000000000000000000000"
kind = "tar"
unpacked = 98765432100
from = "{NETWORK}"
licence = "MIT"
sources = "https://quest.example/library"

[[file]]
id = "original"
label = "{FILE}"
extensions = ["exa"]

[[file]]
id = "patch"
label = "Its patch"
extensions = ["pat"]
optional = true
"#
    );
    let drive = Path::new("/run/media/drive");
    let copies = vec![drive.join(ARCHIVE), drive.join(format!("2 {ARCHIVE}"))];
    let found = FoundRecipe {
        path: drive.join("quest.hearth-recipe"),
        digest: [0; 32],
        recipe: Recipe::parse(&recipe)?,
        parts: Parts {
            downloads: vec![vec![drive.join("quest.tar")]],
            offered: vec![copies, Vec::new()],
        },
    };
    Ok(Arc::new(Found {
        scan,
        contents: DriveContents {
            recipes: vec![found],
            ..DriveContents::default()
        },
    }))
}

/// The pictures of the profiles.
const AVATARS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../hearth-design/assets/avatars"
);

/// The device in sysfs of the controller `id`.
fn device(id: u32) -> PathBuf {
    PathBuf::from(format!("/sys/devices/{id}"))
}

pub struct Console {
    pub controller: UniquePtr<ShellController>,
    now: u64,
}

impl Console {
    /// A console with `games` games and two controllers, at home.
    pub fn new(games: usize, scale: UiScale) -> Result<Self, Box<dyn Error>> {
        Self::prepared(games, scale, |_| {})
    }

    /// A console without games, at `step` of the first boot.
    pub fn first_boot(step: Step, scale: UiScale) -> Result<Self, Box<dyn Error>> {
        Self::started(vec![], 1, scale, Some(Input::FirstBoot(step)), |_| {})
    }

    /// A console that started from the installation medium.
    pub fn installer(scale: UiScale) -> Result<Self, Box<dyn Error>> {
        let found = Input::Installer(Installation::Nothing);
        Self::started(vec![], 1, scale, Some(found), |_| {})
    }

    /// The same as [`Console::new`], with `profiles` profiles.
    pub fn with_profiles(
        games: usize,
        profiles: usize,
        scale: UiScale,
    ) -> Result<Self, Box<dyn Error>> {
        Self::started(titles(games, 0)?, profiles, scale, None, |_| {})
    }

    /// The same as [`Console::with_profiles`], with `apps` apps before the games.
    pub fn with_apps(
        apps: usize,
        games: usize,
        profiles: usize,
        scale: UiScale,
    ) -> Result<Self, Box<dyn Error>> {
        Self::started(titles(games, apps)?, profiles, scale, None, |_| {})
    }

    /// The same as [`Console::with_profiles`], its games for Windows.
    pub fn for_windows(
        games: usize,
        profiles: usize,
        scale: UiScale,
    ) -> Result<Self, Box<dyn Error>> {
        let games = (0..games).map(windows_game).collect::<Result<_, _>>()?;
        Self::started(games, profiles, scale, None, |_| {})
    }

    /// The same as [`Console::new`], its state `prepare`d.
    pub fn prepared(
        games: usize,
        scale: UiScale,
        prepare: impl FnOnce(&mut Shell),
    ) -> Result<Self, Box<dyn Error>> {
        Self::started(titles(games, 0)?, 1, scale, None, prepare)
    }

    fn started(
        games: Vec<Game>,
        profiles: usize,
        scale: UiScale,
        setup: Option<Input>,
        prepare: impl FnOnce(&mut Shell),
    ) -> Result<Self, Box<dyn Error>> {
        let ids = games.iter().map(|game| game.id);
        let history = ids.enumerate().map(|(index, id)| (id, play(index)));
        let history = history.collect();
        let mut settings = Settings::default();
        settings.preferences.ui_scale = scale;
        // Lists are at their place at once.
        settings.preferences.reduced_motion = true;
        let library = Library::playable(games, history, &engines()?);
        let mut shell = Shell::new(settings);
        shell.handle(0, Input::Language(language()));
        if let Some(setup) = setup {
            shell.handle(0, setup);
        }
        for (id, connection) in [(1, Connection::Bluetooth), (2, Connection::BuiltIn)] {
            for event in [
                ControllerEvent::Connected { id },
                ControllerEvent::Named {
                    id,
                    name: CONTROLLER.to_owned(),
                },
                ControllerEvent::Connection { id, connection },
                ControllerEvent::Device {
                    id,
                    syspath: device(id),
                },
                ControllerEvent::Player { id, number: id },
                ControllerEvent::Active { id },
                ControllerEvent::Done,
            ] {
                shell.handle(0, Input::Controller(event));
            }
        }
        let batteries = [1, 2].map(|id| ControllerBattery {
            syspath: device(id).join("power_supply/battery"),
            serial: String::new(),
            percent: 100,
        });
        shell.handle(0, Input::ControllerBatteries(batteries.to_vec()));
        let profiles = (0..profiles).map(profile).collect::<Result<Vec<_>, _>>()?;
        shell.handle(
            0,
            Input::LibraryOpened {
                library,
                current: profiles[0].id,
                profiles,
            },
        );
        shell.handle(0, Input::ScreenReady);
        prepare(&mut shell);
        // Nothing carries the effects out.
        let services = Services {
            supervisor: async_channel::unbounded().0,
            power: async_channel::unbounded().0,
            volume: audio::channel().0,
            sounds: sounds::channel().0,
            brightness: async_channel::unbounded().0,
            language: async_channel::unbounded().0,
            clock: async_channel::unbounded().0,
            importer: async_channel::unbounded().0,
            storage: async_channel::unbounded().0,
            transfers: async_channel::unbounded().0,
            recipes: async_channel::unbounded().0,
            updates: async_channel::unbounded().0,
            installer: async_channel::unbounded().0,
            bluetooth: async_channel::unbounded().0,
            network: async_channel::unbounded().0,
        };
        let mut console = Self {
            controller: ShellController::create(shell, services, AVATARS.into()),
            now: 10_000,
        };
        // The controllers are no longer waited for.
        console.input(Input::Tick);
        console.input(Input::Recovered(None));
        console.input(Input::Foreground(None));
        console.input(Input::SleepAvailable(true));
        console.input(Input::Volume(Some(Volume {
            percent: 100,
            muted: true,
        })));
        console.input(Input::Brightness(Some(100)));
        console.input(Input::Marks(ButtonMarks::Unknown));
        console.input(Input::TimeZone(
            "America/Argentina/ComodRivadavia".to_owned(),
        ));
        Ok(console)
    }

    pub fn input(&mut self, input: Input) {
        self.now += 1000;
        let now = self.now;
        self.controller.pin_mut().handle(now, input);
    }

    pub fn press(&mut self, action: Action) {
        self.now += 1000;
        let now = self.now;
        let mut controller = self.controller.pin_mut();
        controller.as_mut().handle(now, Input::Pressed(action));
        controller.handle(now, Input::Released(action));
    }

    pub fn presses(&mut self, actions: &[Action]) {
        for &action in actions {
            self.press(action);
        }
    }

    /// The controllers go, and do not come back.
    pub fn lose_controllers(&mut self) {
        for id in [1, 2] {
            self.input(Input::Controller(ControllerEvent::Removed { id }));
        }
        self.input(Input::Controller(ControllerEvent::Done));
    }

    /// Connects a television beside the console's own panel.
    pub fn connect_display(&mut self) {
        let displays = [
            Display {
                id: 1,
                connector: "eDP-1".to_owned(),
                built_in: true,
                identity: None,
            },
            Display {
                id: 2,
                connector: "HDMI-A-1".to_owned(),
                built_in: false,
                identity: Some(Identity {
                    make: String::new(),
                    model: DISPLAY.to_owned(),
                    serial: String::new(),
                }),
            },
        ];
        for display in displays {
            let id = display.id;
            self.input(Input::Display(DisplayEvent::Connected(display)));
            self.input(Input::Display(DisplayEvent::Configured {
                serial: id,
                configuration: Configuration {
                    enabled: vec![id],
                    primary: Some(id),
                },
            }));
        }
    }

    /// Plays the first game of the recent row.
    pub fn play(&mut self) {
        let unit = "game".to_owned();
        self.press(Action::Accept);
        self.input(Input::GameStarted {
            instance: unit.clone(),
        });
        self.input(Input::GameMapped(unit.clone()));
        self.input(Input::Foreground(Some(unit)));
    }

    /// Plays it, then leaves it for home.
    pub fn suspend(&mut self) {
        self.play();
        self.press(Action::Guide);
        self.input(Input::Foreground(None));
    }

    /// Opens the section of what fills the storage, which holds `saves`.
    pub fn open_storage(&mut self, saves: Vec<Save>, free: u64) {
        self.presses(&[Action::Down, Action::Right, Action::Accept]);
        self.presses(&[Action::Down; 3]);
        self.input(Input::Storage(storage::Report::Measured(Some(Usage {
            saves,
            free,
            total: 512_000_000_000,
        }))));
    }

    /// Gives it a network port and an adapter for these networks.
    pub fn networks(&mut self, wifi: Wifi) {
        self.cable(Some(wifi));
    }

    /// Connects it by cable to a network whose time its clock follows.
    pub fn follow_network_time(&mut self) {
        self.cable(None);
        self.input(Input::NetworkTime(true));
    }

    fn cable(&mut self, wifi: Option<Wifi>) {
        let wired = Some(Wired {
            enabled: true,
            link: WiredLink::Connected,
        });
        self.input(Input::Network(Event::State(Some(State { wifi, wired }))));
    }

    /// Opens the rows of Settings > Network, on the first network.
    pub fn open_networks(&mut self) {
        self.presses(&[Action::Down, Action::Right, Action::Accept]);
        self.presses(&[Action::Down; 3]);
        self.press(Action::Right);
        // Past Airplane mode, Wired connection and Wi-Fi.
        self.presses(&[Action::Down; 3]);
    }

    /// Gives it a Bluetooth adapter, with which these devices are paired.
    pub fn bluetooth(&mut self, paired: Vec<Device>) {
        for event in [
            bluetooth::Event::Adapter(bluetooth::Adapter::On),
            bluetooth::Event::Paired(paired),
        ] {
            self.input(Input::Bluetooth(event));
        }
    }

    /// Opens the rows of Settings > Controllers, on the first controller.
    pub fn open_controllers(&mut self) {
        self.presses(&[Action::Down, Action::Right, Action::Accept]);
        self.presses(&[Action::Down; 2]);
        self.press(Action::Right);
    }

    /// Opens the rows of Settings > Controllers, on Change player order.
    pub fn open_order_row(&mut self) {
        self.open_controllers();
        // Past the two controllers, Confirm button, Buttons in games and
        // Vibration.
        self.presses(&[Action::Down; 5]);
    }

    /// Opens the rows of Settings > Controllers, on Pair a controller.
    pub fn open_pairing_row(&mut self) {
        self.open_order_row();
        self.press(Action::Down);
    }

    /// Opens the rows of Settings > Sound, on Pair headphones.
    pub fn open_headphones_row(&mut self) {
        self.presses(&[Action::Down, Action::Right, Action::Accept]);
        self.press(Action::Down);
        self.press(Action::Right);
        // Past Volume and Interface sounds.
        self.presses(&[Action::Down; 2]);
    }

    pub fn plug(&mut self, drives: u32) {
        let drives = (1..=drives).map(|id| Drive {
            id: DriveId(id),
            label: (id != 2).then(|| DRIVE.to_owned()),
            size: 2_000_398_934_016,
            mounts: vec![PathBuf::from("/run/media/drive")],
            plugged_in: true,
        });
        self.input(Input::Drives(drives.collect()));
    }

    pub fn import(&mut self, report: Report) {
        self.input(Input::Import(report));
    }

    /// Lists the time zones, at noon on the longest date.
    pub fn read_clock(&mut self) -> Result<(), Box<dyn Error>> {
        self.input(Input::TimeZones(clock::time_zones(language())?));
        self.input(Input::Clock {
            date: Date {
                year: 2028,
                month: 9,
                day: 28,
            },
            time: Time {
                hour: 12,
                minute: 58,
            },
        });
        Ok(())
    }
}

/// The language of the process.
pub fn language() -> Language {
    let locale = std::env::var("LC_ALL").unwrap_or_default();
    Language::all()
        .find(|language| locale.starts_with(language.locale()))
        .unwrap_or_default()
}
