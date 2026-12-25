//! The games in what the player points at.

use std::io;
use std::path::{Path, PathBuf};

use hearth_game::SystemId;
use hearth_game_files::interrupt::Interrupt;
use hearth_game_files::scan::{Candidate, MAX_DEPTH, Refused, Search};

/// The games in the folder or the file at `path`, by title, and the files that look like one
/// and are none. `None` when `interrupt` was set. `disc_reader` is the program that reads
/// CHD files.
pub fn search(
    path: &Path,
    disc_reader: &Path,
    interrupt: &Interrupt,
) -> io::Result<Option<(Vec<Candidate>, Vec<Refused>)>> {
    let is_file = std::fs::metadata(path)?.is_file();
    let folder: PathBuf = if is_file {
        // The folder tells what goes with the file.
        match path.parent() {
            Some(parent) if parent != Path::new("") => parent.to_owned(),
            _ => PathBuf::from("."),
        }
    } else {
        path.to_owned()
    };
    let found = Search {
        folders: std::slice::from_ref(&folder),
        depth: if is_file { 0 } else { MAX_DEPTH },
        may_be_games: !is_file,
        systems: &SystemId::ALL,
        installers: true,
        listed: None,
        disc_reader,
    }
    .run(interrupt, |_| {})?;
    Ok(found.map(|found| {
        let (mut games, mut refused) = found.into_games();
        if is_file {
            let name = path.file_name();
            games.retain(|game| game.path().file_name() == name);
            refused.retain(|refused| Some(refused.file.file.as_ref()) == name);
        }
        (games, refused)
    }))
}
