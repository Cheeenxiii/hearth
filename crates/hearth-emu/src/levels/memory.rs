//! Where the games played are remembered: a file in the engine's cache for each machine,
//! as far as the cost of a picture depends on it.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread::{self, JoinHandle};

use anyhow::Context as _;
use serde::{Deserialize, Serialize};

use super::Scale;
use super::record::{Games, Play};
use crate::cache::write_atomically;

/// The directory of these files, inside the engine's cache.
const DIRECTORY: &str = "levels";

/// What the cost of a level depends on, besides the game.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Machine {
    pub system: String,
    /// What the GPU and its driver say they are.
    pub gpu: String,
    /// Which build of the core draws.
    pub core: String,
    /// The width and height of the picture of each screen.
    pub pictures: Vec<(u32, u32)>,
}

impl Machine {
    /// The name of its file.
    fn file_name(&self) -> String {
        let mut hasher = crc32fast::Hasher::new();
        for part in [&self.system, &self.gpu, &self.core] {
            hasher.update(part.as_bytes());
            hasher.update(&[0]);
        }
        for (width, height) in &self.pictures {
            hasher.update(&width.to_le_bytes());
            hasher.update(&height.to_le_bytes());
        }
        format!("{:08x}.toml", hasher.finalize())
    }
}

/// Tells one build of a core from another.
pub fn core_build(library: &Path) -> anyhow::Result<String> {
    let bytes = fs::read(library).with_context(|| format!("cannot read {}", library.display()))?;
    Ok(format!("{:08x}", crc32fast::hash(&bytes)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Read {
    machine: Machine,
    games: Games,
}

#[derive(Serialize)]
struct Written<'a> {
    machine: &'a Machine,
    games: &'a Games,
}

/// The games remembered for the machine as it is now, and the one being played.
pub struct Memory {
    /// Without one, nothing is remembered.
    directory: Option<PathBuf>,
    machine: Machine,
    games: Games,
    game: String,
    /// The write under way, which nothing waits for but the next one and the end.
    writing: Option<JoinHandle<()>>,
}

impl Memory {
    /// Reads what the engine's cache `directory` holds for `machine`. A file that cannot be
    /// read, is malformed or belongs to another machine is taken for an absent one.
    pub fn open(directory: Option<&Path>, machine: Machine, game: String) -> Memory {
        let directory = directory.map(|cache| cache.join(DIRECTORY));
        let games = directory
            .as_ref()
            .and_then(|directory| read(&directory.join(machine.file_name())))
            .filter(|read| read.machine == machine)
            .map(|read| read.games)
            .unwrap_or_default();
        Memory {
            directory,
            machine,
            games,
            game,
            writing: None,
        }
    }

    /// Starts the game at one of `scales`, as [`Games::start`] says. The start is kept only
    /// with [`Memory::keep`].
    pub fn start(&mut self, scales: &[Scale], reported: Scale) -> Play {
        self.games.start(&self.game, scales, reported)
    }

    /// Keeps what `play` showed so far. It is on the disk when this returns.
    pub fn keep(&mut self, play: &Play) {
        self.keep_in_play(play);
        self.settle();
    }

    /// The same without the wait for the disk, which would hold the game back.
    pub fn keep_in_play(&mut self, play: &Play) {
        self.games.keep(&self.game, play);
        self.settle();
        let Some(directory) = self.directory.clone() else {
            return;
        };
        let name = self.machine.file_name();
        let contents = toml::to_string(&Written {
            machine: &self.machine,
            games: &self.games,
        });
        self.writing = Some(thread::spawn(move || {
            let written = contents
                .map_err(anyhow::Error::from)
                .and_then(|contents| Ok(write_atomically(&directory, &name, &contents)?));
            // The game does not depend on it.
            if let Err(error) = written {
                tracing::warn!("cannot remember the level of the game: {error:#}");
            }
        }));
    }

    fn settle(&mut self) {
        if let Some(writing) = self.writing.take()
            && writing.join().is_err()
        {
            tracing::error!("the thread that keeps the levels panicked");
        }
    }
}

impl Drop for Memory {
    fn drop(&mut self) {
        self.settle();
    }
}

fn read(path: &Path) -> Option<Read> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
        Err(error) => {
            tracing::warn!(path = %path.display(), "cannot read the remembered levels: {error}");
            return None;
        }
    };
    toml::from_str(&text)
        .inspect_err(|error| {
            tracing::warn!(path = %path.display(), "the remembered levels are damaged: {error}");
        })
        .ok()
}

#[cfg(test)]
mod tests {
    use super::super::meter::Stretch;
    use super::*;

    fn machine() -> Machine {
        Machine {
            system: "psp".to_owned(),
            gpu: "a GPU, version 1".to_owned(),
            core: "0123abcd".to_owned(),
            pictures: vec![(1280, 725)],
        }
    }

    /// Plays `game` so that its next start is one level down.
    fn play_late(cache: Option<&Path>, machine: Machine, game: &str) {
        let mut memory = Memory::open(cache, machine, game.to_owned());
        let mut play = memory.start(&[1, 2, 3], 3);
        for _ in 0..20 {
            play.went(Stretch::GpuLate);
        }
        play.ended();
        memory.keep(&play);
    }

    fn next(cache: Option<&Path>, machine: Machine, game: &str) -> Scale {
        Memory::open(cache, machine, game.to_owned())
            .start(&[1, 2, 3], 3)
            .scale()
    }

    #[test]
    fn a_game_is_remembered_by_the_machine_it_was_played_on() -> anyhow::Result<()> {
        let cache = tempfile::tempdir()?;
        let cache = Some(cache.path());
        play_late(cache, machine(), "/games/a.iso");
        assert_eq!(next(cache, machine(), "/games/a.iso"), 2);
        let others = [
            Machine {
                system: "3ds".to_owned(),
                ..machine()
            },
            Machine {
                gpu: "a GPU, version 2".to_owned(),
                ..machine()
            },
            Machine {
                core: "0123abce".to_owned(),
                ..machine()
            },
            Machine {
                pictures: vec![(1920, 1088)],
                ..machine()
            },
        ];
        for other in others {
            assert_eq!(next(cache, other.clone(), "/games/a.iso"), 3, "{other:?}");
        }
        Ok(())
    }

    #[test]
    fn a_lost_or_damaged_cache_only_forgets() -> anyhow::Result<()> {
        let cache = tempfile::tempdir()?;
        play_late(None, machine(), "/games/a.iso");
        play_late(Some(cache.path()), machine(), "/games/a.iso");
        let path = cache.path().join(DIRECTORY).join(machine().file_name());
        let kept = fs::read_to_string(&path)?;
        let other = kept.replace("version 1", "version 2");
        for damaged in ["", "games = 1", &kept[..kept.len() / 2], &other] {
            fs::write(&path, damaged)?;
            assert_eq!(next(Some(cache.path()), machine(), "/games/a.iso"), 3);
        }
        fs::write(&path, &kept)?;
        assert_eq!(next(Some(cache.path()), machine(), "/games/a.iso"), 2);
        Ok(())
    }
}
