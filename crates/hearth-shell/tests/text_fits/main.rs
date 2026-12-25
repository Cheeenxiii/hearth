//! Every text of the interface fits its frame (`docs/design/design-system.md`,
//! "Room for text"): the views of the shell, over its real state, at each
//! interface size and in each language, laid out at the sizes of screens the
//! design targets, with names as long as they come. `check.qml` measures them; no
//! picture is drawn.

mod console;

use std::collections::BTreeMap;
use std::error::Error;
use std::path::Path;
use std::pin::Pin;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use cxx::UniquePtr;
use cxx_qt::QObject;
use cxx_qt::casting::Upcast;
use cxx_qt_lib::{
    QGuiApplication, QMap, QMapPair_QString_QVariant, QObjectMutPtr, QQmlApplicationEngine,
    QString, QStringList, QUrl, QVariant,
};
use hearth_design::avatars::COLLECTIONS;
use hearth_design::text_entry::{self, Charset, Kind, Limit, Phase, Request};
use hearth_games::{Exit, GameId, SaveError, Termination};
use hearth_library::{
    Addition, Additions, Carrier, DISC_READER, FromGame, Game, GamesDrive, GamesDriveId, Hold,
    ImportEnd, ImportReport, InstallSizes, Interruption, KnownProgram, Library, MAX_PROFILES, Need,
    NotImported, Place, PreviousVersion, Prospect, Reason, STORAGE_RESERVE, Save, Transfer,
    TransferFailure, TransferProgress, TransferRequest,
};
use hearth_shell::controller::ShellController;
use hearth_shell::drives::{DriveId, GamesDrives, GamesPartition};
use hearth_shell::first_boot::Step;
use hearth_shell::importer::Report;
use hearth_shell::installation::{self, Disk};
use hearth_shell::language::Language;
use hearth_shell::recipes::{self, Find};
use hearth_shell::settings::UiScale;
use hearth_shell::state::{
    Action, Battery, Charge, Connection, ControllerEvent, Discs, Input, Level, LevelKey,
    PowerRequest, ScanId, SoundOutput, TestAxis, TestEvent, TextSubject, TransferEvent,
    TransferRun, TransferStep, TransferStopped, Warning,
};
use hearth_shell::storage::{self, DriveReport};
use hearth_shell::updates;

use hearth_wireless::bluetooth::{self, Code, Device, DeviceId, Event, Failure};
use hearth_wireless::network::{self, Link, NetworkId, Security, Signal, Wifi};

use console::{
    ARCHIVE, CONTROLLER, Console, DISPLAY, DRIVE, FILE, GAME, HEADPHONES, NETWORK, OTHER_GAME,
    PROFILE, folders, found, network, wifi, windows_game, with_recipe,
};

const CHECK: &str = include_str!("check.qml");
/// Which of `UiScale::ALL` a process checks.
const SCALE: &str = "TEXT_FITS_SCALE";
/// The panel of a handheld, 4:3, 16:9, 21:9 and a television.
const SIZES: [&str; 5] = [
    "1280x800",
    "1024x768",
    "1920x1080",
    "2560x1080",
    "3840x2160",
];
/// The model of a disk, in place of a name.
const DISK: &str = "Western Digital WD_BLACK SN850X NVMe Solid State Drive";
/// What a text may be cut short in: names that the interface does not choose.
const NAMES: [&str; 11] = [
    GAME, OTHER_GAME, CONTROLLER, HEADPHONES, DISPLAY, DRIVE, ARCHIVE, DISK, NETWORK, PROFILE, FILE,
];
/// The most slots before the Library tile.
const ROW_SLOTS: usize = 12;
/// The entries of quick access over a game, on a console with every one.
const MENU_ENTRIES: usize = 7;
/// As many as play a game together.
const PLAYERS: u32 = 4;
const CONTROLLER_BUTTONS: usize = 12;
/// Those at the left of its drawing.
const LEFT_BUTTONS: usize = 4;
/// The version that an update brings.
const VERSION: &str = "2027.12.28.1234";

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// Qt has one language and one application in a process: each language has its own,
/// and each interface size, to share the processors. It also has to stay on the first
/// thread of the process, where the harness of Rust runs no test, so this program is its own.
fn main() -> Result<()> {
    match std::env::var(SCALE) {
        Ok(scale) => fits_at(UiScale::ALL[scale.parse::<usize>()?]),
        Err(_) => fits_at_every_scale(),
    }
}

fn fits_at_every_scale() -> Result<()> {
    let checks = Language::all()
        .flat_map(|language| (0..UiScale::ALL.len()).map(move |scale| (language, scale)));
    let checks = checks.map(|(language, scale)| {
        let check = Command::new(std::env::current_exe()?)
            .env("LC_ALL", format!("{}.UTF-8", language.locale()))
            .env(SCALE, scale.to_string())
            .env("QT_QPA_PLATFORM", "offscreen")
            .env("QT_FORCE_STDERR_LOGGING", "1")
            .spawn()?;
        Ok((language, scale, check))
    });
    let mut fits = true;
    for (language, scale, mut check) in checks.collect::<Result<Vec<_>>>()? {
        let status = check.wait()?;
        let factor = UiScale::ALL[scale].factor();
        println!("{} at x{factor:.2}: {status}", language.locale());
        fits &= status.success();
    }
    if !fits {
        return Err("a check failed, as listed above".into());
    }
    Ok(())
}

fn fits_at(scale: UiScale) -> Result<()> {
    hearth_shell::bridge::init();
    let dir = tempfile::tempdir()?;
    let mut check = Check::new(dir.path())?;
    home(&mut check, scale)?;
    settings(&mut check, scale)?;
    networks(&mut check, scale)?;
    controllers(&mut check, scale)?;
    devices(&mut check, scale)?;
    headphones(&mut check, scale)?;
    airplane_mode(&mut check, scale)?;
    system_update(&mut check, scale)?;
    options(&mut check, scale)?;
    additions(&mut check, scale)?;
    apps(&mut check, scale)?;
    profiles(&mut check, scale)?;
    quick_access(&mut check, scale)?;
    importing(&mut check, scale)?;
    updates_of_games(&mut check, scale)?;
    recipes(&mut check, scale)?;
    downloads(&mut check, scale)?;
    questions(&mut check, scale)?;
    installer(&mut check, scale)?;
    first_boots(&mut check, scale)?;
    text(&mut check, scale)?;
    program_keyboard(&mut check, scale)?;
    notices(&mut check, scale)?;
    no_controller(&mut check, scale)?;
    if check.faults > 0 {
        return Err(format!("{} texts do not fit", check.faults).into());
    }
    Ok(())
}

struct Check {
    app: UniquePtr<QGuiApplication>,
    page: QUrl,
    faults: i32,
}

impl Check {
    /// The engine takes the translation from `i18n`, beside its page.
    fn new(dir: &Path) -> Result<Self> {
        let page = dir.join("check.qml");
        std::fs::write(&page, CHECK)?;
        let language = console::language();
        let translations = dir.join("i18n");
        std::fs::create_dir(&translations)?;
        std::fs::write(
            translations.join(format!("qml_{}.qm", language.locale())),
            language.translation(),
        )?;
        let page = page.to_str().ok_or("the directory is not UTF-8")?;
        Ok(Self {
            app: QGuiApplication::new(),
            page: QUrl::from_local_file(&page.into()),
            faults: 0,
        })
    }

    /// Lays out one view of the console as it is now, in which `shows`, a component,
    /// is to show.
    fn view(&mut self, console: &mut Console, view: &str, shows: &str, scene: &str) {
        let list = |texts: &[&str]| {
            let texts: Vec<_> = texts.iter().map(|&text| QString::from(text)).collect();
            QVariant::from(&QStringList::from(&cxx_qt_lib::QList::from(texts)))
        };
        let mut properties = QMap::<QMapPair_QString_QVariant>::default();
        for (name, value) in [
            (
                "shell",
                QVariant::from(&object(console.controller.pin_mut())),
            ),
            ("view", QVariant::from(&QString::from(view))),
            ("shows", QVariant::from(&QString::from(shows))),
            ("scene", QVariant::from(&QString::from(scene))),
            ("sizes", list(&SIZES)),
            ("names", list(&NAMES)),
        ] {
            properties.insert(name.into(), value);
        }
        let mut engine = QQmlApplicationEngine::new();
        let mut engine = engine.pin_mut();
        engine.as_mut().set_initial_properties(&properties);
        engine
            .as_mut()
            .on_object_creation_failed(|_, url| panic!("{url} did not load"))
            .release();
        engine.load(&self.page);
        self.faults += self.app.pin_mut().exec();
    }

    fn home(&mut self, console: &mut Console, shows: &str, scene: &str) {
        self.view(console, "HomeScreen", shows, scene);
    }

    fn menu(&mut self, console: &mut Console, shows: &str, scene: &str) {
        self.view(console, "QuickAccess", shows, scene);
    }

    fn companion(&mut self, console: &mut Console, scene: &str) {
        self.view(console, "Companion", "Companion", scene);
    }

    /// The companion of home with a title focused, whose art must show.
    fn companion_title(&mut self, console: &mut Console, scene: &str) {
        self.view(console, "Companion", "GameTile", scene);
    }
}

/// The controller as QML takes it.
fn object(controller: Pin<&mut ShellController>) -> QObjectMutPtr {
    let model: Pin<&mut hearth_shell::bridge::controller::ffi::QAbstractListModel> =
        controller.upcast_pin();
    let object: Pin<&mut QObject> = model.upcast_pin();
    // SAFETY: the only engine that gets it goes before the console does, and uses it
    // while the console runs nothing else.
    #[allow(unsafe_code)]
    unsafe {
        QObjectMutPtr::from_raw(std::ptr::from_mut(object.get_unchecked_mut()))
    }
}

