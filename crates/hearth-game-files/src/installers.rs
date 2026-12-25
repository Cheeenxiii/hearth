//! The installers of Windows games on a drive: which files are one, and which go with it
//! ([ADR 0054](../../../docs/adr/0054-installers-of-windows-games.md)).

use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};

use hearth_game::InstallerKind;

use crate::cover::Cover;
use crate::files::{self, Found, GameFile};
use crate::format;
use crate::package::{self, PackageError};
use crate::pe;
use crate::scan::{Candidate, Source, size_of};
use crate::title;
use crate::windows;

/// Extension of the packages of Windows Installer.
const PACKAGE: &str = "msi";

/// Extension of the archives that hold the files of such a package.
const PACKAGE_ARCHIVE: &str = "cab";

/// Extension of the parts in which Inno Setup divides the files of a large game.
const PART: &str = "bin";

/// The first bytes of a compound file, which such a package is.
const COMPOUND_FILE: [u8; 8] = [0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1];

/// The tool that made the installer at `path`; `None` for any other file.
pub fn kind_of(path: &Path) -> io::Result<Option<InstallerKind>> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    match format::extension_of(&name).as_deref() {
        Some(PACKAGE) => {
            let mut start = Vec::new();
            File::open(path)?
                .take(COMPOUND_FILE.len() as u64)
                .read_to_end(&mut start)?;
            Ok((start == COMPOUND_FILE).then_some(InstallerKind::Msi))
        }
        Some(windows::PROGRAM_EXTENSION) => {
            let manifest = pe::manifest(&mut File::open(path)?)?;
            Ok(manifest.and_then(|manifest| {
                [
                    ("Nullsoft.NSIS.exehead", InstallerKind::Nsis),
                    ("JR.Inno.Setup", InstallerKind::InnoSetup),
                ]
                .into_iter()
                .find_map(|(name, kind)| manifest.contains(name).then_some(kind))
            }))
        }
        _ => Ok(None),
    }
}

/// Whether a file of this name may be the installer of a game.
pub fn may_be_installer(name: &str) -> bool {
    matches!(
        format::extension_of(name).as_deref(),
        Some(PACKAGE | windows::PROGRAM_EXTENSION)
    ) && !windows::is_no_installer(format::stem(name))
}

/// The game that the file at `path` installs, if it is an installer.
pub fn examine(path: PathBuf, cover: Option<Cover>) -> Result<Option<Candidate>, PackageError> {
    let Some(kind) = kind_of(&path).map_err(package::from_io)? else {
        return Ok(None);
    };
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let stem = format::stem(&name);
    let mut files = Vec::new();
    for entry in fs::read_dir(path.parent().unwrap_or(&path)).map_err(package::from_io)? {
        let entry = entry.map_err(package::from_io)?;
        let beside = entry.file_name().to_string_lossy().into_owned();
        if (beside == name || is_part(&beside, stem, kind))
            && entry.file_type().map_err(package::from_io)?.is_file()
        {
            let metadata = entry.metadata().map_err(package::from_io)?;
            files.push(GameFile {
                path: beside,
                found: Found::on_drive(entry.path(), &metadata),
                data: true,
            });
        }
    }
    files.sort_by(|a, b| (a.path != name, &a.path).cmp(&(b.path != name, &b.path)));
    let files = files::distinct(files)?;
    Ok(Some(Candidate {
        title: title::of_installer(stem),
        size: size_of(0, &files),
        already_on_console: false,
        format: windows::FORMAT,
        files,
        cover,
        source: Source::Installer { path, kind },
    }))
}

/// Whether the file `name` holds data of the installer `stem`, beside it.
fn is_part(name: &str, stem: &str, kind: InstallerKind) -> bool {
    let extension = format::extension_of(name);
    match kind {
        InstallerKind::Msi => extension.as_deref() == Some(PACKAGE_ARCHIVE),
        InstallerKind::InnoSetup => {
            extension.as_deref() == Some(PART)
                && format::stem(name)
                    .strip_prefix(stem)
                    .and_then(|rest| rest.strip_prefix('-'))
                    .is_some_and(|number| number.starts_with(|c: char| c.is_ascii_digit()))
        }
        InstallerKind::Nsis => false,
    }
}
