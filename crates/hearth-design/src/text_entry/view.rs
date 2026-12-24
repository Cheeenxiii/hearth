//! Text entry as QML reads it.
//!
//! [`TextEntryView`] publishes the state of a [`TextEntry`], and only what
//! changed: a key press notifies the few properties it touches.

use std::pin::Pin;
use std::rc::Rc;

use cxx::UniquePtr;
use cxx_qt::CxxQtType;
use cxx_qt_lib::{QList, QMap, QMapPair_QString_QVariant, QString, QStringList, QVariant};

use super::{Arrangement, Charset, DOT, Face, Key, Kind, Phase, Placed, Shift, TextEntry};
use crate::text_entry_bridge::{TextEntryView, ffi};

/// What the properties show, as last published.
#[derive(Clone, PartialEq)]
pub struct TextEntryViewRust {
    open: bool,
    minimum: i32,
    password: bool,
    /// The keys of each of [`Face::ALL`], and what they were made for.
    faces: Rc<[Vec<KeyView>]>,
    faces_for: Option<(Kind, Charset)>,
    /// What the keys of `faces` read, and what the labels were made for.
    labels: Rc<[Vec<String>]>,
    labels_for: Option<(Kind, Arrangement)>,
    face: ffi::Face,
    shift: ffi::Shift,
    focus: i32,
    focus_has_forms: bool,
    pressed: Vec<i32>,
    text: String,
    caret: i32,
    forms: Forms,
    chosen: i32,
    ready: bool,
    empty: bool,
    revealed: bool,
    touch: bool,
}

#[derive(Clone, PartialEq)]
struct KeyView {
    placed: Placed,
    allowed: bool,
}

/// The open row of variants.
#[derive(Clone, Default, PartialEq)]
struct Forms {
    row: i32,
    column: i32,
    forms: Vec<char>,
}

impl Default for TextEntryViewRust {
    fn default() -> Self {
        Self {
            open: false,
            minimum: 0,
            password: false,
            faces: Rc::new([]),
            faces_for: None,
            labels: Rc::new([]),
            labels_for: None,
            face: ffi::Face::LettersFace,
            shift: ffi::Shift::ShiftOff,
            focus: -1,
            focus_has_forms: false,
            pressed: Vec::new(),
            text: String::new(),
            caret: 0,
            forms: Forms::default(),
            chosen: 0,
            ready: false,
            empty: true,
            revealed: false,
            touch: false,
        }
    }
}

impl TextEntryViewRust {
    /// `before` gives its faces and labels, which most inputs leave as they are.
    fn of(entry: &TextEntry, before: &Self) -> Self {
        let text = entry.text();
        let variants = entry.variants();
        let faces_for = Some((entry.kind(), entry.charset()));
        let faces = if before.faces_for == faces_for {
            Rc::clone(&before.faces)
        } else {
            Rc::new(Face::ALL.map(|face| key_views(entry, face)))
        };
        let labels_for = Some((entry.kind(), entry.arrangement()));
        let labels = if before.labels_for == labels_for {
            Rc::clone(&before.labels)
        } else {
            Rc::new(Face::ALL.map(|face| key_labels(entry, face)))
        };
        Self {
            open: true,
            minimum: index(entry.min_chars()),
            password: entry.is_password(),
            faces,
            faces_for,
            labels,
            labels_for,
            face: match entry.face() {
                Face::Letters => ffi::Face::LettersFace,
                Face::Capitals => ffi::Face::CapitalsFace,
                Face::Symbols => ffi::Face::SymbolsFace,
            },
            shift: match entry.shift() {
                Shift::Off => ffi::Shift::ShiftOff,
                Shift::Once => ffi::Shift::ShiftOnce,
                Shift::Lock => ffi::Shift::ShiftLock,
            },
            focus: entry.focus().map_or(-1, index),
            focus_has_forms: entry.focus_has_forms(),
            pressed: entry.pressed().into_iter().map(index).collect(),
            caret: utf16_position(&text, entry.caret()),
            text,
            forms: variants.map_or_else(Forms::default, |variants| Forms {
                row: i32::from(variants.row),
                column: i32::from(variants.column),
                forms: variants.forms.clone(),
            }),
            chosen: variants.map_or(0, |variants| index(variants.chosen)),
            ready: entry.ready(),
            empty: entry.is_empty(),
            revealed: entry.revealed(),
            touch: entry.touch_last(),
        }
    }
}