fn home(check: &mut Check, scale: UiScale) -> Result<()> {
    let mut console = Console::new(0, scale)?;
    check.home(&mut console, "RecentView", "home without a game");
    check.companion(&mut console, "companion with the clock");

    let mut console = Console::new(3, scale)?;
    check.home(&mut console, "RecentView", "home");
    check.companion_title(&mut console, "companion with a game played");
    console.presses(&[Action::Right; 2]);
    check.companion(&mut console, "companion with a game never played");
    console.press(Action::Down);
    check.home(&mut console, "RecentView", "home on Add");
    console.press(Action::Right);
    check.home(&mut console, "RecentView", "home on Settings");

    let mut console = Console::new(ROW_SLOTS + 3, scale)?;
    console.presses(&[Action::Right; ROW_SLOTS]);
    check.home(&mut console, "RecentView", "home on the Library tile");
    console.press(Action::Accept);
    check.home(&mut console, "LibraryView", "library");
    // The last game has the longest name.
    console.presses(&[Action::Down; ROW_SLOTS]);
    console.presses(&[Action::Right; ROW_SLOTS]);
    check.home(&mut console, "LibraryView", "library on a long name");
    // Its hints are longer once it is paused. Home shows then.
    console.suspend();
    console.presses(&[Action::Right; ROW_SLOTS]);
    console.press(Action::Accept);
    console.presses(&[Action::Down; ROW_SLOTS]);
    console.presses(&[Action::Right; ROW_SLOTS]);
    check.home(&mut console, "LibraryView", "library on a paused game");

    let mut console = Console::new(3, scale)?;
    console.press(Action::Accept);
    console.input(Input::Tick);
    check.home(&mut console, "Spinner", "a launch that B cancels");
    let mut console = Console::new(3, scale)?;
    console.play();
    check.companion(&mut console, "companion during a game");
    let mut console = Console::new(3, scale)?;
    console.suspend();
    check.home(&mut console, "RecentView", "home with a paused game");
    console.presses(&[Action::Right, Action::Accept]);
    check.home(
        &mut console,
        "ConfirmDialog",
        "closing a game to play another",
    );
    Ok(())
}

fn settings(check: &mut Check, scale: UiScale) -> Result<()> {
    let mut console = Console::new(1, scale)?;
    console.connect_display();
    console.presses(&[Action::Down, Action::Right, Action::Accept]);
    let sections = [
        ("Display", 9),
        ("Sound", 2),
        ("Controllers", 6),
        ("Storage", 1),
        ("Language and region", 5),
        ("System", 3),
    ];
    for (index, (section, rows)) in sections.into_iter().enumerate() {
        check.home(
            &mut console,
            "SettingsView",
            &format!("settings, {section}"),
        );
        console.press(Action::Right);
        for row in 0..rows {
            check.home(
                &mut console,
                "SettingsView",
                &format!("settings, {section}, row {row}"),
            );
            // On the last row of all, the page it opens.
            console.press(Action::Down);
        }
        if index + 1 < sections.len() {
            console.presses(&[Action::Back, Action::Down]);
        }
    }
    console.press(Action::Accept);
    check.home(&mut console, "FactoryResetStage", "settings, factory reset");
    console.presses(&[Action::Down, Action::Accept]);
    check.home(&mut console, "ResetDialog", "confirming the factory reset");
    console.presses(&[Action::Back, Action::Back, Action::Up, Action::Accept]);
    check.home(&mut console, "AboutPage", "settings, About");
    region(check, scale)?;
    storage(check, scale)?;
    games_drives(check, scale)
}

/// Settings > Storage, its pages and the dialog about a save.
fn storage(check: &mut Check, scale: UiScale) -> Result<()> {
    let save = |player, title: Option<&str>| -> Result<Save> {
        Ok(Save {
            profile: console::profile(player)?.id,
            game: GameId::from_digest([0xff; 32]),
            title: title.map(Into::into),
            installed: false,
            size: 888_800_000,
            written: SystemTime::UNIX_EPOCH,
        })
    };
    for (scene, free) in [
        ("with room", 300_000_000_000),
        ("almost full", 1_900_000_000),
        ("full", 0),
    ] {
        let mut console = Console::new(3, scale)?;
        console.open_storage(vec![save(0, Some(GAME))?], free);
        check.home(
            &mut console,
            "SettingsView",
            &format!("settings, a storage {scene}"),
        );
    }
    let mut console = Console::new(0, scale)?;
    console.open_storage(Vec::new(), 300_000_000_000);
    check.home(
        &mut console,
        "SettingsView",
        "settings, a storage without a game",
    );

    let mut console = Console::new(3, scale)?;
    console.suspend();
    console.open_storage(Vec::new(), 300_000_000_000);
    console.presses(&[Action::Right, Action::Accept]);
    check.home(
        &mut console,
        "ChoicePage",
        "the games that fill the storage, one of them open",
    );
    console.press(Action::Accept);
    check.view(
        &mut console,
        "NoticeLayer",
        "NoticeLayer",
        "notice of a game to close before it is removed",
    );
    let mut many = Console::new(500, scale)?;
    many.open_storage(Vec::new(), 300_000_000_000);
    many.presses(&[Action::Right, Action::Accept]);
    many.presses(&[Action::Down; 40]);
    check.home(&mut many, "ChoicePage", "hundreds of games, scrolled");
    console.input(Input::Storage(storage::Report::SaveNotDeleted));
    check.view(
        &mut console,
        "NoticeLayer",
        "NoticeLayer",
        "notice of a save that is not deleted",
    );
    console.presses(&[Action::Down, Action::Accept]);
    check.home(
        &mut console,
        "RemoveGameDialog",
        "removing a game from the storage",
    );

    for profiles in [1, 2] {
        let mut console = Console::with_profiles(3, profiles, scale)?;
        let saves = vec![save(0, Some(GAME))?, save(profiles - 1, None)?];
        console.open_storage(saves, 300_000_000_000);
        console.presses(&[Action::Right, Action::Down]);
        console.press(Action::Accept);
        check.home(
            &mut console,
            "ChoicePage",
            &format!("the saves without a game, {profiles} profiles"),
        );
        console.press(Action::Accept);
        check.home(
            &mut console,
            "DeleteSaveDialog",
            &format!("deleting a save, {profiles} profiles"),
        );
    }
    Ok(())
}

/// The drives for games in Settings > Storage, their pages and their dialogs.
fn games_drives(check: &mut Check, scale: UiScale) -> Result<()> {
    let id = GamesDriveId::from_bytes([1; 16]);
    let drive = |report| Input::Storage(storage::Report::Drive(report));
    let known = |connected| {
        drive(DriveReport::Known(vec![GamesDrive {
            id,
            model: DISK.into(),
            size: 2_000_398_934_016,
            connected,
        }]))
    };
    let partition = |id, disk: &str| GamesPartition {
        id,
        at: Some("/run/media/games".into()),
        is_damaged: false,
        disk: disk.into(),
        is_removable: true,
    };
    let disk = |name: &str| Disk {
        name: name.into(),
        model: Some(DISK.into()),
        size: 2_000_398_934_016,
        drive: String::new(),
    };
    let found = |partitions| {
        Input::GamesDrives(GamesDrives {
            partitions,
            disks: vec![disk("sda"), disk("sdb")],
        })
    };
    let open = || -> Result<Console> {
        let mut console = Console::new(1, scale)?;
        console.input(known(false));
        console.input(found(vec![partition(id, "sda")]));
        console.input(known(true));
        console.input(drive(DriveReport::Connected {
            id,
            games: vec![Game {
                place: Place::Drive(id),
                ..console::game(1)?
            }],
        }));
        Ok(console)
    };

    let mut console = open()?;
    console.input(Input::Import(Report::FreeSpace(vec![
        (Place::Console, 300_000_000_000),
        (Place::Drive(id), 1_900_000_000_000),
    ])));
    console.open_storage(Vec::new(), 300_000_000_000);
    console.press(Action::Right);
    for row in ["new games", "a drive", "a disk"] {
        console.press(Action::Down);
        check.home(&mut console, "SettingsView", &format!("settings, {row}"));
    }
    console.press(Action::Accept);
    check.home(&mut console, "PrepareDriveDialog", "erasing a drive");
    console.presses(&[Action::Right, Action::Accept]);
    check.home(&mut console, "SettingsView", "settings, a disk prepared");
    console.presses(&[Action::Up, Action::Accept]);
    check.home(&mut console, "ChoicePage", "the page of a drive");
    console.input(found(Vec::new()));
    console.input(known(false));
    check.home(&mut console, "ChoicePage", "the page of a drive away");
    console.press(Action::Accept);
    check.home(&mut console, "ForgetDriveDialog", "forgetting a drive");
    console.press(Action::Back);
    console.input(found(vec![GamesPartition {
        at: None,
        is_damaged: true,
        ..partition(id, "sda")
    }]));
    check.home(&mut console, "ChoicePage", "the page of a damaged drive");
    console.press(Action::Back);
    check.home(&mut console, "SettingsView", "settings, a damaged drive");

    let mut console = Console::new(1, scale)?;
    let other = GamesDriveId::from_bytes([2; 16]);
    console.input(found(vec![partition(other, "sda")]));
    console.open_storage(Vec::new(), 300_000_000_000);
    console.presses(&[Action::Right, Action::Down, Action::Accept]);
    check.home(
        &mut console,
        "PrepareDriveDialog",
        "erasing the drive of another console",
    );

    for (scene, report) in [
        ("not prepared", DriveReport::NotPrepared),
        ("ejected", DriveReport::Ejected),
        ("not ejected", DriveReport::NotEjected(id)),
        ("not forgotten", DriveReport::NotForgotten),
        ("unreadable", DriveReport::Unreadable(id)),
    ] {
        let mut console = Console::new(1, scale)?;
        console.input(known(false));
        console.input(found(vec![partition(id, "sda")]));
        console.input(drive(report));
        check.view(
            &mut console,
            "NoticeLayer",
            "NoticeLayer",
            &format!("notice of a drive {scene}"),
        );
    }
    let mut console = open()?;
    console.input(found(Vec::new()));
    console.input(known(false));
    console.presses(&[Action::Right, Action::Accept]);
    check.view(
        &mut console,
        "NoticeLayer",
        "NoticeLayer",
        "notice of a game whose drive is away",
    );
    Ok(())
}

