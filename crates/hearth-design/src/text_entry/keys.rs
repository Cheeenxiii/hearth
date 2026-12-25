//! The keys: which ones each page holds, where they stand on the grid, and
//! the accented forms of the letters.

use serde::{Deserialize, Serialize};

use super::Kind;

/// The grid of the keyboard, which the keys cover without a hole.
pub const COLUMNS: u8 = 12;
pub const ROWS: u8 = 5;

const DIGITS: &str = "1234567890";
const SYMBOLS: [&str; 3] = ["!\"#$%&()=?+*", ":;<>[]{}\\|~^", "-_'@/,.`€£¥°"];

/// Where the focus starts, as a row and a column: on "g" in every arrangement.
pub(super) const START: (u8, u8) = (2, 4);

/// Where the letters stand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Arrangement {
    Qwerty,
    Azerty,
    Qwertz,
}

impl Arrangement {
    pub const ALL: [Self; 3] = [Self::Qwerty, Self::Azerty, Self::Qwertz];

    /// The one that players of a language know, by its code or its locale.
    pub fn of_locale(locale: &str) -> Self {
        match locale {
            "fr" | "fr_FR" => Self::Azerty,
            _ => Self::Qwerty,
        }
    }

    /// The one after it in `ALL`, and the first after the last.
    pub(super) fn next(self) -> Self {
        let after = Self::ALL.iter().skip_while(|&&one| one != self).nth(1);
        *after.unwrap_or(&Self::ALL[0])
    }

    /// What players call it, in every language.
    pub fn name(self) -> &'static str {
        match self {
            Self::Qwerty => "QWERTY",
            Self::Azerty => "AZERTY",
            Self::Qwertz => "QWERTZ",
        }
    }

    /// The letters of each row, without the signs beside them.
    pub fn letters(self) -> [String; 3] {
        self.rows()
            .map(|row| row.chars().filter(char::is_ascii_alphabetic).collect())
    }

    /// The rows of letters. They hold the same characters in every
    /// arrangement, printable ASCII that any text may hold.
    fn rows(self) -> [&'static str; 3] {
        match self {
            Self::Qwerty => ["qwertyuiop-_", "asdfghjkl'@/", "zxcvbnm,.!"],
            Self::Azerty => ["azertyuiop-_", "qsdfghjklm'@", "wxcvbn/,.!"],
            Self::Qwertz => ["qwertzuiop-_", "asdfghjkl'@/", "yxcvbnm,.!"],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    /// Letters are in lower case: [`Face::label`] tells what they type.
    Char(char),
    Backspace,
    Shift,
    /// Goes to the other page.
    Page,
    /// Goes to the next arrangement of the letters.
    Arrangement,
    Space,
    /// In place of Space in an address.
    Colon,
    Left,
    Right,
    Done,
    /// In place of Done over a program: a key of its own, which closes nothing.
    Enter,
    /// Over a program: moves the keyboard to the other side of the screen, off
    /// what it hides.
    Side,
    /// The eye of a password: shows it whole, and hides it again.
    Reveal,
}

/// A key and its place on the grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Placed {
    pub key: Key,
    pub row: u8,
    /// The first column it covers.
    pub column: u8,
    /// How many columns it covers.
    pub columns: u8,
}

impl Placed {
    /// The column where the focus stands when it comes from the side.
    pub(super) fn middle(self) -> u8 {
        self.column + (self.columns - 1) / 2
    }
}

/// What the keys read: a page, the letters in either case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Face {
    Letters,
    Capitals,
    Symbols,
}

impl Face {
    pub const ALL: [Self; 3] = [Self::Letters, Self::Capitals, Self::Symbols];

    pub(super) fn page(self) -> Page {
        match self {
            Self::Letters | Self::Capitals => Page::Letters,
            Self::Symbols => Page::Symbols,
        }
    }

    /// What the key of a character reads.
    pub fn label(self, c: char) -> char {
        match self {
            Self::Capitals => capital(c),
            Self::Letters | Self::Symbols => c,
        }
    }
}

