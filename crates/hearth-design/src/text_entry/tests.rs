use std::collections::BTreeSet;

use super::keys::{forms, layout};
use super::*;
use crate::navigation::{REPEAT_DELAY_MS, REPEAT_FAST_AFTER_MS};

const TEXT: Request = Request {
    text: String::new(),
    kind: Kind::Text,
    min_chars: 0,
    max: Limit::Chars(32),
    charset: Charset::Any,
};

fn entry_of(request: Request) -> TextEntry {
    TextEntry::new(request, Arrangement::Qwerty)
}

fn text() -> TextEntry {
    entry_of(TEXT)
}

fn text_of(start: &str) -> TextEntry {
    entry_of(Request {
        text: start.to_owned(),
        ..TEXT
    })
}

fn name() -> TextEntry {
    entry_of(Request {
        kind: Kind::Name,
        min_chars: 1,
        ..TEXT
    })
}

fn password() -> TextEntry {
    entry_of(Request {
        kind: Kind::Password,
        min_chars: 8,
        max: Limit::Bytes(63),
        ..TEXT
    })
}

impl TextEntry {
    fn index_of(&self, key: Key) -> usize {
        self.keys
            .iter()
            .position(|placed| placed.key == key)
            .unwrap_or_else(|| panic!("no {key:?} on this page"))
    }

    fn finger(&mut self, now_ms: u64, finger: i32, phase: Phase, (row, column): (u8, u8)) -> Reply {
        let input = Input::Touch {
            finger,
            phase,
            x: (f64::from(column) + 0.5) / f64::from(COLUMNS),
            y: (f64::from(row) + 0.5) / f64::from(ROWS),
        };
        self.handle(now_ms, input)
    }

    fn touch_key(&mut self, now_ms: u64, finger: i32, key: Key) -> Reply {
        let placed = self.keys[self.index_of(key)];
        self.finger(now_ms, finger, Phase::Down, (placed.row, placed.column))
    }

    fn lift(&mut self, now_ms: u64, finger: i32) -> Reply {
        self.finger(now_ms, finger, Phase::Up, (0, 0))
    }

    fn tap(&mut self, now_ms: u64, key: Key) -> Reply {
        let reply = self.touch_key(now_ms, 0, key);
        self.lift(now_ms, 0);
        reply
    }

    fn write(&mut self, now_ms: u64, text: &str) {
        for c in text.chars() {
            let key = if c == ' ' { Key::Space } else { Key::Char(c) };
            assert_eq!(self.tap(now_ms, key), Reply::Nothing, "{c}");
        }
    }

    fn press(&mut self, now_ms: u64, button: Button) -> Reply {
        self.handle(now_ms, Input::Pressed(button))
    }

    fn click(&mut self, now_ms: u64, button: Button) -> Reply {
        let reply = self.press(now_ms, button);
        self.handle(now_ms, Input::Released(button));
        reply
    }

    fn edit_key(&mut self, now_ms: u64, edit: Edit, pressed: bool) -> Reply {
        self.handle(now_ms, Input::Edit { edit, pressed })
    }

    fn tick(&mut self, now_ms: u64) {
        assert_eq!(self.handle(now_ms, Input::Tick), Reply::Nothing);
    }

    fn focus_on(&mut self, key: Key) {
        self.touch_last = false;
        let placed = self.keys[self.index_of(key)];
        self.focus = (placed.row, placed.middle());
    }

    fn focused(&self) -> Option<Key> {
        self.focus().map(|index| self.keys[index].key)
    }

    fn pressed_keys(&self) -> Vec<Key> {
        let keys = self.pressed();
        keys.into_iter().map(|index| self.keys[index].key).collect()
    }

    fn forms(&self) -> Option<String> {
        self.variants().map(|open| open.forms.iter().collect())
    }

    fn chosen(&self) -> Option<char> {
        self.variants().map(|open| open.forms[open.chosen])
    }
}

const EDGE: Reply = Reply::Boundary(None);

fn edge(direction: Direction) -> Reply {
    Reply::Boundary(Some(direction))
}

// The keys.

#[test]
fn the_keys_cover_the_grid_without_hole_or_overlap() {
    for arrangement in Arrangement::ALL {
        for page in [Page::Letters, Page::Symbols] {
            for kind in [Kind::Text, Kind::Password, Kind::Address] {
                let mut keys = layout(arrangement, page, kind).into_iter().peekable();
                for row in 0..ROWS {
                    let mut column = 0;
                    while let Some(placed) = keys.next_if(|placed| placed.row == row) {
                        assert_eq!(placed.column, column, "{arrangement:?} {page:?} {placed:?}");
                        column += placed.columns;
                    }
                    assert_eq!(column, COLUMNS, "{arrangement:?} {page:?} row {row}");
                }
                assert_eq!(keys.next(), None);
            }
        }
    }
}

#[test]
fn the_pages_together_hold_every_printable_ascii_character() {
    let letters = |arrangement| -> BTreeSet<_> {
        let keys = layout(arrangement, Page::Letters, Kind::Text).into_iter();
        keys.filter_map(|placed| match placed.key {
            Key::Char(c) if c.is_ascii() => Some(c),
            _ => None,
        })
        .collect()
    };
    for arrangement in Arrangement::ALL {
        assert_eq!(letters(arrangement).len(), 44, "{arrangement:?}");
        assert_eq!(letters(arrangement), letters(Arrangement::Qwerty));
        let mut typed: BTreeSet<char> = [' '].into();
        for page in [Page::Letters, Page::Symbols] {
            for placed in layout(arrangement, page, Kind::Text) {
                if let Key::Char(c) = placed.key {
                    typed.extend([c, keys::capital(c)]);
                }
            }
        }
        for c in ' '..='~' {
            assert!(typed.contains(&c), "{arrangement:?} {c:?}");
        }
    }
}