/// Settings > System > System update, from a drive without any to an end.
fn system_update(check: &mut Check, scale: UiScale) -> Result<()> {
    let version = || VERSION.to_owned();
    let found = || updates::Report::Found {
        drive: DriveId(1),
        version: version(),
        directory: "/run/media/drive".into(),
    };
    let open = || -> Result<Console> {
        let mut console = Console::new(1, scale)?;
        console.presses(&[Action::Down, Action::Right, Action::Accept]);
        console.presses(&[Action::Down; 5]);
        console.presses(&[Action::Right, Action::Accept]);
        console.plug(1);
        Ok(console)
    };
    let mut console = open()?;
    // Nothing to focus there, nor while the update is applied.
    check.home(&mut console, "UiText", "system update, no update");
    console.input(Input::Update(updates::Report::Untrusted(DriveId(1))));
    check.home(&mut console, "UiText", "system update, a damaged one");

    let mut console = open()?;
    console.input(Input::Update(found()));
    check.home(&mut console, "UpdateStage", "the update found");
    refuse_without_charger(check, &mut console, "UpdateStage", "the update found");
    console.press(Action::Accept);
    console.input(Input::Update(updates::Report::Applying {
        version: version(),
        directory: Some("/run/media/drive".into()),
        progress: 100,
    }));
    check.home(&mut console, "ProgressBar", "the update being applied");
    console.input(Input::Update(updates::Report::Ready { version: version() }));
    check.home(&mut console, "UpdateStage", "the update ready");
    console.presses(&[Action::Back, Action::Down, Action::Down, Action::Accept]);
    check.home(
        &mut console,
        "FactoryResetStage",
        "factory reset with an update ready",
    );

    for failure in [updates::Failure::Damaged, updates::Failure::NotWritten] {
        let mut console = open()?;
        console.input(Input::Update(found()));
        console.press(Action::Accept);
        console.input(Input::Update(updates::Report::Stopped(failure)));
        check.home(
            &mut console,
            "UpdateStage",
            &format!("an update that stopped, {failure:?}"),
        );
    }

    // Online, from the look to the end of a download.
    let looks = |answer: Option<updates::Online>| -> Result<Console> {
        let mut console = open()?;
        console.input(cable());
        if let Some(answer) = answer {
            console.input(Input::Update(updates::Report::Online(answer)));
        }
        Ok(console)
    };
    for answer in [
        None,
        Some(updates::Online::UpToDate),
        Some(updates::Online::Unanswered),
    ] {
        let what = format!("the look for an update online, {answer:?}");
        check.home(&mut looks(answer)?, "UiText", &what);
    }
    let mut console = looks(Some(updates::Online::Newer(version())))?;
    check.home(&mut console, "UpdateStage", "the update online");
    console.press(Action::Accept);
    check.home(&mut console, "ProgressBar", "the update being downloaded");
    let stopped = updates::Report::Stopped(updates::Failure::NotWritten);
    console.input(Input::Update(stopped));
    check.home(&mut console, "UpdateStage", "a download that stopped");
    console.presses(&[Action::Accept, Action::Down]);
    check.home(
        &mut console,
        "SettingsView",
        "settings, looking for updates",
    );
    Ok(())
}

/// A network cable, plugged in.
fn cable() -> Input {
    Input::Network(network::Event::State(Some(network::State {
        wifi: None,
        wired: Some(network::Wired {
            enabled: true,
            link: network::WiredLink::Connected,
        }),
    })))
}

/// The pages of Settings > Language and region.
fn region(check: &mut Check, scale: UiScale) -> Result<()> {
    let mut console = Console::new(1, scale)?;
    console.presses(&[Action::Down, Action::Right, Action::Accept]);
    console.presses(&[Action::Down; 4]);
    console.presses(&[Action::Right, Action::Accept]);
    check.home(&mut console, "ChoicePage", "settings, languages");
    console.presses(&[Action::Back, Action::Down, Action::Down, Action::Accept]);
    console.read_clock()?;
    check.home(
        &mut console,
        "TimeZonePages",
        "settings, regions of the time zones",
    );
    console.press(Action::Accept);
    check.home(&mut console, "TimeZonePages", "settings, cities");
    console.presses(&[Action::Back, Action::Back, Action::Down, Action::Accept]);
    for row in ["date", "time"] {
        check.home(
            &mut console,
            "SettingsView",
            &format!("settings, clock on the {row}"),
        );
        console.press(Action::Accept);
        console.read_clock()?;
        check.home(
            &mut console,
            "SettingsView",
            &format!("settings, editing the {row}"),
        );
        console.presses(&[Action::Back, Action::Down]);
    }
    console.follow_network_time();
    console.press(Action::Accept);
    check.home(
        &mut console,
        "SettingsView",
        "settings, a clock that the network sets",
    );
    Ok(())
}

/// Settings > Network, its pages and its dialogs.
fn networks(check: &mut Check, scale: UiScale) -> Result<()> {
    let link = |network: NetworkId, link| Some(network::Connection { network, link });
    let secured = |known| network(Security::Passphrase, Some(Signal::Good), known);
    let scenes: [(&str, Wifi); 9] = [
        ("searching", wifi(vec![])),
        ("a new network", wifi(vec![secured(false)?])),
        ("a known network", wifi(vec![secured(true)?])),
        (
            "a network out of range",
            wifi(vec![
                network(Security::Passphrase, None, true)?,
                secured(false)?,
            ]),
        ),
        (
            "a network that needs an account",
            wifi(vec![network(
                Security::Enterprise,
                Some(Signal::Weak),
                false,
            )?]),
        ),
        (
            "a network too old",
            wifi(vec![network(
                Security::Outdated,
                Some(Signal::Fair),
                false,
            )?]),
        ),
        ("connecting", {
            let network = secured(true)?;
            Wifi {
                connection: link(network.id.clone(), Link::Connecting),
                ..wifi(vec![network])
            }
        }),
        ("connected", {
            let network = secured(true)?;
            Wifi {
                connection: link(network.id.clone(), Link::Connected),
                ..wifi(vec![network])
            }
        }),
        (
            "Wi-Fi blocked",
            Wifi {
                hardware_blocked: true,
                ..wifi(vec![])
            },
        ),
    ];
    for (scene, state) in scenes {
        let mut console = Console::new(1, scale)?;
        console.networks(state);
        console.open_networks();
        let mut settings = |console: &mut Console, shows: &str, place: &str| {
            let scene = format!("settings, Network, {scene}, {place}");
            check.home(console, shows, &scene);
        };
        settings(&mut console, "SettingsView", "a network");
        console.press(Action::Up);
        settings(&mut console, "SettingsView", "Wi-Fi");
        console.press(Action::Up);
        settings(&mut console, "SettingsView", "the wired connection");
        console.press(Action::Up);
        settings(&mut console, "SettingsView", "airplane mode");
        console.presses(&[Action::Down; 4]);
        settings(&mut console, "SettingsView", "the last row");
    }

    let mut console = Console::new(1, scale)?;
    console.networks(wifi(vec![]));
    console.open_networks();
    for _ in 0..10 {
        console.input(Input::Tick);
    }
    check.home(
        &mut console,
        "SettingsView",
        "settings, no network in range",
    );

    for (kind, security) in [("secured", Security::Passphrase), ("open", Security::Open)] {
        let known = network(security, Some(Signal::Good), true)?;
        let mut console = Console::new(1, scale)?;
        console.networks(Wifi {
            connection: link(known.id.clone(), Link::Connected),
            ..wifi(vec![known])
        });
        console.open_networks();
        console.press(Action::Accept);
        check.home(
            &mut console,
            "NetworkPage",
            &format!("settings, page of the {kind} network in use"),
        );
        console.press(Action::Down);
        check.home(
            &mut console,
            "NetworkPage",
            &format!("settings, page of the {kind} network, on Forget"),
        );
        console.press(Action::Accept);
        check.home(
            &mut console,
            "ForgetNetworkDialog",
            &format!("forgetting the {kind} network"),
        );
    }
    joins(check, scale, &wifi(vec![secured(true)?]))
}

fn device(id: &str, kind: bluetooth::Kind) -> Device {
    Device {
        id: DeviceId(id.to_owned()),
        name: CONTROLLER.to_owned(),
        address: id.to_owned(),
        kind,
        connected: false,
        trusted: true,
    }
}

/// The pages of a connected controller, and the order of the players.
fn controllers(check: &mut Check, scale: UiScale) -> Result<()> {
    let mut console = Console::new(1, scale)?;
    console.open_controllers();
    console.press(Action::Accept);
    check.home(&mut console, "ControllerPage", "the page of a controller");
    console.press(Action::Accept);
    for axis in [
        TestAxis::LeftX,
        TestAxis::LeftY,
        TestAxis::RightX,
        TestAxis::RightY,
        TestAxis::L2,
        TestAxis::R2,
    ] {
        let value = if matches!(axis, TestAxis::L2 | TestAxis::R2) {
            100
        } else {
            -100
        };
        console.input(Input::Test(TestEvent::Axis { axis, value }));
    }
    check.home(
        &mut console,
        "ControllerTestPage",
        "the test of a controller",
    );

    let mut console = Console::new(1, scale)?;
    console.suspend();
    console.open_controllers();
    console.press(Action::Accept);
    check.home(
        &mut console,
        "ControllerPage",
        "the page of a controller, with a game open",
    );

    let mut console = Console::new(1, scale)?;
    console.open_order_row();
    console.press(Action::Accept);
    console.input(Input::PressedOn {
        controller: 2,
        action: Action::Accept,
    });
    check.home(&mut console, "PlayerOrderStage", "the order of the players");
    Ok(())
}

/// Settings > Sound with headphones, and the pairing of others.
fn headphones(check: &mut Check, scale: UiScale) -> Result<()> {
    let paired = || vec![device("paired", bluetooth::Kind::Audio)];
    let mut console = Console::new(1, scale)?;
    console.bluetooth(paired());
    console.open_headphones_row();
    check.home(&mut console, "SettingsView", "settings, pairing headphones");
    console.press(Action::Down);
    check.home(&mut console, "SettingsView", "settings, paired headphones");

    let pairing = || -> Result<Console> {
        let mut console = Console::new(1, scale)?;
        console.bluetooth(paired());
        console.open_headphones_row();
        console.press(Action::Accept);
        Ok(console)
    };
    let mut console = pairing()?;
    check.home(&mut console, "Spinner", "searching for headphones");
    for _ in 0..30 {
        console.input(Input::Tick);
    }
    check.home(&mut console, "Spinner", "no headphones found yet");
    console.input(Input::Bluetooth(Event::SearchFailed(Failure::Other)));
    check.home(&mut console, "UiText", "a search of headphones that failed");
    Ok(())
}

