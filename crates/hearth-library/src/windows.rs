//! Windows games on a drive: folders that hold one, the program that starts it, and its
//! files ([ADR 0037](../../../docs/adr/0037-the-engine-for-windows-games.md#finding-a-game)).

use std::cmp::Reverse;
use std::fs::{self, DirEntry, File};
use std::io::{self, Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};

use hearth_games::SystemId;

use crate::files::{self, Found, GameFile};
use crate::format::{self, GameFormat, System};
use crate::interrupt::Interrupt;
use crate::package::{self, PackageError};

pub(crate) const FORMAT: GameFormat = GameFormat {
    system: SystemId::Pc,
    extension: PROGRAM_EXTENSION,
};

const PROGRAM_EXTENSION: &str = "exe";

/// Folders in which a game keeps its program, away from the rest of its files.
const PROGRAM_FOLDERS: &[&str] = &[
    "bin", "bin32", "bin64", "binaries", "win32", "win64", "x64", "x86",
];

/// How deep a program may be in such folders, as in `Binaries/Win64`.
const PROGRAM_DEPTH: usize = 2;

/// Starts of the names of programs that come with a game and never start it: those that
/// install or remove it, install what it needs, or report its crashes.
const HELPERS: &[&str] = &[
    "crash",
    "directx",
    "dotnet",
    "dxsetup",
    "dxwebsetup",
    "install",
    "oalinst",
    "physx",
    "setup",
    "unins",
    "unitycrashhandler",
    "vc_redist",
    "vcredist",
];

/// Ends of the names of programs that go with a game, and start it only when nothing else
/// does.
const COMPANIONS: &[&str] = &[
    "config", "editor", "launcher", "server", "settings", "updater",
];

/// Most files a game may have, and how deep.
const FILES_LIMIT: usize = 200_000;
const DEPTH_LIMIT: usize = 32;

/// What computers add to a folder of their own.
const LITTER: &[&str] = &[".DS_Store", "Thumbs.db", "desktop.ini"];

/// A program that may start the game of a folder.
struct Program {
    /// Below the game's folder.
    path: String,
    /// Lowercase, without its extension.
    name: String,
    size: u64,
    has_window: bool,
}

/// The files of the Windows game in the folder `dir`, the program that starts it first, or
/// `None` if the folder holds no such game, or once `interrupt` is set.
pub(crate) fn game_in(
    dir: &Path,
    interrupt: &Interrupt,
) -> Result<Option<Vec<GameFile>>, PackageError> {
    let mut programs = Vec::new();
    find_programs(dir, "", 0, &mut programs).map_err(package::from_io)?;
    let folder = dir
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let Some(program) = main_program(programs, &folder) else {
        return Ok(None);
    };
    let Some(mut files) = files_of(dir, interrupt)? else {
        return Ok(None);
    };
    if files.iter().any(|file| is_cartridge(&file.path)) {
        return Ok(None);
    }
    files.sort_by(|a, b| (a.path != program.path, &a.path).cmp(&(b.path != program.path, &b.path)));
    files::distinct(files).map(Some)
}

/// Whether a file is a game for a console: the folder is then an emulator's, and the
/// games in it are found one by one. Many games have a `readme.md`.
fn is_cartridge(path: &str) -> bool {
    format::file_type(path).is_some_and(|kind| {
        matches!(kind.system, System::Of(_)) && format::extension_of(path).as_deref() != Some("md")
    })
}

/// Adds the programs of the folder `dir`, at `below` in the game's.
fn find_programs(
    dir: &Path,
    below: &str,
    depth: usize,
    programs: &mut Vec<Program>,
) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let kind = entry.file_type()?;
        if kind.is_dir() {
            let holds_programs = PROGRAM_FOLDERS
                .iter()
                .any(|folder| name.eq_ignore_ascii_case(folder));
            if holds_programs && depth < PROGRAM_DEPTH {
                find_programs(
                    &entry.path(),
                    &format!("{below}{name}/"),
                    depth + 1,
                    programs,
                )?;
            }
        } else if kind.is_file()
            && !format::is_system_entry(&name)
            && format::extension_of(&name).as_deref() == Some(PROGRAM_EXTENSION)
        {
            programs.extend(program(&entry, &name, below)?);
        }
    }
    Ok(())
}

/// The program in a file, unless it is none that Windows runs, or a helper.
fn program(entry: &DirEntry, name: &str, below: &str) -> io::Result<Option<Program>> {
    let stem = format::stem(name).to_lowercase();
    if HELPERS.iter().any(|helper| stem.starts_with(helper)) {
        return Ok(None);
    }
    let Some(has_window) = has_window(&entry.path())? else {
        return Ok(None);
    };
    Ok(Some(Program {
        path: format!("{below}{name}"),
        name: stem,
        size: entry.metadata()?.len(),
        has_window,
    }))
}

