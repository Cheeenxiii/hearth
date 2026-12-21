//! The games the shell offers: the files of one folder (M1).
//!
//! The M3 library replaces the folder with a database keyed by the same game
//! ids, so the rest of the shell only sees [`Library`] and [`Title`].

use std::path::{Path, PathBuf};

use hearth_games::{Engines, GameId, SystemId};
use tracing::warn;

/// File extensions of raw game files, by system id.
const EXTENSIONS: &[(&str, &str)] = &[
    ("gba", "gba"),
    ("nes", "nes"),
    ("sfc", "snes"),
    ("smc", "snes"),
    ("md", "md"),
    ("gen", "md"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Title {
    pub id: GameId,
    /// Derived from the file name until the M3 library brings real titles
    /// (see [`title_of_file`]).
    pub name: String,
    pub system: SystemId,
    pub content: PathBuf,
}

impl Title {
    /// The hue, in degrees, of the game's key colour: its tile and tint
    /// while it has no art. Stable for a game, whatever its file name.
    pub fn key_hue(&self) -> u16 {
        let [high, low, ..] = *self.id.as_bytes();
        u16::from_be_bytes([high, low]) % 360
    }
}

/// A game's title from its file name: no extension, `_` as a space, `.`
/// as a space between two letters (`Mega.Man`, not `Dr. Mario` or `v1.1`),
/// bracketed and parenthesised tags such as `(USA)` or `[!]` removed, runs
/// of spaces collapsed. A name made only of tags keeps them.
pub fn title_of_file(path: &Path) -> String {
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut title = String::with_capacity(stem.len());
    let mut closing = Vec::new();
    let mut previous = None;
    let mut chars = stem.chars().peekable();
    while let Some(c) = chars.next() {
        let between_letters = previous.is_some_and(char::is_alphabetic)
            && chars.peek().copied().is_some_and(char::is_alphabetic);
        previous = Some(c);
        match c {
            '(' => closing.push(')'),
            '[' => closing.push(']'),
            _ if closing.last() == Some(&c) => {
                closing.pop();
            }
            _ if !closing.is_empty() => {}
            '_' => title.push(' '),
            '.' if between_letters => title.push(' '),
            _ => title.push(c),
        }
    }
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    if title.is_empty() {
        stem.split_whitespace().collect::<Vec<_>>().join(" ")
    } else {
        title
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Library {
    titles: Vec<Title>,
}

impl Library {
    pub fn new(mut titles: Vec<Title>) -> Self {
        titles.sort_by_cached_key(|title| title.name.to_lowercase());
        Self { titles }
    }

    /// Lists the games in `dir` that an installed engine can run. Files that
    /// cannot be read or identified are logged and left out.
    pub fn scan(dir: &Path, engines: &Engines) -> std::io::Result<Self> {
        let mut titles = Vec::new();
        for entry in std::fs::read_dir(dir)? {
            let path = match entry {
                Ok(entry) => entry.path(),
                Err(error) => {
                    warn!(dir = %dir.display(), %error, "cannot read a folder entry");
                    continue;
                }
            };
            if !path.is_file() {
                continue;
            }
            let Some(system) = system_of(&path) else {
                continue;
            };
            if engines.for_system(system).is_none() {
                continue;
            }
            let id = match GameId::of_file(&path) {
                Ok(id) => id,
                Err(error) => {
                    warn!(path = %path.display(), %error, "cannot read a game file");
                    continue;
                }
            };
            titles.push(Title {
                id,
                name: title_of_file(&path),
                system,
                content: path,
            });
        }
        Ok(Self::new(titles))
    }

    pub fn len(&self) -> usize {
        self.titles.len()
    }

    pub fn is_empty(&self) -> bool {
        self.titles.is_empty()
    }

    pub fn get(&self, index: usize) -> Option<&Title> {
        self.titles.get(index)
    }

    pub fn position(&self, id: &GameId) -> Option<usize> {
        self.titles.iter().position(|title| &title.id == id)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Title> {
        self.titles.iter()
    }
}

fn system_of(path: &Path) -> Option<SystemId> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    let (_, system) = EXTENSIONS.iter().find(|(ext, _)| *ext == extension)?;
    system.parse().ok()
}

#[cfg(test)]
pub(crate) mod tests {
    use hearth_games::InvalidGameId;

    use super::*;

    /// A library of `len` GBA titles named and identified by their index.
    pub(crate) fn library(len: usize) -> Result<Library, InvalidGameId> {
        let titles = (0..len)
            .map(|index| {
                Ok(Title {
                    id: format!("{index:064x}").parse()?,
                    name: format!("{index:04}"),
                    system: SystemId::Gba,
                    content: PathBuf::from(format!("/games/{index:04}.gba")),
                })
            })
            .collect::<Result<_, InvalidGameId>>()?;
        Ok(Library::new(titles))
    }

    #[test]
    fn every_extension_names_a_known_system() {
        for (extension, system) in EXTENSIONS {
            assert!(system.parse::<SystemId>().is_ok(), "{extension}: {system}");
        }
    }

    #[test]
    fn titles_drop_extensions_tags_and_separators() {
        for (file, title) in [
            ("Advance_Wars (USA) [!].gba", "Advance Wars"),
            ("Mega.Man.Zero (Europe) (En,Fr,De).gba", "Mega Man Zero"),
            ("  Kirby  _  Squeak (Rev 1).sfc", "Kirby Squeak"),
            ("Dr. Tumble v1.1.gb", "Dr. Tumble v1.1"),
            ("星の庭.sfc", "星の庭"),
            ("(Demo).nes", "(Demo)"),
            ("Unclosed (tag.md", "Unclosed"),
        ] {
            assert_eq!(title_of_file(Path::new(file)), title, "{file}");
        }
    }

    #[test]
    fn the_key_hue_comes_from_the_game_id() -> Result<(), InvalidGameId> {
        let title = |id: &str| -> Result<Title, InvalidGameId> {
            Ok(Title {
                id: id.parse()?,
                name: String::new(),
                system: SystemId::Gba,
                content: PathBuf::new(),
            })
        };
        let zeros = "0".repeat(64);
        assert_eq!(title(&zeros)?.key_hue(), 0);
        let id = format!("0169{}", "f".repeat(60));
        assert_eq!(title(&id)?.key_hue(), 0x0169 % 360);
        Ok(())
    }

    #[test]
    fn scan_keeps_files_an_engine_runs_sorted_by_name() -> Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        let engines = root.path().join("engines");
        let games = root.path().join("games");
        std::fs::create_dir_all(&engines)?;
        std::fs::create_dir_all(games.join("folder.gba"))?;
        std::fs::write(
            engines.join("hearth-emu.toml"),
            "systems = [\"gba\"]\nexec = [\"/usr/bin/hearth-emu\", \"{content}\"]\n",
        )?;
        std::fs::write(games.join("zelda.GBA"), b"zelda")?;
        std::fs::write(games.join("Advance_Wars (USA).gba"), b"wars")?;
        std::fs::write(games.join("mario.nes"), b"no engine")?;
        std::fs::write(games.join("notes.txt"), b"not a game")?;

        let library = Library::scan(&games, &Engines::load(&engines)?)?;
        let names: Vec<_> = library.iter().map(|title| title.name.as_str()).collect();
        assert_eq!(names, ["Advance Wars", "zelda"]);
        let zelda = games.join("zelda.GBA");
        assert_eq!(library.position(&GameId::of_file(&zelda)?), Some(1));
        Ok(())
    }
}
