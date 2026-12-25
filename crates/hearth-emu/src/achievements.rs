//! The achievements of the game, watched in the console's memory
//! ([ADR 0090](../../../docs/adr/0090-achievements.md)).

use std::fs;
use std::path::Path;

use anyhow::Context as _;
use hearth_achievements::watch::WatchList;
use hearth_engine::AchievementProgress;
use hearth_rcheevos::{Console, Measured, Memory, Runtime};

pub struct Achievements {
    pub console: Console,
    runtime: Runtime,
    watched: Vec<u32>,
}

impl Achievements {
    /// Those of the file at `path`, for a game of `system`; `None` when there is nothing
    /// to watch. One whose condition is not understood is left out.
    pub fn read(path: &Path, system: &str) -> anyhow::Result<Option<Achievements>> {
        let console =
            console(system).with_context(|| format!("no achievements on the system {system}"))?;
        let text =
            fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
        let list =
            WatchList::read(&text).with_context(|| format!("cannot read {}", path.display()))?;
        let mut runtime = Runtime::new();
        let mut watched = Vec::new();
        for achievement in list.achievements {
            match runtime.watch(achievement.id, &achievement.condition) {
                Ok(()) => watched.push(achievement.id),
                Err(hearth_rcheevos::NotUnderstood) => {
                    tracing::warn!(id = achievement.id, "the condition is not understood");
                }
            }
        }
        tracing::info!(watched = watched.len(), "achievements read");
        Ok((!watched.is_empty()).then_some(Achievements {
            console,
            runtime,
            watched,
        }))
    }

    /// Evaluates the frame that the console has just run, and returns what it unlocked.
    pub fn frame(&mut self, memory: &Memory) -> Vec<u32> {
        let unlocked = self.runtime.frame(&|address| memory.read(address));
        if !unlocked.is_empty() {
            self.watched.retain(|id| !unlocked.contains(id));
        }
        unlocked
    }

    /// How far the player is in those that count something and have started to.
    pub fn progress(&self) -> Vec<AchievementProgress> {
        self.watched
            .iter()
            .filter_map(|&id| {
                let Measured { value, target } = self.runtime.measured(id)?;
                (value > 0).then_some(AchievementProgress { id, value, target })
            })
            .collect()
    }
}

fn console(system: &str) -> Option<Console> {
    Some(match system {
        "gb" => Console::GameBoy,
        "gba" => Console::GameBoyAdvance,
        "gbc" => Console::GameBoyColor,
        "md" => Console::MegaDrive,
        "nds" => Console::NintendoDs,
        "nes" => Console::Nintendo,
        "ps1" => Console::PlayStation,
        "psp" => Console::Psp,
        "snes" => Console::SuperNintendo,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use hearth_achievements::watch::Watched;

    use super::*;

    fn read(conditions: &[(u32, &str)]) -> anyhow::Result<Option<Achievements>> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("achievements.toml");
        let list = conditions.iter().map(|&(id, condition)| Watched {
            id,
            condition: condition.to_owned(),
        });
        fs::write(&path, WatchList::new(list.collect()).write()?)?;
        Achievements::read(&path, "snes")
    }

    #[test]
    fn one_that_is_not_understood_does_not_stop_the_others() -> anyhow::Result<()> {
        let achievements = read(&[(1, "nonsense"), (2, "0xH0001=1")])?;
        assert_eq!(achievements.map(|read| read.watched), Some(vec![2]));
        assert!(read(&[(1, "nonsense")])?.is_none());
        assert!(read(&[])?.is_none());
        Ok(())
    }

    #[test]
    fn progress_is_told_of_what_has_started() -> anyhow::Result<()> {
        let mut achievements = read(&[(1, "M:0xH0001>=10"), (2, "M:0xH0002>=10")])?
            .context("two achievements to watch")?;
        let mut memory = |first: u8| {
            achievements
                .runtime
                .frame(&|address| if address == 1 { first } else { 0 })
        };
        memory(0);
        memory(4);
        let expected = AchievementProgress {
            id: 1,
            value: 4,
            target: 10,
        };
        assert_eq!(achievements.progress(), [expected]);
        Ok(())
    }
}