impl TextEntryViewRust {
    /// What still shows while the screen fades out: of a password, only its
    /// length.
    fn closed(&self) -> Self {
        let mut closed = Self {
            open: false,
            ..self.clone()
        };
        if closed.password {
            closed.text = closed.text.chars().map(|_| DOT).collect();
            closed.forms = Forms::default();
            closed.pressed.clear();
        }
        closed
    }
}

impl TextEntryView {
    pub fn create() -> UniquePtr<Self> {
        ffi::new_text_entry_view()
    }

    /// Notifies the properties that `entry` changes. Once it is closed, the
    /// others stand, as the screen is fading out, but for a password.
    pub fn publish(mut self: Pin<&mut Self>, entry: Option<&TextEntry>) {
        let after = match entry {
            Some(entry) => TextEntryViewRust::of(entry, self.rust()),
            None if self.open => self.rust().closed(),
            None => return,
        };
        let before = std::mem::replace(&mut *self.as_mut().rust_mut(), after);
        let after = self.rust();
        type Notify = fn(Pin<&mut TextEntryView>);
        let changes: [(bool, Notify); 18] = [
            (before.minimum != after.minimum, Self::minimum_changed),
            (before.password != after.password, Self::password_changed),
            (before.faces_for != after.faces_for, Self::faces_changed),
            (before.labels_for != after.labels_for, Self::labels_changed),
            (before.face != after.face, Self::face_changed),
            (before.shift != after.shift, Self::shift_changed),
            (before.focus != after.focus, Self::focus_changed),
            (
                before.focus_has_forms != after.focus_has_forms,
                Self::focus_has_forms_changed,
            ),
            (before.pressed != after.pressed, Self::pressed_changed),
            (before.text != after.text, Self::text_changed),
            (before.caret != after.caret, Self::caret_changed),
            (before.forms != after.forms, Self::variants_changed),
            (before.chosen != after.chosen, Self::variants_chosen_changed),
            (before.ready != after.ready, Self::ready_changed),
            (before.empty != after.empty, Self::empty_changed),
            (before.revealed != after.revealed, Self::revealed_changed),
            (before.touch != after.touch, Self::touch_changed),
            (before.open != after.open, Self::open_changed),
        ];
        for (changed, notify) in changes {
            if changed {
                notify(self.as_mut());
            }
        }
    }

    pub(crate) fn open(&self) -> bool {
        self.open
    }

    pub(crate) fn faces(&self) -> QList<QVariant> {
        let mut faces = QList::default();
        for face in self.faces.iter() {
            faces.append(QVariant::from(&keys(face)));
        }
        faces
    }

    pub(crate) fn labels(&self) -> QList<QVariant> {
        let mut faces = QList::default();
        for labels in self.labels.iter() {
            let labels: QStringList = labels.iter().map(QString::from).collect();
            faces.append(QVariant::from(&labels));
        }
        faces
    }

    pub(crate) fn face(&self) -> ffi::Face {
        self.face
    }

    pub(crate) fn shift(&self) -> ffi::Shift {
        self.shift
    }

    pub(crate) fn focus_has_forms(&self) -> bool {
        self.focus_has_forms
    }

    pub(crate) fn focus(&self) -> i32 {
        self.focus
    }

    pub(crate) fn pressed(&self) -> QList<i32> {
        let mut pressed = QList::default();
        for &key in &self.pressed {
            pressed.append(key);
        }
        pressed
    }

    pub(crate) fn text(&self) -> QString {
        QString::from(self.text.as_str())
    }