/// Settings > Controllers, the page of a device and the pairing of others.
fn devices(check: &mut Check, scale: UiScale) -> Result<()> {
    let paired = || {
        vec![
            device("paired", bluetooth::Kind::Gamepad),
            device("typed", bluetooth::Kind::Keyboard),
        ]
    };
    let mut console = Console::new(1, scale)?;
    console.bluetooth(paired());
    console.open_pairing_row();
    check.home(
        &mut console,
        "SettingsView",
        "settings, pairing a controller",
    );
    console.press(Action::Down);
    check.home(&mut console, "SettingsView", "settings, a paired device");
    console.press(Action::Accept);
    check.home(&mut console, "ControllerPage", "the page of a device");
    console.press(Action::Accept);
    check.home(&mut console, "ForgetDeviceDialog", "forgetting a device");

    let found = [
        device("found", bluetooth::Kind::Gamepad),
        device("keys", bluetooth::Kind::Keyboard),
    ];
    let pairing = || -> Result<Console> {
        let mut console = Console::new(1, scale)?;
        console.bluetooth(paired());
        console.open_pairing_row();
        console.press(Action::Accept);
        Ok(console)
    };
    let mut console = pairing()?;
    check.home(&mut console, "Spinner", "searching for controllers");
    for _ in 0..30 {
        console.input(Input::Tick);
    }
    check.home(&mut console, "Spinner", "no controller found yet");
    console.input(Input::Bluetooth(Event::SearchFailed(Failure::Other)));
    check.home(&mut console, "UiText", "a search that failed");
    let mut console = pairing()?;
    console.input(Input::Bluetooth(Event::SearchFailed(Failure::Blocked)));
    check.home(&mut console, "UiText", "Bluetooth blocked");

    let connecting = || -> Result<Console> {
        let mut console = pairing()?;
        console.input(Input::Bluetooth(Event::Found(found.to_vec())));
        console.press(Action::Accept);
        Ok(console)
    };
    check.home(&mut connecting()?, "PairingStage", "pairing a device");
    let mut console = connecting()?;
    console.input(Input::Bluetooth(Event::PairingEnded {
        device: found[0].id.clone(),
        result: Err(Failure::NoAnswer),
    }));
    check.home(&mut console, "PairingStage", "a device not paired");
    let device = found[0].clone();
    let code = Code::new("888888");
    for (event, shows) in [
        (
            Event::Confirm {
                device: device.clone(),
                code: code.clone(),
            },
            "CompareCodeDialog",
        ),
        (Event::ShowCode { device, code }, "TypeCodeDialog"),
    ] {
        let mut console = connecting()?;
        console.input(Input::Bluetooth(event));
        check.home(&mut console, shows, &format!("a code to pair, {shows}"));
    }
    Ok(())
}

/// What airplane mode changes in Settings.
fn airplane_mode(check: &mut Check, scale: UiScale) -> Result<()> {
    let mut console = Console::new(1, scale)?;
    console.networks(wifi(vec![]));
    console.bluetooth(vec![]);
    console.presses(&[Action::Down, Action::Right, Action::Accept]);
    console.presses(&[Action::Down; 3]);
    console.presses(&[Action::Right, Action::Accept]);
    check.home(&mut console, "SettingsView", "settings, in airplane mode");
    console.press(Action::Down);
    check.home(
        &mut console,
        "SettingsView",
        "settings, Bluetooth in airplane mode",
    );
    console.press(Action::Accept);
    console.press(Action::Up);
    check.home(
        &mut console,
        "SettingsView",
        "settings, airplane mode with Bluetooth on",
    );
    Ok(())
}

/// The dialogs of a join and its text entries, from the page of the known network
/// of `wifi`.
fn joins(check: &mut Check, scale: UiScale, wifi: &Wifi) -> Result<()> {
    let joining = || -> Result<Console> {
        let mut console = Console::new(1, scale)?;
        console.networks(wifi.clone());
        console.open_networks();
        console.presses(&[Action::Accept; 2]);
        Ok(console)
    };
    let joined = &wifi.networks[0];
    check.home(&mut joining()?, "JoinDialog", "joining a network");
    for reason in [
        network::Failure::OutOfRange,
        network::Failure::NoAddress,
        network::Failure::Other,
        network::Failure::WrongPassphrase,
    ] {
        let mut console = joining()?;
        console.networks(Wifi {
            failure: Some(network::JoinFailure {
                network: joined.id.clone(),
                reason,
            }),
            ..wifi.clone()
        });
        let shows = if reason == network::Failure::WrongPassphrase {
            "Keyboard"
        } else {
            "JoinFailedDialog"
        };
        check.home(&mut console, shows, &format!("a join failed, {reason:?}"));
    }
    let refused = |console: &mut Console, refusal| {
        let command = network::Command::Join {
            network: joined.id.clone(),
            passphrase: None,
        };
        console.input(Input::Network(network::Event::Refused(command, refusal)));
    };
    let mut console = joining()?;
    refused(&mut console, network::Refusal::LessProtected);
    check.home(
        &mut console,
        "JoinFailedDialog",
        "a less protected network in range",
    );
    let mut console = joining()?;
    refused(&mut console, network::Refusal::PassphraseNeeded);
    check.home(&mut console, "Keyboard", "text entry, a network's password");

    let mut console = Console::new(1, scale)?;
    console.networks(wifi.clone());
    console.open_networks();
    console.presses(&[Action::Down, Action::Accept]);
    check.home(&mut console, "Keyboard", "text entry, a network's name");
    for typed in NETWORK.chars() {
        console.input(Input::Typing(text_entry::Input::Typed(typed)));
    }
    console.press(Action::Option);
    check.home(&mut console, "JoinDialog", "looking for a network");
    console.input(Input::Network(network::Event::Found {
        ssid: joined.id.ssid.clone(),
        network: None,
    }));
    check.home(&mut console, "JoinFailedDialog", "a name not found");
    Ok(())
}

fn options(check: &mut Check, scale: UiScale) -> Result<()> {
    let mut console = Console::new(3, scale)?;
    console.suspend();
    console.press(Action::Option);
    check.home(&mut console, "GameOptions", "options of a game");
    console.presses(&[Action::Down, Action::Accept]);
    check.home(&mut console, "GameDetails", "game details");
    console.presses(&[Action::Back, Action::Down, Action::Accept]);
    for layout in ["the console's", "original", "matching"] {
        check.home(
            &mut console,
            "GameButtons",
            &format!("buttons, {layout} layout"),
        );
        console.press(Action::Right);
    }
    // Down the left side of the drawing, then across to the same row of the other.
    console.press(Action::Down);
    for button in 0..CONTROLLER_BUTTONS {
        check.home(
            &mut console,
            "GameButtons",
            &format!("buttons, button {button}"),
        );
        if button + 1 == LEFT_BUTTONS {
            console.press(Action::Right);
            console.presses(&[Action::Up; LEFT_BUTTONS - 1]);
        } else {
            console.press(Action::Down);
        }
    }
    console.press(Action::Accept);
    check.home(&mut console, "ChooseButtonDialog", "choosing a button");
    console.press(Action::Up);
    check.home(
        &mut console,
        "ChooseButtonDialog",
        "choosing the button of another",
    );
    console.press(Action::Accept);
    check.home(&mut console, "GameButtons", "buttons, a layout of its own");

    let mut console = Console::new(3, scale)?;
    console.suspend();
    console.presses(&[Action::Option, Action::Down, Action::Down, Action::Down]);
    console.press(Action::Accept);
    check.home(
        &mut console,
        "ConfirmDialog",
        "closing a game from its options",
    );
    let mut console = Console::new(3, scale)?;
    console.presses(&[Action::Right, Action::Right, Action::Option]);
    check.home(
        &mut console,
        "GameOptions",
        "options of a game never played",
    );
    console.presses(&[Action::Down, Action::Accept]);
    check.home(
        &mut console,
        "GameDetails",
        "details of a game that can be removed",
    );
    console.press(Action::Accept);
    check.home(&mut console, "RemoveGameDialog", "removing a game");

    let mut console = Console::with_profiles(3, 2, scale)?;
    console.presses(&[Action::Option, Action::Down, Action::Down, Action::Down]);
    console.press(Action::Accept);
    check.home(
        &mut console,
        "RemoveGameDialog",
        "removing a game of several players",
    );
    console.presses(&[Action::Right, Action::Accept]);
    check.home(&mut console, "RecentView", "home without the game removed");
    Ok(())
}

/// What was added to a game: the row of its details, the page it opens, and its dialogs.
fn additions(check: &mut Check, scale: UiScale) -> Result<()> {
    const VERSION: &str = "2027.01.15.123456";
    let id = windows_game(1)?.id;
    let addition = |index: usize| Addition {
        name: if index.is_multiple_of(2) {
            GAME.to_owned()
        } else {
            "Island".to_owned()
        },
        version: index.is_multiple_of(3).then(|| VERSION.to_owned()),
        added: SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000),
    };
    let open = |profiles, added, previous| -> Result<Console> {
        let mut console = Console::for_windows(3, profiles, scale)?;
        console.presses(&[Action::Right, Action::Option, Action::Down, Action::Accept]);
        console.import(Report::Additions {
            id,
            additions: Some(Additions {
                version: Some(VERSION.to_owned()),
                added: (0..added).map(addition).collect(),
                previous,
            }),
        });
        Ok(console)
    };
    let previous = |version: Option<&str>| {
        Some(PreviousVersion {
            version: version.map(str::to_owned),
            size: 123_456_789_000,
        })
    };
    for profiles in [1, 2] {
        let mut console = open(profiles, 30, previous(Some(VERSION)))?;
        check.home(
            &mut console,
            "GameDetails",
            "details of a game with additions",
        );
        console.press(Action::Accept);
        check.home(&mut console, "GameAdditions", "what was added to a game");
        console.press(Action::Accept);
        check.home(
            &mut console,
            "GoBackDialog",
            &format!("going back to the previous version, {profiles} profiles"),
        );
        console.presses(&[Action::Back, Action::Down]);
        check.home(&mut console, "GameAdditions", "additions, the second row");
        console.press(Action::Accept);
        check.home(
            &mut console,
            "DeletePreviousDialog",
            "deleting the previous version",
        );
        console.press(Action::Back);
        console.presses(&[Action::Down; 30]);
        check.home(&mut console, "GameAdditions", "additions, scrolled");
    }
    let mut console = open(1, 1, None)?;
    console.press(Action::Accept);
    check.home(
        &mut console,
        "GameAdditions",
        "additions without a previous version",
    );
    let mut console = open(1, 0, previous(None))?;
    console.presses(&[Action::Accept, Action::Accept]);
    check.home(
        &mut console,
        "GoBackDialog",
        "going back to a version without a number",
    );
    for (report, scene) in [
        (Report::WentBack { id, game: None }, "going back"),
        (
            Report::PreviousDeleted { id, deleted: false },
            "deleting the previous version",
        ),
    ] {
        let mut console = Console::for_windows(3, 1, scale)?;
        console.import(report);
        let scene = format!("notice of {scene}, failed");
        check.view(&mut console, "NoticeLayer", "NoticeLayer", &scene);
    }
    Ok(())
}

