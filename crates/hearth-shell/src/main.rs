//! hearth-shell: the home screen and HOME menu process of Hearth.
//!
//! The Qt event loop runs on the main thread, where the state machine
//! lives; the game supervisor runs on its own thread and reports back
//! through the Qt event loop.

use std::io::ErrorKind;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc;
use std::thread;

use anyhow::{Context, anyhow};
use clap::Parser;
use cxx_qt_lib::QGuiApplication;
use hearth_games::Engines;
use hearth_shell::bridge::host::Host;
use hearth_shell::controller::ShellController;
use hearth_shell::library::Library;
use hearth_shell::paths::Paths;
use hearth_shell::settings::Settings;
use hearth_shell::state::{Input, Shell};
use hearth_shell::supervisor::{Command, Supervisor};
use tracing::{error, info, warn};
use tracing_subscriber::EnvFilter;

#[derive(Debug, Parser)]
#[command(version, about)]
struct Cli {
    /// Player data: games and saves.
    #[arg(long, value_name = "DIR", default_value = "/var/lib/hearth")]
    data_dir: PathBuf,

    /// Engine manifests.
    #[arg(long, value_name = "DIR", default_value = hearth_games::ENGINES_DIR)]
    engines: PathBuf,
}

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .init();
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

fn run(cli: Cli) -> anyhow::Result<i32> {
    let paths = Paths::new(cli.engines, &cli.data_dir);
    let engines = Engines::load(&paths.engines)
        .with_context(|| format!("cannot load the engines in {}", paths.engines.display()))?;
    let library = match Library::scan(&paths.games, &engines) {
        Ok(library) => library,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            info!(dir = %paths.games.display(), "no games folder yet");
            Library::default()
        }
        Err(error) => {
            return Err(anyhow!(error).context(format!(
                "cannot list the games in {}",
                paths.games.display()
            )));
        }
    };
    info!(titles = library.len(), "library scanned");

    hearth_shell::bridge::init();
    let mut app = QGuiApplication::new();
    let (commands, receiver) = async_channel::unbounded::<Command>();
    let controller = ShellController::create(Shell::new(library.clone()), commands);
    let mut host = Host::bind(controller)?;
    let qt_thread = host
        .qt_thread()
        .ok_or_else(|| anyhow!("the shell controller is gone"))?;

    let (ready, started) = mpsc::channel();
    let supervisor = thread::Builder::new()
        .name("supervisor".into())
        .spawn(move || {
            async_io::block_on(async move {
                let report = move |input| {
                    if qt_thread
                        .queue(move |controller| controller.handle_now(input))
                        .is_err()
                    {
                        warn!("a game report arrived after the shell closed");
                    }
                };
                match start_supervisor(engines, paths, &library, report).await {
                    Ok(supervisor) => {
                        if ready.send(Ok(())).is_ok() {
                            supervisor.run(receiver).await;
                        }
                    }
                    Err(error) => {
                        if ready.send(Err(error)).is_err() {
                            error!("the shell ended before the supervisor started");
                        }
                    }
                }
            });
        })
        .context("cannot start the supervisor thread")?;
    started
        .recv()
        .map_err(|_| anyhow!("the supervisor thread ended"))??;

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

/// Connects the supervisor and adopts the game a previous shell left
/// running, before any game effect can be issued.
async fn start_supervisor<R: Fn(Input)>(
    engines: Engines,
    paths: Paths,
    library: &Library,
    report: R,
) -> anyhow::Result<Supervisor<R>> {
    let mut supervisor = Supervisor::connect(engines, paths, Settings::default(), report)
        .await
        .context("cannot reach systemd")?;
    supervisor
        .recover(library)
        .await
        .context("cannot recover the game of a previous shell")?;
    Ok(supervisor)
}
