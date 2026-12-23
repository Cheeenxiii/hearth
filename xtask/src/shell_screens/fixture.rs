//! The player data the shell starts with: libraries of a few games, which
//! leave empty slots in the recent row, and of more games than the row
//! holds, imported and played through `hearth-library` as the shell's own
//! import and sessions would record them.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result, ensure};
use hearth_games::SystemId;
use hearth_library::{DISC_READER, ImportEnd, Interrupt, Library};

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

/// The games of [`usb_drive`].
pub const USB_GAMES: usize = 10;
/// Its new games, all as large as a GBA cartridge at most, so that the copy
/// takes a while.
const NEW_TITLES: [&str; USB_GAMES - 2] = [
    "Quartz Harbour",
    "Rowan Court",
    "Saffron Skies",
    "The Long Way Back to the Lantern Market at the End of Winter",
    "Umber Station",
    "Velvet Canal",
    "Willow Exchange",
    "Yarrow Fields",
];
/// The pictures of the profiles of a library with games, the first one
/// current: it played them.
pub const PROFILES: [&str; 3] = ["cubes/fox", "birds-and-cats/cat-05", "people/child-19"];
/// The profile that plays the game.
pub const PLAYER: usize = 1;
const NEW_GAME_SIZE: u64 = 32 * 1024 * 1024;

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
/// and records sessions of the first [`PLAYED`] of them by the first of
/// [`PROFILES`]. Without games it leaves the one profile to the shell to
/// create.
pub fn create(data: &Path, catalog: &Path, games: usize) -> Result<()> {
    let titles = TITLES.get(..games).context("more games than titles")?;
    let drive = data.with_file_name("drive");
    fs::create_dir_all(&drive)?;
    fs::create_dir_all(catalog)?;
    let library = Library::open(data, catalog, Path::new(DISC_READER))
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
        .scan(
            std::slice::from_ref(&drive),
            &[SystemId::Gba],
            &interrupt,
            |_| {},
        )?
        .context("the scan was interrupted")?;
    let candidates: Vec<_> = contents.new_games().cloned().collect();
    ensure!(
        candidates.len() == titles.len(),
        "found {} of {} games on the drive",
        candidates.len(),
        titles.len()
    );
    let report = library.import(&candidates, &interrupt, |_| {});
    ensure!(
        report.end == ImportEnd::Completed && report.imported.len() == titles.len(),
        "imported {} of {} games",
        report.imported.len(),
        titles.len()
    );
    let profiles = PROFILES
        .iter()
        .map(|avatar| library.create_profile(avatar))
        .collect::<Result<Vec<_>, _>>()?;
    let player = profiles[0].id;
    let games = library.games()?;
    // The row goes by the time a game was added until it is played later.
    let added = SystemTime::now();
    for (rank, title) in titles.iter().take(PLAYED).enumerate() {
        let game = games
            .iter()
            .find(|game| game.title == *title)
            .with_context(|| format!("{title} is not in the library"))?;
        let hours = u64::try_from(rank + 1)?;
        let ended = added + Duration::from_secs(u64::try_from(PLAYED - rank)?);
        library.record_session(&player, &game.id, ended, Duration::from_secs(hours * 1500))?;
    }
    Ok(())
}

/// Whether [`PLAYER`] is the current profile and has played one game, the
/// only one it was given to play.
pub fn check_player(data: &Path, catalog: &Path) -> Result<Vec<String>> {
    let library = Library::open(data, catalog, Path::new(DISC_READER))
        .with_context(|| format!("cannot open the library in {}", data.display()))?;
    let profiles = library.profiles()?;
    let player = profiles.get(PLAYER).context("a profile is missing")?;
    let mut failures = Vec::new();
    if library.current_profile()?.map(|current| current.id) != Some(player.id) {
        failures.push(format!("{:?} is not the current profile", player.name));
    }
    let played = library.history(&player.id)?.len();
    if played != 1 {
        failures.push(format!("{:?} has played {played} games", player.name));
    }
    Ok(failures)
}

/// Fills a USB drive beside `data`: new games with a cover, two that
/// [`create`] imported, and a damaged package. Returns where it is.
pub fn usb_drive(data: &Path) -> Result<PathBuf> {
    let drive = data.with_file_name("usb");
    fs::create_dir(&drive)?;
    let cover = data.with_file_name("cover.png");
    write_cover(&cover)?;
    for (index, title) in NEW_TITLES.iter().enumerate() {
        let game = File::create(drive.join(format!("{title}.gba")))?;
        game.set_len(NEW_GAME_SIZE - u64::try_from(index)?)?;
        fs::copy(&cover, drive.join(format!("{title}.png")))?;
    }
    for (index, title) in TITLES.iter().take(USB_GAMES - NEW_TITLES.len()).enumerate() {
        fs::write(
            drive.join(format!("{title}.gba")),
            format!("HEARTH-TEST shell screens {index}"),
        )?;
    }
    fs::write(drive.join("Zephyr Pier.hearth"), "not a package")?;
    Ok(drive)
}

/// Makes a USB drive beside `data` that holds an update, as far as the shell
/// looks at it. Returns where it is.
pub fn update_drive(data: &Path) -> Result<PathBuf> {
    let drive = data.with_file_name("update");
    fs::create_dir(&drive)?;
    for file in ["SHA256SUMS", "hearth_next.efi"] {
        fs::write(drive.join(file), "")?;
    }
    Ok(drive)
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