    pub(crate) fn caret(&self) -> i32 {
        self.caret
    }

    pub(crate) fn variants(&self) -> QStringList {
        let mut forms = QStringList::default();
        for &form in &self.forms.forms {
            forms.append(QString::from(String::from(form).as_str()));
        }
        forms
    }

    pub(crate) fn variants_row(&self) -> i32 {
        self.forms.row
    }

    pub(crate) fn variants_column(&self) -> i32 {
        self.forms.column
    }

    pub(crate) fn variants_chosen(&self) -> i32 {
        self.chosen
    }

    pub(crate) fn ready(&self) -> bool {
        self.ready
    }

    pub(crate) fn empty(&self) -> bool {
        self.empty
    }

    pub(crate) fn minimum(&self) -> i32 {
        self.minimum
    }

    pub(crate) fn password(&self) -> bool {
        self.password
    }

    pub(crate) fn revealed(&self) -> bool {
        self.revealed
    }

    pub(crate) fn touch(&self) -> bool {
        self.touch
    }
}

impl From<ffi::TouchPhase> for Phase {
    fn from(phase: ffi::TouchPhase) -> Self {
        match phase {
            ffi::TouchPhase::TouchDown => Self::Down,
            ffi::TouchPhase::TouchMoved => Self::Moved,
            ffi::TouchPhase::TouchUp => Self::Up,
            _ => Self::Cancelled,
        }
    }
}

fn key_views(entry: &TextEntry, face: Face) -> Vec<KeyView> {
    entry
        .keys_of(face)
        .into_iter()
        .map(|placed| KeyView {
            placed,
            allowed: match placed.key {
                Key::Char(c) => entry.allows(c),
                _ => true,
            },
        })
        .collect()
}

/// What the keys of a face read, for those whose text is the same in every
/// language.
fn key_labels(entry: &TextEntry, face: Face) -> Vec<String> {
    entry
        .keys_of(face)
        .into_iter()
        .map(|placed| match placed.key {
            Key::Char(c) => face.label(c).to_string(),
            Key::Colon => ":".to_owned(),
            Key::Arrangement => entry.arrangement().name().to_owned(),
            _ => String::new(),
        })
        .collect()
}

fn keys(face: &[KeyView]) -> QList<QVariant> {
    let mut keys = QList::default();
    for key in face {
        let mut map = QMap::<QMapPair_QString_QVariant>::default();
        let mut insert = |name: &str, value: QVariant| map.insert(QString::from(name), value);
        insert("kind", QVariant::from(&key_kind(key.placed.key).repr));
        insert("row", QVariant::from(&i32::from(key.placed.row)));
        insert("column", QVariant::from(&i32::from(key.placed.column)));
        insert("columns", QVariant::from(&i32::from(key.placed.columns)));
        insert("allowed", QVariant::from(&key.allowed));
        keys.append(QVariant::from(&map));
    }
    keys
}

fn key_kind(key: Key) -> ffi::KeyKind {
    match key {
        Key::Char(_) => ffi::KeyKind::CharacterKey,
        Key::Backspace => ffi::KeyKind::BackspaceKey,
        Key::Shift => ffi::KeyKind::ShiftKey,
        Key::Page => ffi::KeyKind::PageKey,
        Key::Arrangement => ffi::KeyKind::ArrangementKey,
        Key::Space => ffi::KeyKind::SpaceKey,
        Key::Colon => ffi::KeyKind::ColonKey,
        Key::Left => ffi::KeyKind::LeftKey,
        Key::Right => ffi::KeyKind::RightKey,
        Key::Done => ffi::KeyKind::DoneKey,
        Key::Enter => ffi::KeyKind::EnterKey,
        Key::Side => ffi::KeyKind::SideKey,
        Key::Reveal => ffi::KeyKind::RevealKey,
    }
}

/// The UTF-16 units, in which Qt counts, before the character at `index`.
fn utf16_position(text: &str, index: usize) -> i32 {
    self::index(text.chars().take(index).map(char::len_utf16).sum())
}

