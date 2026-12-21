//! The player data the shell starts with: a library large enough to fill
//! the recent row and scroll it, imported and played through
//! `hearth-library` as the shell's own import and sessions would record
//! them.

use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result, ensure};
use hearth_games::SystemId;
use hearth_library::{ImportEnd, Interrupt, Library};

/// Game titles, as file names on the drive; the first `PLAYED` are played,
/// the first most recently.
const TITLES: [&str; 16] = [
    "Glass Lighthouse",
    "Hollow Kettle",
    "Amber Orchard",
    "Copper Tide",
    "Dusk Meadow",
    "Ember Lantern",
    "Fable Mill",
    "Granite Path",
    "Ivory Gate",
    "Juniper Vale",
    "Kestrel Bay",
    "Lumen Forge",
    "Moss Hollow",
    "Night Harbor",
    "Opal Ridge",
    "Pebble Run",
];

/// More than the recent row holds, so that it is full.
pub const PLAYED: usize = 12;

/// Imports the games into the library under `data` and records sessions.
pub fn create(data: &Path, catalog: &Path) -> Result<()> {
    let drive = data.with_file_name("drive");
    fs::create_dir_all(&drive)?;
    fs::create_dir_all(catalog)?;
    for (index, title) in TITLES.iter().enumerate() {
        // Distinct contents: a game's id is the hash of its file.
        fs::write(
            drive.join(format!("{title}.gba")),
            format!("hearth shell screens {index}"),
        )?;
    }
    let library = Library::open(&data.join("library"), catalog)
        .with_context(|| format!("cannot open a library in {}", data.display()))?;
    let interrupt = Interrupt::new();
    let contents = library
        .scan(&drive, &[SystemId::Gba], &interrupt, |_| {})?
        .context("the scan was interrupted")?;
    let candidates: Vec<_> = contents.new_games().cloned().collect();
    ensure!(
        candidates.len() == TITLES.len(),
        "found {} of {} games on the drive",
        candidates.len(),
        TITLES.len()
    );
    let report = library.import(&candidates, &interrupt, |_| {})?;
    ensure!(
        report.end == ImportEnd::Completed && report.imported.len() == TITLES.len(),
        "imported {} of {} games",
        report.imported.len(),
        TITLES.len()
    );
    let games = library.games()?;
    let now = SystemTime::now();
    for (rank, title) in TITLES.iter().take(PLAYED).enumerate() {
        let game = games
            .iter()
            .find(|game| game.title == *title)
            .with_context(|| format!("{title} is not in the library"))?;
        let hours = u64::try_from(rank + 1)?;
        let ended = now - Duration::from_secs(hours * 3600);
        library.record_session(&game.id, ended, Duration::from_secs(hours * 1500))?;
    }
    Ok(())
}
