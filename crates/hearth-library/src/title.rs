//! Game titles from file names and catalog names.
//!
//! Both follow the same rule ([experience.md](../../../docs/design/experience.md#home)):
//! underscores and dots used as word separators become spaces, bracketed and
//! parenthesised tags (`(USA)`, `[!]`) are removed, runs of spaces are collapsed, and an
//! article that catalogs move to the end of the name (`Legend of Zelda, The - A Link to
//! the Past`) comes back to the front.

/// Articles that catalog names move behind a comma, with the separator that follows
/// each when it is put back in front.
const ARTICLES: &[(&str, &str)] = &[
    ("The", " "),
    ("A", " "),
    ("An", " "),
    ("Le", " "),
    ("La", " "),
    ("Les", " "),
    ("L'", ""),
    ("Der", " "),
    ("Die", " "),
    ("Das", " "),
    ("El", " "),
    ("Los", " "),
    ("Las", " "),
    ("Il", " "),
    ("Lo", " "),
    ("Gli", " "),
];

/// Longest title kept, in characters.
pub(crate) const LIMIT: usize = 200;

/// `title` with control characters turned into spaces, without bidirectional formatting
/// characters (which would reorder the text around it), runs of white space or
/// characters beyond [`LIMIT`].
pub(crate) fn sanitize(title: &str) -> String {
    let words = title
        .chars()
        .filter(|&c| !is_bidi_format(c))
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>();
    words
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(LIMIT)
        .collect()
}

pub(crate) fn is_bidi_format(c: char) -> bool {
    matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// The title shown for a game known only by `name`, a file name without its extension
/// or a catalog name. Falls back to the sanitized name when cleaning leaves nothing.
pub(crate) fn clean(name: &str) -> String {
    let name = sanitize(name);
    let separated = separate_words(&name);
    let untagged = remove_tags(&separated);
    let collapsed = untagged.split_whitespace().collect::<Vec<_>>().join(" ");
    let title = restore_article(&collapsed);
    if title.is_empty() { name } else { title }
}

/// Words in the name of an installer that say what it does or for which computers it is.
const INSTALLER_WORDS: &[&str] = &[
    "32bit",
    "64bit",
    "amd64",
    "install",
    "installer",
    "setup",
    "win",
    "win32",
    "win64",
    "windows",
    "x64",
    "x86",
];

/// The title shown for the game that an installer called `name`, without its extension,
/// installs: without those words and versions, as in `setup_star_quest_1.2_(64bit)`.
pub(crate) fn of_installer(name: &str) -> String {
    let cleaned = clean(name);
    let title = cleaned
        .split_whitespace()
        .map(|word| {
            word.split('-')
                .filter(|part| !is_of_installer(part))
                .map(without_setup)
                .collect::<Vec<_>>()
                .join("-")
        })
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if title.is_empty() { cleaned } else { title }
}

fn is_of_installer(part: &str) -> bool {
    let lower = part.to_lowercase();
    let version = lower.strip_prefix('v').unwrap_or(&lower);
    let is_version = version.contains('.')
        && version.chars().all(|c| c.is_ascii_digit() || c == '.')
        && version.contains(|c: char| c.is_ascii_digit());
    is_version || INSTALLER_WORDS.contains(&lower.as_str())
}

/// `StarQuest` for `StarQuestSetup`.
fn without_setup(part: &str) -> &str {
    ["Setup", "Installer"]
        .iter()
        .find_map(|end| part.strip_suffix(end))
        .unwrap_or(part)
}

/// Turns `_` into spaces, and `.` too when it joins two words (`super.mario`), so that
/// abbreviations (`Bros. 3`) and decimals (`2.5`) keep their dot.
fn separate_words(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    chars
        .iter()
        .enumerate()
        .map(|(index, &c)| match c {
            '_' => ' ',
            '.' => {
                let before = index.checked_sub(1).and_then(|i| chars.get(i));
                let after = chars.get(index + 1);
                match (before, after) {
                    (Some(b), Some(a)) if b.is_alphabetic() && a.is_alphabetic() => ' ',
                    _ => '.',
                }
            }
            c => c,
        })
        .collect()
}

/// Removes every `(...)` and `[...]` group, nested or not. An unclosed group runs to the
/// end of the name.
fn remove_tags(name: &str) -> String {
    let mut depth = 0usize;
    let mut kept = String::with_capacity(name.len());
    for c in name.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' if depth > 0 => depth -= 1,
            _ if depth == 0 => kept.push(c),
            _ => {}
        }
    }
    kept
}

/// Moves a trailing article of the main title (the part before ` - `) to its front.
fn restore_article(title: &str) -> String {
    let (main, subtitle) = match title.split_once(" - ") {
        Some((main, subtitle)) => (main, Some(subtitle)),
        None => (title, None),
    };
    let restored = ARTICLES.iter().find_map(|(article, separator)| {
        let stem = main.strip_suffix(article)?.strip_suffix(", ")?;
        (!stem.is_empty()).then(|| format!("{article}{separator}{stem}"))
    });
    match (restored, subtitle) {
        (Some(main), Some(subtitle)) => format!("{main} - {subtitle}"),
        (Some(main), None) => main,
        (None, _) => title.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_tags_and_collapses_spaces() {
        assert_eq!(clean("Super Mario World (USA)"), "Super Mario World");
        assert_eq!(
            clean("Metroid  Fusion (Europe) (En,Fr,De) [!]"),
            "Metroid Fusion"
        );
        assert_eq!(clean("Game (Rev 1 (Beta))"), "Game");
        assert_eq!(clean("Game (unclosed"), "Game");
    }

    #[test]
    fn turns_separators_into_spaces() {
        assert_eq!(clean("advance_wars"), "advance wars");
        assert_eq!(clean("super.mario.world"), "super mario world");
        assert_eq!(clean("Super Mario Bros. 3 (USA)"), "Super Mario Bros. 3");
        assert_eq!(clean("Mega Man 2.5"), "Mega Man 2.5");
    }

    #[test]
    fn restores_a_trailing_article() {
        assert_eq!(
            clean("Legend of Zelda, The - A Link to the Past (USA)"),
            "The Legend of Zelda - A Link to the Past"
        );
        assert_eq!(clean("Aventure, L' (France)"), "L'Aventure");
        assert_eq!(clean("Lion King, The"), "The Lion King");
        assert_eq!(clean(", The"), ", The");
        assert_eq!(clean("Theme Park"), "Theme Park");
    }

    #[test]
    fn keeps_the_name_when_nothing_is_left() {
        assert_eq!(clean(" (USA) "), "(USA)");
        assert_eq!(clean("___"), "___");
    }

    #[test]
    fn drops_control_and_bidi_characters_and_long_tails() {
        assert_eq!(
            clean("Evil\u{202e}cfs.\u{0007}Game\n(USA)"),
            "Evilcfs. Game"
        );
        assert_eq!(sanitize(&"x".repeat(500)).chars().count(), LIMIT);
        assert_eq!(sanitize(" a \t b "), "a b");
    }

    #[test]
    fn keeps_non_latin_titles() {
        assert_eq!(clean("ドラゴンクエスト (Japan)"), "ドラゴンクエスト");
    }
}
