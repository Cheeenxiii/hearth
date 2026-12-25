//! Names of directories that a person can read, and that any common file system can keep,
//! also one that is shared with Windows.

use hearth_id::is_bidi_format;

/// Longest name made from a title, in bytes. The encrypted folders of some NAS stop at 143,
/// and a number may follow.
const LIMIT: usize = 120;

/// Longest id of a system.
const SYSTEM_LIMIT: usize = 32;

/// The name for a game called `title`, with a number when `is_taken` says that another has it.
pub(super) fn for_title(title: &str, is_taken: impl Fn(&str) -> bool) -> String {
    let name = plain(title);
    if !is_taken(&name) {
        return name;
    }
    let mut number = 2_u64;
    loop {
        let numbered = format!("{name} ({number})");
        if !is_taken(&numbered) {
            return numbered;
        }
        number += 1;
    }
}

/// Whether the id of a system can name a directory.
pub(super) fn is_system(id: &str) -> bool {
    id.len() <= SYSTEM_LIMIT
        && id.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !is_device(id)
}

fn plain(title: &str) -> String {
    let is_kept = |c: char| !c.is_control() && !is_bidi_format(c) && !r#"<>:"/\|?*"#.contains(c);
    let kept = title.replace(|c| !is_kept(c), " ");
    let mut name = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    name.truncate(name.floor_char_boundary(LIMIT));
    // A name that starts with a dot is hidden, and Windows drops dots and spaces at the end.
    let name = name.trim_matches(['.', ' ']);
    if name.is_empty() {
        "Game".to_owned()
    } else if is_device(name) {
        format!("_{name}")
    } else {
        name.to_owned()
    }
}

/// Whether Windows takes `name` for a device, which it does whatever its extension.
fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let stem = stem.to_ascii_uppercase();
    let is_port = |kind| {
        stem.strip_prefix(kind).is_some_and(|number| {
            let mut number = number.chars();
            matches!(number.next(), Some('0'..='9' | '¹' | '²' | '³')) && number.next().is_none()
        })
    };
    matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || is_port("COM")
        || is_port("LPT")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_becomes_a_name_that_every_disk_can_keep() {
        for (title, name) in [
            ("Quest", "Quest"),
            ("Pokémon: Édition Rouge", "Pokémon Édition Rouge"),
            ("Fate/stay night", "Fate stay night"),
            ("../../etc", "etc"),
            (".hack", "hack"),
            ("Wait... ", "Wait"),
            ("What?\u{202e}\n", "What"),
            ("???", "Game"),
            ("con", "_con"),
            ("Aux.Game", "_Aux.Game"),
            ("COM¹", "_COM¹"),
            ("Com 1", "Com 1"),
            ("Console", "Console"),
        ] {
            assert_eq!(for_title(title, |_| false), name, "{title:?}");
        }
    }

    #[test]
    fn a_long_title_is_cut_between_characters() {
        let name = for_title(&"é".repeat(200), |_| false);
        assert_eq!(name, "é".repeat(LIMIT / 2));
        let name = for_title(&format!("a{}", "é".repeat(200)), |_| false);
        assert_eq!(name.len(), LIMIT - 1);
        let name = for_title(&format!("{} .b", "a".repeat(LIMIT - 2)), |_| false);
        assert_eq!(name, "a".repeat(LIMIT - 2));
    }

    #[test]
    fn a_name_that_is_taken_gets_a_number() {
        let taken = ["Quest", "Quest (2)"];
        assert_eq!(
            for_title("Quest", |name| taken.contains(&name)),
            "Quest (3)"
        );
    }

    #[test]
    fn a_system_is_a_plain_word() {
        for id in ["gba", "3ds", "ps-1"] {
            assert!(is_system(id), "{id}");
        }
        for id in [
            "",
            ".",
            "..",
            "a/b",
            "GBA",
            "-a",
            "con",
            "a.b",
            &"a".repeat(33),
        ] {
            assert!(!is_system(id), "{id}");
        }
    }
}
