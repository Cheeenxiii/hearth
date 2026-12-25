//! The games in what the player points at.

use std::fs;
use std::io;
use std::path::Path;

use hearth_game::SystemId;
use hearth_game_files::files::At;
use hearth_game_files::interrupt::Interrupt;
use hearth_game_files::package::PackageError;
use hearth_game_files::scan::{Candidate, FileName, MAX_DEPTH, Refused, Search, Source};

/// What there is in a folder or a file.
#[derive(Debug, Default)]
pub struct Found {
    /// The games, by title.
    pub games: Vec<Candidate>,
    /// What looks like a game and is none, and what cannot be read.
    pub refused: Vec<Refused>,
    /// When the only game is the folder itself, a Windows game: those in its own folders,
    /// which the player may have meant instead.
    pub within: Vec<Candidate>,
}

/// Looks for the games in the folder or the file at `path`. `None` when `interrupt` was set.
/// `disc_reader` is the program that reads CHD files.
pub fn search(path: &Path, disc_reader: &Path, interrupt: &Interrupt) -> io::Result<Option<Found>> {
    // The name of `.` and what a link leads to.
    let path = fs::canonicalize(path)?;
    let looker = Looker {
        disc_reader,
        interrupt,
    };
    if fs::metadata(&path)?.is_file() {
        return looker.in_file(&path);
    }
    let Some(mut found) = looker.look(&path, MAX_DEPTH, true)? else {
        return Ok(None);
    };
    let is_the_folder =
        |game: &Candidate| matches!(&game.source, Source::Folder { .. }) && game.path() == path;
    if found.games.iter().any(is_the_folder) {
        let Some(within) = looker.look(&path, MAX_DEPTH, false)? else {
            return Ok(None);
        };
        found.within = within.games;
        found
            .within
            .retain(|game| !matches!(game.source, Source::Installer { .. }));
    }
    Ok(Some(found))
}

/// Why a file is not a game, as a sentence for the player.
pub fn reason(error: PackageError) -> &'static str {
    match error {
        PackageError::Damaged => "it is damaged, or a file that goes with it is missing",
        PackageError::NeedsNewerHearth => "it was made for a newer Hearth",
        PackageError::NotRecognised => "it is not a game that Hearth knows",
        PackageError::Encrypted => "it is encrypted",
        PackageError::Unreadable => "it cannot be read",
    }
}

struct Looker<'a> {
    disc_reader: &'a Path,
    interrupt: &'a Interrupt,
}

impl Looker<'_> {
    /// The games that `file` is, or is a part of: its folder tells what goes with it.
    fn in_file(&self, file: &Path) -> io::Result<Option<Found>> {
        let folder = file.parent().unwrap_or(file);
        let Some(mut found) = self.look(folder, 0, false)? else {
            return Ok(None);
        };
        found.games.retain(|game| {
            let is_file = |at: &At| matches!(at, At::File(path) if path == file);
            game.path() == file || game.files.iter().any(|part| is_file(&part.found.at))
        });
        let name = FileName::of(file).file;
        found.refused.retain(|refused| refused.file.file == name);
        Ok(Some(found))
    }

    fn look(&self, folder: &Path, depth: usize, may_be_game: bool) -> io::Result<Option<Found>> {
        let findings = Search {
            folders: &[folder.to_owned()],
            depth,
            may_be_games: may_be_game,
            systems: &SystemId::ALL,
            installers: true,
            listed: None,
            disc_reader: self.disc_reader,
        }
        .run(self.interrupt, |_| {})?;
        let Some(findings) = findings else {
            return Ok(None);
        };
        let mut found = Found::default();
        for mut examined in findings.examined {
            found.games.append(&mut examined.games);
            found.refused.append(&mut examined.refused);
            found
                .refused
                .extend(examined.passed_over.map(|reason| Refused {
                    file: FileName::of(&examined.path),
                    reason,
                }));
        }
        found
            .games
            .sort_by_cached_key(|game| (game.title().to_lowercase(), game.path().to_owned()));
        Ok(Some(found))
    }
}