#[test]
fn the_focus_starts_on_g_in_every_arrangement() {
    for arrangement in Arrangement::ALL {
        let entry = TextEntry::new(TEXT, arrangement);
        let focused = entry.focus().map(|index| entry.keys()[index].key);
        assert_eq!(focused, Some(Key::Char('g')), "{arrangement:?}");
    }
}

#[test]
fn a_key_changes_the_arrangement_and_keeps_the_text() {
    let mut entry = text_of("a");
    for arrangement in [
        Arrangement::Azerty,
        Arrangement::Qwertz,
        Arrangement::Qwerty,
    ] {
        entry.focus_on(Key::Arrangement);
        let reply = entry.handle(0, Input::Pressed(Button::Accept));
        entry.handle(0, Input::Released(Button::Accept));
        assert_eq!(reply, Reply::Arranged(arrangement));
        assert_eq!(entry.arrangement(), arrangement);
        assert_eq!(entry.keys(), layout(arrangement, Page::Letters, Kind::Text));
        assert_eq!(entry.focused(), Some(Key::Arrangement));
    }
    assert_eq!(entry.text(), "a");
}

#[test]
fn a_letter_tells_that_it_has_forms() {
    let mut entry = text();
    for (key, forms) in [('g', false), ('e', true), ('-', false)] {
        entry.focus_on(Key::Char(key));
        assert_eq!(entry.focus_has_forms(), forms, "{key}");
    }
    let mut ascii = entry_of(Request {
        charset: Charset::PrintableAscii,
        ..TEXT
    });
    ascii.focus_on(Key::Char('e'));
    assert!(!ascii.focus_has_forms());
    let mut full = entry_of(Request {
        text: "ab".to_owned(),
        max: Limit::Bytes(3),
        ..TEXT
    });
    full.focus_on(Key::Char('e'));
    assert!(!full.focus_has_forms());
}

#[test]
fn a_letter_held_as_the_arrangement_changes_opens_nothing() {
    let mut entry = text();
    entry.touch_key(0, 1, Key::Char('a'));
    let reply = entry.touch_key(100, 2, Key::Arrangement);
    assert_eq!(reply, Reply::Arranged(Arrangement::Azerty));
    let pressed = entry.pressed();
    assert_eq!(pressed, [entry.index_of(Key::Arrangement)]);
    entry.tick(1000);
    assert_eq!((entry.text().as_str(), entry.variants()), ("a", None));
}

#[test]
fn the_arrangement_changes_from_the_symbols_too() {
    let mut entry = text();
    entry.tap(0, Key::Page);
    let symbols = entry.keys().to_vec();
    entry.tap(100, Key::Arrangement);
    assert_eq!(entry.keys(), symbols);
    entry.tap(200, Key::Page);
    assert_eq!(
        entry.keys(),
        layout(Arrangement::Azerty, Page::Letters, Kind::Text)
    );
}

#[test]
fn the_arrangement_is_that_of_the_locale() {
    for (locale, expected) in [
        ("en_GB", Arrangement::Qwerty),
        ("fr_FR", Arrangement::Azerty),
        ("fr", Arrangement::Azerty),
    ] {
        assert_eq!(Arrangement::of_locale(locale), expected, "{locale}");
    }
}

#[test]
fn a_password_takes_the_last_column_of_space_for_the_eye() {
    let bottom = |kind| {
        layout(Arrangement::Qwerty, Page::Letters, kind)
            .into_iter()
            .filter(|placed| placed.row == 4)
            .map(|placed| (placed.key, placed.columns))
            .collect::<Vec<_>>()
    };
    let end = [(Key::Left, 1), (Key::Right, 1), (Key::Done, 2)];
    let plain = [(Key::Page, 2), (Key::Arrangement, 2), (Key::Space, 4)];
    let eye = [
        (Key::Page, 2),
        (Key::Arrangement, 2),
        (Key::Space, 3),
        (Key::Reveal, 1),
    ];
    assert_eq!(bottom(Kind::Text), [&plain[..], &end].concat());
    assert_eq!(bottom(Kind::Password), [&eye[..], &end].concat());
}

#[test]
fn an_address_has_a_colon_in_place_of_the_space() {
    let mut entry = entry_of(Request {
        kind: Kind::Address,
        charset: Charset::VisibleAscii,
        ..TEXT
    });
    assert!(entry.keys().iter().all(|placed| placed.key != Key::Space));
    entry.write(0, "tv");
    assert_eq!(entry.click(0, Button::Action), Reply::Nothing);
    entry.tap(0, Key::Colon);
    assert_eq!(entry.handle(0, Input::Typed(' ')), Reply::Boundary(None));
    assert_eq!(entry.given_back(), "tv::");
    assert_eq!(entry.handle(0, Input::Done), Reply::Done("tv::".to_owned()));
}

#[test]
fn every_accented_form_has_a_capital() {
    for form in ('a'..='z').flat_map(|letter| forms(letter).chars()) {
        assert_ne!(keys::capital(form), form);
    }
}

