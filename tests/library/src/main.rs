//! Imports the games of a folder into the player's library, as an import from
//! a USB drive does, so that a level 3 scenario starts with games on the
//! console. It goes through `hearth-library` like the shell, and imports only
//! games of the systems an installed engine runs.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::Parser;
use hearth_games::{ENGINES_DIR, Engines, SystemId};
use hearth_library::{DISC_READER, ImportEnd, Interrupt, Library, Place};

#[derive(Parser)]
struct Args {
    /// Folder of game files to import.
    games: PathBuf,
    /// The player's data, which holds the library.
    #[arg(long, default_value = "/var/lib/hearth")]
    data_dir: PathBuf,
    /// Catalog files that name games.
    #[arg(long, default_value = "/usr/share/hearth/catalog")]
    catalog: PathBuf,
    /// Engine manifests.
    #[arg(long, default_value = ENGINES_DIR)]
    engines: PathBuf,
}

fn main() -> Result<()> {
    let args = Args::parse();
    let engines = Engines::load(&args.engines).context("loading the engines")?;
    let systems: Vec<SystemId> = SystemId::ALL
        .into_iter()
        .filter(|&system| engines.for_system(system).is_some())
        .collect();
    let library = Library::open(&args.data_dir, &args.catalog, Path::new(DISC_READER))
        .context("opening the library")?;
    let interrupt = Interrupt::new();
    let contents = library
        .scan(
            std::slice::from_ref(&args.games),
            &systems,
            &interrupt,
            |_| {},
        )?
        .context("the scan was interrupted")?;
    let candidates: Vec<_> = contents.new_games().cloned().collect();
    let report = library.import(&candidates, Place::Console, &interrupt, |_| {});
    if report.end != ImportEnd::Completed || !report.not_imported.is_empty() {
        bail!("import incomplete: {report:?}");
    }
    println!("imported {} games", report.imported.len());
    Ok(())
}
