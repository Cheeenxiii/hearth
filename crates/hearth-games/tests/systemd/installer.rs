//! The probe engine as the main process of an installation unit: it writes what it sees of
//! the console to the staging directory, then ends as it is told.

use std::env;
use std::fs;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process;
use std::thread;

use anyhow::Context as _;

/// Written in the staging directory: the names of the files beside the installer, one a line.
pub const FILES_SEEN: &str = "files-seen";

/// Written there too: the locale of the unit.
pub const LOCALE_SEEN: &str = "locale-seen";

/// Written there too, when the unit has a display that accepts it.
pub const DISPLAY_REACHED: &str = "display-reached";

/// Written there too, when it updates a game: the text of the game's file [`GAME_FILE`].
pub const GAME_SEEN: &str = "game-seen";
pub const GAME_FILE: &str = "game";

/// How far the probe says it is.
pub const PROGRESS: u32 = 250;

#[derive(clap::Args, Debug)]
pub struct Options {
    /// Exit with this status; without it, run until killed.
    #[arg(long)]
    exit: Option<i32>,
    #[arg(long)]
    kind: String,
    #[arg(long)]
    staging_dir: PathBuf,
    #[arg(long)]
    content_dir: Option<PathBuf>,
    installer: PathBuf,
}

pub fn run(options: &Options) -> anyhow::Result<()> {
    anyhow::ensure!(options.kind == "msi", "kind {}", options.kind);
    fs::read(&options.installer)?;
    let directory = options.installer.parent().context("no directory")?;
    let mut names = Vec::new();
    for entry in fs::read_dir(directory)? {
        names.push(entry?.file_name().to_string_lossy().into_owned());
    }
    names.sort();
    fs::write(options.staging_dir.join(FILES_SEEN), names.join("\n"))?;
    fs::write(options.staging_dir.join(LOCALE_SEEN), env::var("LANG")?)?;
    anyhow::ensure!(
        fs::OpenOptions::new()
            .append(true)
            .open(&options.installer)
            .is_err(),
        "the installer can be written"
    );
    if let Some(content_dir) = &options.content_dir {
        fs::copy(
            content_dir.join(GAME_FILE),
            options.staging_dir.join(GAME_SEEN),
        )?;
        anyhow::ensure!(
            fs::write(content_dir.join("written"), "").is_err(),
            "the game can be written"
        );
    }
    if let Some(display) = env::var_os("WAYLAND_DISPLAY") {
        UnixStream::connect(display)?;
        fs::write(options.staging_dir.join(DISPLAY_REACHED), "")?;
    }
    anyhow::ensure!(
        !Path::new("/dev/input").exists(),
        "the controllers are there"
    );
    sd_notify::notify(&[sd_notify::NotifyState::Status(&PROGRESS.to_string())])?;
    match options.exit {
        Some(status) => process::exit(status),
        None => loop {
            thread::park();
        },
    }
}
