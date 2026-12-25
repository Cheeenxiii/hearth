//! Windows games on a drive: folders that hold one, the program that starts it, and its
//! files ([ADR 0037](../../../docs/adr/0037-the-engine-for-windows-games.md#finding-a-game)).

use std::cmp::Reverse;
use std::fs::{self, DirEntry, File};
use std::io::{self, Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};

use hearth_game::{SystemId, is_storable};

use crate::files::{self, Found, GameFile};
use crate::format::{self, FileType, GameFormat, System};
use crate::installers;
use crate::interrupt::Interrupt;
use crate::package::{self, Archive, PackageError};

pub const FORMAT: GameFormat = GameFormat {
    system: SystemId::Pc,
    extension: PROGRAM_EXTENSION,
};

pub const PROGRAM_EXTENSION: &str = "exe";

/// The type of `game`, the name of the program that starts a game, if it is one.
pub fn program_type(game: &str) -> Option<FileType> {
    let is_program = format::extension_of(game).as_deref() == Some(PROGRAM_EXTENSION);
    is_program.then_some(FileType::of(PROGRAM_EXTENSION, SystemId::Pc))
}

/// Folders in which a game keeps its program, away from the rest of its files.
const PROGRAM_FOLDERS: &[&str] = &["bin", "binaries", "game", "release", "system"];

/// Starts of the names of such folders that say for which computers the program is, as in
/// `x64_dx12`.
const PLATFORM_FOLDERS: &[&str] = &["bin32", "bin64", "win32", "win64", "winx64", "x64", "x86"];

/// How deep a program may be in such folders, as in `Binaries/Win64`.
const PROGRAM_DEPTH: usize = 2;

/// Starts of the names of programs that install a game, or that a disc starts to offer it.
const INSTALLER_STARTS: &[&str] = &["autoplay", "autorun", "install", "setup"];

/// Starts of the names of programs that repair or remove a game, or install a driver.
const MAINTENANCE_STARTS: &[&str] = &["oalinst", "repair", "unins"];

/// Ends of a word in such names, as in `StarQuestSetup_x64`.
const INSTALLER_ENDS: &[&str] = &["install", "installer", "setup"];

/// Parts of the names of programs that install what a game needs, report its crashes, or play
/// the games of another system and need to be told which.
const HELPERS: &[&str] = &[
    "crashhandler",
    "crashpad",
    "crashreport",
    "crashsender",
    "directx",
    "dosbox",
    "dotnet",
    "physx",
    "scummvm",
    "vcredist",
];

/// Ends of a word in the names of programs that go with a game, and start it only when nothing
/// else does.
const COMPANIONS: &[&str] = &[
    "config", "editor", "launcher", "server", "settings", "updater",
];

/// Extension of Mega Drive games, and of the texts that come with many programs.
const TEXT_OR_CARTRIDGE: &str = "md";

/// What the size of a Mega Drive cartridge is a multiple of.
const CARTRIDGE_BANK: u64 = 0x1_0000;

/// Most files a game may have, and how deep.
const FILES_LIMIT: usize = 200_000;
const DEPTH_LIMIT: usize = 32;

/// What computers add to a folder of their own.
const LITTER: &[&str] = &[".DS_Store", "Thumbs.db", "desktop.ini"];

/// A program that may start the game of a folder.
#[derive(Clone)]
pub struct Program {
    /// Below the game's folder.
    pub path: String,
    /// Letters and digits of its name, lowercase, without its extension.
    name: String,
    is_companion: bool,
    size: u64,
    has_window: bool,
}

impl Program {
    /// The folder it is in, below the game's.
    pub fn folder(&self) -> &str {
        self.path.rsplit_once('/').map_or("", |(folder, _)| folder)
    }

    pub fn depth(&self) -> usize {
        self.path.matches('/').count()
    }
}

/// The program that starts the Windows game in the folder `dir`, by its path below it.
/// `None` if the folder holds no such game, or is where a game keeps its program. Fails
/// only if what cannot be read may be the program.
pub fn program_in(dir: &Path) -> io::Result<Option<String>> {
    let folder = dir
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    if keeps_programs(&folder) {
        return Ok(None);
    }
    let mut programs = Vec::new();
    let read = find_programs(dir, "", 0, &mut programs);
    match main_program(programs, &folder) {
        Some(program) => Ok(Some(program.path)),
        None => read.map(|()| None),
    }
}

/// Whether what a game file is named and sized like is a game for a console. A folder that
/// holds one is an emulator's, and the games in it are found one by one.
pub fn is_console_game(extension: &str, size: u64) -> bool {
    extension != TEXT_OR_CARTRIDGE || (size > 0 && size.is_multiple_of(CARTRIDGE_BANK))
}

