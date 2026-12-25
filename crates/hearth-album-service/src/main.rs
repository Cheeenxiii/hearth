//! hearth-album: takes pictures of the game in front and keeps them in the album
//! ([ADR 0086](../../../docs/adr/0086-pictures-and-clips-of-games.md)). It is a process of its
//! own because a driver can crash the one that captures and encodes, and a crate of its own so
//! that the shell, which reads the album, links neither.
//!
//! The bus starts it at the first request, and it leaves once it has had none for a while.

mod service;
mod source;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context as _;
use clap::Parser;
use hearth_album::Album;
use hearth_system::journal;
use zbus::Connection;

use crate::source::Compositor;

/// How long the program stays without a request.
const LINGER: Duration = Duration::from_secs(10);

#[derive(Parser)]
#[command(about)]
struct Cli {
    /// Where the pictures and the clips are kept.
    #[arg(long, value_name = "DIR", default_value = hearth_album::DIRECTORY)]
    album: PathBuf,
}

fn main() -> ExitCode {
    journal::init();
    match run(&Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("{error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: &Cli) -> anyhow::Result<()> {
    let album = Album::open(&cli.album)
        .with_context(|| format!("cannot open the album in {}", cli.album.display()))?;
    if let Err(error) = album.clear_leftovers() {
        tracing::error!(%error, "cannot delete what a crash left in the album");
    }
    async_io::block_on(async {
        let bus = Connection::session()
            .await
            .context("cannot reach the session bus")?;
        service::serve(&bus, album, Arc::new(Compositor), LINGER)
            .await
            .context("cannot serve the album")
    })
}