fn apps(check: &mut Check, scale: UiScale) -> Result<()> {
    let mut console = Console::with_apps(3, 1, 2, scale)?;
    check.home(&mut console, "RecentView", "home on an app");
    console.press(Action::Accept);
    check.home(&mut console, "WhoPlaysDialog", "who opens an app");
    console.press(Action::Back);
    console.press(Action::Option);
    check.home(&mut console, "GameOptions", "options of an app");
    console.presses(&[Action::Down, Action::Accept]);
    check.home(&mut console, "GameDetails", "details of an app");
    console.press(Action::Accept);
    check.home(
        &mut console,
        "RemoveGameDialog",
        "removing an app of several players",
    );

    let mut console = Console::with_apps(3, 1, 1, scale)?;
    console.presses(&[Action::Right, Action::Right, Action::Option]);
    check.home(
        &mut console,
        "GameOptions",
        "options of an app never opened",
    );
    console.presses(&[Action::Down, Action::Down, Action::Accept]);
    check.home(&mut console, "RemoveGameDialog", "removing an app");

    let mut console = Console::with_apps(3, 1, 1, scale)?;
    check.companion_title(&mut console, "companion with an app opened");
    console.presses(&[Action::Right, Action::Right]);
    check.companion_title(&mut console, "companion with an app never opened");

    let mut console = Console::with_apps(3, 1, 1, scale)?;
    console.play();
    check.companion(&mut console, "companion during an app");
    console.press(Action::Quick);
    check.menu(&mut console, "RowList", "Quick access over an app");
    for error in [SaveError::NoSpace, SaveError::Failed] {
        console.input(Input::SaveError(Some(error)));
        // Close app, above Sleep and Power.
        console.presses(&[Action::Down; MENU_ENTRIES]);
        console.presses(&[Action::Up, Action::Up, Action::Accept]);
        check.menu(
            &mut console,
            "ConfirmDialog",
            "closing an app that cannot save",
        );
        console.press(Action::Back);
    }

    let mut console = Console::with_apps(3, 1, 1, scale)?;
    console.suspend();
    console.presses(&[Action::Right, Action::Accept]);
    check.home(
        &mut console,
        "ConfirmDialog",
        "closing an app to open another",
    );

    let mut console = Console::with_apps(3, ROW_SLOTS, 1, scale)?;
    console.presses(&[Action::Right; ROW_SLOTS]);
    check.home(
        &mut console,
        "RecentView",
        "home on the Library tile, with apps",
    );
    console.press(Action::Accept);
    check.home(
        &mut console,
        "LibraryView",
        "games beside apps in the library",
    );
    console.press(Action::R1);
    check.home(&mut console, "LibraryView", "apps in the library");
    console.presses(&[Action::Back, Action::Left]);
    check.companion_title(&mut console, "companion with a game, after the apps");
    Ok(())
}

fn profiles(check: &mut Check, scale: UiScale) -> Result<()> {
    let mut console = Console::with_profiles(3, MAX_PROFILES - 1, scale)?;
    console.press(Action::Up);
    check.home(&mut console, "ProfileButton", "home on the profile button");
    console.press(Action::Accept);
    check.home(&mut console, "ProfileTiles", "profiles");
    console.presses(&[Action::Right, Action::Action]);
    check.home(&mut console, "ProfilePage", "the page of a profile");
    console.presses(&[Action::Down, Action::Down, Action::Accept]);
    check.home(&mut console, "RemoveProfileDialog", "removing a profile");
    console.presses(&[Action::Back, Action::Up, Action::Accept]);
    check.home(&mut console, "AvatarGrid", "the first pictures of profiles");
    console.presses(&[Action::R1; COLLECTIONS.len() - 1]);
    check.home(&mut console, "AvatarGrid", "the last pictures of profiles");

    let mut console = Console::with_profiles(3, MAX_PROFILES, scale)?;
    console.press(Action::Accept);
    check.home(&mut console, "WhoPlaysDialog", "who plays a game");
    console.suspend();
    console.presses(&[Action::Up, Action::Accept, Action::Right, Action::Accept]);
    check.home(
        &mut console,
        "ConfirmDialog",
        "closing a game to change the profile",
    );

    let mut console = Console::with_profiles(3, 2, scale)?;
    console.press(Action::Accept);
    check.home(&mut console, "WhoPlaysDialog", "who plays, of two profiles");
    Ok(())
}

fn quick_access(check: &mut Check, scale: UiScale) -> Result<()> {
    let mut console = Console::new(3, scale)?;
    console.connect_display();
    console.bluetooth(vec![]);
    console.input(Input::Battery(Some(Battery {
        percent: 100,
        charge: Charge::Charging,
        warning: Warning::None,
    })));
    console.play();
    console.press(Action::Quick);
    for entry in 0..MENU_ENTRIES {
        check.menu(
            &mut console,
            "RowList",
            &format!("Quick access, entry {entry}"),
        );
        console.press(Action::Right);
        check.menu(
            &mut console,
            "RowList",
            &format!("Quick access, entry {entry} changed"),
        );
        console.press(Action::Down);
    }
    console.press(Action::Accept);
    check.menu(&mut console, "PowerMenu", "power menu");
    console.press(Action::Back);
    console.input(Input::SaveError(Some(SaveError::NoSpace)));
    // Close game, above Sleep and Power.
    console.presses(&[Action::Up, Action::Up, Action::Accept]);
    check.menu(
        &mut console,
        "ConfirmDialog",
        "closing a game that cannot save",
    );

    let mut console = Console::new(3, scale)?;
    console.play();
    console.input(Input::Discs(Discs {
        numbers: vec![1, 2, 3, 4],
        current: 1,
        failed: false,
    }));
    console.press(Action::Quick);
    // Change disc, after Volume.
    console.press(Action::Down);
    check.menu(&mut console, "RowList", "Quick access on Change disc");
    console.press(Action::Accept);
    check.menu(&mut console, "DiscMenu", "discs of a game");

    let mut console = Console::new(1, scale)?;
    for id in 3..=PLAYERS {
        for event in [
            ControllerEvent::Connected { id },
            ControllerEvent::Player { id, number: id },
            ControllerEvent::Done,
        ] {
            console.input(Input::Controller(event));
        }
    }
    console.play();
    for id in 2..=PLAYERS {
        console.input(Input::Controller(ControllerEvent::Removed { id }));
        console.input(Input::Controller(ControllerEvent::Done));
        check.menu(
            &mut console,
            "LostControllers",
            &format!("a game that lost {} controllers", id - 1),
        );
    }
    Ok(())
}

fn importing(check: &mut Check, scale: UiScale) -> Result<()> {
    let open = |games| -> Result<Console> {
        let mut console = Console::new(games, scale)?;
        console.presses(&[Action::Down, Action::Accept, Action::Accept]);
        Ok(console)
    };
    let (drive, scan) = (DriveId(1), ScanId(1));
    let found = found(scan)?;
    let scanned = |found| Report::Scanned { drive, scan, found };

    let mut console = open(1)?;
    console.press(Action::Back);
    check.home(&mut console, "AddView", "the origins of games");
    console.plug(1);
    console.import(scanned(Some(Arc::clone(&found))));
    check.home(&mut console, "AddView", "the origins of games with a drive");

    let mut console = open(1)?;
    check.home(&mut console, "ImportView", "import without a drive");
    console.press(Action::Accept);
    check.home(&mut console, "ImportHelp", "import help");
    console.press(Action::Back);
    console.plug(3);
    check.home(&mut console, "ImportView", "import with several drives");

    let mut console = open(1)?;
    console.plug(1);
    console.import(Report::Checked {
        drive,
        scan,
        files: 123_456,
    });
    // Nothing to focus there.
    check.home(&mut console, "StageTemplate", "import reading the drive");
    console.import(scanned(None));
    check.home(
        &mut console,
        "ImportView",
        "import with an unreadable drive",
    );

    let mut console = open(1)?;
    console.plug(1);
    console.import(Report::FreeSpace(vec![(
        Place::Console,
        STORAGE_RESERVE + 1_234_567_890,
    )]));
    console.import(scanned(Some(Arc::clone(&found))));
    check.home(&mut console, "ImportChoice", "import choosing games");
    for row in 0..found.contents.games.len() {
        console.press(Action::Down);
        check.home(
            &mut console,
            "ImportChoice",
            &format!("import on game {row}"),
        );
    }
    console.import(Report::FreeSpace(vec![(Place::Console, STORAGE_RESERVE)]));
    check.home(&mut console, "ImportChoice", "import without room");

    // Every game, as the scan chose them, or one of them; then what became of them.
    let copy = |only: Option<&str>| -> Result<Console> {
        let mut console = open(1)?;
        console.plug(1);
        console.import(scanned(Some(Arc::clone(&found))));
        for game in &found.contents.games {
            console.press(Action::Down);
            if only.is_some_and(|title| title != game.title()) && !game.already_on_console() {
                console.press(Action::Accept);
            }
        }
        for _ in &found.contents.games {
            console.press(Action::Up);
        }
        console.press(Action::Accept);
        console.import(Report::Copying { index: 0 });
        for copied in [0, 123_456_789, 734_003_200] {
            console.import(Report::Progress {
                copied,
                kept: 0,
                total: 98_765_432_100,
            });
            console.input(Input::Tick);
        }
        Ok(console)
    };
    let mut console = copy(None)?;
    check.home(&mut console, "ImportView", "import copying");
    console.presses(&[Action::Back, Action::Up]);
    check.home(
        &mut console,
        "AddView",
        "the origins of games during a copy",
    );
    console.press(Action::Accept);
    check.home(&mut console, "AddView", "the transfers");
    console.press(Action::Accept);
    console.press(Action::Accept);
    check.home(&mut console, "StopImportDialog", "import stopping");
    let mut console = copy(Some(GAME))?;
    console.presses(&[Action::Back, Action::Up, Action::Accept]);
    check.home(&mut console, "AddView", "the transfer of one game");
    let refused: Vec<NotImported> = found.contents.refused.clone();
    for (scene, end, not_imported) in [
        ("import done", ImportEnd::Completed, refused),
        ("import done, all of it", ImportEnd::Completed, Vec::new()),
        (
            "import interrupted",
            ImportEnd::Interrupted(Interruption::DriveRemoved),
            Vec::new(),
        ),
        (
            "import on a full storage",
            ImportEnd::StorageFull,
            Vec::new(),
        ),
    ] {
        let mut console = copy(None)?;
        console.import(Report::Finished(ImportReport {
            end,
            imported: Vec::new(),
            updated: Vec::new(),
            already_on_console: not_imported.len(),
            not_imported,
        }));
        check.home(&mut console, "ImportView", scene);
    }
    Ok(())
}

