//! hearth-compositor: Hearth's display server.
//!
//! It owns the outputs: it applies each panel's orientation before any
//! client connects, draws its own image on every output, and shows clients
//! fullscreen above it. It never draws a cursor.

mod accept;
mod backend;
mod capture;
mod capture_protocol;
mod controller_protocol;
mod decoration_protocol;
mod display_source;
mod displays;
mod game_protocol;
mod handlers;
mod input;
mod layout;
mod orientation;
mod output_level;
mod popups;
mod protocols;
mod retained;
mod scene;
mod service;
mod shell_protocol;
mod stage;
mod state;
mod windows;

use std::path::PathBuf;
use std::process::ExitCode;

use calloop::signals::{Signal, Signals};
use clap::Parser;
use smithay::reexports::calloop::EventLoop;
use smithay::reexports::wayland_server::Display;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::prelude::*;

use crate::backend::headless::{Headless, VirtualOutputSpec};
use crate::backend::{Backend, control, drm::Drm};
use crate::capture::Captures;
use crate::service::Service;
use crate::state::{Hearth, State};

/// The events that may wait for a client that does not read them, in bytes,
/// before it is disconnected. The library's default holds only seconds of
/// touches, and a game may read nothing for longer while it loads.
const CLIENT_BUFFER_SIZE: usize = 1024 * 1024;

#[derive(Debug, Parser)]
#[command(version, about)]
struct Cli {
    /// Drive virtual outputs rendered in memory instead of the DRM devices
    /// of the seat.
    #[arg(long)]
    headless: bool,

    /// Virtual display connected at startup, `NAME:WIDTHxHEIGHT[:ORIENTATION]`
    /// (orientation: normal, upside-down, left-side-up, right-side-up).
    #[arg(long = "output", value_name = "SPEC", requires = "headless")]
    outputs: Vec<VirtualOutputSpec>,

    /// Control socket that connects, disconnects, touches and captures virtual
    /// displays.
    #[arg(long, value_name = "PATH", requires = "headless")]
    control: Option<PathBuf>,
}

fn main() -> ExitCode {
    init_logging();
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("{error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> anyhow::Result<()> {
    let mut event_loop: EventLoop<'static, State> = EventLoop::try_new()?;
    let loop_handle = event_loop.handle();

    // Blocks SIGTERM and SIGINT in this thread. It must come before anything
    // that starts threads (Mesa does when the renderer is created), so that
    // every thread inherits the mask and the signals reach the event loop.
    let signal = event_loop.get_signal();
    loop_handle
        .insert_source(
            Signals::new(&[Signal::SIGTERM, Signal::SIGINT])?,
            move |event, _, state| {
                tracing::info!(signal = ?event.signal(), "stopping");
                state.hearth.stopping();
                signal.stop();
            },
        )
        .map_err(|e| e.error)?;

    let display: Display<State> = Display::new()?;
    let capture_display: Display<State> = Display::new()?;
    for display in [&display, &capture_display] {
        display
            .handle()
            .backend_handle()
            .set_default_max_buffer_size(CLIENT_BUFFER_SIZE);
    }
    let service = Service::start(&loop_handle)?;
    let mut hearth = Hearth::new(
        &display,
        &capture_display,
        loop_handle.clone(),
        event_loop.get_signal(),
        service,
    )?;

    let backend = if cli.headless {
        let mut headless = Headless::new()?;
        for spec in cli.outputs {
            headless.connect(&mut hearth, spec, None)?;
        }
        Backend::Headless(headless)
    } else {
        Backend::Drm(Drm::new(&mut hearth)?)
    };
    hearth.listen(display, capture_display)?;
    // Last: a test that finds it finds the Wayland socket too.
    let control_socket = cli
        .control
        .map(|path| control::listen(&loop_handle, path))
        .transpose()?;

    let mut state = State {
        hearth,
        backend,
        captures: Captures::default(),
    };
    event_loop.run(None, &mut state, State::after_dispatch)?;
    drop(control_socket);
    Ok(())
}

/// Logs to the journal when started by systemd with its output on the
/// journal (`JOURNAL_STREAM` is set), else to stderr.
fn init_logging() {
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,smithay=warn"));
    let journal = std::env::var_os("JOURNAL_STREAM")
        .is_some()
        .then(|| tracing_journald::layer().ok())
        .flatten();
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