#[test]
fn a_point_outside_the_keyboard_goes_to_the_nearest_key() {
    let mut entry = text();
    let mut touch = |x, y| {
        let phase = Phase::Down;
        entry.handle(
            0,
            Input::Touch {
                finger: 0,
                phase,
                x,
                y,
            },
        );
        entry.pressed_keys()
    };
    assert_eq!(touch(-0.1, -0.1), [Key::Char('1')]);
    assert_eq!(touch(1.1, -0.1), [Key::Backspace]);
    assert_eq!(touch(0.0, 0.2), [Key::Char('q')]);
    assert_eq!(touch(1.0, 0.3), [Key::Char('_')]);
    assert_eq!(touch(-0.1, 1.1), [Key::Page]);
}

// Touch.

#[test]
fn a_key_types_when_pressed_and_shows_until_lifted() {
    let mut entry = text();
    assert_eq!(entry.touch_key(0, 1, Key::Char('h')), Reply::Nothing);
    assert_eq!(entry.text(), "h");
    assert_eq!(entry.pressed_keys(), [Key::Char('h')]);
    entry.lift(50, 1);
    assert_eq!(entry.text(), "h");
    assert!(entry.pressed().is_empty());
}

#[test]
fn several_fingers_type_in_the_order_they_land() {
    let mut entry = text();
    entry.touch_key(0, 1, Key::Char('z'));
    entry.touch_key(5, 2, Key::Char('a'));
    entry.touch_key(9, 3, Key::Char('z'));
    assert_eq!(entry.text(), "zaz");
    assert_eq!(entry.pressed_keys(), [Key::Char('a'), Key::Char('z')]);
    entry.lift(20, 1);
    assert_eq!(entry.pressed_keys(), [Key::Char('a'), Key::Char('z')]);
    entry.lift(20, 3);
    assert_eq!(entry.pressed_keys(), [Key::Char('a')]);
}

#[test]
fn a_finger_that_slides_changes_nothing() {
    let mut entry = text();
    entry.touch_key(0, 1, Key::Char('h'));
    entry.finger(10, 1, Phase::Moved, (0, 11));
    assert_eq!(entry.text(), "h");
    assert_eq!(entry.pressed_keys(), [Key::Char('h')]);
    entry.finger(20, 1, Phase::Up, (4, 0));
    assert_eq!((entry.text().as_str(), entry.page), ("h", Page::Letters));
}

#[test]
fn a_cancelled_touch_releases_the_key_and_keeps_what_it_typed() {
    let mut entry = text();
    entry.touch_key(0, 1, Key::Char('e'));
    entry.finger(10, 1, Phase::Cancelled, (0, 0));
    assert!(entry.pressed().is_empty());
    assert_eq!(entry.next_deadline_ms(), None);
    assert_eq!(entry.text(), "e");

    entry.touch_key(100, 1, Key::Char('e'));
    entry.tick(500);
    entry.finger(510, 1, Phase::Moved, (0, 3));
    assert_eq!(entry.chosen(), Some('é'));
    entry.finger(520, 1, Phase::Cancelled, (0, 3));
    assert_eq!((entry.text().as_str(), entry.variants()), ("ee", None));
}

#[test]
fn the_focus_hides_at_a_touch_and_a_first_press_only_shows_it() {
    let mut entry = text();
    entry.touch_key(0, 1, Key::Char('h'));
    entry.lift(0, 1);
    assert_eq!((entry.focus(), entry.touch_last()), (None, true));
    assert_eq!(entry.click(10, Button::Accept), Reply::Nothing);
    assert_eq!(entry.focused(), Some(Key::Char('g')));
    assert!(!entry.touch_last());

    entry.handle(20, Input::PlaceCaret(0));
    assert_eq!((entry.focus(), entry.touch_last()), (None, true));
    entry.press(30, Button::Move(Direction::Right));
    assert_eq!(entry.focused(), Some(Key::Char('g')));
    entry.tick(430);
    assert_eq!(entry.focused(), Some(Key::Char('h')));
    entry.handle(440, Input::Released(Button::Move(Direction::Right)));

    entry.tap(450, Key::Char('h'));
    entry.click(460, Button::Context);
    assert_eq!((entry.text().as_str(), entry.touch_last()), ("h", false));
}

// The variants.

#[test]
fn a_letter_held_by_a_finger_opens_its_variants_and_lifting_takes_one() {
    let mut entry = text();
    entry.touch_key(0, 1, Key::Char('e'));
    assert_eq!(entry.next_deadline_ms(), Some(REPEAT_DELAY_MS));
    entry.tick(REPEAT_DELAY_MS - 1);
    assert_eq!(entry.variants(), None);
    entry.tick(REPEAT_DELAY_MS);
    assert_eq!(entry.text(), "e");
    let expected = Variants {
        row: 0,
        column: 2,
        forms: "eéèêë".chars().collect(),
        chosen: 0,
    };
    assert_eq!(entry.variants(), Some(&expected));
    assert_eq!(entry.next_deadline_ms(), None);

    entry.finger(410, 1, Phase::Moved, (0, 4));
    assert_eq!(entry.chosen(), Some('è'));
    entry.finger(420, 1, Phase::Moved, (2, 9));
    assert_eq!(entry.chosen(), Some('è'));
    entry.finger(430, 1, Phase::Up, (2, 9));
    assert_eq!((entry.text().as_str(), entry.variants()), ("è", None));
    assert!(entry.pressed().is_empty());
}

#[test]
fn a_finger_that_slid_before_the_variants_open_has_chosen() {
    let mut entry = text();
    entry.touch_key(0, 1, Key::Char('e'));
    entry.finger(100, 1, Phase::Moved, (0, 3));
    entry.tick(400);
    assert_eq!(entry.chosen(), Some('é'));
}

