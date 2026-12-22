//! Every text of the interface fits its frame (`docs/design/design-system.md`,
//! "Room for text"): the views of the shell, over its real state, at each
//! interface size and in each language, laid out at the sizes of screens the
//! design targets, with names as long as they come. `check.qml` measures them; no
//! picture is drawn.

mod console;

use std::error::Error;
use std::path::Path;
use std::pin::Pin;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};

use cxx_qt::QObject;
use cxx_qt::casting::Upcast;
use cxx_qt_lib::{
    QGuiApplication, QMap, QMapPair_QString_QVariant, QObjectMutPtr, QQmlApplicationEngine,
    QQmlEngine, QString, QStringList, QUrl, QVariant,
};
use hearth_games::{Exit, SaveError};
use hearth_library::{ImportEnd, ImportReport, Interruption, NotImported, STORAGE_RESERVE};
use hearth_shell::controller::ShellController;
use hearth_shell::drives::DriveId;
use hearth_shell::first_boot::Step;
use hearth_shell::importer::Report;
use hearth_shell::language::Language;
use hearth_shell::settings::UiScale;
use hearth_shell::state::text_entry::{self, Charset, Kind, Limit, Phase, Request};
use hearth_shell::state::{Action, ControllerEvent, Input, PowerRequest, ScanId, TextSubject};

use console::{ARCHIVE, CONTROLLER, Console, DISPLAY, DRIVE, GAME, OTHER_GAME, first_boot, found};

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
/// What a text may be cut short in: names that the interface does not choose.
const NAMES: [&str; 6] = [GAME, OTHER_GAME, CONTROLLER, DISPLAY, DRIVE, ARCHIVE];
/// The most slots before the Library tile.
const ROW_SLOTS: usize = 12;
/// The entries of the HOME menu over a game, on a console with every one.
const MENU_ENTRIES: usize = 8;
const PLAYSTATION_BUTTONS: usize = 12;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// Qt has one language and one application in a process: each language has its own,
/// and each interface size, to share the processors.
#[test]
fn texts_fit_their_frames() -> Result<()> {
    let checks = Language::all()
        .flat_map(|language| (0..UiScale::ALL.len()).map(move |scale| (language, scale)));
    let checks = checks.map(|(language, scale)| {
        Command::new(std::env::current_exe()?)
            .args(["--exact", "--ignored", "--nocapture", "at_this_scale"])
            .env("LC_ALL", format!("{}.UTF-8", language.locale()))
            .env(SCALE, scale.to_string())
            .env("QT_QPA_PLATFORM", "offscreen")
            .env("QT_FORCE_STDERR_LOGGING", "1")
            .spawn()
    });
    let checks = checks.collect::<std::io::Result<Vec<_>>>()?;
    let mut fits = true;
    for mut check in checks {
        fits &= check.wait()?.success();
    }
    assert!(fits, "texts overflow, as listed above");
    Ok(())
}

#[test]
#[ignore = "texts_fit_their_frames runs it in each language, at each interface size"]
fn at_this_scale() -> Result<()> {
    let scale = UiScale::ALL[std::env::var(SCALE)?.parse::<usize>()?];
    hearth_shell::bridge::init();
    let _app = QGuiApplication::new();
    let dir = tempfile::tempdir()?;
    let mut check = Check::new(dir.path())?;
    home(&mut check, scale)?;
    settings(&mut check, scale)?;
    options(&mut check, scale)?;
    home_menu(&mut check, scale)?;
    importing(&mut check, scale)?;
    first_boots(&mut check, scale)?;
    text(&mut check, scale)?;
    notices(&mut check, scale)?;
    assert_eq!(check.faults, 0);
    Ok(())
}

