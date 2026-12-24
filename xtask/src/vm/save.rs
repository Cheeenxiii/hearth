//! The save of the test ROM, or of the Windows or native test game, exported from the guest as it
//! powers off. It proves what the journal cannot: that the game ran, that the gamepad reached
//! it, and that the save was written.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use anyhow::{Context, Result, bail};
use hearth_games::{GameId, ProfileId};

use super::guest::PLAY_SECONDS;
use super::scenario::Scenario;

/// What each program of `tests/roms` keeps in its save memory after its signature, as
/// little-endian 32-bit numbers.
const SIGNATURE: &[u8] = b"HRTH";
const BOOTS: usize = 4;
const SECONDS: usize = 8;
const PRESSES: usize = 12;

/// Length of `tests/gamepad/recordings/play.rec`, and the buttons it presses.
pub const RECORDING_SECONDS: u32 = 27;
const RECORDING_PRESSES: u32 = 42;

/// Ticks of `tests/windows/game.c` and `tests/program`, which add a byte to `played` at each.
const TICKS_PER_SECOND: u32 = 10;

#[derive(Debug, PartialEq, Eq)]
pub struct Save {
    boots: u32,
    pub seconds: u32,
    presses: u32,
}

impl Save {
    fn parse(ram: &[u8]) -> Option<Self> {
        let number = |offset: usize| -> Option<u32> {
            Some(u32::from_le_bytes(
                ram.get(offset..offset + 4)?.try_into().ok()?,
            ))
        };
        if !ram.starts_with(SIGNATURE) {
            return None;
        }
        Some(Self {
            boots: number(BOOTS)?,
            seconds: number(SECONDS)?,
            presses: number(PRESSES)?,
        })
    }

    /// Reads the save that the test ROM left in `game`, its save directory.
    pub fn read(game: &Path) -> Result<Self> {
        hearth_test_save::saved_ram(game)
            .as_deref()
            .and_then(Self::parse)
            .with_context(|| format!("{} holds no save of the test ROM", game.display()))
    }

    /// Reads the save of the Windows test game, the one game under `saves`.
    fn read_windows(saves: &Path) -> Result<Self> {
        let game = one_game(saves)?;
        Self::read_lengths(
            &hearth_test_save::installed_windows_picture(&game),
            &hearth_test_save::windows_data(&game, "played"),
            &hearth_test_save::windows_data(&game, "presses"),
        )
    }

    /// Reads the save that the native test game left in `game`, its save directory.
    pub fn read_native(game: &Path) -> Result<Self> {
        let home = game.join("home");
        Self::read_lengths(
            &game.join("program/picture"),
            &home.join("played"),
            &home.join("presses"),
        )
    }

    /// What was typed into the native test game that left its save in `game`.
    pub fn typed(game: &Path) -> Result<String> {
        let path = game.join("home/typed");
        match fs::read_to_string(&path) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(String::new()),
            read => read.with_context(|| format!("failed to read {}", path.display())),
        }
    }

    /// Reads the save of a test game that adds a byte to the file of what it counts.
    fn read_lengths(boots: &Path, played: &Path, presses: &Path) -> Result<Self> {
        // The game creates each file with its first byte.
        let length = |path: &Path| -> Result<u32> {
            match fs::metadata(path) {
                Ok(metadata) => Ok(u32::try_from(metadata.len())?),
                Err(error) if error.kind() == ErrorKind::NotFound => Ok(0),
                Err(error) => {
                    Err(error).with_context(|| format!("failed to read {}", path.display()))
                }
            }
        };
        Ok(Self {
            boots: length(boots)?,
            seconds: length(played)? / TICKS_PER_SECOND,
            presses: length(presses)?,
        })
    }

    /// Checks that the game started `starts` times and was played with the recording for
    /// `played` seconds. It must have run for nine tenths of them and seen nine tenths of the
    /// presses, which leaves room for a slow virtual machine.
    pub fn check(&self, starts: u32, played: u32) -> Result<()> {
        if self.boots != starts {
            bail!("the save tells of {} starts, expected {starts}", self.boots);
        }
        if self.seconds < played * 9 / 10 {
            bail!("the game ran for {}s of {played}s of play", self.seconds);
        }
        let presses = played * RECORDING_PRESSES / RECORDING_SECONDS;
        if self.presses < presses * 9 / 10 {
            bail!("the game saw {} of {presses} button presses", self.presses);
        }
        Ok(())
    }
}

/// The save directory of the one game under `saves`, `<profile id>/<game id>/`.
fn one_game(saves: &Path) -> Result<PathBuf> {
    let mut games = Vec::new();
    for profile in directories_of::<ProfileId>(saves)? {
        games.extend(directories_of::<GameId>(&profile)?);
    }
    match <[PathBuf; 1]>::try_from(games) {
        Ok([game]) => Ok(game),
        Err(games) => bail!("{} games have saves, expected one", games.len()),
    }
}