#[test]
fn the_variants_stay_within_the_columns() {
    let mut entry = text();
    entry.touch_key(0, 1, Key::Char('o'));
    entry.tick(400);
    assert_eq!(entry.forms().as_deref(), Some("oôöóòõøœ"));
    assert_eq!(
        entry.variants().map(|open| (open.row, open.column)),
        Some((0, 4))
    );
}

#[test]
fn the_variants_take_the_case_of_the_letter_typed() {
    let mut entry = text();
    entry.click(0, Button::L2);
    entry.touch_key(0, 1, Key::Char('s'));
    assert_eq!(entry.shift(), Shift::Off);
    entry.tick(400);
    assert_eq!(entry.forms().as_deref(), Some("Sẞ"));
    entry.lift(410, 1);
    assert_eq!(entry.text(), "S");
}

#[test]
fn a_variant_replaces_its_letter_in_the_middle_of_the_text() {
    let mut entry = text_of("nol");
    entry.handle(0, Input::PlaceCaret(1));
    entry.touch_key(0, 1, Key::Char('e'));
    entry.tick(400);
    entry.finger(410, 1, Phase::Moved, (0, 6));
    entry.lift(420, 1);
    assert_eq!((entry.text().as_str(), entry.caret()), ("nëol", 2));
}

#[test]
fn another_press_ends_the_wait_for_the_variants() {
    let mut entry = text();
    entry.touch_key(0, 1, Key::Char('e'));
    entry.touch_key(100, 2, Key::Char('b'));
    entry.tick(450);
    entry.tick(600);
    assert_eq!(entry.variants(), None);

    for input in [
        Input::Pressed(Button::L2),
        Input::Pressed(Button::Move(Direction::Right)),
        Input::Typed('x'),
        Input::PlaceCaret(0),
    ] {
        entry.touch_key(1000, 1, Key::Char('e'));
        entry.handle(1100, input);
        entry.tick(1400);
        assert_eq!(entry.variants(), None, "{input:?}");
    }
}

#[test]
fn a_second_finger_elsewhere_closes_the_variants_and_types() {
    let mut entry = text();
    entry.touch_key(0, 1, Key::Char('e'));
    entry.tick(400);
    entry.finger(410, 1, Phase::Moved, (0, 3));
    entry.touch_key(420, 2, Key::Char('b'));
    assert_eq!((entry.text().as_str(), entry.variants()), ("eb", None));
    entry.lift(430, 1);
    assert_eq!(entry.text(), "eb");
}

#[test]
fn a_finger_takes_a_variant_that_the_controller_opened() {
    let mut entry = text();
    entry.focus_on(Key::Char('e'));
    entry.press(0, Button::Accept);
    entry.tick(400);
    entry.handle(450, Input::Released(Button::Accept));
    entry.finger(500, 1, Phase::Down, (0, 3));
    assert_eq!((entry.text().as_str(), entry.chosen()), ("e", Some('é')));
    entry.lift(520, 1);
    assert_eq!((entry.text().as_str(), entry.variants()), ("é", None));
}

#[test]
fn the_variants_with_the_controller() {
    let mut entry = text();
    entry.focus_on(Key::Char('e'));
    entry.press(0, Button::Accept);
    entry.tick(400);
    entry.handle(500, Input::Released(Button::Accept));
    assert_eq!(entry.chosen(), Some('e'));

    assert_eq!(
        entry.click(510, Button::Move(Direction::Left)),
        edge(Direction::Left)
    );
    assert_eq!(
        entry.click(510, Button::Move(Direction::Up)),
        edge(Direction::Up)
    );
    assert_eq!(entry.click(510, Button::Context), EDGE);
    assert_eq!(entry.click(510, Button::Option), EDGE);
    entry.press(600, Button::Move(Direction::Right));
    assert_eq!(entry.chosen(), Some('é'));
    entry.tick(1000);
    assert_eq!(entry.chosen(), Some('è'));
    assert_eq!(entry.click(1010, Button::Accept), Reply::Nothing);
    assert_eq!((entry.text().as_str(), entry.variants()), ("è", None));
    assert_eq!(entry.focused(), Some(Key::Char('e')));
    entry.tick(1100);
    assert_eq!(entry.focused(), Some(Key::Char('e')));
}

#[test]
fn back_closes_the_variants_and_keeps_the_plain_letter() {
    let mut entry = text();
    entry.focus_on(Key::Char('e'));
    entry.press(0, Button::Accept);
    entry.tick(400);
    entry.click(410, Button::Move(Direction::Right));
    assert_eq!(entry.click(420, Button::Back), Reply::Nothing);
    assert_eq!((entry.text().as_str(), entry.variants()), ("e", None));
    assert_eq!(entry.click(430, Button::Back), Reply::Cancelled);
}

#[test]
fn only_variants_that_the_text_accepts_show() {
    let open = |request| {
        let mut entry = entry_of(request);
        entry.touch_key(0, 1, Key::Char('e'));
        entry.tick(400);
        (entry.text(), entry.forms())
    };
    let ascii = Request {
        charset: Charset::PrintableAscii,
        ..TEXT
    };
    assert_eq!(open(ascii), ("e".to_owned(), None));
    let bytes = |max| Request {
        text: "ab".to_owned(),
        max: Limit::Bytes(max),
        ..TEXT
    };
    assert_eq!(open(bytes(3)), ("abe".to_owned(), None));
    assert_eq!(open(bytes(4)).1.as_deref(), Some("eéèêë"));
    // The text is full, but the letter leaves its place.
    let full = Request {
        max: Limit::Chars(1),
        ..TEXT
    };
    assert_eq!(open(full).1.as_deref(), Some("eéèêë"));
}

// Shift and the pages.

