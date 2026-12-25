//! The shell with text entry open over an empty home, to try the on-screen
//! keyboard and measure it (`cargo xtask text-entry`). It runs under
//! `hearth-compositor`, prints the text entered, and has no library, games
//! or system services.

use std::collections::HashMap;
use std::path::Path;
use std::time::SystemTime;

use anyhow::{Context, anyhow};
use clap::Parser;
use cxx_qt_lib::QGuiApplication;
use hearth_design::avatars;
use hearth_design::text_entry::{Charset, Kind, Limit, Request};
use hearth_games::ProfileId;
use hearth_library::{Profile, ProfileName};
use hearth_shell::audio;
use hearth_shell::bridge::host::Host;
use hearth_shell::controller::{Services, ShellController};
use hearth_shell::covers::Covers;
use hearth_shell::input::now_ms;
use hearth_shell::language::Language;
use hearth_shell::library::Library;
use hearth_shell::paths::Pictures;
use hearth_shell::settings::Settings;
use hearth_shell::state::{Input, Shell, TextSubject};
use hearth_system::journal;

/// The pictures of the profiles and of the themes.
const PICTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../hearth-design/assets");

#[derive(Debug, Parser)]
struct Cli {
    /// Ask for a password rather than a name.
    #[arg(long)]
    password: bool,

    /// The starting text.
    #[arg(long, default_value = "")]
    text: String,

    /// The locale of the interface's language.
    #[arg(long, default_value = "en_GB")]
    language: String,
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    journal::init();

    let (subject, request) = if cli.password {
        (
            TextSubject::Password,
            Request {
                text: cli.text,
                kind: Kind::Password,
                min_chars: 8,
                max: Limit::Chars(63),
                charset: Charset::PrintableAscii,
            },
        )
    } else {
        (
            TextSubject::Name,
            Request {
                text: cli.text,
                kind: Kind::Name,
                min_chars: 1,
                max: Limit::Chars(16),
                charset: Charset::Any,
            },
        )
    };
    let library = Library::new(Vec::new(), HashMap::new());
    let player = Profile {
        id: ProfileId::generate(),
        name: ProfileName::Default(1),
        avatar: avatars::DEFAULT.to_owned(),
        theme: String::new(),
        created: SystemTime::now(),
    };
    let mut shell = Shell::new(Settings::default());
    let language = Language::all()
        .find(|language| language.locale() == cli.language)
        .with_context(|| format!("no translation for {}", cli.language))?;
    // Text entry opens over a home that shows already.
    for input in [
        Input::Language(language),
        Input::LibraryOpened {
            library,
            current: player.id,
            profiles: vec![player],
        },
        Input::ScreenReady,
    ] {
        shell.handle(now_ms(), input);
    }
    shell.ask_text(subject, request, |_, text| {
        match text {
            Some(text) => println!("entered {text}"),
            None => println!("cancelled"),
        }
        Vec::new()
    });

    // What the shell asks of these services stays in the channels.
    let (supervisor, _commands) = async_channel::unbounded();
    let (power, _power_commands) = async_channel::unbounded();
    let (volume, _volumes) = audio::channel();
    let (sounds, _sounds) = pipewire::channel::channel();
    let (brightness, _brightnesses) = async_channel::unbounded();
    let (language, _languages) = async_channel::unbounded();
    let (clock, _clock_commands) = async_channel::unbounded();
    let (importer, _imports) = async_channel::unbounded();
    let (storage, _storage_commands) = async_channel::unbounded();
    let (transfers, _transfers) = async_channel::unbounded();
    let (updates, _update_commands) = async_channel::unbounded();
    let (installer, _disks) = async_channel::unbounded();
    let (bluetooth, _bluetooth_commands) = async_channel::unbounded();
    let (network, _network_commands) = async_channel::unbounded();
    let services = Services {
        supervisor,
        power,
        volume,
        sounds,
        brightness,
        language,
        clock,
        importer,
        storage,
        transfers,
        recipes: async_channel::unbounded().0,
        updates,
        installer,
        bluetooth,
        network,
    };

    hearth_shell::bridge::init();
    let mut app = QGuiApplication::new();
    let controller = ShellController::create(
        shell,
        services,
        Pictures {
            avatars: Path::new(PICTURES).join("avatars"),
            themes: Path::new(PICTURES).join("themes"),
        },
    );
    let mut host = Host::bind(controller, Covers::default())?;
    host.load()?;
    // The state is past its first screen already: only the views are left to
    // load.
    host.qt_thread()
        .context("the shell controller is gone")?
        .queue(ShellController::library_opened)
        .context("the shell closed")?;
    match app
        .as_mut()
        .context("the Qt application could not be created")?
        .exec()
    {
        0 => Ok(()),
        code => Err(anyhow!("the event loop failed with {code}")),
    }
}
