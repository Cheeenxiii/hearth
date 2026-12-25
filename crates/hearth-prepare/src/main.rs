//! `hearth-prepare`: the preparation tool, as a command.

use std::env;
use std::io::{self, IsTerminal as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use anyhow::{Context as _, Result, ensure};
use clap::{Args, Parser, Subcommand};
use hearth_prepare::{Candidate, Interrupt, Order, Packer, Verified, search};

/// The program that reads CHD files, beside this one.
const DISC_READER: &str = "hearth-prepare-disc";

/// The folder of the lists of titles, beside this program.
const CATALOG: &str = "catalog";

/// Prepares games for a Hearth console: each becomes one file with its title and its cover.
#[derive(Parser)]
#[command(version)]
struct Arguments {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Lists the games found in these folders and files.
    List {
        #[arg(required = true)]
        paths: Vec<PathBuf>,
    },
    /// Makes a package of each game found in these folders and files.
    Pack(Pack),
}

#[derive(Args)]
struct Pack {
    /// The folder where the packages go.
    #[arg(long, short)]
    output: PathBuf,
    /// The title of the game, when there is only one.
    #[arg(long)]
    title: Option<String>,
    /// An image for the cover of the game, when there is only one.
    #[arg(long)]
    cover: Option<PathBuf>,
    /// A patch to apply to the game, when there is only one: IPS, UPS, BPS, xdelta or PPF.
    #[arg(long)]
    patch: Option<PathBuf>,
    /// Replace the packages that are already there.
    #[arg(long)]
    replace: bool,
    #[arg(required = true)]
    paths: Vec<PathBuf>,
}

fn main() -> Result<ExitCode> {
    tracing_subscriber::fmt()
        .with_writer(io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::builder()
                .with_default_directive(tracing_subscriber::filter::LevelFilter::ERROR.into())
                .from_env_lossy(),
        )
        .init();
    let interrupt = Arc::new(Interrupt::new());
    let stopped = Arc::clone(&interrupt);
    ctrlc::set_handler(move || stopped.stop())?;

    let program = env::current_exe()?;
    let beside = program.parent().context("this program is in no folder")?;
    let disc_reader = beside
        .join(DISC_READER)
        .with_extension(env::consts::EXE_EXTENSION);
    let is_whole = match Arguments::parse().command {
        Command::List { paths } => {
            let (games, is_whole) = find(&paths, &disc_reader, &interrupt)?;
            for game in &games {
                let cover = if game.has_cover() {
                    ", with a cover"
                } else {
                    ""
                };
                println!(
                    "{} ({}, {} bytes{cover})",
                    game.title(),
                    game.system(),
                    game.size()
                );
            }
            is_whole
        }
        Command::Pack(pack) => {
            let (games, is_whole) = find(&pack.paths, &disc_reader, &interrupt)?;
            is_whole
                & make(
                    &pack,
                    &games,
                    &disc_reader,
                    &beside.join(CATALOG),
                    &interrupt,
                )?
        }
    };
    Ok(if is_whole {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// The games at `paths`, and whether all that looks like one is.
fn find(
    paths: &[PathBuf],
    disc_reader: &Path,
    interrupt: &Interrupt,
) -> Result<(Vec<Candidate>, bool)> {
    let mut games = Vec::new();
    let mut is_whole = true;
    for path in paths {
        let (found, refused) = search(path, disc_reader, interrupt)
            .with_context(|| format!("cannot read {}", path.display()))?
            .context("stopped")?;
        if found.is_empty() && refused.is_empty() {
            eprintln!("{}: no game found", path.display());
            is_whole = false;
        }
        for refused in refused {
            let name = refused.file.entry.unwrap_or(refused.file.file);
            eprintln!("{name}: {}", refused.reason);
            is_whole = false;
        }
        games.extend(found);
    }
    Ok((games, is_whole))
}

/// Makes the packages, and says whether each was.
fn make(
    pack: &Pack,
    games: &[Candidate],
    disc_reader: &Path,
    catalog: &Path,
    interrupt: &Interrupt,
) -> Result<bool> {
    let is_for_one = pack.title.is_some() || pack.cover.is_some() || pack.patch.is_some();
    ensure!(
        games.len() <= 1 || !is_for_one,
        "a title, a cover or a patch is for one game, and {} were found",
        games.len()
    );
    let mut packer = Packer::new(&pack.output, disc_reader, catalog, pack.replace);
    let mut is_whole = true;
    for game in games {
        let order = Order {
            game,
            title: pack.title.as_deref(),
            cover: pack.cover.as_deref(),
            patch: pack.patch.as_deref(),
        };
        let mut meter = Meter::default();
        let packed = packer.pack(order, interrupt, &mut |done, total| meter.show(done, total));
        meter.clear();
        match packed {
            Ok(packed) => {
                println!("{}: {}", packed.title, packed.path.display());
                if packed.patched == Some(Verified::No) {
                    println!(
                        "  The patch does not say which game it is for: try the game before you \
                         rely on it."
                    );
                }
            }
            Err(error) => {
                eprintln!("{}: {:#}", game.title(), anyhow::Error::from(error));
                is_whole = false;
            }
        }
        ensure!(interrupt.get().is_none(), "stopped");
    }
    Ok(is_whole)
}

/// How far a package is, on a terminal.
#[derive(Default)]
struct Meter {
    shown: Option<u64>,
}

impl Meter {
    fn show(&mut self, done: u64, total: u64) {
        let percent = done.saturating_mul(100) / total.max(1);
        if self.shown != Some(percent) && io::stderr().is_terminal() {
            self.write(&format!("\r{percent} %"));
            self.shown = Some(percent);
        }
    }

    fn clear(&self) {
        if self.shown.is_some() {
            self.write("\r      \r");
        }
    }

    /// A terminal that cannot be written to is no reason to stop.
    fn write(&self, text: &str) {
        let mut terminal = io::stderr();
        let _ = terminal
            .write_all(text.as_bytes())
            .and_then(|()| terminal.flush());
    }
}