#[test]
fn shift_goes_from_once_to_lock_to_off() {
    let mut entry = text();
    entry.click(0, Button::L2);
    assert_eq!((entry.shift(), entry.face().label('é')), (Shift::Once, 'É'));
    entry.write(0, "1-a");
    assert_eq!((entry.text().as_str(), entry.shift()), ("1-A", Shift::Off));
    entry.tap(0, Key::Shift);
    entry.tap(0, Key::Shift);
    assert_eq!(entry.shift(), Shift::Lock);
    entry.write(0, "bc");
    entry.tap(0, Key::Shift);
    entry.write(0, "d");
    assert_eq!(
        (entry.text().as_str(), entry.shift()),
        ("1-ABCd", Shift::Off)
    );
}

#[test]
fn a_refused_letter_does_not_end_one_capital() {
    let mut entry = entry_of(Request {
        max: Limit::Chars(0),
        ..TEXT
    });
    entry.click(0, Button::L2);
    assert_eq!(entry.tap(0, Key::Char('a')), EDGE);
    assert_eq!(entry.shift(), Shift::Once);
}

#[test]
fn changing_page_keeps_the_place_of_the_focus() {
    let mut entry = text();
    entry.click(0, Button::R2);
    assert_eq!(entry.page, Page::Symbols);
    assert_eq!(entry.focused(), Some(Key::Char('[')));
    // The symbols have no Shift.
    assert_eq!(entry.click(0, Button::L2), EDGE);
    entry.focus_on(Key::Page);
    entry.click(0, Button::Accept);
    assert_eq!(
        (entry.page, entry.focused()),
        (Page::Letters, Some(Key::Page))
    );
    entry.focus_on(Key::Shift);
    entry.click(0, Button::Accept);
    assert_eq!(
        (entry.shift(), entry.focused()),
        (Shift::Once, Some(Key::Shift))
    );
}

#[test]
fn a_key_held_across_a_change_of_page_shows_only_where_it_is() {
    let mut entry = text();
    entry.touch_key(0, 1, Key::Char('-'));
    entry.touch_key(0, 2, Key::Char('1'));
    entry.touch_key(0, 3, Key::Page);
    assert_eq!(entry.pressed_keys(), [Key::Char('1'), Key::Page]);
}

// The kinds.

#[test]
fn a_name_starts_with_a_capital() {
    let mut entry = name();
    assert_eq!(entry.shift(), Shift::Once);
    entry.write(0, "bo");
    assert_eq!((entry.text().as_str(), entry.shift()), ("Bo", Shift::Off));
    entry.click(0, Button::Context);
    assert_eq!(entry.shift(), Shift::Off);
    entry.click(0, Button::Context);
    assert_eq!(entry.shift(), Shift::Once);
}

#[test]
fn a_name_respects_a_shift_the_player_turned_off() {
    let mut entry = name();
    entry.click(0, Button::L2);
    entry.click(0, Button::L2);
    assert_eq!(entry.shift(), Shift::Off);
    entry.write(0, "b");
    entry.click(0, Button::Context);
    assert_eq!((entry.text().as_str(), entry.shift()), ("", Shift::Off));
}

#[test]
fn only_an_empty_name_starts_shifted() {
    assert_eq!(text().shift(), Shift::Off);
    assert_eq!(password().shift(), Shift::Off);
    let mut entry = entry_of(Request {
        text: "B".to_owned(),
        kind: Kind::Name,
        ..TEXT
    });
    assert_eq!(entry.shift(), Shift::Off);
    entry.edit_key(0, Edit::Backspace, true);
    assert_eq!(entry.shift(), Shift::Once);
}

#[test]
fn a_name_is_given_back_without_the_spaces_at_its_ends() {
    let mut entry = name();
    assert!(entry.is_empty() && !entry.ready());
    entry.write(0, "  ");
    assert!(entry.is_empty() && !entry.ready());
    assert_eq!(entry.click(0, Button::Option), EDGE);
    entry.write(0, "a b ");
    assert!(!entry.is_empty() && entry.ready());
    assert_eq!(entry.text(), "  A b ");
    assert_eq!(
        entry.click(0, Button::Option),
        Reply::Done("A b".to_owned())
    );
}

#[test]
fn a_text_is_given_back_as_typed() {
    let mut entry = text_of(" a ");
    let done = Reply::Done(" a ".to_owned());
    assert_eq!(entry.tap(0, Key::Done), done);
    assert_eq!(entry.handle(0, Input::Done), done);
    assert_eq!(entry.handle(0, Input::Cancel), Reply::Cancelled);
}

#[test]
fn a_password_shows_its_last_character_for_a_second() {
    let mut entry = password();
    entry.write(0, "a");
    entry.write(500, "b");
    assert_eq!(entry.text(), "•b");
    assert_eq!(entry.next_deadline_ms(), Some(500 + PASSWORD_REVEAL_MS));
    entry.tick(1499);
    assert_eq!(entry.text(), "•b");
    entry.tick(1500);
    assert_eq!(
        (entry.text().as_str(), entry.next_deadline_ms()),
        ("••", None)
    );

    entry.write(2000, "c");
    entry.click(2010, Button::Context);
    assert_eq!(entry.text(), "••");
    entry.tap(2020, Key::Reveal);
    assert!(entry.revealed());
    assert_eq!(entry.text(), "ab");
    entry.tap(2030, Key::Reveal);
    assert_eq!(entry.text(), "••");
}