/// Whether the file is a cartridge of a console, even one that this console does not run.
fn is_cartridge(file: &GameFile) -> bool {
    let is_named_so =
        format::file_type(&file.path).is_some_and(|kind| matches!(kind.system, System::Of(_)));
    let extension = format::extension_of(&file.path).unwrap_or_default();
    is_named_so && is_console_game(&extension, file.found.size)
}

fn keeps_programs(folder: &str) -> bool {
    let name = letters(folder);
    PROGRAM_FOLDERS.contains(&name.as_str())
        || PLATFORM_FOLDERS.iter().any(|start| name.starts_with(start))
}

/// Adds the programs of the folder `dir`, at `below` in the game's. What cannot be read is
/// passed over, and fails the search at its end.
fn find_programs(
    dir: &Path,
    below: &str,
    depth: usize,
    programs: &mut Vec<Program>,
) -> io::Result<()> {
    let mut read = Ok(());
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let kind = entry.file_type()?;
        if kind.is_dir() {
            if keeps_programs(&name) && depth < PROGRAM_DEPTH {
                let below = format!("{below}{name}/");
                read = read.and(find_programs(&entry.path(), &below, depth + 1, programs));
            }
        } else if kind.is_file()
            && !format::is_system_entry(&name)
            && format::extension_of(&name).as_deref() == Some(PROGRAM_EXTENSION)
        {
            match program(&entry, &name, below) {
                Ok(program) => programs.extend(program),
                Err(error) => read = read.and(Err(error)),
            }
        }
    }
    read
}

/// The program in a file, unless it is none that Windows runs, a helper or an installer.
pub fn program(entry: &DirEntry, name: &str, below: &str) -> io::Result<Option<Program>> {
    let stem = format::stem(name);
    if is_helper(stem) {
        return Ok(None);
    }
    let path = entry.path();
    let Some(has_window) = has_window(&path)? else {
        return Ok(None);
    };
    if installers::kind_of(&path)?.is_some() {
        return Ok(None);
    }
    Ok(Some(Program {
        path: format!("{below}{name}"),
        name: letters(stem),
        is_companion: is_companion(stem),
        size: entry.metadata()?.len(),
        has_window,
    }))
}

fn is_helper(stem: &str) -> bool {
    let name = letters(stem);
    is_no_installer(stem)
        || INSTALLER_STARTS.iter().any(|start| name.starts_with(start))
        || has_word_ending(stem, INSTALLER_ENDS)
}

/// Whether the name `stem` is that of a program that neither starts nor installs a game.
pub fn is_no_installer(stem: &str) -> bool {
    let name = letters(stem);
    HELPERS.iter().any(|part| name.contains(part))
        || MAINTENANCE_STARTS
            .iter()
            .any(|start| name.starts_with(start))
}

fn is_companion(stem: &str) -> bool {
    has_word_ending(stem, COMPANIONS)
}

/// Whether a word of the name `stem` ends as one of `ends`, a number after it aside.
fn has_word_ending(stem: &str, ends: &[&str]) -> bool {
    words(stem).iter().any(|word| {
        let word = word.trim_end_matches(|c: char| c.is_ascii_digit());
        ends.iter().any(|end| word.ends_with(end))
    })
}

