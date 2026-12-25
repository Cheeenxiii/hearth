//! hearth-shell: the home screen and quick access process of Hearth.
//!
//! The Qt event loop runs on the main thread, where the state machine
//! lives; the game supervisor runs on its own thread and reports back
//! through the Qt event loop.

use std::env;
use std::fs::File;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, mpsc};
use std::thread;

use anyhow::{Context, anyhow};
use clap::Parser;
use cxx_qt::CxxQtThread;
use cxx_qt_lib::QGuiApplication;
use futures_util::future::{self, Either};
use hearth_games::{Engines, Games, ProfileId};
use hearth_library::Profile;
use hearth_shell::bridge::host::Host;
use hearth_shell::controller::{Services, ShellController};
use hearth_shell::covers::Covers;
use hearth_shell::first_boot::Step;
use hearth_shell::importer::{Finds, Importer};
use hearth_shell::installation::Found;
use hearth_shell::installers::{Installers, Preparers, Unpackers};
use hearth_shell::language;
use hearth_shell::library::Library;
use hearth_shell::logind::Inhibit;
use hearth_shell::paths::{AVATARS_DIR, CATALOG_DIR, Paths, Pictures, THEMES_DIR};
use hearth_shell::profiles;
use hearth_shell::recipes::{self, Recipes};
use hearth_shell::settings::Settings;
use hearth_shell::state::{Input, Shell};
use hearth_shell::supervisor::{Command, Supervisor};
use hearth_shell::transfers::Transfers;
use hearth_shell::{
    audio, backlight, clock, drives, first_boot, installation, logind, machine, sounds, storage,
    updates, upower,
};
use hearth_system::{journal, service};
use hearth_wireless::{bluetooth, network};
use tracing::{error, info, warn};

#[derive(Debug, Parser)]
#[command(version, about)]
struct Cli {
    /// Player data: the library and saves.
    #[arg(long, value_name = "DIR", default_value = "/var/lib/hearth")]
    data_dir: PathBuf,

    /// Catalog files that name games.
    #[arg(long, value_name = "DIR", default_value = CATALOG_DIR)]
    catalog: PathBuf,

    /// Pictures that profiles have.
    #[arg(long, value_name = "DIR", default_value = AVATARS_DIR)]
    avatars: PathBuf,

    /// Pictures of the themes.
    #[arg(long, value_name = "DIR", default_value = THEMES_DIR)]
    themes: PathBuf,

    /// The program that reads discs.
    #[arg(long, value_name = "FILE", default_value = hearth_library::DISC_READER)]
    disc_reader: PathBuf,

    /// Engine manifests.
    #[arg(long, value_name = "DIR", default_value = hearth_games::ENGINES_DIR)]
    engines: PathBuf,

    /// Where the system looks for updates: a link that the shell makes to the
    /// USB drive that holds one.
    #[arg(long, value_name = "LINK", default_value = updates::SOURCE)]
    updates: PathBuf,

    /// The kernel command line, which tells the installation medium.
    #[arg(long, value_name = "FILE", default_value = installation::KERNEL_COMMAND_LINE)]
    kernel_command_line: PathBuf,

    /// What the installer shares with the unit that installs the system.
    #[arg(long, value_name = "DIR", default_value = installation::DIRECTORY)]
    installation: PathBuf,
}

fn main() -> ExitCode {
    journal::init();
    match run(Cli::parse()) {
        Ok(0) => ExitCode::SUCCESS,
        Ok(code) => {
            error!(code, "the event loop failed");
            ExitCode::FAILURE
        }
        Err(error) => {
            error!("{error:#}");
            ExitCode::FAILURE
        }
    }
}

/// Whether no shell ran before this one in the session, which the runtime
/// directory of the unit remembers.
fn is_first_start() -> anyhow::Result<bool> {
    let directory = env::var_os("RUNTIME_DIRECTORY").context("RUNTIME_DIRECTORY is not set")?;
    match File::create_new(Path::new(&directory).join("started")) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(error).context("cannot write in the runtime directory"),
    }
}