struct Check {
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
            page: QUrl::from_local_file(&page.into()),
            faults: 0,
        })
    }

    /// Lays out one view of the console as it is now.
    fn view(&mut self, console: &mut Console, view: &str, scene: &str) {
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
            ("scene", QVariant::from(&QString::from(scene))),
            ("sizes", list(&SIZES)),
            ("names", list(&NAMES)),
        ] {
            properties.insert(name.into(), value);
        }
        // It stays negative when the page does not load.
        let ended = Arc::new(AtomicI32::new(-1));
        let faults = Arc::clone(&ended);
        let mut engine = QQmlApplicationEngine::new();
        let mut engine = engine.pin_mut();
        engine.as_mut().set_initial_properties(&properties);
        let base: Pin<&mut QQmlEngine> = engine.as_mut().upcast_pin();
        base.on_exit(move |_, code| faults.store(code, Ordering::Relaxed))
            .release();
        engine.load(&self.page);
        let ended = ended.load(Ordering::Relaxed);
        assert!(ended >= 0, "{scene}: the page did not load");
        self.faults += ended;
    }

    fn home(&mut self, console: &mut Console, scene: &str) {
        self.view(console, "HomeScreen", scene);
    }

    fn menu(&mut self, console: &mut Console, scene: &str) {
        self.view(console, "HomeMenu", scene);
    }

    fn companion(&mut self, console: &mut Console, scene: &str) {
        self.view(console, "Companion", scene);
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
    check.home(&mut console, "home without a game");
    check.companion(&mut console, "companion with the clock");

    let mut console = Console::new(3, scale)?;
    check.home(&mut console, "home");
    check.companion(&mut console, "companion with a game played");
    console.presses(&[Action::Right; 2]);
    check.companion(&mut console, "companion with a game never played");
    console.press(Action::Down);
    check.home(&mut console, "home on Import");
    console.press(Action::Right);
    check.home(&mut console, "home on Settings");

    let mut console = Console::new(ROW_SLOTS + 3, scale)?;
    console.presses(&[Action::Right; ROW_SLOTS]);
    check.home(&mut console, "home on the Library tile");
    console.press(Action::Accept);
    check.home(&mut console, "library");

    let mut console = Console::new(3, scale)?;
    console.play();
    check.companion(&mut console, "companion during a game");
    let mut console = Console::new(3, scale)?;
    console.suspend();
    check.home(&mut console, "home with a paused game");
    console.presses(&[Action::Right, Action::Accept]);
    check.home(&mut console, "closing a game to play another");
    Ok(())
}

fn settings(check: &mut Check, scale: UiScale) -> Result<()> {
    let mut console = Console::new(1, scale)?;
    console.connect_display();
    console.presses(&[Action::Down, Action::Right, Action::Accept]);
    let sections = [
        ("Display", 7),
        ("Controllers", 2),
        ("Language and region", 4),
        ("System", 2),
    ];
    for (index, (section, rows)) in sections.into_iter().enumerate() {
        check.home(&mut console, &format!("settings, {section}"));
        console.press(Action::Right);
        for row in 0..rows {
            check.home(&mut console, &format!("settings, {section}, row {row}"));
            // On the last row of all, the page it opens.
            console.press(Action::Down);
        }
        if index + 1 < sections.len() {
            console.presses(&[Action::Back, Action::Down]);
        }
    }
    console.press(Action::Accept);
    check.home(&mut console, "settings, About");
    region(check, scale)
}

/// The pages of Settings > Language and region.
fn region(check: &mut Check, scale: UiScale) -> Result<()> {
    let mut console = Console::new(1, scale)?;
    console.presses(&[Action::Down, Action::Right, Action::Accept]);
    console.presses(&[Action::Down, Action::Down, Action::Right, Action::Accept]);
    check.home(&mut console, "settings, languages");
    console.presses(&[Action::Back, Action::Down, Action::Accept]);
    console.read_clock()?;
    check.home(&mut console, "settings, regions of the time zones");
    console.press(Action::Accept);
    check.home(&mut console, "settings, cities");
    console.presses(&[Action::Back, Action::Back, Action::Down, Action::Accept]);
    for row in ["date", "time"] {
        check.home(&mut console, &format!("settings, clock on the {row}"));
        console.press(Action::Accept);
        console.read_clock()?;
        check.home(&mut console, &format!("settings, editing the {row}"));
        console.presses(&[Action::Back, Action::Down]);
    }
    Ok(())
}

