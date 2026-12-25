//! hearth-report: writes what is known of the machine and of its start to the self-test
//! drive ([ADR 0061](../../../docs/adr/0061-a-drive-that-tests-a-machine.md)).
//!
//! It runs beside the session and needs nothing of it, so that a machine whose screen stays
//! dark leaves a report too. The power may be cut at any time: everything is on the drive a
//! few seconds after it happened.

mod facts;
mod folder;
mod session;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use anyhow::Context as _;
use hearth_system::journal;
use serde::Serialize;
use signal_hook::consts::SIGTERM;
use signal_hook::iterator::Signals;

use crate::facts::Facts;
use crate::folder::Folder;
use crate::session::Session;

/// Between two rounds of writing.
const INTERVAL: Duration = Duration::from_secs(5);

/// Where systemd-coredump keeps the memory of the programs that crashed.
const CORE_DUMPS: &str = "/var/lib/systemd/coredump";

/// What core dumps leave free on the drive: a long journal is smaller.
const RESERVE: u64 = 64 << 20;

/// The file that sums up the machine and its start.
#[derive(Serialize)]
struct Report<'a> {
    #[serde(flatten)]
    facts: &'a Facts,
    session: &'a Session,
}

fn main() -> ExitCode {
    journal::init();
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("{error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> anyhow::Result<()> {
    let drive = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .context("usage: hearth-report <directory>")?;
    let mut signals = Signals::new([SIGTERM]).context("cannot wait for the end")?;
    let (end, ended) = mpsc::channel();
    thread::spawn(move || {
        if signals.forever().next().is_some() {
            let _ = end.send(());
        }
    });

    let root = Path::new("/");
    let mut session = Session::default();
    let mut folder = Folder::create(&drive, &Facts::read(root).machine.label())?;
    tracing::info!(folder = %folder.path().display(), "writing the report");
    let mut ending = false;
    let mut failure = String::new();
    loop {
        session.follow();
        let report = Report {
            facts: &Facts::read(root),
            session: &session,
        };
        let failures: Vec<String> = [
            folder.write_report(&report),
            folder.append_journal(),
            folder.copy_core_dumps(Path::new(CORE_DUMPS), RESERVE),
        ]
        .into_iter()
        .filter_map(|written| Some(format!("{:#}", written.err()?)))
        .collect();
        // A full drive stays full: it is told once.
        let failures = failures.join("; ");
        if failures != failure {
            if !failures.is_empty() {
                tracing::warn!("the report is incomplete: {failures}");
            }
            failure = failures;
        }
        if ending {
            return Ok(());
        }
        ending = ended.recv_timeout(INTERVAL) != Err(RecvTimeoutError::Timeout);
    }
}
