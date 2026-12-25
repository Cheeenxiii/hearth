//! hearth-recovery: the client that `hearth-recovery.service` starts when the
//! shell has failed for good.

use std::path::PathBuf;
use std::process::ExitCode;
use std::thread;

use anyhow::{Context, anyhow};
use async_io::block_on;
use clap::Parser;
use cxx_qt_lib::QGuiApplication;
use hearth_recovery::bridge::controller::RecoveryController;
use hearth_recovery::system;
use hearth_shell_client::{Host, Translations, View};
use hearth_system::{journal, service};
use tracing::{error, warn};

// `TRANSLATIONS`, every translation of the screen by its locale without the
// encoding, and `SOURCE`, the place there of the source text's.
include!(concat!(env!("OUT_DIR"), "/translations.rs"));

const VIEW: View = View {
    module: "Hearth.Recovery",
    window: "RecoveryWindow",
};

#[derive(Debug, Parser)]
#[command(version, about)]
struct Cli {
    /// Player data, which games have their part of.
    #[arg(long, value_name = "DIR", default_value = "/var/lib/hearth")]
    data_dir: PathBuf,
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

fn run(cli: Cli) -> anyhow::Result<i32> {
    let translations = Translations {
        all: TRANSLATIONS,
        source: SOURCE,
    };
    let language = block_on(translations.system_language()).unwrap_or_else(|error| {
        error!(%error, "cannot read the system locale");
        translations.source_language()
    });

    hearth_recovery::bridge::init();
    let mut app = QGuiApplication::new();
    let (commands, received) = async_channel::unbounded();
    let mut host = Host::start(RecoveryController::create(commands), VIEW, language)?;
    let qt_thread = host
        .qt_thread()
        .ok_or_else(|| anyhow!("the controller is gone"))?;
    // It ends with the process: what it waits for does not end by itself.
    thread::Builder::new()
        .name("system".into())
        .spawn(move || {
            block_on(system::serve(&cli.data_dir, received, |input| {
                if qt_thread
                    .queue(move |controller| controller.handle(input))
                    .is_err()
                {
                    warn!("a report arrived after the screen closed");
                }
            }));
        })
        .context("cannot start the system thread")?;
    if let Some(interval) = service::watchdog_interval_ms() {
        host.start_watchdog(interval);
    }
    service::notify_ready();
    Ok(app
        .as_mut()
        .ok_or_else(|| anyhow!("Qt did not start"))?
        .exec())
}
