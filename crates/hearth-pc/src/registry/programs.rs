//! What installers registered for Windows' list of programs.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use serde::Serialize;

use super::file::{Registry, text_of};
use super::{Part, Snapshot};

/// The keys that hold one key for each program.
const LISTS: [&str; 2] = [
    r"Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
    r"Software\\Wow6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
];

/// The file that says it to the library, beside what the installer wrote.
const FILE: &str = "programs.toml";

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Program {
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<String>,
    /// Where it is, below the environment's prefix.
    #[serde(skip_serializing_if = "Option::is_none")]
    folder: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Programs {
    programs: Vec<Program>,
}

impl Programs {
    /// The programs registered in `registry`, that of the environment whose
    /// prefix is `prefix`, and not in `system`, which no installer changed.
    pub fn registered(registry: &Snapshot, system: &Snapshot, prefix: &Path) -> Programs {
        let mut programs = Vec::new();
        for part in Part::ALL {
            let (registry, system) = (registry.part(part), system.part(part));
            let keys = registry.keys().into_iter();
            programs.extend(
                keys.filter(|key| is_program(key) && !system.has_key(key))
                    .filter_map(|key| Program::read(registry, key, prefix)),
            );
        }
        Programs { programs }
    }

    /// Writes them in the directory `staging`.
    pub fn write(&self, staging: &Path) -> anyhow::Result<()> {
        let path = staging.join(FILE);
        fs::write(&path, toml::to_string(self)?)
            .with_context(|| format!("cannot write {}", path.display()))
    }
}

fn is_program(key: &str) -> bool {
    LISTS.iter().any(|list| {
        let start = key.get(..list.len());
        start.is_some_and(|start| start.eq_ignore_ascii_case(list))
            && key[list.len()..]
                .strip_prefix(r"\\")
                .is_some_and(|name| !name.contains(r"\\"))
    })
}

impl Program {
    fn read(registry: &Registry, key: &str, prefix: &Path) -> Option<Program> {
        let text = |name: &str| {
            let text = text_of(registry.value(key, name)?)?;
            (!text.trim().is_empty()).then_some(text)
        };
        let folder = || {
            if let Some(folder) = text("\"InstallLocation\"") {
                return find(prefix, folder.trim_matches('"'));
            }
            // A program in it.
            ["\"DisplayIcon\"", "\"UninstallString\""]
                .into_iter()
                .filter_map(text)
                .find_map(|command| {
                    let (folder, _) = program_of(&command)?.rsplit_once('\\')?;
                    find(prefix, folder)
                })
        };
        Some(Program {
            name: text("\"DisplayName\"")?,
            version: text("\"DisplayVersion\""),
            folder: folder(),
        })
    }
}

/// The program that a command line starts.
fn program_of(command: &str) -> Option<&str> {
    const EXTENSION: &str = ".exe";
    if let Some(quoted) = command.strip_prefix('"') {
        return quoted.split('"').next();
    }
    // Lowercase, a letter may take another number of bytes.
    let end = command.to_ascii_lowercase().find(EXTENSION)? + EXTENSION.len();
    Some(&command[..end])
}

/// The directory that Windows calls `path`, below `prefix`. Its names may have
/// letters of another case.
fn find(prefix: &Path, path: &str) -> Option<String> {
    let below = path
        .strip_prefix(['C', 'c'])?
        .strip_prefix(':')?
        .split(['\\', '/'])
        .filter(|name| !name.is_empty());
    let mut found = PathBuf::from("drive_c");
    for name in below {
        let entries = fs::read_dir(prefix.join(&found)).ok()?;
        let names = entries.filter_map(|entry| entry.ok()?.file_name().into_string().ok());
        let name = names
            .filter(|entry| entry.to_lowercase() == name.to_lowercase())
            // Its own spelling first.
            .min_by_key(|entry| entry != name)?;
        found.push(name);
    }
    prefix
        .join(&found)
        .is_dir()
        .then(|| found.to_str().map(str::to_owned))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_program_of_a_command_is_found_with_or_without_quotes() {
        for (command, program) in [
            (
                r#""C:\Quest\unins000.exe" /SILENT"#,
                Some(r"C:\Quest\unins000.exe"),
            ),
            (
                r"C:\My Quest\Uninstall.EXE /S",
                Some(r"C:\My Quest\Uninstall.EXE"),
            ),
            (r"C:\Quest\quest.exe,0", Some(r"C:\Quest\quest.exe")),
            (r"C:\Quest\quest.ico", None),
        ] {
            assert_eq!(program_of(command), program, "{command}");
        }
    }

    #[test]
    fn a_folder_is_found_whatever_the_case_of_its_name() -> anyhow::Result<()> {
        let prefix = tempfile::tempdir()?;
        fs::create_dir_all(prefix.path().join("drive_c/Games/Quest"))?;
        fs::write(prefix.path().join("drive_c/Games/file"), "")?;
        let quest = Some("drive_c/Games/Quest".to_owned());
        assert_eq!(find(prefix.path(), r"c:\GAMES\quest\"), quest);
        assert_eq!(find(prefix.path(), r"C:\Games\file"), None);
        assert_eq!(find(prefix.path(), r"D:\Games\Quest"), None);
        assert_eq!(find(prefix.path(), r"C:\Games\..\Quest"), None);
        Ok(())
    }
}
