//! Texts that the player reads, in one language or in several.

use std::collections::BTreeMap;

use hearth_games::{TITLE_LIMIT, is_bidi_format};
use serde::{Deserialize, Serialize};

const ENGLISH: &str = "en";

/// A text a recipe gives in one language, or in several by their codes.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize, Serialize)]
#[serde(untagged, expecting = "a text, or a table of texts by language")]
pub enum Text {
    One(String),
    ByLanguage(BTreeMap<String, String>),
}

impl Text {
    /// The text in the language with the code `language`, else in English.
    pub fn in_language(&self, language: &str) -> &str {
        match self {
            Self::One(text) => text,
            Self::ByLanguage(texts) => texts
                .get(language)
                .or_else(|| texts.get(ENGLISH))
                .map_or("", String::as_str),
        }
    }

    /// What is wrong with the text, if anything.
    pub(crate) fn fault(&self) -> Option<&'static str> {
        match self {
            Self::One(text) => line_fault(text),
            Self::ByLanguage(texts) if !texts.contains_key(ENGLISH) => Some("has no English"),
            Self::ByLanguage(texts) => texts.iter().find_map(|(language, text)| {
                if is_language(language) {
                    line_fault(text)
                } else {
                    Some("has a key that is not the code of a language")
                }
            }),
        }
    }
}

/// What is wrong with a line shown to the player, if anything.
pub(crate) fn line_fault(line: &str) -> Option<&'static str> {
    if line.chars().all(|c| c.is_whitespace() || is_ignorable(c)) {
        Some("is empty")
    } else if line.chars().count() > TITLE_LIMIT {
        Some("is over 200 characters")
    } else if line.contains(is_invisible) {
        Some("has invisible characters")
    } else {
        None
    }
}

/// Whether `c` has no place in a line: it shows nothing, or reorders what is around it. Some
/// scripts and pictures need those that join characters, keep them apart or choose their form.
fn is_invisible(c: char) -> bool {
    let shapes_its_neighbours = matches!(
        c,
        '\u{200c}' | '\u{200d}' | '\u{180b}'..='\u{180f}' | '\u{fe00}'..='\u{fe0f}' | '\u{e0100}'..='\u{e01ef}'
    );
    c.is_control() || is_bidi_format(c) || (is_ignorable(c) && !shapes_its_neighbours)
}

/// Whether Unicode has `c` show nothing by itself (`Default_Ignorable_Code_Point`).
pub(crate) fn is_ignorable(c: char) -> bool {
    matches!(
        c,
        '\u{ad}'
            | '\u{34f}'
            | '\u{61c}'
            | '\u{115f}'..='\u{1160}'
            | '\u{17b4}'..='\u{17b5}'
            | '\u{180b}'..='\u{180f}'
            | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{3164}'
            | '\u{fe00}'..='\u{fe0f}'
            | '\u{feff}'
            | '\u{ffa0}'
            | '\u{fff0}'..='\u{fff8}'
            | '\u{1bca0}'..='\u{1bca3}'
            | '\u{1d173}'..='\u{1d17a}'
            | '\u{e0000}'..='\u{e0fff}'
    )
}

/// Whether `code` has the form of a language tag, such as `fr` or `pt-BR`.
fn is_language(code: &str) -> bool {
    let mut parts = code.split('-');
    let is_first = |part: &str| {
        (2..=3).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_lowercase())
    };
    parts.next().is_some_and(is_first)
        && parts.all(|part| {
            (2..=8).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_alphanumeric())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn by_language(texts: &[(&str, &str)]) -> Text {
        let owned = |&(language, text): &(&str, &str)| (language.to_owned(), text.to_owned());
        Text::ByLanguage(texts.iter().map(owned).collect())
    }

    #[test]
    fn a_text_is_in_the_language_asked_or_else_in_english() {
        let text = by_language(&[("en", "Jump"), ("fr", "Sauter")]);
        assert_eq!(text.in_language("fr"), "Sauter");
        assert_eq!(text.in_language("de"), "Jump");
        assert_eq!(Text::One("Jump".into()).in_language("fr"), "Jump");
    }

    #[test]
    fn a_text_is_a_visible_line_with_english_among_its_languages() {
        assert_eq!(
            by_language(&[("en", "Map"), ("pt-BR", "Mapa")]).fault(),
            None
        );
        assert!(by_language(&[("fr", "Carte")]).fault().is_some());
        assert!(
            by_language(&[("en", "Map"), ("French", "Carte")])
                .fault()
                .is_some()
        );
        for line in [
            "",
            " ",
            "a\nb",
            "a\u{202e}b",
            "\u{200b}",
            "\u{200d}",
            "a\u{34f}b",
            "a\u{3164}b",
            &"x".repeat(201),
        ] {
            assert!(line_fault(line).is_some(), "{line:?}");
        }
        for line in [&"é".repeat(200), "\u{2764}\u{fe0f}"] {
            assert_eq!(line_fault(line), None, "{line:?}");
        }
    }
}