fn run(cli: Cli) -> anyhow::Result<i32> {
    let mut paths = Paths::new(
        cli.engines,
        cli.catalog,
        cli.disc_reader,
        Pictures {
            avatars: cli.avatars,
            themes: cli.themes,
        },
        &cli.data_dir,
    );
    let installs = installation::is_offered(&cli.kernel_command_line)
        .context("cannot read the kernel command line")?;
    if installs {
        paths.first_boot = installation::first_boot_record(&cli.installation);
    }
    let first_start = is_first_start().unwrap_or_else(|error| {
        warn!("cannot tell a start from a restart: {error:#}");
        false
    });
    let pictures = paths.pictures.clone();
    let settings = Settings::load(&paths.settings);

    // The supervisor thread opens the library and connects to systemd while
    // Qt starts and shows the boot scene.
    let (commands, receiver) = async_channel::unbounded::<Command>();
    let (volume, volumes) = audio::channel();
    let (brightness, brightnesses) = async_channel::unbounded();
    let (power, power_commands) = async_channel::unbounded();
    let (language_choice, languages) = async_channel::unbounded();
    let (clock, clock_commands) = async_channel::unbounded();
    let (bluetooth, bluetooth_commands) = async_channel::unbounded();
    let (network, network_commands) = async_channel::unbounded();
    let (importer, imports) = async_channel::unbounded();
    let (storage, storage_commands) = async_channel::unbounded();
    let (transfers, orders) = async_channel::unbounded();
    let (recipes, recipe_commands) = async_channel::unbounded();
    let (updates, update_commands) = async_channel::unbounded();
    let (installer, disks) = async_channel::unbounded();
    let under_way = installer.clone();
    let finds = Finds::default();
    let supervised = settings.clone();
    let update_files = updates::Files {
        source: cli.updates,
        record: paths.update.clone(),
    };
    let covers = Covers::new(finds.clone());
    let opened_covers = covers.clone();
    let (bound, controller_ready) = mpsc::sync_channel::<CxxQtThread<ShellController>>(1);
    let supervisor = thread::Builder::new()
        .name("supervisor".into())
        .spawn(move || {
            async_io::block_on(async move {
                let (opened, language, installation) =
                    future::join3(open(&paths), language::current(), async {
                        if installs {
                            Some(installation::found().await)
                        } else {
                            None
                        }
                    })
                    .await;
                let Ok(qt_thread) = controller_ready.recv() else {
                    return;
                };
                let Opened {
                    engines,
                    games,
                    store,
                    library,
                    profiles,
                    player,
                    first_step,
                } = match opened {
                    Ok(opened) => opened,
                    Err(error) => {
                        error!("{error:#}");
                        if qt_thread.queue(ShellController::start_failed).is_err() {
                            warn!("the library failed to open after the shell closed");
                        }
                        return;
                    }
                };
                info!(games = library.len(), "library opened");
                opened_covers.open(Arc::clone(&store));
                let report = move |input| {
                    if qt_thread
                        .queue(move |controller| controller.handle_now(input))
                        .is_err()
                    {
                        warn!("a report arrived after the shell closed");
                    }
                };
                if first_start {
                    report(Input::PoweredOn);
                }
                match language {
                    Ok(language) => report(Input::Language(language)),
                    Err(error) => error!(%error, "cannot read the system locale"),
                }
                if let Some(found) = installation {
                    if let Found::UnderWay(disk) = &found
                        && under_way.try_send(disk.clone()).is_err()
                    {
                        error!("nothing follows the installation");
                    }
                    report(Input::Installer(found));
                } else if let Some(step) = first_step {
                    report(Input::FirstBoot(step));
                }
                report(Input::LibraryOpened {
                    library: library.clone(),
                    profiles,
                    current: player,
                });
                let sound_report = report.clone();
                let audio = audio::follow(volumes, move |event| {
                    sound_report(match event {
                        audio::Event::Volume(volume) => Input::Volume(volume),
                        audio::Event::Output(output) => Input::SoundOutput(output),
                    });
                });
                if let Err(error) = audio {
                    error!(%error, "cannot follow the sound output");
                }
                let update_report = report.clone();
                if let Err(error) = updates::start(update_files, update_commands, move |update| {
                    update_report(Input::Update(update));
                }) {
                    error!(%error, "cannot update the system");
                }
                let stay_awake = || {
                    async_io::block_on(logind::inhibit(Inhibit::Sleep)).inspect_err(
                        |error| warn!(%error, "the console may sleep while games are copied"),
                    )
                };
                let importer = Importer::new(
                    Arc::clone(&store),
                    library.systems().to_vec(),
                    finds.clone(),
                    games.engines_cache(),
                    report.clone(),
                    stay_awake,
                );
                let carried = Transfers::new(
                    Arc::clone(&store),
                    Recipes::new(Arc::clone(&store), finds, report.clone()),
                    report.clone(),
                    stay_awake,
                );
                let recipe_store = Arc::clone(&store);
                let recipe_report = report.clone();
                let language_report = report.clone();
                let language_answer = report.clone();
                let language_games = games.clone();
                let clock_answer = report.clone();
                let zone_report = report.clone();
                let followed = if installs {
                    drives::Kind::Installable
                } else {
                    drives::Kind::Usb
                };
                let install_report = report.clone();
                let (recovered, recovery) = async_channel::bounded::<()>(1);
                let bluetooth_report = report.clone();
                let network_report = report.clone();
                let network_time_report = report.clone();
                let storage_report = report.clone();
                let follow_system = future::join5(
                    future::join3(
                        logind::serve(power_commands, report.clone()),
                        logind::watch_power(report.clone()),
                        logind::watch_lid(report.clone()),
                    ),
                    future::join3(
                        backlight::serve(brightnesses, report.clone()),
                        upower::watch(report.clone()),
                        machine::watch(engines.clone(), report.clone()),
                    ),
                    future::join(
                        language::serve(languages, language_games, move |language, taken| {
                            language_answer(Input::LanguageAnswered { language, taken });
                        }),
                        language::watch(move |language| language_report(Input::Language(language))),
                    ),
                    future::join3(
                        clock::serve(clock_commands, move |command, taken| {
                            clock_answer(Input::ClockAnswered { command, taken });
                        }),
                        clock::watch(move |zone| zone_report(Input::TimeZone(zone))),
                        clock::watch_network_time(move |set| {
                            network_time_report(Input::NetworkTime(set));
                        }),
                    ),
                    future::join4(
                        future::join(
                            async {
                                // An installation of a shell before this one may still write.
                                let _ = recovery.recv().await;
                                future::join3(
                                    importer.serve(imports),
                                    carried.serve(orders),
                                    recipes::serve(recipe_store, recipe_commands, recipe_report),
                                )
                                .await;
                            },
                            storage::serve(Arc::clone(&store), storage_commands, move |report| {
                                storage_report(Input::Storage(report))
                            }),
                        ),
                        future::join(
                            installation::serve(cli.installation, disks, move |report| {
                                install_report(Input::Installation(report));
                            }),
                            drives::follow(followed, report.clone()),
                        ),
                        bluetooth::serve(bluetooth_commands, move |event| {
                            bluetooth_report(Input::Bluetooth(event));
                        }),
                        network::serve(network_commands, move |event| {
                            network_report(Input::Network(event));
                        }),
                    ),
                );
                let mut supervisor =
                    Supervisor::new(games, store, engines, paths, supervised, report);
                // The system is followed for as long as the supervisor serves.
                let served = Box::pin(async move {
                    supervisor.recover(&library, player).await;
                    drop(recovered);
                    supervisor.run(receiver).await;
                });
                if let Either::Right((_, served)) =
                    future::select(served, Box::pin(follow_system)).await
                {
                    served.await;
                }
            });
        })
        .context("cannot start the supervisor thread")?;

    hearth_shell::bridge::init();
    let mut app = QGuiApplication::new();
    let shell = Shell::new(settings);
    let services = Services {
        supervisor: commands,
        power,
        volume,
        sounds: sounds::play().context("cannot start the interface sounds")?,
        brightness,
        language: language_choice,
        clock,
        importer,
        recipes,
        storage,
        transfers,
        updates,
        installer,
        bluetooth,
        network,
    };
    let controller = ShellController::create(shell, services, pictures);
    let mut host = Host::bind(controller, covers)?;
    let qt_thread = host
        .qt_thread()
        .ok_or_else(|| anyhow!("the shell controller is gone"))?;
    bound
        .send(qt_thread)
        .map_err(|_| anyhow!("the supervisor thread ended"))?;

    if let Some(interval_ms) = service::watchdog_interval_ms() {
        host.start_watchdog(interval_ms);
        info!(interval_ms, "watchdog enabled");
    }
    host.load()?;
    let code = match app.as_mut() {
        Some(app) => app.exec(),
        None => return Err(anyhow!("the Qt application could not be created")),
    };
    drop(host);
    if supervisor.join().is_err() {
        error!("the supervisor thread failed");
    }
    Ok(code)
}