/// What a drive holds for games of the console: their rows, the list that corrects which
/// game each is for, the copy and its end.
fn updates_of_games(check: &mut Check, scale: UiScale) -> Result<()> {
    let (drive, scan) = (DriveId(1), ScanId(1));
    let found = folders(scan)?;
    let open = || -> Result<Console> {
        let mut console = Console::for_windows(30, 1, scale)?;
        console.presses(&[Action::Down, Action::Accept, Action::Accept]);
        console.plug(1);
        console.import(Report::Scanned {
            drive,
            scan,
            found: Some(Arc::clone(&found)),
        });
        Ok(console)
    };
    let mut console = open()?;
    check.home(&mut console, "ImportChoice", "import with updates");
    for find in 0..found.contents.games.len() {
        console.press(Action::Down);
        check.home(
            &mut console,
            "ImportChoice",
            &format!("import on update {find}"),
        );
        console.press(Action::Option);
        check.home(
            &mut console,
            "DestinationPage",
            &format!("the games that update {find} may be for"),
        );
        console.press(Action::Back);
    }
    console.press(Action::Option);
    console.presses(&[Action::Down; 40]);
    check.home(
        &mut console,
        "DestinationPage",
        "the games an update may be for, scrolled",
    );
    console.press(Action::Back);

    let failure = |reason| NotImported {
        file: found.contents.games[0].file_name(),
        game: Some(GAME.to_owned()),
        reason,
    };
    let failures = [
        Reason::DoesNotGoWith,
        Reason::AfterAnother,
        Reason::GameOpen,
        Reason::ForWhichGame,
    ]
    .map(failure);
    let removed = NotImported {
        game: None,
        ..failure(Reason::DoesNotGoWith)
    };
    let failures = failures.into_iter().chain([removed]).collect::<Vec<_>>();
    for (scene, not_imported) in [("", Vec::new()), (", some not", failures)] {
        let mut console = open()?;
        console.press(Action::Accept);
        console.import(Report::Copying { index: 1 });
        check.home(&mut console, "ImportView", "import copying an update");
        let finish = |console: &mut Console| {
            console.import(Report::Finished(ImportReport {
                end: ImportEnd::Completed,
                imported: Vec::new(),
                updated: vec![GameId::from_digest([0; 32])],
                already_on_console: 0,
                not_imported: not_imported.clone(),
            }));
        };
        finish(&mut console);
        let scene = format!("import done with updates alone{scene}");
        check.home(&mut console, "ImportView", &scene);

        let mut console = open()?;
        console.presses(&[Action::Accept, Action::Back, Action::Back]);
        finish(&mut console);
        let scene = format!("notice of an {scene}");
        check.view(&mut console, "NoticeLayer", "NoticeLayer", &scene);
    }
    Ok(())
}

/// A drive that holds a recipe: its row, its page in each state, the list of what
/// can be supplied and the dialog that replaces a program.
fn recipes(check: &mut Check, scale: UiScale) -> Result<()> {
    let (drive, scan) = (DriveId(1), ScanId(1));
    let looked = |check: &mut Check, known| {
        let found = with_recipe(scan)?;
        let find = Find {
            found: Arc::clone(&found),
            position: 0,
        };
        let mut console = Console::new(1, scale)?;
        console.presses(&[Action::Down, Action::Accept]);
        console.plug(1);
        console.import(Report::FreeSpace(vec![(
            Place::Console,
            STORAGE_RESERVE + 987_654_321_000,
        )]));
        console.import(Report::Scanned {
            drive,
            scan,
            found: Some(found),
        });
        check.home(&mut console, "AddView", "the origins with a recipe");
        console.press(Action::Accept);
        check.home(&mut console, "ImportChoice", "a drive with recipes alone");
        console.press(Action::Accept);
        check.home(&mut console, "RecipePage", "a recipe being read");
        let prospect = Prospect {
            place: Place::Console,
            known,
            offered: vec![
                vec![FromGame {
                    title: GAME.to_owned(),
                    path: format!("/library/{ARCHIVE}").into(),
                }],
                Vec::new(),
            ],
            sizes: InstallSizes {
                copied: 98_765_432_100,
                room: 98_765_432_100,
            },
        };
        let report = recipes::Report::Prospect(find, Some(prospect));
        console.input(Input::Recipe(report));
        Ok::<_, Box<dyn Error>>(console)
    };
    let mut console = looked(check, None)?;
    check.home(&mut console, "RecipePage", "a recipe without its file");
    console.press(Action::Down);
    check.home(&mut console, "RecipePage", "a recipe on a file");
    console.press(Action::Accept);
    check.home(&mut console, "RecipePage", "the files for a recipe");
    console.presses(&[Action::Down, Action::Accept, Action::Up]);
    check.home(&mut console, "RecipePage", "a recipe to install");
    console.import(Report::FreeSpace(vec![(Place::Console, STORAGE_RESERVE)]));
    check.home(&mut console, "RecipePage", "a recipe without room");

    for (revision, installed) in [(1, false), (1, true), (3, true)] {
        let known = KnownProgram {
            kind: hearth_recipe::Kind::App,
            revision,
            installed,
            files: BTreeMap::new(),
        };
        let mut console = looked(check, Some(known))?;
        console.presses(&[Action::Down, Action::Accept, Action::Accept, Action::Up]);
        console.press(Action::Accept);
        let scene = format!("replacing revision {revision}, installed: {installed}");
        check.home(&mut console, "ReplaceProgramDialog", &scene);
    }
    Ok(())
}

/// Transfers in the list, in each state and with the entries of each.
fn downloads(check: &mut Check, scale: UiScale) -> Result<()> {
    let dir = tempfile::tempdir()?;
    let library = Library::open(
        &dir.path().join("library"),
        &dir.path().join("catalog"),
        Path::new(DISC_READER),
    )?;
    let asked = |carrier| -> Result<Transfer> {
        let transfer = library.add_transfer(
            &TransferRequest {
                title: GAME.to_owned(),
                cover: None,
                origin: NETWORK.to_owned(),
                subject: String::new(),
                carrier,
                resumable: true,
                place: Place::Console,
                size: 987_654_321,
                room: 1000,
                hold: None,
            },
            &[],
        )?;
        transfer.ok_or_else(|| "no room for a transfer".into())
    };
    let first = asked(Carrier::Network)?;
    let transfers = [first.clone(), asked(Carrier::Network)?];
    let id = first.id;
    let open = |transfers: &[Transfer]| -> Result<Console> {
        let mut console = Console::new(1, scale)?;
        console.input(Input::Transfers(transfers.to_vec()));
        console.presses(&[Action::Down, Action::Accept, Action::Accept]);
        Ok(console)
    };
    let received = TransferEvent::Step(TransferStep::Progress(TransferProgress {
        received: 7_340_032,
        to_write: 1,
    }));

    let mut console = open(&transfers)?;
    for _ in 0..3 {
        console.input(Input::Tick);
    }
    console.input(Input::Transfer(id, TransferRun::FIRST, received));
    check.home(&mut console, "AddView", "downloads");
    console.press(Action::Accept);
    check.home(&mut console, "TransferOptions", "options of a download");
    console.presses(&[Action::Down, Action::Accept]);
    check.home(
        &mut console,
        "RemoveTransferDialog",
        "a download being removed",
    );

    let told = |event| -> Result<Console> {
        let mut console = open(&transfers)?;
        console.input(Input::Transfer(id, TransferRun::FIRST, event));
        Ok(console)
    };
    let mut scenes = vec![
        (
            "waiting for the network".to_owned(),
            told(TransferEvent::Stopped(TransferStopped::OriginGone))?,
        ),
        (
            "installing".to_owned(),
            told(TransferEvent::Step(TransferStep::Installing))?,
        ),
    ];
    for hold in Hold::ALL {
        let held = Transfer {
            hold: Some(hold),
            ..first.clone()
        };
        scenes.push((format!("{hold:?}"), open(&[held])?));
    }
    for (scene, mut console) in scenes {
        check.home(&mut console, "AddView", &format!("a download, {scene}"));
        console.press(Action::Accept);
        check.home(
            &mut console,
            "TransferOptions",
            &format!("options of a download, {scene}"),
        );
    }

    for event in [
        TransferEvent::Done,
        TransferEvent::Stopped(TransferStopped::Needs(Need::OtherFiles)),
        TransferEvent::Stopped(TransferStopped::Failed(TransferFailure::DamagedFile)),
    ] {
        let mut console = Console::new(1, scale)?;
        console.input(Input::Transfers(transfers.to_vec()));
        console.input(Input::Transfer(id, TransferRun::FIRST, event));
        check.view(
            &mut console,
            "NoticeLayer",
            "NoticeLayer",
            &format!("notice of a download, {event:?}"),
        );
    }
    Ok(())
}