/// Whether the program in the file at `path` is one with windows, rather than one for a
/// terminal; `None` for a file that holds no program for a PC.
fn has_window(path: &Path) -> io::Result<Option<bool>> {
    /// The offsets of the PE format.
    const HEADER_OFFSET: u64 = 0x3c;
    const MACHINE: usize = 4;
    const SUBSYSTEM: usize = 24 + 68;
    const MACHINES: [u16; 2] = [0x014c, 0x8664];
    const WINDOWS: u16 = 2;
    const TERMINAL: u16 = 3;

    let mut file = File::open(path)?;
    let mut magic = [0; 2];
    let mut offset = [0; 4];
    let mut header = [0; SUBSYSTEM + 2];
    let read = file
        .read_exact(&mut magic)
        .and_then(|()| file.seek(SeekFrom::Start(HEADER_OFFSET)))
        .and_then(|_| file.read_exact(&mut offset))
        .and_then(|()| file.seek(SeekFrom::Start(u32::from_le_bytes(offset).into())))
        .and_then(|_| file.read_exact(&mut header));
    match read {
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        read => read?,
    }
    let word = |at: usize| u16::from_le_bytes([header[at], header[at + 1]]);
    let is_program = magic == *b"MZ" && header.starts_with(b"PE\0\0");
    if !is_program || !MACHINES.contains(&word(MACHINE)) {
        return Ok(None);
    }
    Ok(match word(SUBSYSTEM) {
        WINDOWS => Some(true),
        TERMINAL => Some(false),
        _ => None,
    })
}

/// The program that starts the game of `folder`: rather one with windows, not a companion,
/// named like the folder, and then the largest.
fn main_program(programs: Vec<Program>, folder: &str) -> Option<Program> {
    let folder = letters(folder);
    programs.into_iter().min_by_key(|program| {
        let name = letters(&program.name);
        let is_companion = COMPANIONS.iter().any(|end| name.ends_with(end));
        let is_namesake = !name.is_empty() && folder.starts_with(&name);
        (
            !program.has_window,
            is_companion,
            !is_namesake,
            Reverse(program.size),
            program.path.clone(),
        )
    })
}

/// The letters and digits of a name, lowercase.
fn letters(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Every file below `dir`, but those computers add; `None` once `interrupt` is set.
fn files_of(dir: &Path, interrupt: &Interrupt) -> Result<Option<Vec<GameFile>>, PackageError> {
    let mut files = Vec::new();
    let mut pending: Vec<(PathBuf, String, usize)> = vec![(dir.to_owned(), String::new(), 0)];
    while let Some((dir, below, depth)) = pending.pop() {
        for entry in fs::read_dir(&dir).map_err(package::from_io)? {
            if interrupt.get().is_some() {
                return Ok(None);
            }
            let entry = entry.map_err(package::from_io)?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("._") || LITTER.iter().any(|one| name.eq_ignore_ascii_case(one)) {
                continue;
            }
            let path = format!("{below}{name}");
            let kind = entry.file_type().map_err(package::from_io)?;
            if kind.is_dir() {
                if depth == DEPTH_LIMIT {
                    return Err(PackageError::NotRecognised);
                }
                pending.push((entry.path(), format!("{path}/"), depth + 1));
            } else if kind.is_file() {
                if files.len() == FILES_LIMIT || !files::is_storable(&path) {
                    return Err(PackageError::NotRecognised);
                }
                let metadata = entry.metadata().map_err(package::from_io)?;
                files.push(GameFile {
                    path,
                    found: Found::on_drive(entry.path(), &metadata),
                    data: true,
                });
            }
        }
    }
    Ok(Some(files))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(path: &str, size: u64, has_window: bool) -> Program {
        Program {
            path: path.to_owned(),
            name: format::stem(path).to_lowercase(),
            size,
            has_window,
        }
    }

    fn chosen(programs: Vec<Program>, folder: &str) -> Option<String> {
        main_program(programs, folder).map(|program| program.path)
    }

    #[test]
    fn the_program_named_like_the_folder_starts_the_game() {
        let programs = vec![
            program("Benchmark.exe", 900, true),
            program("StarQuest.exe", 100, true),
        ];
        assert_eq!(
            chosen(programs, "Star Quest (v1.2)").as_deref(),
            Some("StarQuest.exe")
        );
    }

    #[test]
    fn without_a_namesake_the_largest_with_windows_that_is_no_companion_does() {
        let programs = vec![
            program("tool.exe", 900, false),
            program("StarLauncher.exe", 800, true),
            program("small.exe", 100, true),
            program("bin/game.exe", 200, true),
        ];
        assert_eq!(chosen(programs, "Quest").as_deref(), Some("bin/game.exe"));
        let alone = vec![program("StarLauncher.exe", 800, true)];
        assert_eq!(chosen(alone, "Quest").as_deref(), Some("StarLauncher.exe"));
        assert_eq!(chosen(Vec::new(), "Quest"), None);
    }

    #[test]
    fn a_console_game_makes_the_folder_an_emulators() {
        assert!(is_cartridge("roms/Game.sfc"));
        assert!(!is_cartridge("README.md"));
        assert!(!is_cartridge("music/disc.cue"));
        assert!(!is_cartridge("data.pak"));
    }
}
