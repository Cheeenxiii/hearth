//! The player data the shell starts with: libraries of a few games, which
//! leave empty slots in the recent row, and of more games than the row
//! holds, imported and played through `hearth-library` as the shell's own
//! import and sessions would record them.

use std::fs::{self, File};
use std::io::Write;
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

/// Games played then removed, of which only the saves are left: more than
/// their list shows at once.
pub const REMOVED_TITLES: [&str; 14] = [
    "Amber Tide",
    "Birch Lantern",
    "Clover Station",
    "Drift Meadow",
    "Echo Summit",
    "Foxglove Lane",
    "Glass Orchard",
    "Heron Point",
    "Indigo Mill",
    "Jasper Creek",
    "Larkspur Hill",
    "Marble Quay",
    "Nettle Wood",
    "Walnut Cove",
];
const SAVE_SIZE: usize = 128 * 1024;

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
const COVER_SIZE: (u32, u32) = (600, 400);
const GAME_SIZE_STEP: u64 = 512 * 1024;
/// The two colours of the bands of a cover.
const COVER_COLOURS: [([u8; 3], [u8; 3]); 4] = [
    ([0x1d, 0x3f, 0x72], [0x2f, 0x6f, 0xb5]),
    ([0x7a, 0x2e, 0x1f], [0xd0, 0x6a, 0x2c]),
    ([0x1f, 0x5a, 0x46], [0x3f, 0xa0, 0x74]),
    ([0x4c, 0x2a, 0x66], [0x9a, 0x5a, 0xb0]),
];
const NEW_GAME_SIZE: u64 = 32 * 1024 * 1024;

/// Games played, at most: the others are ordered by the date they were
/// added.
pub const PLAYED: usize = 12;

/// Imports the first `games` of [`TITLES`] into the library under `data`
/// and records sessions of the first [`PLAYED`] of them by the console's one
/// profile, and leaves the saves of [`REMOVED_TITLES`]. Without games it leaves the
/// profile to the shell to create.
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
    let imported = titles.len() + REMOVED_TITLES.len();
    for (index, title) in titles.iter().chain(&REMOVED_TITLES).enumerate() {
        write_game(&drive, title, index)?;
        if index >= PLAYED {
            write_cover(&drive, title, index)?;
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
        candidates.len() == imported,
        "found {} of {imported} games on the drive",
        candidates.len()
    );
    let report = library.import(&candidates, &interrupt, |_| {});
    ensure!(
        report.end == ImportEnd::Completed && report.imported.len() == imported,
        "imported {} of {imported} games",
        report.imported.len()
    );
    let player = library.create_profile("default")?.id;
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
    for title in REMOVED_TITLES {
        let removed = games
            .iter()
            .find(|game| game.title == title)
            .with_context(|| format!("{title} is not in the library"))?;
        let save = library
            .create_save_dir(&player, &removed.id)?
            .context("the profile is not in the library")?;
        fs::write(save.join("game.sav"), vec![0; SAVE_SIZE])?;
        library.remove(&removed.id)?;
    }
    Ok(())
}

/// The game of [`TITLES`] at `index`: what the test core accepts, larger than
/// the one before. A game's id is the hash of its file.
fn write_game(drive: &Path, title: &str, index: usize) -> Result<()> {
    let mut game = File::create(drive.join(format!("{title}.gba")))?;
    write!(game, "HEARTH-TEST shell screens {index}")?;
    game.set_len((u64::try_from(index)? + 1) * GAME_SIZE_STEP)?;
    Ok(())
}

/// A cover beside the game `title`: a ring on bands, in colours of its
/// `index`.
fn write_cover(drive: &Path, title: &str, index: usize) -> Result<()> {
    let (width, height) = COVER_SIZE;
    let (dark, bright) = COVER_COLOURS[index % COVER_COLOURS.len()];
    let centre = (width / 2, height / 2);
    let pixels = (0..height).flat_map(|y| {
        (0..width).flat_map(move |x| {
            let from_centre = x.abs_diff(centre.0).pow(2) + y.abs_diff(centre.1).pow(2);
            let ring = (90 * 90..140 * 140).contains(&from_centre);
            let band = (x + y) / 50 % 2 == 0;
            match (ring, band) {
                (true, _) => [0xff; 3],
                (false, true) => dark,
                (false, false) => bright,
            }
        })
    });
    let file = File::create(drive.join(format!("{title}.png")))?;
    let mut cover = png::Encoder::new(file, width, height);
    cover.set_color(png::ColorType::Rgb);
    cover
        .write_header()?
        .write_image_data(&pixels.collect::<Vec<_>>())?;
    Ok(())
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
    write_cover(&drive, NEW_TITLES[0], 0)?;
    for (index, title) in TITLES.iter().take(USB_GAMES - NEW_TITLES.len()).enumerate() {
        write_game(&drive, title, index)?;
    }
    fs::write(drive.join("Zephyr Pier.hearth"), "not a package")?;
    Ok(drive)
}
