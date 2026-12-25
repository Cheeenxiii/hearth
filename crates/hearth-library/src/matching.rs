//! Which game of the console a patch, an extension or a newer version of a Windows game is
//! for, by their names
//! ([ADR 0055](../../../docs/adr/0055-updates-and-add-ons-of-imported-games.md#which-game-it-is-for)).

use crate::title;
use crate::windows;

/// Words that say that what they name adds to a game.
const ADDING: &[&str] = &[
    "addon",
    "dlc",
    "expansion",
    "extension",
    "hotfix",
    "patch",
    "update",
    "upgrade",
];

/// Numbers written with letters. "I" is left out, since it is a word too.
const ROMAN_NUMBERS: &[&str] = &["ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x"];

/// A name without its versions, nor the words that say what it does.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Name {
    /// Lowercase.
    words: Vec<String>,
    adds: bool,
}

impl Name {
    /// Of a product, or of a file without its extension.
    pub(crate) fn new(name: &str) -> Self {
        let mut words = Vec::new();
        let mut adds = false;
        // The number of a patch is not that of its game.
        let mut after_adding = false;
        for word in windows::words(&title::of_installer(&name.replace("dd-on", "ddon"))) {
            if ADDING.contains(&word.as_str()) {
                (adds, after_adding) = (true, true);
            } else if !(is_version(&word) || after_adding && is_number(&word)) {
                words.push(word);
                after_adding = false;
            }
        }
        Self { words, adds }
    }

    /// How surely this is for `game`, by how many words of that name it has; `None` when
    /// nothing says so.
    pub(crate) fn is_for(&self, game: &Self) -> Option<usize> {
        let rest = self.words.strip_prefix(game.words.as_slice())?;
        let is_same = rest.is_empty();
        let adds_to_it = self.adds && rest.first().is_none_or(|word| !is_number(word));
        (!game.words.is_empty() && (is_same || adds_to_it)).then_some(game.words.len())
    }

    /// Whether it says "DLC", or "patch", and not only the name of a game.
    pub(crate) fn adds(&self) -> bool {
        self.adds
    }
}

/// Whether a word is one like `v2`; those with a dot are gone already.
fn is_version(word: &str) -> bool {
    word.strip_prefix('v').is_some_and(is_digits)
}

fn is_number(word: &str) -> bool {
    is_digits(word) || ROMAN_NUMBERS.contains(&word)
}

fn is_digits(word: &str) -> bool {
    !word.is_empty() && word.chars().all(|c| c.is_ascii_digit())
}

/// What several files for one game are put in order by: the numbers of their names compared as
/// numbers, and those that say "DLC" last.
pub(crate) fn order_key(name: &str) -> (bool, Vec<(u64, String)>) {
    let mut parts = vec![(0_u64, String::new())];
    let mut in_number = false;
    for c in name.to_lowercase().chars() {
        let digit = c.to_digit(10).map(u64::from);
        if digit.is_some() != in_number {
            in_number = digit.is_some();
            if in_number {
                parts.push((0, String::new()));
            }
        }
        if let Some((number, text)) = parts.last_mut() {
            match digit {
                Some(digit) => *number = number.saturating_mul(10).saturating_add(digit),
                None => text.push(c),
            }
        }
    }
    let is_dlc = windows::words(name).iter().any(|word| word == "dlc");
    (is_dlc, parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_for(name: &str, game: &str) -> bool {
        Name::new(name).is_for(&Name::new(game)).is_some()
    }

    #[test]
    fn a_name_that_is_the_game_s_but_for_versions_and_such_words_is_for_it() {
        for name in [
            "setup_quest_1.3_(64bit)",
            "Quest",
            "Quest v2",
            "quest_patch_2",
            "Quest-Update-1.03",
            "Quest DLC 2",
            "QuestPatch",
            "patch_quest_1.0_to_1.1",
        ] {
            assert!(is_for(name, "Quest"), "{name}");
        }
        assert!(is_for("Quest 2 Patch 3", "Quest 2"));
        assert!(is_for("Star Quest - Update 4", "STAR QUEST (v1.2)"));
    }

    #[test]
    fn a_name_that_says_more_needs_a_word_that_adds() {
        assert!(is_for("Quest DLC - The Island", "Quest"));
        assert!(is_for("Quest: The Island Add-on", "Quest"));
        assert!(!is_for("Quest The Island", "Quest"));
        assert!(!is_for("setup_quest_the_island", "Quest"));
    }

    #[test]
    fn another_number_is_another_game() {
        for name in [
            "setup_quest_2",
            "Quest 2 Update",
            "Quest III patch",
            "Quests Patch",
        ] {
            assert!(!is_for(name, "Quest"), "{name}");
        }
        assert!(!is_for("Quest Patch 2", "Quest 2"));
        assert!(!is_for("Patch 2", "Quest"));
        assert!(!is_for("Patch 2", "Patch"));
    }

    #[test]
    fn several_go_in_the_order_of_their_numbers_and_extensions_last() {
        let mut names = [
            "quest_dlc_1",
            "quest_patch_10",
            "quest_patch_9",
            "quest_patch_9_beta",
        ];
        names.sort_by_key(|name| order_key(name));
        assert_eq!(
            names,
            [
                "quest_patch_9",
                "quest_patch_9_beta",
                "quest_patch_10",
                "quest_dlc_1"
            ]
        );
    }
}