fn options(check: &mut Check, scale: UiScale) -> Result<()> {
    let mut console = Console::new(3, scale)?;
    console.suspend();
    console.press(Action::Option);
    check.home(&mut console, "options of a game");
    console.presses(&[Action::Down, Action::Accept]);
    check.home(&mut console, "game details");
    console.presses(&[Action::Back, Action::Down, Action::Accept]);
    for layout in ["the console's", "original", "matching"] {
        check.home(&mut console, &format!("buttons, {layout} layout"));
        console.press(Action::Right);
    }
    for button in 0..PLAYSTATION_BUTTONS {
        console.press(Action::Down);
        check.home(&mut console, &format!("buttons, button {button}"));
    }
    console.press(Action::Accept);
    check.home(&mut console, "choosing a button");

    let mut console = Console::new(3, scale)?;
    console.suspend();
    console.presses(&[Action::Option, Action::Down, Action::Down, Action::Down]);
    console.press(Action::Accept);
    check.home(&mut console, "closing a game from its options");
    let mut console = Console::new(3, scale)?;
    console.presses(&[Action::Right, Action::Right, Action::Option]);
    check.home(&mut console, "options of a game never played");
    Ok(())
}

fn home_menu(check: &mut Check, scale: UiScale) -> Result<()> {
    let mut console = Console::new(3, scale)?;
    console.connect_display();
    console.play();
    console.press(Action::Guide);
    for entry in 0..MENU_ENTRIES {
        check.menu(&mut console, &format!("HOME menu, entry {entry}"));
        console.press(Action::Right);
        check.menu(&mut console, &format!("HOME menu, entry {entry} changed"));
        console.press(Action::Down);
    }
    console.press(Action::Accept);
    check.menu(&mut console, "power menu");
    console.press(Action::Back);
    console.input(Input::SaveError(Some(SaveError::NoSpace)));
    console.presses(&[Action::Up; 9]);
    console.presses(&[Action::Down, Action::Down, Action::Accept]);
    check.menu(&mut console, "closing a game that cannot save");
    Ok(())
}

fn importing(check: &mut Check, scale: UiScale) -> Result<()> {
    let open = |games| -> Result<Console> {
        let mut console = Console::new(games, scale)?;
        console.presses(&[Action::Down, Action::Accept]);
        Ok(console)
    };
    let (drive, scan) = (DriveId(1), ScanId(1));
    let found = found(scan)?;
    let scanned = |found| Report::Scanned { drive, scan, found };

    let mut console = open(1)?;
    check.home(&mut console, "import without a drive");
    console.press(Action::Accept);
    check.home(&mut console, "import help");
    console.press(Action::Back);
    console.plug(3);
    check.home(&mut console, "import with several drives");

    let mut console = open(1)?;
    console.plug(1);
    console.import(Report::Checked {
        drive,
        scan,
        files: 123_456,
    });
    check.home(&mut console, "import reading the drive");
    console.import(scanned(None));
    check.home(&mut console, "import with an unreadable drive");

    let mut console = open(1)?;
    console.plug(1);
    console.import(Report::FreeSpace(STORAGE_RESERVE + 1_234_567_890));
    console.import(scanned(Some(Arc::clone(&found))));
    check.home(&mut console, "import choosing games");
    for row in 0..found.contents.games.len() {
        console.press(Action::Down);
        check.home(&mut console, &format!("import on game {row}"));
    }
    console.import(Report::FreeSpace(STORAGE_RESERVE));
    check.home(&mut console, "import without room");

    // Every game, as the scan chose them, then what became of them.
    let copy = || -> Result<Console> {
        let mut console = open(1)?;
        console.plug(1);
        console.import(scanned(Some(Arc::clone(&found))));
        console.press(Action::Accept);
        console.import(Report::Copying { index: 0 });
        for copied in [0, 123_456_789, 734_003_200] {
            console.import(Report::Progress {
                copied,
                total: 98_765_432_100,
            });
            console.input(Input::Tick);
        }
        Ok(console)
    };
    let mut console = copy()?;
    check.home(&mut console, "import copying");
    console.press(Action::Accept);
    check.home(&mut console, "import stopping");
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
        let mut console = copy()?;
        console.import(Report::Finished(ImportReport {
            end,
            imported: Vec::new(),
            already_on_console: not_imported.len(),
            not_imported,
        }));
        check.home(&mut console, scene);
    }
    Ok(())
}