/// A game that asks questions before it installs: its entry, the dialog that opens it,
/// and what names it while it is open.
fn questions(check: &mut Check, scale: UiScale) -> Result<()> {
    let (drive, scan) = (DriveId(1), ScanId(1));
    let found = found(scan)?;
    let asks = found.contents.games.first().ok_or("no game")?;
    let dir = tempfile::tempdir()?;
    let library = Library::open(
        &dir.path().join("library"),
        &dir.path().join("catalog"),
        Path::new(DISC_READER),
    )?;
    let transfer = library.add_transfer(
        &TransferRequest {
            title: GAME.to_owned(),
            cover: None,
            origin: DRIVE.to_owned(),
            subject: serde_json::json!({
                "installer": asks.file_name().file,
                "size": asks.size(),
            })
            .to_string(),
            carrier: Carrier::Drive,
            resumable: false,
            size: asks.size(),
            place: Place::Console,
            room: 0,
            hold: Some(Hold::Needs(Need::Answer)),
        },
        &[],
    )?;
    let transfer = transfer.ok_or("no room for a transfer")?;
    let open = |hold| -> Result<Console> {
        let mut console = Console::new(3, scale)?;
        console.plug(1);
        console.import(Report::Scanned {
            drive,
            scan,
            found: Some(Arc::clone(&found)),
        });
        console.input(Input::Transfers(vec![Transfer {
            hold: Some(hold),
            ..transfer.clone()
        }]));
        Ok(console)
    };
    let list = [Action::Down, Action::Accept, Action::Up, Action::Accept];

    for hold in [
        Hold::Needs(Need::Answer),
        Hold::Failed(TransferFailure::NotInstalled),
    ] {
        let mut console = open(hold)?;
        console.presses(&list);
        check.home(&mut console, "AddView", &format!("a held game, {hold:?}"));
        console.press(Action::Accept);
        let options = format!("options of a held game, {hold:?}");
        check.home(&mut console, "TransferOptions", &options);
    }

    let mut console = open(Hold::Needs(Need::Answer))?;
    console.suspend();
    console.presses(&list);
    console.presses(&[Action::Accept, Action::Accept]);
    check.home(
        &mut console,
        "OpenInstallerDialog",
        "a game that asks questions, over another one",
    );

    let mut console = open(Hold::Needs(Need::Answer))?;
    console.presses(&list);
    console.presses(&[
        Action::Accept,
        Action::Accept,
        Action::Right,
        Action::Accept,
    ]);
    check.home(&mut console, "AddView", "a game about to ask");
    let instance = "installer".to_owned();
    console.input(Input::GameStarted {
        instance: instance.clone(),
    });
    console.input(Input::GameMapped(instance.clone()));
    console.input(Input::Foreground(Some(instance)));
    check.companion(&mut console, "companion while a game asks");
    console.press(Action::Quick);
    check.menu(
        &mut console,
        "RowList",
        "Quick access over a game that asks",
    );
    console.presses(&[Action::Down; MENU_ENTRIES]);
    console.press(Action::Accept);
    check.menu(&mut console, "PowerMenu", "power menu while a game asks");
    console.press(Action::Back);
    // Stop installing, above Sleep and Power.
    console.presses(&[Action::Up, Action::Up, Action::Accept]);
    check.menu(&mut console, "ConfirmDialog", "stopping a game that asks");
    console.presses(&[Action::Back, Action::Guide]);
    console.input(Input::Foreground(None));
    console.presses(&list);
    check.home(&mut console, "AddView", "a game that asks, paused");
    Ok(())
}

fn first_boots(check: &mut Check, scale: UiScale) -> Result<()> {
    let at = |step| Console::first_boot(step, scale);

    check.home(
        &mut at(Step::Language)?,
        "FirstBootView",
        "first boot, language",
    );
    let mut console = at(Step::Controller)?;
    check.home(&mut console, "FirstBootView", "first boot, controllers");
    console.input(Input::Controller(ControllerEvent::Active { id: 1 }));
    console.press(Action::Accept);
    check.home(
        &mut console,
        "FirstBootView",
        "first boot, a controller that responds",
    );
    check.companion(&mut console, "companion during the first boot");

    let mut console = at(Step::DateAndTime)?;
    for row in ["time zone", "date", "time", "time format", "next"] {
        check.home(
            &mut console,
            "FirstBootView",
            &format!("first boot, clock on the {row}"),
        );
        console.press(Action::Down);
    }
    let mut console = at(Step::DateAndTime)?;
    console.press(Action::Accept);
    console.read_clock()?;
    check.home(
        &mut console,
        "FirstBootView",
        "first boot, regions of the time zones",
    );
    console.press(Action::Accept);
    check.home(&mut console, "FirstBootView", "first boot, cities");
    console.presses(&[Action::Back, Action::Back]);
    for row in ["date", "time"] {
        console.presses(&[Action::Down, Action::Accept]);
        console.read_clock()?;
        check.home(
            &mut console,
            "FirstBootView",
            &format!("first boot, editing the {row}"),
        );
        console.press(Action::Back);
    }
    console.follow_network_time();
    check.home(
        &mut console,
        "FirstBootView",
        "first boot, a clock that the network sets",
    );

    check.home(
        &mut at(Step::InterfaceSize)?,
        "FirstBootView",
        "first boot, interface size",
    );
    let mut console = at(Step::Profile)?;
    check.home(&mut console, "FirstBootView", "first boot, profile");
    console.presses(&[Action::Up, Action::Accept]);
    check.home(&mut console, "FirstBootView", "first boot, pictures");
    let mut console = at(Step::Games)?;
    check.home(&mut console, "FirstBootView", "first boot, games");
    console.plug(1);
    console.import(Report::Scanned {
        drive: DriveId(1),
        scan: ScanId(1),
        found: Some(found(ScanId(1))?),
    });
    check.home(&mut console, "FirstBootView", "first boot, games to import");
    Ok(())
}

/// `scene` with a battery too low for the button in focus, then its notice;
/// the charger is connected again after that.
fn refuse_without_charger(check: &mut Check, console: &mut Console, focus: &str, scene: &str) {
    let battery = |charge| {
        Input::Battery(Some(Battery {
            percent: 20,
            charge,
            warning: Warning::None,
        }))
    };
    console.input(battery(Charge::Discharging));
    check.home(console, focus, &format!("{scene}, a low battery"));
    console.press(Action::Accept);
    let scene = format!("{scene}, refused by a low battery");
    check.view(console, "NoticeLayer", "NoticeLayer", &scene);
    console.input(battery(Charge::Charging));
}

/// The installer, from its choice of a language to each of its ends.
fn installer(check: &mut Check, scale: UiScale) -> Result<()> {
    let disk = |name: &str, model: Option<&str>| Disk {
        name: name.to_owned(),
        model: model.map(str::to_owned),
        size: 2_000_398_934_016,
        drive: String::new(),
    };
    let mut console = Console::installer(scale)?;
    check.home(&mut console, "InstallerView", "installer, language");
    console.press(Action::Accept);
    check.home(&mut console, "InstallerView", "installer, no disk");
    console.input(Input::Disks(vec![disk("nvme0n1", Some(DISK))]));
    check.home(&mut console, "InstallerView", "installer, one disk");
    console.input(Input::Disks(vec![
        disk("mmcblk0", None),
        disk("nvme0n1", Some(DISK)),
    ]));
    check.home(&mut console, "InstallerView", "installer, two disks");
    refuse_without_charger(check, &mut console, "InstallerView", "installer, two disks");
    console.presses(&[Action::Up, Action::Accept, Action::Down, Action::Accept]);
    check.home(&mut console, "InstallDialog", "installer, confirmation");
    console.presses(&[Action::Right, Action::Accept]);
    console.input(Input::Installation(installation::Report::Progress(100)));
    // Nothing to focus while the system is written.
    check.home(&mut console, "ProgressBar", "installer, writing");
    console.input(Input::PowerKey { pressed: true });
    console.input(Input::PowerKey { pressed: false });
    check.view(
        &mut console,
        "NoticeLayer",
        "NoticeLayer",
        "installer, a refused power key",
    );
    console.input(Input::Installation(installation::Report::Failed));
    check.home(&mut console, "InstallerView", "installer, failed");
    refuse_without_charger(check, &mut console, "InstallerView", "installer, failed");
    console.press(Action::Accept);
    console.input(Input::Installation(installation::Report::Installed));
    check.home(&mut console, "InstallerView", "installer, done");
    Ok(())
}

fn program_keyboard(check: &mut Check, scale: UiScale) -> Result<()> {
    let mut console = Console::with_apps(1, 0, 1, scale)?;
    console.input(Input::AsksForKeyboard(true));
    console.play();
    console.input(Input::ProgramField(true));
    let show = |check: &mut Check, console: &mut Console, scene: &str| {
        let scene = format!("the keyboard over a program, {scene}");
        check.view(console, "ProgramKeyboard", "Keyboard", &scene);
    };
    show(check, &mut console, "letters");
    console.press(Action::R2);
    show(check, &mut console, "symbols");
    for phase in [Phase::Down, Phase::Up] {
        console.input(Input::Typing(text_entry::Input::Touch {
            finger: 0,
            phase,
            x: 0.25,
            y: 0.3,
        }));
    }
    show(check, &mut console, "by touch");
    Ok(())
}

fn text(check: &mut Check, scale: UiScale) -> Result<()> {
    for (subject, kind, text) in [
        (TextSubject::Name, Kind::Name, ""),
        (TextSubject::Name, Kind::Name, GAME),
        (TextSubject::Password, Kind::Password, "short"),
    ] {
        let mut console = Console::prepared(1, scale, |shell| {
            let request = Request {
                text: text.to_owned(),
                kind,
                min_chars: 8,
                max: Limit::Chars(200),
                charset: Charset::Any,
            };
            shell.ask_text(subject, request, |_, _| Vec::new());
        })?;
        check.home(
            &mut console,
            "Keyboard",
            &format!("text entry, {subject:?}"),
        );
        console.press(Action::R2);
        check.home(
            &mut console,
            "Keyboard",
            &format!("text entry, {subject:?}, symbols"),
        );
        let touch = |phase| {
            Input::Typing(text_entry::Input::Touch {
                finger: 0,
                phase,
                x: 0.25,
                y: 0.3,
            })
        };
        console.press(Action::R2);
        console.input(touch(Phase::Down));
        console.input(Input::Tick);
        check.home(
            &mut console,
            "Keyboard",
            &format!("text entry, {subject:?}, forms of a letter"),
        );
        console.input(touch(Phase::Up));
        check.home(
            &mut console,
            "Keyboard",
            &format!("text entry, {subject:?}, by touch"),
        );
    }
    Ok(())
}