#[test]
fn a_starting_password_is_hidden_and_given_back_whole() {
    let mut entry = entry_of(Request {
        text: "12345678".to_owned(),
        kind: Kind::Password,
        min_chars: 8,
        ..TEXT
    });
    assert_eq!(entry.text(), "••••••••");
    assert_eq!(
        entry.handle(0, Input::Done),
        Reply::Done("12345678".to_owned())
    );
    entry.click(0, Button::Context);
    assert_eq!(entry.handle(0, Input::Done), EDGE);
}

#[test]
fn a_variant_taken_in_a_password_shows() {
    let mut entry = password();
    entry.touch_key(0, 1, Key::Char('e'));
    entry.tick(400);
    entry.finger(1500, 1, Phase::Moved, (0, 3));
    assert_eq!(entry.text(), "•");
    entry.lift(1500, 1);
    assert_eq!(entry.text(), "é");
}

// The limits.

#[test]
fn limits_count_characters_or_bytes() {
    let of = |max| {
        let mut entry = entry_of(Request { max, ..TEXT });
        let replies = ['é', 'é', 'a'].map(|c| entry.handle(0, Input::Typed(c)));
        (entry.text(), replies)
    };
    let (typed, refused) = (Reply::Nothing, EDGE);
    assert_eq!(
        of(Limit::Chars(2)),
        (
            "éé".to_owned(),
            [typed.clone(), typed.clone(), refused.clone()]
        )
    );
    assert_eq!(
        of(Limit::Bytes(3)),
        ("éa".to_owned(), [typed.clone(), refused, typed])
    );
}

#[test]
fn characters_that_the_charset_refuses_are_not_typed() {
    let mut any = text();
    for c in [
        '\n', '\t', '\u{7f}', '\u{85}', '\u{2028}', '\u{200f}', '\u{202e}', '\u{2066}',
    ] {
        assert_eq!(any.handle(0, Input::Typed(c)), EDGE, "{c:?}");
    }
    let mut ascii = entry_of(Request {
        charset: Charset::PrintableAscii,
        ..TEXT
    });
    for c in ['\n', '\u{7f}', 'é', '€'] {
        assert_eq!(ascii.handle(0, Input::Typed(c)), EDGE, "{c:?}");
    }
    for c in ' '..='~' {
        ascii.edit_key(0, Edit::Backspace, true);
        assert_eq!(ascii.handle(0, Input::Typed(c)), Reply::Nothing, "{c:?}");
    }
}

#[test]
fn a_starting_text_loses_what_its_limits_refuse() {
    let entry = entry_of(Request {
        text: "a\nbcd".to_owned(),
        max: Limit::Chars(3),
        ..TEXT
    });
    assert_eq!((entry.text().as_str(), entry.caret()), ("abc", 3));
}

#[test]
fn the_parts_of_a_composed_character_are_edited_one_by_one() {
    let mut entry = text();
    entry.handle(0, Input::Typed('e'));
    entry.handle(0, Input::Typed('\u{301}'));
    assert_eq!((entry.text().as_str(), entry.caret()), ("e\u{301}", 2));
    entry.click(0, Button::Context);
    assert_eq!(entry.text(), "e");
}

// The caret and the repeat.

/// Feeds the ticks that `next_deadline_ms` asks for, up to `until_ms`, and
/// returns their times.
fn run(entry: &mut TextEntry, until_ms: u64) -> Vec<u64> {
    let mut times = Vec::new();
    while let Some(at) = entry.next_deadline_ms().filter(|&at| at <= until_ms) {
        entry.tick(at);
        times.push(at);
    }
    times
}

#[test]
fn backspace_and_the_caret_repeat_on_the_curve_however_pressed() {
    let long = "x".repeat(32);
    let finger = |key| {
        let keys = layout(Arrangement::Qwerty, Page::Letters, Kind::Text);
        let placed = keys.into_iter().find(|placed| placed.key == key);
        let placed = placed.unwrap_or_else(|| panic!("no {key:?}"));
        Input::Touch {
            finger: 1,
            phase: Phase::Down,
            x: (f64::from(placed.column) + 0.5) / f64::from(COLUMNS),
            y: (f64::from(placed.row) + 0.5) / f64::from(ROWS),
        }
    };
    let lifted = Input::Touch {
        finger: 1,
        phase: Phase::Up,
        x: 0.0,
        y: 0.0,
    };
    let button = |button| (Input::Pressed(button), Input::Released(button));
    let hardware = |edit| {
        let edit = |pressed| Input::Edit { edit, pressed };
        (edit(true), edit(false))
    };
    // How many characters stay, and where the caret ends, after 9 steps.
    let erased = (23, 7);
    let left = (32, 7);
    let right = (32, 25);
    let deleted = (23, 16);
    for ((pressed, released), expected) in [
        ((finger(Key::Backspace), lifted), erased),
        (button(Button::Context), erased),
        (hardware(Edit::Backspace), erased),
        ((finger(Key::Left), lifted), left),
        (button(Button::L1), left),
        (hardware(Edit::Left), left),
        ((finger(Key::Right), lifted), right),
        (button(Button::R1), right),
        (hardware(Edit::Right), right),
        (hardware(Edit::Delete), deleted),
    ] {
        let mut entry = text_of(&long);
        entry.handle(0, Input::PlaceCaret(16));
        entry.handle(0, pressed);
        let times = run(&mut entry, REPEAT_FAST_AFTER_MS);
        assert_eq!(
            times,
            [400, 480, 560, 640, 720, 800, 880, 960],
            "{pressed:?}"
        );
        let state = (entry.text().chars().count(), entry.caret());
        assert_eq!(state, expected, "{pressed:?}");
        assert_eq!(run(&mut entry, 1120), [1040, 1080, 1120]);
        entry.handle(1130, released);
        assert_eq!(entry.next_deadline_ms(), None);
    }
}

