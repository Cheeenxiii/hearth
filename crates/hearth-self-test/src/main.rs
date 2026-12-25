//! hearth-self-test: the client that `hearth-self-test.service` starts before
//! the shell, on the self-test drive only.

use std::process::{self, ExitCode};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use anyhow::{Context, anyhow};
use async_io::block_on;
use cxx_qt::CxxQtThread;
use cxx_qt_lib::QGuiApplication;
use hearth_self_test::bridge::controller::SelfTestController;
use hearth_self_test::outcomes;
use hearth_self_test::state::{Input, Report};
use hearth_shell_client::{Host, Translations, View};
use hearth_system::journal;
use tracing::error;

// `TRANSLATIONS`, every translation of the screens by its locale without the
// encoding, and `SOURCE`, the place there of the source text's.
include!(concat!(env!("OUT_DIR"), "/translations.rs"));

const VIEW: View = View {
    module: "Hearth.SelfTest",
    window: "SelfTestWindow",
};

/// Between two looks at the time.
const TICK: Duration = Duration::from_millis(100);
/// A program that shows no sign of life for this long hangs, as in a driver that
/// cannot draw. A slow machine takes a while to read it and to start.
const HUNG: Duration = Duration::from_secs(60);

fn main() -> ExitCode {
    journal::init();
    match run() {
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

fn run() -> anyhow::Result<i32> {
    let outcomes = outcomes::path().context("the unit gives no STATE_DIRECTORY")?;
    outcomes::write(&outcomes, &Report::default()).context("cannot write the outcomes")?;
    let (alive, signs) = mpsc::channel();
    thread::Builder::new()
        .name("watch".into())
        .spawn(move || watch(&signs))
        .context("cannot start the thread of the watch")?;
    let translations = Translations {
        all: TRANSLATIONS,
        source: SOURCE,
    };
    let language = block_on(translations.system_language()).unwrap_or_else(|error| {
        error!(%error, "cannot read the system locale");
        translations.source_language()
    });

    let sounds = hearth_sounds::play("hearth-self-test")?;
    hearth_self_test::bridge::init();
    let mut app = QGuiApplication::new();
    let host = Host::start(SelfTestController::create(outcomes, sounds), VIEW, language)?;
    let qt_thread = host
        .qt_thread()
        .ok_or_else(|| anyhow!("the controller is gone"))?;
    thread::Builder::new()
        .name("time".into())
        .spawn(move || tell_time(&qt_thread, &alive))
        .context("cannot start the thread of the time")?;
    Ok(app
        .as_mut()
        .ok_or_else(|| anyhow!("Qt did not start"))?
        .exec())
}

/// Tells the controller the time until it is gone, and the watch that the event
/// loop runs.
fn tell_time(controller: &CxxQtThread<SelfTestController>, alive: &Sender<()>) {
    loop {
        let alive = alive.clone();
        let queued = controller.queue(move |controller| {
            controller.handle(Input::Tick);
            // The watch lives as long as its senders.
            let _ = alive.send(());
        });
        if queued.is_err() {
            return;
        }
        thread::sleep(TICK);
    }
}

/// Ends a program that hangs, whose core dump tells where.
fn watch(alive: &Receiver<()>) {
    loop {
        match alive.recv_timeout(HUNG) {
            Ok(()) => {}
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {
                error!("the program hangs");
                process::abort();
            }
        }
    }
}