fn notices(check: &mut Check, scale: UiScale) -> Result<()> {
    let mut notice = |console: &mut Console, scene: &str| {
        check.view(console, "NoticeLayer", "NoticeLayer", scene);
    };
    for exit in [
        Exit::ContentUnreadable,
        Exit::GpuFailed,
        Exit::DisplayLost,
        Exit::SaveFailed,
        Exit::Crashed(Termination::Unknown),
    ] {
        let mut console = Console::with_apps(3, 0, 1, scale)?;
        console.input(Input::EndedUnwatched { game: 0, exit });
        notice(&mut console, &format!("notice of an app, {exit:?}"));
        let mut console = Console::with_apps(3, 0, 1, scale)?;
        console.play();
        console.input(Input::SaveError(Some(SaveError::Failed)));
        console.input(Input::GameExited(exit));
        notice(
            &mut console,
            &format!("notice of an app, {exit:?} while saves fail"),
        );

        let mut console = Console::new(3, scale)?;
        console.input(Input::EndedUnwatched { game: 0, exit });
        notice(&mut console, &format!("notice of an unwatched {exit:?}"));
        console.press(Action::Quick);
        notice(
            &mut console,
            &format!("the same beside quick access, {exit:?}"),
        );
        let mut console = Console::new(3, scale)?;
        console.play();
        console.input(Input::SaveError(Some(SaveError::Failed)));
        console.input(Input::GameExited(exit));
        notice(
            &mut console,
            &format!("notice of {exit:?} while saves fail"),
        );
    }
    for (scene, input) in [
        ("a game that did not start", Input::GameStartFailed(None)),
        ("a game that does not respond", Input::GameEffectFailed),
        ("a full storage", Input::SaveError(Some(SaveError::NoSpace))),
        (
            "a save that failed",
            Input::SaveError(Some(SaveError::Failed)),
        ),
    ] {
        let mut console = Console::new(3, scale)?;
        if matches!(input, Input::GameStartFailed(_)) {
            console.press(Action::Accept);
        } else {
            console.play();
        }
        // One that does not respond is stopped first.
        let stopped = matches!(input, Input::GameEffectFailed);
        console.input(input);
        if stopped {
            console.input(Input::GameExited(Exit::Normal));
        }
        notice(&mut console, &format!("notice of {scene}"));
    }
    for error in [SaveError::NoSpace, SaveError::Failed] {
        let mut console = Console::with_apps(3, 0, 1, scale)?;
        console.play();
        console.input(Input::SaveError(Some(error)));
        notice(&mut console, &format!("notice of an app, {error:?}"));
    }
    for request in [
        PowerRequest::Sleep,
        PowerRequest::Restart,
        PowerRequest::PowerOff,
    ] {
        let mut console = Console::new(3, scale)?;
        console.input(Input::RequestRefused(request));
        notice(&mut console, &format!("notice of a refused {request:?}"));
    }

    let mut console = Console::new(1, scale)?;
    console.input(cable());
    let newer = updates::Online::Newer(VERSION.to_owned());
    console.input(Input::Update(updates::Report::Online(newer)));
    console.input(Input::Tick);
    notice(&mut console, "notice of an update online");
    for security in [Security::Enterprise, Security::Outdated] {
        let mut console = Console::new(1, scale)?;
        console.networks(wifi(vec![network(security, Some(Signal::Good), false)?]));
        console.open_networks();
        console.press(Action::Accept);
        notice(&mut console, &format!("notice of a network, {security:?}"));
    }
    let mut console = Console::new(1, scale)?;
    console.networks(Wifi {
        hardware_blocked: true,
        ..wifi(vec![])
    });
    console.open_networks();
    console.press(Action::Accept);
    notice(&mut console, "notice of Wi-Fi blocked");
    let in_airplane_mode = |needed: bool| -> Result<Console> {
        let mut console = Console::new(1, scale)?;
        console.bluetooth(vec![]);
        if needed {
            // The one connected by Bluetooth.
            console.input(Input::Controller(ControllerEvent::Active { id: 1 }));
        }
        console.presses(&[Action::Down, Action::Right, Action::Accept]);
        console.presses(&[Action::Down; 3]);
        console.presses(&[Action::Right, Action::Accept]);
        Ok(console)
    };
    let mut console = in_airplane_mode(true)?;
    console.presses(&[Action::Down, Action::Accept]);
    notice(&mut console, "notice of a controller that needs Bluetooth");
    let mut console = in_airplane_mode(false)?;
    console.presses(&[Action::Back, Action::Up, Action::Right]);
    console.presses(&[Action::Down; 6]);
    console.press(Action::Accept);
    notice(&mut console, "notice of Bluetooth off");
    let mut console = Console::new(1, scale)?;
    console.input(Input::SoundOutput(SoundOutput::Speakers));
    console.input(Input::Tick);
    console.input(Input::SoundOutput(SoundOutput::Device(
        HEADPHONES.to_owned(),
    )));
    console.input(Input::Tick);
    notice(&mut console, "notice of a sound output with a long name");
    let mut console = Console::new(1, scale)?;
    console.suspend();
    console.open_controllers();
    console.presses(&[Action::Accept, Action::Accept]);
    notice(&mut console, "notice of a game to close to test buttons");
    let mut console = Console::new(1, scale)?;
    console.open_controllers();
    console.presses(&[Action::Accept, Action::Accept]);
    console.input(Input::Test(TestEvent::Ended));
    notice(&mut console, "notice of a test that failed");
    let paired = device("paired", bluetooth::Kind::Gamepad);
    let mut console = Console::new(1, scale)?;
    console.bluetooth(vec![paired.clone()]);
    console.input(Input::Bluetooth(Event::ForgetFailed {
        device: paired.id,
        failure: Failure::Other,
    }));
    notice(&mut console, "notice of a device not forgotten");
    let mut console = Console::new(1, scale)?;
    console.bluetooth(vec![]);
    console.open_pairing_row();
    console.press(Action::Accept);
    console.input(Input::Bluetooth(Event::Found(vec![
        device("found", bluetooth::Kind::Gamepad),
        device("keys", bluetooth::Kind::Keyboard),
    ])));
    console.presses(&[Action::Accept, Action::Down, Action::Accept]);
    notice(&mut console, "notice of a device that waits for another");

    let version = || VERSION.to_owned();
    let drive = DriveId(1);
    for report in [
        updates::Report::Found {
            drive,
            version: version(),
            directory: "/run/media/drive".into(),
        },
        updates::Report::Untrusted(drive),
        updates::Report::Ready { version: version() },
        updates::Report::Stopped(updates::Failure::NotWritten),
        updates::Report::Updated { version: version() },
        updates::Report::RolledBack { version: version() },
    ] {
        let mut console = Console::new(3, scale)?;
        console.plug(1);
        console.input(Input::Update(report.clone()));
        notice(&mut console, &format!("notice of {report:?}"));
    }

    let mut console = Console::new(3, scale)?;
    console.input(Input::ResetRefused);
    notice(&mut console, "notice of a refused factory reset");

    let mut console = Console::new(3, scale)?;
    console.connect_display();
    console.plug(1);
    console.import(Report::Scanned {
        drive: DriveId(1),
        scan: ScanId(1),
        found: Some(found(ScanId(1))?),
    });
    notice(&mut console, "notices of a display and a drive");

    let mut console = Console::new(3, scale)?;
    console.input(Input::LevelKey {
        key: LevelKey::Step {
            level: Level::Volume,
            up: false,
        },
        pressed: true,
    });
    check.view(
        &mut console,
        "NoticeLayer",
        "LevelIndicator",
        "level indicator, muted",
    );
    Ok(())
}

fn no_controller(check: &mut Check, scale: UiScale) -> Result<()> {
    let mut shows = |console: &mut Console, shows: &str, scene: &str| {
        check.view(
            console,
            "NoController",
            shows,
            &format!("no controller, {scene}"),
        );
    };
    let gamepad = DeviceId("gamepad".to_owned());
    let found = Device {
        id: gamepad.clone(),
        name: CONTROLLER.to_owned(),
        address: "gamepad".to_owned(),
        kind: bluetooth::Kind::Gamepad,
        connected: false,
        trusted: false,
    };
    let ended = |result| Event::PairingEnded {
        device: gamepad.clone(),
        result,
    };
    let mut console = Console::new(1, scale)?;
    console.lose_controllers();
    shows(&mut console, "DialogCard", "without Bluetooth");
    console.input(Input::Bluetooth(Event::Adapter(bluetooth::Adapter::On)));
    shows(&mut console, "Spinner", "searching");
    console.input(Input::Bluetooth(Event::Found(vec![found.clone()])));
    console.input(Input::Bluetooth(Event::PairingStarted(gamepad.clone())));
    shows(&mut console, "Spinner", "connecting");
    console.input(Input::Bluetooth(ended(Err(Failure::NoAnswer))));
    shows(&mut console, "DialogCard", "failed");
    console.input(Input::Bluetooth(Event::PairingStarted(gamepad.clone())));
    console.input(Input::Bluetooth(Event::Paired(vec![found.clone()])));
    console.input(Input::Bluetooth(ended(Ok(()))));
    for event in [
        ControllerEvent::Connected { id: 3 },
        ControllerEvent::Connection {
            id: 3,
            connection: Connection::Bluetooth,
        },
        ControllerEvent::Address {
            id: 3,
            address: found.address,
        },
        ControllerEvent::Player { id: 3, number: 1 },
        ControllerEvent::Done,
    ] {
        console.input(Input::Controller(event));
    }
    shows(&mut console, "DialogCard", "waiting for a press");
    Ok(())
}