/// The words of a name, lowercase, as in `StarQuest-setup_x64`.
fn words(name: &str) -> Vec<String> {
    let mut spaced = String::new();
    let mut after_small = false;
    for c in name.chars() {
        if c.is_uppercase() && after_small {
            spaced.push(' ');
        }
        spaced.push(if c.is_alphanumeric() { c } else { ' ' });
        after_small = c.is_lowercase();
    }
    spaced.split_whitespace().map(str::to_lowercase).collect()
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

/// The program that starts the game of `folder`: rather one with windows, named like
/// the folder, not a companion, and then the largest.
pub fn main_program(programs: Vec<Program>, folder: &str) -> Option<Program> {
    let folder = letters(folder);
    programs.into_iter().min_by_key(|program| {
        let is_namesake = !program.name.is_empty() && folder.starts_with(&program.name);
        (
            !program.has_window,
            !is_namesake,
            program.is_companion,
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

/// The files of the Windows game in the folder `dir`, its `program` first, without those
/// computers add. `None` if a cartridge is among them, or once `interrupt` is set.
pub fn files_of(
    dir: &Path,
    program: &str,
    interrupt: &Interrupt,
) -> Result<Option<Vec<GameFile>>, PackageError> {
    let Some(mut files) = files_in(dir, interrupt)? else {
        return Ok(None);
    };
    if files.iter().any(is_cartridge) {
        return Ok(None);
    }
    files.sort_by(|a, b| (a.path != program, &a.path).cmp(&(b.path != program, &b.path)));
    Ok(Some(files))
}

/// Whether a computer adds such a file to a folder of its own.
fn is_litter(name: &str) -> bool {
    name.starts_with("._") || LITTER.iter().any(|one| name.eq_ignore_ascii_case(one))
}

/// The files of the Windows game that a package holds in `folder`, its `program` first,
/// without those computers add.
pub fn files_in_archive(
    archive: &mut Archive,
    folder: &str,
    program: &str,
) -> Result<Vec<GameFile>, PackageError> {
    let mut files = Vec::new();
    for index in 0..archive.len() {
        let Some(Ok(name)) = archive.name_for_index(index) else {
            return Err(PackageError::Damaged);
        };
        let below = name
            .strip_prefix(folder)
            .and_then(|name| name.strip_prefix('/'));
        // The name of a folder ends with the separator.
        let Some(path) = below.filter(|path| !path.is_empty() && !path.ends_with('/')) else {
            continue;
        };
        if path.split('/').any(is_litter) {
            continue;
        }
        let is_program = name == program;
        let path = path.to_owned();
        let file = GameFile {
            path,
            found: package::found(archive, index)?,
            data: true,
        };
        files.push((!is_program, file));
    }
    files.sort_by(|(a_after, a), (b_after, b)| (a_after, &a.path).cmp(&(b_after, &b.path)));
    // Its program is somewhere else.
    if files.first().is_none_or(|(is_other, _)| *is_other) {
        return Err(PackageError::Damaged);
    }
    files::distinct(files.into_iter().map(|(_, file)| file).collect())
}

/// The files in the folder `dir`, without those computers add. `None` once `interrupt` is
/// set.
pub fn files_in(dir: &Path, interrupt: &Interrupt) -> Result<Option<Vec<GameFile>>, PackageError> {
    let mut files = Vec::new();
    let mut pending: Vec<(PathBuf, String, usize)> = vec![(dir.to_owned(), String::new(), 0)];
    while let Some((dir, below, depth)) = pending.pop() {
        for entry in fs::read_dir(&dir).map_err(package::from_io)? {
            if interrupt.get().is_some() {
                return Ok(None);
            }
            let entry = entry.map_err(package::from_io)?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if is_litter(&name) {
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
                if files.len() == FILES_LIMIT || !is_storable(&path) {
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
    files::distinct(files).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(path: &str, size: u64, has_window: bool) -> Program {
        Program {
            path: path.to_owned(),
            name: letters(format::stem(path)),
            is_companion: is_companion(format::stem(path)),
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
    fn a_namesake_starts_the_game_whatever_its_last_word() {
        let programs = vec![
            program("Observer.exe", 100, true),
            program("Tool.exe", 900, true),
        ];
        assert_eq!(
            chosen(programs, "Observer").as_deref(),
            Some("Observer.exe")
        );
        for name in [
            "quest-server",
            "QuestLauncher",
            "questlauncher",
            "Launcher64",
            "QuestLauncher_x64",
        ] {
            assert!(is_companion(name), "{name}");
        }
        assert!(!is_companion("Quest"));
    }

    #[test]
    fn programs_that_install_or_report_never_start_a_game() {
        for name in [
            "setup",
            "Quest-1.0-Setup",
            "questsetup",
            "QuestInstaller",
            "UE4PrereqSetup_x64",
            "unins000",
            "uninst",
            "setup64",
            "setupquest",
            "Install2",
            "oalinst",
            "vc_redist.x64",
            "AUTORUN",
            "UnityCrashHandler64",
            "CrashReportClient",
            "DOSBox",
        ] {
            assert!(is_helper(name), "{name}");
        }
        for name in ["CrashQuest", "Crashlands", "Quest", "Unison", "Car Repair"] {
            assert!(!is_helper(name), "{name}");
        }
    }

    #[test]
    fn a_folder_named_for_programs_is_part_of_a_game() {
        for name in ["bin", "Binaries", "System", "Win64", "x64_dx12", "win_x64"] {
            assert!(keeps_programs(name), "{name}");
        }
        for name in ["Quest", "Quest-win64", "Binary Quest", "Games"] {
            assert!(!keeps_programs(name), "{name}");
        }
    }

    #[test]
    fn a_text_is_no_cartridge() {
        assert!(is_console_game("sfc", 1000));
        assert!(is_console_game("md", 0x8_0000));
        assert!(!is_console_game("md", 5321));
        assert!(!is_console_game("md", 0));
    }
}
