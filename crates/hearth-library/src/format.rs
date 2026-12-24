//! The game files Hearth recognises, by system.

use hearth_games::SystemId;

use crate::disc::Image;
use crate::discs;
use crate::installers;
use crate::player_engines::ENGINE_EXTENSION;
use crate::recipe::RECIPE_EXTENSION;
use crate::windows;

/// File extensions of raw game files, lowercase, and what says the system of such a game.
/// Extensions that say neither the system nor how the file is laid out (`bin`) are not
/// recognised.
const TYPES: &[FileType] = &[
    FileType::of("gba", SystemId::Gba),
    FileType::of("gb", SystemId::Gb),
    FileType::of("gbc", SystemId::Gbc),
    FileType::of("nes", SystemId::Nes),
    FileType::of("sfc", SystemId::Snes),
    FileType::of("smc", SystemId::Snes),
    FileType::of("md", SystemId::Md),
    FileType::of("gen", SystemId::Md),
    FileType::of("nds", SystemId::Nds),
    FileType::n3ds_title("3ds"),
    FileType::n3ds_title("cci"),
    FileType::n3ds_title("cxi"),
    FileType::n3ds_title("3dsx"),
    FileType::disc("chd", Image::Chd),
    FileType::disc("cue", Image::Cue),
    FileType::disc("cso", Image::Cso),
    FileType::disc("iso", Image::Iso),
    FileType {
        extension: discs::LIST_EXTENSION,
        system: System::Set,
    },
];

/// A type of game file, by its extension.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct FileType {
    extension: &'static str,
    pub system: System,
}

/// What says the system of a game file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum System {
    /// Its extension.
    Of(SystemId),
    /// Its extension, for the Nintendo 3DS. Its headers say whether its console's keys
    /// protect it.
    N3dsTitle,
    /// The disc it holds.
    InDisc(Image),
    /// The discs it lists.
    Set,
}

impl FileType {
    const fn of(extension: &'static str, system: SystemId) -> Self {
        Self {
            extension,
            system: System::Of(system),
        }
    }

    const fn n3ds_title(extension: &'static str) -> Self {
        Self {
            extension,
            system: System::N3dsTitle,
        }
    }

    const fn disc(extension: &'static str, image: Image) -> Self {
        Self {
            extension,
            system: System::InDisc(image),
        }
    }

    /// Whether such a file may hold a game for one of `systems`.
    pub(crate) fn may_be_for(self, systems: &[SystemId]) -> bool {
        match self.system {
            System::Of(system) => systems.contains(&system),
            System::N3dsTitle => systems.contains(&SystemId::N3ds),
            System::InDisc(image) => image.systems().iter().any(|one| systems.contains(one)),
            System::Set => systems.contains(&discs::SYSTEM),
        }
    }

    pub(crate) fn format(self, system: SystemId) -> GameFormat {
        GameFormat {
            system,
            extension: self.extension,
        }
    }
}

/// Extension of Hearth game packages.
pub const PACKAGE_EXTENSION: &str = "hearth";

/// Extension of ZIP archives, whose game files are imported like raw files.
pub(crate) const ZIP_EXTENSION: &str = "zip";

/// A recognised game file: its system and its extension as written in the table.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct GameFormat {
    pub system: SystemId,
    pub extension: &'static str,
}

impl GameFormat {
    /// A set of discs, whose entry file is their list.
    pub(crate) const SET: Self = Self {
        system: discs::SYSTEM,
        extension: discs::LIST_EXTENSION,
    };
}

/// The type of a game file from its name (a file name, or a ZIP entry name with `/` or
/// `\` separators), whatever the case of its extension.
pub(crate) fn file_type(name: &str) -> Option<FileType> {
    let extension = extension_of(name)?;
    TYPES
        .iter()
        .find(|known| known.extension == extension)
        .copied()
}

/// Whether a folder or file name on a drive, or a component of a ZIP entry name, is
/// system data rather than the player's: hidden entries (including the `._` metadata
/// files macOS writes beside every file on FAT and exFAT, and its `__MACOSX` folder in
/// archives) and the recycle bin and volume data of Windows.
pub(crate) fn is_system_entry(name: &str) -> bool {
    name.starts_with('.')
        || ["__MACOSX", "$RECYCLE.BIN", "System Volume Information"]
            .iter()
            .any(|system| name.eq_ignore_ascii_case(system))
}