/// The entries of `dir` named by an id.
fn directories_of<Id: FromStr>(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut directories = Vec::new();
    for entry in fs::read_dir(dir).with_context(|| format!("failed to read {}", dir.display()))? {
        let entry = entry?;
        let name = entry.file_name();
        if name.to_str().is_some_and(|name| name.parse::<Id>().is_ok()) {
            directories.push(entry.path());
        }
    }
    Ok(directories)
}

/// Seconds for which `scenario` replays the recording to the game.
fn played(scenario: Scenario) -> u32 {
    match scenario {
        Scenario::Play => PLAY_SECONDS,
        // Whole replays until the time is over, then one on the panel and one on both.
        Scenario::TwoScreens => (PLAY_SECONDS.div_ceil(RECORDING_SECONDS) + 2) * RECORDING_SECONDS,
        // Once before the console restarts and once after it.
        Scenario::ShellKilled
        | Scenario::InputPlumberKilled
        | Scenario::Import
        | Scenario::GamesDrive => 2 * RECORDING_SECONDS,
        // Twice before the console restarts, then once.
        Scenario::WindowsGame => 3 * RECORDING_SECONDS,
        _ => RECORDING_SECONDS,
    }
}

/// Checks the save that `scenario`, which plays, left under `saves`, and returns the
/// seconds the game ran.
pub fn check(scenario: Scenario, saves: &Path) -> Result<u32> {
    let (save, starts) = match scenario {
        Scenario::WindowsGame => (Save::read_windows(saves)?, 2),
        Scenario::Import | Scenario::GamesDrive => (Save::read(&one_game(saves)?)?, 2),
        _ => (Save::read(&one_game(saves)?)?, 1),
    };
    save.check(starts, played(scenario))?;
    Ok(save.seconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ram(numbers: [u32; 3]) -> Vec<u8> {
        let mut ram = SIGNATURE.to_vec();
        ram.extend(numbers.iter().flat_map(|number| number.to_le_bytes()));
        ram.resize(32 * 1024, 0xFF);
        ram
    }

    #[test]
    fn parses_the_test_rom_save() {
        assert_eq!(
            Save::parse(&ram([1, 597, 930])),
            Some(Save {
                boots: 1,
                seconds: 597,
                presses: 930
            })
        );
        assert_eq!(Save::parse(&[0xFF; 32 * 1024]), None);
        assert_eq!(Save::parse(SIGNATURE), None);
    }

    #[test]
    fn a_save_must_show_the_starts_the_time_played_and_the_presses() {
        let check = |starts, [boots, seconds, presses]: [u32; 3]| {
            Save {
                boots,
                seconds,
                presses,
            }
            .check(starts, 600)
        };
        assert!(check(1, [1, 597, 930]).is_ok());
        assert!(check(1, [2, 597, 930]).is_err());
        assert!(check(1, [1, 300, 930]).is_err());
        assert!(check(1, [1, 597, 600]).is_err());
        assert!(check(2, [2, 597, 930]).is_ok());
        assert!(check(2, [1, 597, 930]).is_err());
    }

    #[test]
    fn the_recording_has_the_length_and_presses_expected_of_it() -> Result<()> {
        let recording = include_str!("../../../tests/gamepad/recordings/play.rec");
        let (mut milliseconds, mut presses) = (0, 0);
        for line in recording.lines().filter(|line| !line.starts_with('#')) {
            let [delay, control, value] = line.split(' ').collect::<Vec<_>>()[..] else {
                bail!("unexpected line {line:?}");
            };
            milliseconds += delay.parse::<u32>()?;
            let button = control.starts_with("BTN_") || control.starts_with("ABS_HAT0");
            presses += u32::from(button && value != "0");
        }
        assert_eq!(milliseconds, RECORDING_SECONDS * 1000);
        assert_eq!(presses, RECORDING_PRESSES);
        Ok(())
    }

    #[test]
    fn exactly_one_game_must_have_a_save() -> Result<()> {
        let saves = tempfile::tempdir()?;
        let read = |saves: &Path| one_game(saves).and_then(|game| Save::read(&game));
        let error = |saves: &Path| read(saves).err().map(|error| error.to_string());
        let none = Some("0 games have saves, expected one".to_owned());
        assert_eq!(error(saves.path()), none);
        fs::create_dir(saves.path().join(".removed"))?;
        assert_eq!(
            error(saves.path()),
            none,
            "saves being deleted do not count"
        );
        let profile = saves.path().join(ProfileId::generate().to_string());
        fs::create_dir_all(profile.join("0".repeat(64)))?;
        assert!(error(saves.path()).is_some_and(|error| error.contains("holds no save")));
        let other = saves.path().join(ProfileId::generate().to_string());
        fs::create_dir_all(other.join("1".repeat(64)))?;
        assert_eq!(
            error(saves.path()).as_deref(),
            Some("2 games have saves, expected one")
        );
        assert!(read(&saves.path().join("missing")).is_err());
        Ok(())
    }
}
