//! The game files Hearth recognises, by system.

use hearth_games::SystemId;

/// File extensions of raw game files, lowercase, by system, and how such a game is laid
/// out. An extension belongs to one system only; extensions several systems use (`bin`) are
/// not recognised.
const EXTENSIONS: &[(&str, SystemId, Layout)] = &[
    ("gba", SystemId::Gba, Layout::OneFile),
    ("nes", SystemId::Nes, Layout::OneFile),
    ("sfc", SystemId::Snes, Layout::OneFile),
    ("smc", SystemId::Snes, Layout::OneFile),
    ("md", SystemId::Md, Layout::OneFile),
    ("gen", SystemId::Md, Layout::OneFile),
    ("cue", SystemId::Ps1, Layout::Cue),
    ("chd", SystemId::Ps1, Layout::Image),
    ("pbp", SystemId::Ps1, Layout::Image),
    ("m3u", SystemId::Ps1, Layout::Discs),
];

/// How the files of a game are found from the one recognised.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Layout {
    /// It is the whole game.
    OneFile,
    /// It is a sheet that names the tracks of a disc.
    Cue,
    /// It is the image of a whole disc.
    Image,
    /// It is a list of the discs of a set.
    Discs,
}

impl Layout {
    /// Whether the file recognised is one disc.
    pub(crate) fn is_disc(self) -> bool {
        matches!(self, Self::Cue | Self::Image)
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
    pub layout: Layout,
}

impl GameFormat {
    /// The format of a set of discs of this one.
    pub(crate) fn of_set(self) -> Self {
        Self {
            extension: "m3u",
            layout: Layout::Discs,
            ..self
        }
    }
}

/// The format of a game file from its name (a file name, or a ZIP entry name with `/` or
/// `\` separators), whatever the case of its extension.
pub(crate) fn game_format(name: &str) -> Option<GameFormat> {
    let extension = extension_of(name)?;
    EXTENSIONS
        .iter()
        .find(|(known, ..)| *known == extension)
        .map(|&(extension, system, layout)| GameFormat {
            system,
            extension,
            layout,
        })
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

/// The extensions of raw game files for `systems`, in the order of the table, for the
/// import help. Packages (`.hearth`) and ZIP archives are not included.
pub fn extensions(systems: &[SystemId]) -> Vec<&'static str> {
    EXTENSIONS
        .iter()
        .filter(|(_, system, _)| systems.contains(system))
        .map(|&(extension, ..)| extension)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_extension_is_lowercase_and_unique() {
        for (index, (extension, ..)) in EXTENSIONS.iter().enumerate() {
            assert_eq!(*extension, extension.to_ascii_lowercase());
            assert!(
                EXTENSIONS[index + 1..]
                    .iter()
                    .all(|(other, ..)| other != extension),
                "{extension}"
            );
            assert_ne!(*extension, PACKAGE_EXTENSION);
            assert_ne!(*extension, ZIP_EXTENSION);
        }
    }

    fn system(name: &str) -> Option<SystemId> {
        game_format(name).map(|format| format.system)
    }

    #[test]
    fn game_format_ignores_case_and_folders() {
        assert_eq!(system("a/Game.SFC"), Some(SystemId::Snes));
        assert_eq!(system("a\\b\\game.gen"), Some(SystemId::Md));
        assert_eq!(game_format("x.Gba").map(|f| f.extension), Some("gba"));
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
        assert_eq!(extensions(&[SystemId::Ps1]), ["cue", "chd", "pbp", "m3u"]);
    }
}