#[test]
fn backspace_with_the_focused_key_repeats_too() {
    let mut entry = text_of("abc");
    entry.focus_on(Key::Backspace);
    entry.press(0, Button::Accept);
    entry.tick(400);
    assert_eq!(entry.text(), "a");
    entry.handle(410, Input::Released(Button::Accept));
    assert_eq!(entry.next_deadline_ms(), None);
}

#[test]
fn no_other_key_repeats() {
    let mut entry = password();
    for key in [Key::Shift, Key::Page, Key::Reveal, Key::Char('1')] {
        entry.touch_key(0, 1, key);
        entry.tick(PASSWORD_REVEAL_MS);
        assert_eq!(entry.next_deadline_ms(), None, "{key:?}");
        entry.lift(PASSWORD_REVEAL_MS, 1);
    }
    entry.press(0, Button::Action);
    entry.tick(PASSWORD_REVEAL_MS);
    assert_eq!(entry.text(), "1 ");
    entry.edit_key(0, Edit::Home, true);
    assert_eq!(entry.next_deadline_ms(), None);
}

#[test]
fn only_the_last_press_repeats() {
    let mut entry = text_of("abcdef");
    entry.press(0, Button::Context);
    entry.press(100, Button::L1);
    entry.tick(500);
    assert_eq!((entry.text().as_str(), entry.caret()), ("abcde", 3));
    assert_eq!(entry.pressed_keys(), [Key::Backspace, Key::Left]);
    // The release of the other does not stop it.
    entry.handle(510, Input::Released(Button::Context));
    entry.tick(580);
    assert_eq!(entry.caret(), 2);
}

#[test]
fn the_ends_of_the_text_are_boundaries() {
    let mut entry = text_of("a");
    assert_eq!(entry.click(0, Button::R1), EDGE);
    assert_eq!(entry.edit_key(0, Edit::Delete, true), EDGE);
    assert_eq!(entry.click(0, Button::L1), Reply::Nothing);
    assert_eq!(entry.click(0, Button::L1), EDGE);
    assert_eq!(entry.click(0, Button::Context), EDGE);
    assert_eq!(entry.edit_key(0, Edit::Home, true), Reply::Nothing);
    assert_eq!(entry.edit_key(0, Edit::End, true), Reply::Nothing);
    assert_eq!(entry.caret(), 1);
    // A repeat stops there without another boundary.
    entry.press(100, Button::Context);
    entry.tick(500);
    assert_eq!(entry.next_deadline_ms(), None);
    assert_eq!(entry.press(600, Button::Context), EDGE);
    assert_eq!(entry.next_deadline_ms(), None);
}

#[test]
fn a_touch_on_the_field_places_the_caret() {
    let mut entry = text_of("abc");
    entry.handle(0, Input::PlaceCaret(1));
    entry.write(0, "x");
    assert_eq!((entry.text().as_str(), entry.caret()), ("axbc", 2));
    entry.handle(0, Input::PlaceCaret(9));
    assert_eq!(entry.caret(), 4);
}

// The controller.

#[test]
fn buttons_press_their_keys() {
    let mut entry = text_of("a");
    for (button, key) in [
        (Button::Accept, Key::Char('g')),
        (Button::Context, Key::Backspace),
        (Button::Action, Key::Space),
        (Button::Option, Key::Done),
        (Button::L1, Key::Left),
        (Button::R1, Key::Right),
        (Button::L2, Key::Shift),
        (Button::R2, Key::Page),
    ] {
        entry.press(0, button);
        assert_eq!(entry.pressed_keys(), [key]);
        entry.handle(0, Input::Released(button));
        assert!(entry.pressed().is_empty());
    }
    assert_eq!(entry.text(), "a ");
}

#[test]
fn the_focus_starts_on_g_and_repeats_to_the_edge() {
    let mut entry = text();
    assert_eq!(entry.focused(), Some(Key::Char('g')));
    entry.press(0, Button::Move(Direction::Right));
    assert_eq!(entry.focused(), Some(Key::Char('h')));
    assert_eq!(run(&mut entry, 2000), [400, 480, 560, 640, 720, 800, 880]);
    assert_eq!(entry.focused(), Some(Key::Char('/')));
    assert_eq!(
        entry.press(2000, Button::Move(Direction::Right)),
        edge(Direction::Right)
    );
    assert_eq!(entry.next_deadline_ms(), None);
}

#[test]
fn the_focus_never_wraps() {
    let mut entry = text();
    for (key, direction, button) in [
        (
            Key::Char('1'),
            Direction::Left,
            Button::Move(Direction::Left),
        ),
        (Key::Char('5'), Direction::Up, Button::Move(Direction::Up)),
        (Key::Space, Direction::Down, Button::Move(Direction::Down)),
        (Key::Done, Direction::Right, Button::Move(Direction::Right)),
    ] {
        entry.focus_on(key);
        assert_eq!(entry.click(0, button), edge(direction));
        assert_eq!(entry.focused(), Some(key));
    }
}

#[test]
fn up_and_down_keep_their_column_across_wide_keys() {
    let mut entry = text();
    entry.focus_on(Key::Char('n'));
    entry.click(0, Button::Move(Direction::Down));
    assert_eq!(entry.focused(), Some(Key::Space));
    entry.click(0, Button::Move(Direction::Up));
    assert_eq!(entry.focused(), Some(Key::Char('n')));
    // From the side, a wide key is entered at its middle.
    entry.focus_on(Key::Left);
    entry.click(0, Button::Move(Direction::Left));
    assert_eq!(entry.focused(), Some(Key::Space));
    entry.click(0, Button::Move(Direction::Up));
    assert_eq!(entry.focused(), Some(Key::Char('v')));
    entry.focus_on(Key::Space);
    entry.click(0, Button::Move(Direction::Right));
    assert_eq!(entry.focused(), Some(Key::Left));
}

