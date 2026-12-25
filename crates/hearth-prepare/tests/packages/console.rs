//! What the console makes of the packages: the same games as from the player's own files.

use std::fs;
use std::path::Path;

use hearth_library::{Interrupt, Library, Place};
use hearth_prepare::SystemId;

use crate::player::discs::playstation;
use crate::player::programs::program;
use crate::player::{DISC_READER, PNG, Player, TestResult, chd, cue};

/// Imports what is in `folder`, and gives the only game with the paths of its files.
fn import(folder: &Path) -> TestResult<(hearth_library::Game, Vec<String>)> {
    let data = tempfile::tempdir()?;
    let library = Library::open(data.path(), data.path(), Path::new(DISC_READER))?;
    let interrupt = Interrupt::new();
    let found = library
        .scan(&[folder.to_owned()], &SystemId::ALL, &interrupt, |_| {})?
        .ok_or("stopped")?;
    assert_eq!(found.refused, []);
    let report = library.import(&found.games, Place::Console, &interrupt, |_| {});
    assert_eq!(report.not_imported, []);
    let game = library.games()?.pop().ok_or("no game")?;
    let mut paths = Vec::new();
    if let Some(dir) = &game.reachable_files()?.content_dir {
        list(dir, dir, &mut paths)?;
    }
    paths.sort();
    Ok((game, paths))
}

fn list(root: &Path, dir: &Path, paths: &mut Vec<String>) -> TestResult {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            list(root, &path, paths)?;
        } else {
            paths.push(path.strip_prefix(root)?.display().to_string());
        }
    }
    Ok(())
}

#[test]
fn a_package_and_the_files_it_was_made_of_are_one_game() -> TestResult {
    let (one, two, track, start) = (chd(1), chd(2), playstation(), program(300));
    let games: [&[(&str, &[u8])]; 4] = [
        &[("Quest.gba", b"cartridge"), ("Quest.png", PNG)],
        &[
            ("Epic (Disc 1).chd", &one),
            ("Epic (Disc 2).chd", &two),
            ("Epic.png", PNG),
        ],
        &[
            ("Tale.cue", &cue("Tale.bin")),
            ("Tale.bin", &track),
            ("Tale.sbi", b"side"),
        ],
        &[
            ("Star/Star.exe", &start),
            ("Star/Data/a.pak", b"levels"),
            ("Star.png", PNG),
        ],
    ];
    for files in games {
        let player = Player::with(files)?;
        let packed = player.pack_all()?;
        let (from_files, their_paths) = import(&player.at("games"))?;
        let (from_package, its_paths) = import(&player.at("packages"))?;
        assert_eq!(from_package.id, packed.id);
        assert_eq!(from_package.id, from_files.id);
        assert_eq!(from_package.title, from_files.title);
        assert_eq!(from_package.system, from_files.system);
        assert_eq!(from_package.size, from_files.size);
        assert_eq!(its_paths, their_paths);
    }
    Ok(())
}
