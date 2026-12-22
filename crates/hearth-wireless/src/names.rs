//! The names devices and networks give themselves: anyone nearby chooses them.

/// The longest name kept, in characters.
const LIMIT: usize = 64;

/// `name` on one line, of bounded length, without the characters that nothing shows or that
/// change how the text around them reads. Empty if nothing is left to see.
pub fn clean(name: &str) -> String {
    let visible: String = name
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| !is_invisible(*c))
        .collect();
    let line = visible.split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = line.chars().take(LIMIT).collect();
    short.trim_end().to_owned()
}

/// Control characters, Unicode's `Default_Ignorable_Code_Point` (zero-width characters, marks
/// of direction, fillers, selectors), annotation marks and the empty Braille pattern.
fn is_invisible(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
            | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}'
            | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{1bca0}'..='\u{1bca3}'
            | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_one_clean_line_of_bounded_length() {
        assert_eq!(clean("  8BitDo\tPro\n2 "), "8BitDo Pro 2");
        assert_eq!(clean("Café 🎮"), "Café 🎮");
        assert_eq!(clean("Pad\u{0}\u{1b}[31m\u{202e}x"), "Pad[31mx");
        assert_eq!(clean("a\u{61c}b\u{200b}c\u{2066}d\u{feff}e"), "abcde");
        assert_eq!(clean(&"é".repeat(300)).chars().count(), LIMIT);
    }

    #[test]
    fn a_name_with_nothing_to_see_is_empty() {
        for blank in [
            "",
            " \u{a0}\u{3000}",
            "\u{7}\n",
            "\u{61c}\u{200d}",
            "\u{3164}\u{2800}",
        ] {
            assert_eq!(clean(blank), "", "{blank:?}");
        }
    }
}
