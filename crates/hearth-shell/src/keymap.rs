//! The keymap of the keys that the on-screen keyboard presses in a program.
//!
//! Every character of the keyboard has a key, for a program that reads keys and
//! asks for no text. Those of a US keyboard are where that keyboard has them,
//! which is what a program that reads positions expects; the others are on
//! codes that a keyboard with keys rarely has.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::LazyLock;

use hearth_design::text_entry::{Edit, Typed, characters};

/// A key by its evdev code, and whether Shift is held on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Key {
    pub(crate) code: u32,
    pub(crate) shift: bool,
}

/// What XKB adds to the evdev code of a key.
const XKB_OFFSET: u32 = 8;

/// The runs of keys of a US keyboard: the code of the first, then what each
/// types without Shift and with it.
const US: [(u32, &str, &str); 5] = [
    (2, "1234567890-=", "!@#$%^&*()_+"),
    (16, "qwertyuiop[]", "QWERTYUIOP{}"),
    (30, "asdfghjkl;'`", "ASDFGHJKL:\"~"),
    (43, "\\zxcvbnm,./", "|ZXCVBNM<>?"),
    (57, " ", " "),
];
/// The first code of the characters that a US keyboard lacks, two a key.
const EXTRA: u32 = 195;

const SHIFT: u32 = 42;
/// The keys that type no character, with their names in XKB.
const NAMED: [(u32, &str); 8] = [
    (28, "Return"),
    (14, "BackSpace"),
    (111, "Delete"),
    (105, "Left"),
    (106, "Right"),
    (102, "Home"),
    (107, "End"),
    (SHIFT, "Shift_L"),
];

/// The characters of each code, without Shift and with it.
static CHARACTERS: LazyLock<BTreeMap<u32, [char; 2]>> = LazyLock::new(|| {
    let mut keys: BTreeMap<u32, [char; 2]> = US
        .into_iter()
        .flat_map(|(first, plain, shifted)| {
            let pairs = plain.chars().zip(shifted.chars());
            (first..).zip(pairs.map(|(plain, shifted)| [plain, shifted]))
        })
        .collect();
    let mut extra = Vec::new();
    for c in characters() {
        if !extra.contains(&c) && !keys.values().flatten().any(|&known| known == c) {
            extra.push(c);
        }
    }
    let pairs = extra.chunks(2);
    keys.extend((EXTRA..).zip(pairs.map(|pair| [pair[0], *pair.last().unwrap_or(&pair[0])])));
    keys
});

/// The key that does what the player typed; none for a character that the
/// keyboard does not have.
pub(crate) fn key_of(typed: Typed) -> Option<Key> {
    let code = match typed {
        Typed::Char(c) => {
            return CHARACTERS.iter().find_map(|(&code, characters)| {
                let level = characters.iter().position(|&known| known == c)?;
                Some(Key {
                    code,
                    shift: level > 0,
                })
            });
        }
        Typed::Enter => 28,
        Typed::Edit(Edit::Backspace) => 14,
        Typed::Edit(Edit::Delete) => 111,
        Typed::Edit(Edit::Left) => 105,
        Typed::Edit(Edit::Right) => 106,
        Typed::Edit(Edit::Home) => 102,
        Typed::Edit(Edit::End) => 107,
    };
    Some(Key { code, shift: false })
}

/// The keymap, in the text format of XKB.
pub(crate) fn keymap() -> String {
    let mut codes = String::new();
    let mut symbols = String::new();
    let named = NAMED.map(|(code, name)| (code, format!("[ {name} ]")));
    let typing = CHARACTERS.iter().map(|(&code, &[plain, shifted])| {
        let (plain, shifted) = (u32::from(plain), u32::from(shifted));
        (code, format!("[ U{plain:04X}, U{shifted:04X} ]"))
    });
    for (code, levels) in typing.chain(named) {
        // Writing to a string cannot fail.
        let _ = writeln!(codes, "<K{code}> = {};", code + XKB_OFFSET);
        let _ = writeln!(symbols, "key <K{code}> {{ {levels} }};");
    }
    format!(
        "xkb_keymap {{
xkb_keycodes {{
minimum = 8;
maximum = 255;
{codes}}};
xkb_types {{ include \"complete\" }};
xkb_compat {{ include \"complete\" }};
xkb_symbols {{
{symbols}modifier_map Shift {{ <K{SHIFT}> }};
}};
}};
"
    )
}

#[cfg(test)]
mod tests {
    use xkbcommon::xkb;

    use super::*;

    #[test]
    fn every_character_of_the_keyboard_has_a_key_that_types_it() -> Result<(), &'static str> {
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let keymap = xkb::Keymap::new_from_string(
            &context,
            keymap(),
            xkb::KEYMAP_FORMAT_TEXT_V1,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
        .ok_or("XKB does not read the keymap")?;
        let mut state = xkb::State::new(&keymap);
        let shift = 1 << keymap.mod_get_index(xkb::MOD_NAME_SHIFT);
        for c in characters() {
            let key = key_of(Typed::Char(c)).unwrap_or_else(|| panic!("no key for {c:?}"));
            state.update_mask(if key.shift { shift } else { 0 }, 0, 0, 0, 0, 0);
            let code = xkb::Keycode::new(key.code + XKB_OFFSET);
            assert_eq!(state.key_get_utf8(code), c.to_string(), "{key:?}");
        }
        Ok(())
    }

    #[test]
    fn the_other_keys_have_the_meaning_programs_know() {
        for (typed, name) in [
            (Typed::Enter, "Return"),
            (Typed::Edit(Edit::Backspace), "BackSpace"),
            (Typed::Edit(Edit::Delete), "Delete"),
            (Typed::Edit(Edit::Left), "Left"),
            (Typed::Edit(Edit::Right), "Right"),
            (Typed::Edit(Edit::Home), "Home"),
            (Typed::Edit(Edit::End), "End"),
        ] {
            let key = key_of(typed).map(|key| key.code);
            let named = NAMED.iter().find(|(_, known)| *known == name);
            assert_eq!(key, named.map(|&(code, _)| code), "{name}");
        }
    }
}
