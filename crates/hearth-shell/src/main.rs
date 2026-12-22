//! hearth-shell: the home screen and HOME menu process of Hearth.
//!
//! The Qt event loop runs on the main thread, where the state machine
//! lives; the game supervisor runs on its own thread and reports back
//! through the Qt event loop.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, mpsc};
use std::thread;

use anyhow::{Context, anyhow};
use clap::Parser;
use cxx_qt::CxxQtThread;
use cxx_qt_lib::QGuiApplication;
use futures_util::future::{self, Either};
use hearth_games::{Engines, Games, SystemId};
use hearth_shell::bridge::host::Host;
use hearth_shell::controller::{Services, ShellController};
use hearth_shell::importer::{Finds, Importer};
use hearth_shell::installation::Found;
use hearth_shell::language::{self, Language};
use hearth_shell::library::Library;
use hearth_shell::paths::{CATALOG_DIR, Paths};
use hearth_shell::service;
use hearth_shell::settings::Settings;
use hearth_shell::state::{Input, Shell};
use hearth_shell::supervisor::{Command, Supervisor};
use hearth_shell::{audio, backlight, clock, drives, first_boot, installation, logind, updates};
use tracing::{error, info, warn};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::prelude::*;

#[derive(Debug, Parser)]
#[command(version, about)]
struct Cli {
    /// Player data: the library and saves.
    #[arg(long, value_name = "DIR", default_value = "/var/lib/hearth")]
    data_dir: PathBuf,

    /// Catalog files that name games.
    #[arg(long, value_name = "DIR", default_value = CATALOG_DIR)]
    catalog: PathBuf,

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
    init_logging();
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

/// Logs to the journal when started by systemd with its output on the
/// journal (`JOURNAL_STREAM` is set), else to stderr. In the journal, a
/// field keeps its own name, upper-cased (`GAME`), as the shell contract
/// says.
fn init_logging() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let journal = std::env::var_os("JOURNAL_STREAM")
        .is_some()
        .then(|| tracing_journald::layer().ok())
        .flatten()
        .map(|layer| layer.with_field_prefix(None));
    let registry = tracing_subscriber::registry().with(filter);
    match journal {
        Some(journal) => registry.with(journal).init(),
        None => registry
            .with(
                tracing_subscriber::fmt::layer()
                    .with_writer(std::io::stderr)
                    .with_ansi(false),
            )
            .init(),
    }
}