/// The last component of a file or entry name.
pub(crate) fn base_name(name: &str) -> &str {
    name.rsplit(['/', '\\']).next().unwrap_or(name)
}

/// The base name without its extension.
pub(crate) fn stem(name: &str) -> &str {
    let base = base_name(name);
    match base.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => base,
    }
}

/// The lowercase extension of a file or entry name.
pub(crate) fn extension_of(name: &str) -> Option<String> {
    let base = base_name(name);
    let (stem, extension) = base.rsplit_once('.')?;
    (!stem.is_empty()).then(|| extension.to_ascii_lowercase())
}

/// Extensions with a use beside those of raw game files: archives, the parts of a disc,
/// installers and covers.
const OTHER_EXTENSIONS: [&str; 11] = [
    PACKAGE_EXTENSION,
    RECIPE_EXTENSION,
    ENGINE_EXTENSION,
    ZIP_EXTENSION,
    installers::PART,
    installers::PACKAGE,
    installers::PACKAGE_ARCHIVE,
    windows::PROGRAM_EXTENSION,
    "png",
    "jpg",
    "jpeg",
];

/// Every extension that Hearth has a use for, which a player engine cannot take for the games
/// of a system it declares.
pub fn known_extensions() -> Vec<&'static str> {
    TYPES
        .iter()
        .map(|kind| kind.extension)
        .chain(OTHER_EXTENSIONS)
        .collect()
}

/// The extensions of raw game files for `systems`, in the order of the table, for the
/// import help. Packages (`.hearth`) and ZIP archives are not included.
pub fn extensions(systems: &[SystemId]) -> Vec<&'static str> {
    TYPES
        .iter()
        .filter(|kind| kind.may_be_for(systems))
        .map(|kind| kind.extension)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_extension_is_lowercase_and_unique() {
        for (index, FileType { extension, .. }) in TYPES.iter().enumerate() {
            assert_eq!(*extension, extension.to_ascii_lowercase());
            assert!(
                TYPES[index + 1..]
                    .iter()
                    .all(|other| other.extension != *extension),
                "{extension}"
            );
            assert_ne!(*extension, PACKAGE_EXTENSION);
            assert_ne!(*extension, ZIP_EXTENSION);
        }
    }

    fn system(name: &str) -> Option<SystemId> {
        match file_type(name)?.system {
            System::Of(system) => Some(system),
            System::N3dsTitle => Some(SystemId::N3ds),
            System::InDisc(_) | System::Set => None,
        }
    }

    #[test]
    fn a_file_type_ignores_case_and_folders() {
        assert_eq!(system("a/Game.SFC"), Some(SystemId::Snes));
        assert_eq!(system("a\\b\\game.gen"), Some(SystemId::Md));
        assert_eq!(file_type("x.Gba").map(|kind| kind.extension), Some("gba"));
        assert_eq!(system("GAME.NDS"), Some(SystemId::Nds));
        assert_eq!(system("Game.3DSX"), Some(SystemId::N3ds));
        assert_eq!(system("game.bin"), None);
        assert_eq!(system("gba"), None);
        assert_eq!(system(".gba"), None);
        assert_eq!(system("dir.gba/game"), None);
    }

    #[test]
    fn system_entries_are_recognised() {
        for name in [
            "._Game.sfc",
            ".Trashes",
            "__MACOSX",
            "$Recycle.Bin",
            "System Volume Information",
        ] {
            assert!(is_system_entry(name), "{name}");
        }
        assert!(!is_system_entry("Games"));
    }

    #[test]
    fn names_split_on_both_separators() {
        assert_eq!(base_name("a/b\\c.sfc"), "c.sfc");
        assert_eq!(stem("roms\\Zelda (USA).sfc"), "Zelda (USA)");
        assert_eq!(stem("noext"), "noext");
        assert_eq!(stem(".hidden"), ".hidden");
    }

    #[test]
    fn extensions_follow_the_systems_given() {
        assert_eq!(extensions(&[SystemId::Gba]), ["gba"]);
        assert_eq!(
            extensions(&[SystemId::Md, SystemId::Snes]),
            ["sfc", "smc", "md", "gen"]
        );
        assert_eq!(extensions(&[SystemId::Nds]), ["nds"]);
        assert_eq!(extensions(&[SystemId::Ps1]), ["chd", "cue", "m3u"]);
        assert_eq!(extensions(&[SystemId::Psp]), ["chd", "cso", "iso"]);
    }
}