/// Which characters the keyboard shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Page {
    Letters,
    Symbols,
}

impl Page {
    pub(super) fn other(self) -> Self {
        match self {
            Self::Letters => Self::Symbols,
            Self::Symbols => Self::Letters,
        }
    }
}

/// The keys of a page, row by row from the left, for a kind of text.
pub(super) fn layout(arrangement: Arrangement, page: Page, kind: Kind) -> Vec<Placed> {
    let mut top = chars(DIGITS);
    top.push((Key::Backspace, 2));
    let [second, third, fourth] = match page {
        Page::Letters => {
            let [second, third, fourth] = arrangement.rows().map(chars);
            [second, third, [vec![(Key::Shift, 2)], fourth].concat()]
        }
        Page::Symbols => SYMBOLS.map(chars),
    };
    let mut bottom = vec![(Key::Page, 2), (Key::Arrangement, 2)];
    match kind {
        Kind::Password => bottom.extend([(Key::Space, 3), (Key::Reveal, 1)]),
        Kind::Address => bottom.push((Key::Colon, 4)),
        Kind::Program => bottom.extend([(Key::Space, 3), (Key::Side, 1)]),
        Kind::Name | Kind::Text => bottom.push((Key::Space, 4)),
    }
    let last = match kind {
        Kind::Program => Key::Enter,
        _ => Key::Done,
    };
    bottom.extend([(Key::Left, 1), (Key::Right, 1), (last, 2)]);

    let mut placed = Vec::new();
    for (row, keys) in (0..).zip([top, second, third, fourth, bottom]) {
        let mut column = 0;
        for (key, columns) in keys {
            placed.push(Placed {
                key,
                row,
                column,
                columns,
            });
            column += columns;
        }
    }
    placed
}

fn chars(characters: &str) -> Vec<(Key, u8)> {
    characters.chars().map(|c| (Key::Char(c), 1)).collect()
}

/// The row and the column under a point of the keyboard, whose sides are 0
/// and 1; the nearest ones for a point outside it.
pub(super) fn cell(x: f64, y: f64) -> (u8, u8) {
    // The casts saturate.
    let row = (y * f64::from(ROWS)) as u8;
    let column = (x * f64::from(COLUMNS)) as u8;
    (row.min(ROWS - 1), column.min(COLUMNS - 1))
}

/// The index of the key that covers a cell.
pub(super) fn at(keys: &[Placed], (row, column): (u8, u8)) -> Option<usize> {
    keys.iter().position(|placed| {
        placed.row == row && (placed.column..placed.column + placed.columns).contains(&column)
    })
}

/// The accented forms of a letter in lower case.
pub(super) fn forms(letter: char) -> &'static str {
    match letter {
        'a' => "àâäáãåæ",
        'c' => "ç",
        'e' => "éèêë",
        'i' => "îïíì",
        'n' => "ñ",
        'o' => "ôöóòõøœ",
        's' => "ß",
        'u' => "ùûüú",
        'y' => "ÿý",
        _ => "",
    }
}

/// Every character that the keyboard types, whatever the arrangement; some come
/// twice.
pub fn characters() -> impl Iterator<Item = char> {
    let rows = [DIGITS, " "].into_iter().chain(SYMBOLS);
    let letters = Arrangement::Qwerty.rows().into_iter().flat_map(str::chars);
    letters
        .flat_map(|letter| std::iter::once(letter).chain(forms(letter).chars()))
        .flat_map(|c| [c, capital(c)])
        .chain(rows.flat_map(str::chars))
}

/// The capital of a letter; the character itself when it has none.
pub(super) fn capital(c: char) -> char {
    // Unicode writes it "SS", which is not one character.
    if c == 'ß' {
        return 'ẞ';
    }
    let mut capital = c.to_uppercase();
    match (capital.next(), capital.next()) {
        (Some(capital), None) => capital,
        _ => c,
    }
}