#[test]
fn release_all_drops_what_is_held() {
    let mut entry = text_of("abc");
    entry.press(0, Button::Context);
    entry.touch_key(0, 1, Key::Char('e'));
    entry.tick(400);
    assert!(entry.variants().is_some());
    entry.handle(410, Input::ReleaseAll);
    assert_eq!((entry.variants(), entry.pressed()), (None, Vec::new()));
    assert_eq!(entry.next_deadline_ms(), None);
    entry.lift(420, 1);
    assert_eq!((entry.text().as_str(), entry.caret()), ("abe", 3));
}

#[test]
fn a_password_is_never_printed() {
    let request = Request {
        text: "secret".to_owned(),
        kind: Kind::Password,
        ..TEXT
    };
    let mut entry = entry_of(request.clone());
    let done = entry.handle(0, Input::Done);
    let printed = format!("{request:?} {entry:?} {done:?} {:?}", Input::Typed('s'));
    assert!(matches!(done, Reply::Done(text) if text == "secret"));
    assert_eq!(
        printed,
        "Request { kind: Password, .. } TextEntry { kind: Password, .. } Done Typed"
    );
}

#[cfg(feature = "qt")]
#[test]
fn the_keys_of_a_hardware_keyboard_type() {
    let left = |pressed| Input::Edit {
        edit: Edit::Left,
        pressed,
    };
    assert_eq!(Input::of_key(HardwareKey::Left, "", true), [left(true)]);
    assert_eq!(Input::of_key(HardwareKey::Left, "", false), [left(false)]);
    assert_eq!(Input::of_key(HardwareKey::Enter, "\r", true), [Input::Done]);
    assert_eq!(Input::of_key(HardwareKey::Enter, "\r", false), []);
    assert_eq!(
        Input::of_key(HardwareKey::Escape, "\u{1b}", true),
        [Input::Cancel]
    );
    assert_eq!(Input::of_key(HardwareKey::Up, "", true), []);
    // Qt::Key_Tab and Qt::Key_E
    assert_eq!(
        Input::of_key(HardwareKey { repr: 0x0100_0001 }, "\t", true),
        []
    );
    let e = HardwareKey { repr: 0x45 };
    assert_eq!(Input::of_key(e, "é", true), [Input::Typed('é')]);
    assert_eq!(Input::of_key(e, "é", false), []);
}

// Over a program.

fn over_program() -> TextEntry {
    TextEntry::over_program(Arrangement::Qwerty)
}

/// What the program was sent, an edit as an arrow.
fn sent(keyboard: &mut TextEntry) -> String {
    let typed = keyboard.take_typed();
    typed
        .into_iter()
        .map(|typed| match typed {
            Typed::Char(c) => c,
            Typed::Edit(Edit::Backspace) => '⌫',
            Typed::Edit(Edit::Left) => '←',
            Typed::Edit(Edit::Right) => '→',
            Typed::Edit(edit) => panic!("{edit:?} was sent"),
            Typed::Enter => '⏎',
        })
        .collect()
}

#[test]
fn a_program_is_sent_what_the_buttons_type() {
    let mut keyboard = over_program();
    for button in [
        Button::L2,
        Button::Accept,
        Button::Accept,
        Button::Action,
        Button::L1,
        Button::R1,
        Button::Context,
        Button::Option,
    ] {
        assert_eq!(keyboard.click(0, button), Reply::Nothing);
    }
    assert_eq!(sent(&mut keyboard), "Gg ←→⌫⏎");
    assert_eq!(sent(&mut keyboard), "");
    assert_eq!(keyboard.click(0, Button::Back), Reply::Cancelled);
}

#[test]
fn a_program_is_sent_an_edit_again_while_its_key_is_held() {
    let mut keyboard = over_program();
    keyboard.press(0, Button::Context);
    keyboard.tick(REPEAT_DELAY_MS);
    assert_eq!(sent(&mut keyboard), "⌫⌫");
}

#[test]
fn a_form_takes_the_place_of_its_letter_in_a_program() {
    let mut keyboard = over_program();
    keyboard.touch_key(0, 0, Key::Shift);
    keyboard.touch_key(0, 0, Key::Char('e'));
    keyboard.tick(REPEAT_DELAY_MS);
    assert_eq!(keyboard.forms().as_deref(), Some("EÉÈÊË"));
    keyboard.press(500, Button::Move(Direction::Right));
    keyboard.press(500, Button::Accept);
    assert_eq!(sent(&mut keyboard), "E⌫É");

    keyboard.touch_key(1000, 0, Key::Char('e'));
    keyboard.tick(1000 + REPEAT_DELAY_MS);
    keyboard.press(2000, Button::Accept);
    assert_eq!(sent(&mut keyboard), "e");
}

#[test]
fn the_keyboard_over_a_program_changes_side_and_has_enter() {
    let mut keyboard = over_program();
    assert_eq!(keyboard.tap(0, Key::Side), Reply::SideChanged);
    assert_eq!(keyboard.tap(0, Key::Enter), Reply::Nothing);
    assert_eq!(sent(&mut keyboard), "⏎");
    let keys = keyboard.keys();
    assert!(!keys.iter().any(|placed| placed.key == Key::Done));
}
