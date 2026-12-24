//! What a name or a path that comes with a game may be, for the console to keep and show it.

/// Longest title kept, in characters.
pub const TITLE_LIMIT: usize = 200;

/// Longest path of a file below the directory of its game, in bytes, which leaves the system
/// room for the directories above it.
const PATH_LIMIT: usize = 1024;

/// Whether `c` reorders the text around it.
pub fn is_bidi_format(c: char) -> bool {
    matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Whether a path a game gives can be kept as it is below the game's directory: relative, of
/// plain names, with the separator of the console, and not too long. A replacement character
/// stands for bytes that were not UTF-8.
pub fn is_storable(path: &str) -> bool {
    path.len() <= PATH_LIMIT
        && !path
            .contains(|c: char| matches!(c, '\\' | char::REPLACEMENT_CHARACTER) || c.is_control())
        && path
            .split('/')
            .all(|name| !matches!(name, "" | "." | "..") && name.len() <= 255)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_relative_paths_are_kept() {
        for path in ["game.bin", "CD 1/Track 01.bin", "..game", "é.bin"] {
            assert!(is_storable(path), "{path}");
        }
        let long = "x".repeat(256);
        for path in [
            "",
            "a\u{fffd}b",
            "/game.bin",
            "a//b",
            "./a",
            "../a",
            "a/..",
            "a/",
            "a\\b",
            "a\nb",
            &long,
        ] {
            assert!(!is_storable(path), "{path}");
        }
    }
}
