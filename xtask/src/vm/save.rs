//! The test ROM's save, exported from the guest as it powers off. It proves what the
//! journal cannot: that the game ran, that the gamepad reached it, and that its save
//! is on the disk.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use super::guest::PLAY_SECONDS;
use super::scenario::Scenario;

/// What `tests/roms/hearth-test` keeps in battery RAM after its signature, as
/// little-endian 32-bit numbers.
const SIGNATURE: &[u8] = b"HRTH";
const BOOTS: usize = 4;
const SECONDS: usize = 8;
const PRESSES: usize = 12;

/// Length of `tests/gamepad/recordings/play.rec`, which presses more than one button per
/// second.
const RECORDING_SECONDS: u32 = 27;

#[derive(Debug, PartialEq, Eq)]
struct Save {
    boots: u32,
    seconds: u32,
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

    /// Reads the save of the one game under `saves`.
    fn read(saves: &Path) -> Result<Self> {
        let games = fs::read_dir(saves)
            .and_then(|entries| {
                entries
                    .map(|entry| Ok(entry?.path()))
                    .collect::<Result<Vec<PathBuf>, _>>()
            })
            .with_context(|| format!("failed to read {}", saves.display()))?;
        let [game] = games.as_slice() else {
            bail!("{} games have saves, expected one", games.len());
        };
        hearth_test_save::saved_ram(game)
            .as_deref()
            .and_then(Self::parse)
            .with_context(|| format!("{} holds no save of the test ROM", game.display()))
    }

    /// Checks that the game started once and was played for `played` seconds: it ran for
    /// nine tenths of them at least, which leaves room for a slow virtual machine, and
    /// saw a press per second.
    fn check(&self, played: u32) -> Result<()> {
        if self.boots != 1 {
            bail!("the game started {} times, expected once", self.boots);
        }
        if self.seconds < played * 9 / 10 {
            bail!("the game ran for {}s of {played}s of play", self.seconds);
        }
        if self.presses < played {
            bail!(
                "the game saw {} button presses in {played}s of play",
                self.presses
            );
        }
        Ok(())
    }
}

/// Seconds for which `scenario` replays the recording to the game.
fn played(scenario: Scenario) -> u32 {
    match scenario {
        Scenario::Play => PLAY_SECONDS,
        Scenario::ShellKilled => 2 * RECORDING_SECONDS,
        _ => RECORDING_SECONDS,
    }
}

/// Checks the save that `scenario`, which plays, left under `saves`.
pub fn check(scenario: Scenario, saves: &Path) -> Result<()> {
    Save::read(saves)?.check(played(scenario))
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
    fn a_save_must_show_one_start_the_time_played_and_the_presses() {
        let check = |boots, seconds, presses| {
            Save {
                boots,
                seconds,
                presses,
            }
            .check(600)
        };
        assert!(check(1, 597, 930).is_ok());
        assert!(check(2, 597, 930).is_err());
        assert!(check(1, 300, 930).is_err());
        assert!(check(1, 597, 0).is_err());
    }

    #[test]
    fn exactly_one_game_must_have_a_save() -> Result<()> {
        let saves = tempfile::tempdir()?;
        assert!(Save::read(saves.path()).is_err());
        fs::create_dir(saves.path().join("game"))?;
        assert!(Save::read(saves.path()).is_err());
        assert!(Save::read(&saves.path().join("missing")).is_err());
        Ok(())
    }
}