fn first_boots(check: &mut Check, scale: UiScale) -> Result<()> {
    let at = |step| Console::prepared(0, scale, first_boot(step));

    check.home(&mut at(Step::Language)?, "first boot, language");
    let mut console = at(Step::Controller)?;
    check.home(&mut console, "first boot, controllers");
    console.input(Input::Controller(ControllerEvent::Active { id: 1 }));
    console.press(Action::Accept);
    check.home(&mut console, "first boot, a controller that responds");
    check.companion(&mut console, "companion during the first boot");

    let mut console = at(Step::DateAndTime)?;
    for row in ["time zone", "date", "time", "time format", "next"] {
        check.home(&mut console, &format!("first boot, clock on the {row}"));
        console.press(Action::Down);
    }
    let mut console = at(Step::DateAndTime)?;
    console.press(Action::Accept);
    console.read_clock()?;
    check.home(&mut console, "first boot, regions of the time zones");
    console.press(Action::Accept);
    check.home(&mut console, "first boot, cities");
    console.presses(&[Action::Back, Action::Back]);
    for row in ["date", "time"] {
        console.presses(&[Action::Down, Action::Accept]);
        console.read_clock()?;
        check.home(&mut console, &format!("first boot, editing the {row}"));
        console.press(Action::Back);
    }

    check.home(&mut at(Step::InterfaceSize)?, "first boot, interface size");
    let mut console = at(Step::Games)?;
    check.home(&mut console, "first boot, games");
    console.plug(1);
    console.import(Report::Scanned {
        drive: DriveId(1),
        scan: ScanId(1),
        found: Some(found(ScanId(1))?),
    });
    check.home(&mut console, "first boot, games to import");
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
        check.home(&mut console, &format!("text entry, {subject:?}"));
        console.press(Action::R2);
        check.home(&mut console, &format!("text entry, {subject:?}, symbols"));
        for phase in [Phase::Down, Phase::Up] {
            console.input(Input::Typing(text_entry::Input::Touch {
                finger: 0,
                phase,
                x: 0.5,
                y: 0.5,
            }));
        }
        check.home(&mut console, &format!("text entry, {subject:?}, by touch"));
    }
    Ok(())
}

fn notices(check: &mut Check, scale: UiScale) -> Result<()> {
    let mut console = Console::new(3, scale)?;
    console.input(Input::EndedUnwatched {
        game: 0,
        exit: Exit::SaveFailed,
    });
    console.input(Input::RequestRefused(PowerRequest::PowerOff));
    check.view(&mut console, "NoticeLayer", "notices of failures");
    console.press(Action::Guide);
    check.view(&mut console, "NoticeLayer", "notices beside the HOME menu");

    let mut console = Console::new(3, scale)?;
    console.connect_display();
    console.plug(1);
    console.import(Report::Scanned {
        drive: DriveId(1),
        scan: ScanId(1),
        found: Some(found(ScanId(1))?),
    });
    check.view(
        &mut console,
        "NoticeLayer",
        "notices of a display and a drive",
    );
    Ok(())
}