fn run(cli: Cli) -> anyhow::Result<i32> {
    let mut paths = Paths::new(cli.engines, cli.catalog, &cli.data_dir);
    let installs = installation::is_offered(&cli.kernel_command_line)
        .context("cannot read the kernel command line")?;
    if installs {
        paths.first_boot = installation::first_boot_record(&cli.installation);
    }
    let settings = Settings::load(&paths.settings);
    let first_step = first_boot::first_step(&paths.first_boot);
    let engines = Engines::load(&paths.engines)
        .with_context(|| format!("cannot load the engines in {}", paths.engines.display()))?;

    // The supervisor thread opens the library and connects to systemd, then
    // waits for the Qt side before it recovers a game and serves commands.
    let (commands, receiver) = async_channel::unbounded::<Command>();
    let (volume, volumes) = audio::channel();
    let (brightness, brightnesses) = async_channel::unbounded();
    let (power, power_commands) = async_channel::unbounded();
    let (language_choice, languages) = async_channel::unbounded();
    let (clock, clock_commands) = async_channel::unbounded();
    let (importer, imports) = async_channel::unbounded();
    let (updates, update_commands) = async_channel::unbounded();
    let (installer, disks) = async_channel::unbounded();
    let systems: Vec<_> = SystemId::ALL
        .into_iter()
        .filter(|&system| engines.for_system(system).is_some())
        .collect();
    let finds = Finds::default();
    let (ready, opened) = mpsc::sync_channel(1);
    let supervised = settings.clone();
    let update_files = updates::Files {
        source: cli.updates,
        record: paths.update.clone(),
    };
    let (imported_systems, importer_finds) = (systems.clone(), finds.clone());
    let (bound, controller_ready) = mpsc::sync_channel::<CxxQtThread<ShellController>>(1);
    let supervisor = thread::Builder::new()
        .name("supervisor".into())
        .spawn(move || {
            async_io::block_on(async move {
                let (opened, language, installation) =
                    future::join3(open(&engines, &paths), language::current(), async {
                        if installs {
                            installation::found().await
                        } else {
                            Found::Nothing
                        }
                    })
                    .await;
                let language = language.unwrap_or_else(|error| {
                    error!(%error, "cannot read the system locale");
                    Language::default()
                });
                let (games, store, library) = match opened {
                    Ok(opened) => opened,
                    Err(error) => {
                        if ready.send(Err(error)).is_err() {
                            error!("the shell ended before the supervisor started");
                        }
                        return;
                    }
                };
                if ready
                    .send(Ok((library.clone(), language, installation)))
                    .is_err()
                {
                    return;
                }
                let Ok(qt_thread) = controller_ready.recv() else {
                    return;
                };
                let report = move |input| {
                    if qt_thread
                        .queue(move |controller| controller.handle_now(input))
                        .is_err()
                    {
                        warn!("a report arrived after the shell closed");
                    }
                };
                let volume_report = report.clone();
                let audio =
                    audio::follow(volumes, move |volume| volume_report(Input::Volume(volume)));
                if let Err(error) = audio {
                    error!(%error, "cannot follow the volume");
                }
                let update_report = report.clone();
                if let Err(error) = updates::start(update_files, update_commands, move |update| {
                    update_report(Input::Update(update));
                }) {
                    error!(%error, "cannot update the system");
                }
                let importer = Importer::new(
                    Arc::clone(&store),
                    imported_systems,
                    importer_finds,
                    report.clone(),
                );
                let language_report = report.clone();
                let language_answer = report.clone();
                let clock_answer = report.clone();
                let zone_report = report.clone();
                let followed = if installs {
                    drives::Kind::Installable
                } else {
                    drives::Kind::Usb
                };
                let install_report = report.clone();
                let follow_system = future::join5(
                    future::join3(
                        logind::serve(power_commands, report.clone()),
                        logind::watch_power(report.clone()),
                        logind::watch_lid(report.clone()),
                    ),
                    backlight::serve(brightnesses, report.clone()),
                    future::join(
                        language::serve(languages, move |language, taken| {
                            language_answer(Input::LanguageAnswered { language, taken });
                        }),
                        language::watch(move |language| language_report(Input::Language(language))),
                    ),
                    future::join(
                        clock::serve(clock_commands, move |command, taken| {
                            clock_answer(Input::ClockAnswered { command, taken });
                        }),
                        clock::watch(move |zone| zone_report(Input::TimeZone(zone))),
                    ),
                    future::join3(
                        importer.serve(imports),
                        installation::serve(cli.installation, disks, move |report| {
                            install_report(Input::Installation(report));
                        }),
                        drives::follow(followed, report.clone()),
                    ),
                );
                let mut supervisor =
                    Supervisor::new(games, store, engines, paths, supervised, report);
                // The system is followed for as long as the supervisor serves.
                let served = Box::pin(async move {
                    supervisor.recover(&library).await;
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
    let (library, language, installation) = opened
        .recv()
        .map_err(|_| anyhow!("the supervisor thread ended"))??;
    info!(games = library.len(), "library opened");

    hearth_shell::bridge::init();
    let mut app = QGuiApplication::new();
    let mut shell = Shell::new(library, settings);
    shell.set_language(language);
    if installs {
        if let Found::UnderWay(disk) = &installation
            && installer.try_send(disk.clone()).is_err()
        {
            error!("nothing follows the installation");
        }
        shell.begin_installer(&installation);
    } else if let Some(step) = first_step {
        shell.begin_first_boot(step);
    }
    let services = Services {
        supervisor: commands,
        power,
        volume,
        brightness,
        language: language_choice,
        clock,
        importer,
        updates,
        installer,
    };
    let controller = ShellController::create(shell, services, systems);
    let mut host = Host::bind(controller, finds)?;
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

/// Opens the library and connects to systemd: without them the shell has
/// nothing to offer. Returns the games the state starts with.
async fn open(
    engines: &Engines,
    paths: &Paths,
) -> anyhow::Result<(Games, Arc<hearth_library::Library>, Library)> {
    let (root, catalog) = (paths.library.clone(), paths.catalog.clone());
    let store = blocking::unblock(move || hearth_library::Library::open(&root, &catalog))
        .await
        .with_context(|| format!("cannot open the library in {}", paths.library.display()))?;
    let store = Arc::new(store);
    let reader = Arc::clone(&store);
    let games = blocking::unblock(move || reader.games())
        .await
        .context("cannot read the library")?;
    let systemd = Games::connect(&paths.data)
        .await
        .context("cannot reach systemd")?;
    Ok((systemd, store, Library::playable(games, engines)))
}
