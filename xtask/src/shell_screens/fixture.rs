//! The player data the shell starts with: libraries of a few games, which
//! leave empty slots in the recent row, and of more games than the row
//! holds, imported and played through `hearth-library` as the shell's own
//! import and sessions would record them.

use std::fs::{self, File};
use std::path::Path;
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result, ensure};
use hearth_games::SystemId;
use hearth_library::{ImportEnd, Interrupt, Library};

/// Game titles, as file names on the drive; the first `PLAYED` imported are
/// played, the first most recently.
pub const TITLES: [&str; 16] = [
    "Glass Lighthouse",
    // Markup, which shows as written.
    "<small>",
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

/// The game with a cover, by its place in [`TITLES`] and in the recent row.
pub const COVERED: usize = 1;
/// The colours of the two halves of its cover, twice as wide as high.
pub const COVER_HALVES: [[u8; 3]; 2] = [[0xc0, 0x40, 0x40], [0x40, 0x40, 0xc0]];
const COVER_SIZE: (u32, u32) = (2400, 1200);
/// The game that is slow to open, by its place in [`TITLES`] and in the
/// recent row: its content ends as the test core expects of one.
pub const SLOW: usize = 2;
const SLOW_SUFFIX: &str = "SLOW";

/// Games played, at most: the others are ordered by the date they were
/// added.
const PLAYED: usize = 12;

/// Imports the first `games` of [`TITLES`] into the library under `data`
/// and records sessions of the first [`PLAYED`] of them.
pub fn create(data: &Path, catalog: &Path, games: usize) -> Result<()> {
    let titles = TITLES.get(..games).context("more games than titles")?;
    let drive = data.with_file_name("drive");
    fs::create_dir_all(&drive)?;
    fs::create_dir_all(catalog)?;
    let library = Library::open(&data.join("library"), catalog)
        .with_context(|| format!("cannot open a library in {}", data.display()))?;
    if titles.is_empty() {
        return Ok(());
    }
    for (index, title) in titles.iter().enumerate() {
        // What the test core accepts, and distinct contents: a game's id is
        // the hash of its file.
        let suffix = if index == SLOW { SLOW_SUFFIX } else { "" };
        fs::write(
            drive.join(format!("{title}.gba")),
            format!("HEARTH-TEST shell screens {index}{suffix}"),
        )?;
        if index == COVERED {
            write_cover(&drive.join(format!("{title}.png")))?;
        }
    }
    let interrupt = Interrupt::new();
    let contents = library
        .scan(&drive, &[SystemId::Gba], &interrupt, |_| {})?
        .context("the scan was interrupted")?;
    let candidates: Vec<_> = contents.new_games().cloned().collect();
    ensure!(
        candidates.len() == titles.len(),
        "found {} of {} games on the drive",
        candidates.len(),
        titles.len()
    );
    let report = library.import(&candidates, &interrupt, |_| {})?;
    ensure!(
        report.end == ImportEnd::Completed && report.imported.len() == titles.len(),
        "imported {} of {} games",
        report.imported.len(),
        titles.len()
    );
    let games = library.games()?;
    let now = SystemTime::now();
    for (rank, title) in titles.iter().take(PLAYED).enumerate() {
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

fn write_cover(path: &Path) -> Result<()> {
    let (width, height) = COVER_SIZE;
    let mut cover = png::Encoder::new(File::create(path)?, width, height);
    cover.set_color(png::ColorType::Rgb);
    let half = usize::try_from(width / 2)?;
    let row = COVER_HALVES.map(|colour| colour.repeat(half)).concat();
    cover
        .write_header()?
        .write_image_data(&row.repeat(usize::try_from(height)?))?;
    Ok(())
}