/// The character of `text` at a position in UTF-16 units, or their number
/// past the end.
pub fn char_index(text: &str, position: i32) -> usize {
    let position = usize::try_from(position).unwrap_or_default();
    text.chars()
        .scan(0, |before, c| {
            let start = *before;
            *before += c.len_utf16();
            Some(start)
        })
        .take_while(|&start| start < position)
        .count()
}

/// A count or position as Qt's `int`; a line of text never comes near the
/// limit.
fn index(value: usize) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text_entry::{Input, Limit, Request};

    #[test]
    fn a_closed_password_leaves_only_its_length() {
        let mut entry = TextEntry::new(
            Request {
                text: "secret".to_owned(),
                kind: Kind::Password,
                min_chars: 0,
                max: Limit::Chars(63),
                charset: Charset::Any,
            },
            Arrangement::Qwerty,
        );
        entry.handle(0, Input::Typed('e'));
        let mut open = TextEntryViewRust::of(&entry, &Default::default());
        assert_eq!(open.text, "••••••e");
        open.forms.forms = vec!['e', 'é'];
        open.pressed = vec![14];
        let closed = open.closed();
        assert_eq!(closed.text, "•••••••");
        assert!(!closed.open && closed.forms.forms.is_empty() && closed.pressed.is_empty());
    }

    #[test]
    fn an_address_has_its_own_faces() {
        let view = |kind, before: &TextEntryViewRust| {
            let request = Request {
                text: String::new(),
                kind,
                min_chars: 0,
                max: Limit::Chars(63),
                charset: Charset::VisibleAscii,
            };
            TextEntryViewRust::of(&TextEntry::new(request, Arrangement::Qwerty), before)
        };
        let text = view(Kind::Text, &TextEntryViewRust::default());
        let address = view(Kind::Address, &text);
        for (keys, labels) in address.faces.iter().zip(address.labels.iter()) {
            let is_colon = |key: &KeyView| key_kind(key.placed.key) == ffi::KeyKind::ColonKey;
            let colon = keys.iter().position(is_colon);
            assert_eq!(colon.map(|index| labels[index].as_str()), Some(":"));
        }
    }

    #[test]
    fn the_arrangement_changes_the_labels_alone() {
        for charset in [Charset::Any, Charset::PrintableAscii] {
            let view = |arrangement, before: &TextEntryViewRust| {
                let request = Request {
                    text: String::new(),
                    kind: Kind::Password,
                    min_chars: 0,
                    max: Limit::Chars(63),
                    charset,
                };
                let entry = TextEntry::new(request, arrangement);
                TextEntryViewRust::of(&entry, before)
            };
            let drawn = |view: &TextEntryViewRust| {
                let keys = view.faces.iter().map(|face| {
                    let keys = face.iter().map(|KeyView { placed, allowed }| {
                        let place = (placed.row, placed.column, placed.columns);
                        (key_kind(placed.key), place, *allowed)
                    });
                    keys.collect::<Vec<_>>()
                });
                keys.collect::<Vec<_>>()
            };
            let mut before = TextEntryViewRust::default();
            for arrangement in Arrangement::ALL {
                let fresh = view(arrangement, &TextEntryViewRust::default());
                let kept = view(arrangement, &before);
                assert!(drawn(&kept) == drawn(&fresh), "{arrangement:?}");
                assert_eq!(kept.labels, fresh.labels);
                assert_ne!(kept.labels, before.labels);
                before = kept;
            }
        }
    }

    #[test]
    fn positions_count_utf16_units_as_qt_does() {
        let text = "a🎮é";
        for (index, position) in [(0, 0), (1, 1), (2, 3), (3, 4)] {
            assert_eq!(utf16_position(text, index), position);
            assert_eq!(char_index(text, position), index);
        }
        assert_eq!(char_index(text, 9), 3);
        assert_eq!(char_index(text, -1), 0);
    }
}
