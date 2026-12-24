//! The edited text: its characters, its caret and what it refuses.

use super::{Charset, Edit, Limit};

/// A line of text that never breaks its limits.
///
/// A character is a Rust `char`: a combining accent, or each part of an
/// emoji made of several, counts for one. The caret can stand between them
/// and Backspace takes them one by one.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct Text {
    chars: Vec<char>,
    /// From 0, before the first character, to their number.
    caret: usize,
    max: Limit,
    charset: Charset,
}

impl Text {
    /// Types `text`, less the characters that the limits refuse.
    pub(super) fn new(text: &str, max: Limit, charset: Charset) -> Self {
        let mut typed = Self {
            chars: Vec::new(),
            caret: 0,
            max,
            charset,
        };
        for c in text.chars() {
            typed.insert(c);
        }
        typed
    }

    pub(super) fn chars(&self) -> &[char] {
        &self.chars
    }

    pub(super) fn caret(&self) -> usize {
        self.caret
    }

    /// Puts the caret before the character at `index`, or at the end.
    pub(super) fn place_caret(&mut self, index: usize) {
        self.caret = index.min(self.chars.len());
    }

    /// Whether `c` can be typed.
    pub(super) fn accepts(&self, c: char) -> bool {
        let fits = match self.max {
            Limit::Chars(max) => self.chars.len() < max,
            Limit::Bytes(max) => self.bytes() + c.len_utf8() <= max,
        };
        fits && self.allows(c)
    }

    /// Types a character at the caret; false when it is refused.
    pub(super) fn insert(&mut self, c: char) -> bool {
        let accepted = self.accepts(c);
        if accepted {
            self.chars.insert(self.caret, c);
            self.caret += 1;
        }
        accepted
    }

    /// Whether `c` can take the place of the character at `index`.
    pub(super) fn can_replace(&self, index: usize, c: char) -> bool {
        let fits = |old: &char| match self.max {
            Limit::Chars(_) => true,
            Limit::Bytes(max) => self.bytes() - old.len_utf8() + c.len_utf8() <= max,
        };
        self.allows(c) && self.chars.get(index).is_some_and(fits)
    }

    /// Puts `c` in the place of the character at `index`, where
    /// [`Text::can_replace`] allows it. The caret stays.
    pub(super) fn replace(&mut self, index: usize, c: char) {
        if self.can_replace(index, c) {
            self.chars[index] = c;
        }
    }

    /// False when there is nothing to erase, or nowhere to go for Left and
    /// Right.
    pub(super) fn edit(&mut self, edit: Edit) -> bool {
        let end = self.chars.len();
        match edit {
            Edit::Backspace if self.caret > 0 => {
                self.caret -= 1;
                self.chars.remove(self.caret);
            }
            Edit::Delete if self.caret < end => {
                self.chars.remove(self.caret);
            }
            Edit::Left if self.caret > 0 => self.caret -= 1,
            Edit::Right if self.caret < end => self.caret += 1,
            Edit::Backspace | Edit::Delete | Edit::Left | Edit::Right => return false,
            Edit::Home => self.caret = 0,
            Edit::End => self.caret = end,
        }
        true
    }

    fn bytes(&self) -> usize {
        self.chars.iter().map(|c| c.len_utf8()).sum()
    }

    pub(super) fn charset(&self) -> Charset {
        self.charset
    }

    pub(super) fn allows(&self, c: char) -> bool {
        match self.charset {
            Charset::Any => !c.is_control() && !is_invisible_format(c),
            Charset::PrintableAscii => c == ' ' || c.is_ascii_graphic(),
            Charset::VisibleAscii => c.is_ascii_graphic(),
        }
    }
}

/// Whether `c` breaks the line or changes the direction of the text around
/// it, which Unicode does not count as control characters.
fn is_invisible_format(c: char) -> bool {
    matches!(
        c,
        '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}' | '\u{061c}'
    )
}
