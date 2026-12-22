//! The player data the shell starts with: libraries of a few games, which
//! leave empty slots in the recent row, and of more games than the row
//! holds, imported and played through `hearth-library` as the shell's own
//! import and sessions would record them.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result, ensure};
use hearth_games::SystemId;
use hearth_library::{ImportEnd, Interrupt, Library};

/// Game titles, as file names on the drive; the first `PLAYED` imported are
/// played, the first most recently.
pub const TITLES: [&str; 16] = [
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
pub const PROFILES: [&str; 3] = ["fox", "owl", "panda"];
/// The profile that plays the game.
pub const PLAYER: usize = 1;
const COVER_SIZE: (u32, u32) = (600, 400);
const NEW_GAME_SIZE: u64 = 32 * 1024 * 1024;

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
    let library = Library::open(data, catalog)
        .with_context(|| format!("cannot open a library in {}", data.display()))?;
    if titles.is_empty() {
        return Ok(());
    }
    for (index, title) in titles.iter().enumerate() {
        // What the test core accepts, and distinct contents: a game's id is
        // the hash of its file.
        fs::write(
            drive.join(format!("{title}.gba")),
            format!("HEARTH-TEST shell screens {index}"),
        )?;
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
    let now = SystemTime::now();
    for (rank, title) in titles.iter().take(PLAYED).enumerate() {
        let game = games
            .iter()
            .find(|game| game.title == *title)
            .with_context(|| format!("{title} is not in the library"))?;
        let hours = u64::try_from(rank + 1)?;
        let ended = now - Duration::from_secs(hours * 3600);
        library.record_session(&player, &game.id, ended, Duration::from_secs(hours * 1500))?;
    }
    Ok(())
}

/// Whether [`PLAYER`] is the current profile and played the first of
/// [`TITLES`], and nothing else.
pub fn check_player(data: &Path, catalog: &Path) -> Result<Vec<String>> {
    let library = Library::open(data, catalog)
        .with_context(|| format!("cannot open the library in {}", data.display()))?;
    let profiles = library.profiles()?;
    let player = profiles.get(PLAYER).context("a profile is missing")?;
    let mut failures = Vec::new();
    if library.current_profile()?.map(|current| current.id) != Some(player.id) {
        failures.push(format!("{} is not the current profile", player.name));
    }
    let games = library.games()?;
    let played: Vec<_> = library
        .history(&player.id)?
        .keys()
        .filter_map(|id| games.iter().find(|game| game.id == *id))
        .map(|game| game.title.clone())
        .collect();
    if played != TITLES[..1] {
        failures.push(format!("{} played {played:?}", player.name));
    }
    Ok(failures)
}

/// Fills a USB drive beside `data`: new games, one with a cover, two that
/// [`create`] imported, and a damaged package. Returns where it is.
pub fn usb_drive(data: &Path) -> Result<PathBuf> {
    let drive = data.with_file_name("usb");
    fs::create_dir(&drive)?;
    for (index, title) in NEW_TITLES.iter().enumerate() {
        let game = File::create(drive.join(format!("{title}.gba")))?;
        game.set_len(NEW_GAME_SIZE - u64::try_from(index)?)?;
    }
    let cover = File::create(drive.join(format!("{}.png", NEW_TITLES[0])))?;
    let mut cover = png::Encoder::new(cover, COVER_SIZE.0, COVER_SIZE.1);
    cover.set_color(png::ColorType::Grayscale);
    let bands =
        (0..COVER_SIZE.1).flat_map(|y| (0..COVER_SIZE.0).map(move |x| (x + y).to_le_bytes()[0]));
    cover
        .write_header()?
        .write_image_data(&bands.collect::<Vec<_>>())?;
    for (index, title) in TITLES.iter().take(USB_GAMES - NEW_TITLES.len()).enumerate() {
        fs::write(
            drive.join(format!("{title}.gba")),
            format!("HEARTH-TEST shell screens {index}"),
        )?;
    }
    fs::write(drive.join("Zephyr Pier.hearth"), "not a package")?;
    Ok(drive)
}