/// What the supervisor works with, and what the interface starts with.
struct Opened {
    engines: Engines,
    games: Games,
    store: Arc<hearth_library::Library>,
    library: Library,
    profiles: Vec<Profile>,
    player: ProfileId,
    first_step: Option<Step>,
}

/// Loads the engines, opens the library and connects to systemd: without
/// them the shell has nothing to offer. Reads the games, the profiles
/// with the current one's history, and the first boot's record.
async fn open(paths: &Paths) -> anyhow::Result<Opened> {
    let engines = Engines::load(&paths.engines)
        .with_context(|| format!("cannot load the engines in {}", paths.engines.display()))?;
    let (data, catalog) = (paths.data.clone(), paths.catalog.clone());
    let disc_reader = paths.disc_reader.clone();
    let store =
        blocking::unblock(move || hearth_library::Library::open(&data, &catalog, &disc_reader))
            .await
            .with_context(|| format!("cannot open the library in {}", paths.data.display()))?;
    let games = Games::connect(&paths.data)
        .await
        .context("cannot reach systemd")?;
    let store = store.with_unpacker(Unpackers(games.clone()));
    let store = match Preparers::new(games.clone(), &engines) {
        Some(preparers) => store.with_preparer(preparers),
        None => store,
    };
    let store = Arc::new(match Installers::new(games.clone(), &engines) {
        Some(installers) => store.with_installers(installers),
        None => store,
    });
    let reader = Arc::clone(&store);
    let ((profiles, player), titles) = blocking::unblock(move || {
        let profiles = profiles::open(&reader)?;
        Ok::<_, hearth_library::Error>((profiles, reader.games()?))
    })
    .await
    .context("cannot read the library")?;
    Ok(Opened {
        library: Library::playable(titles, player.history, &engines),
        profiles,
        player: player.profile,
        engines,
        games,
        store,
        first_step: first_boot::first_step(&paths.first_boot),
    })
}
