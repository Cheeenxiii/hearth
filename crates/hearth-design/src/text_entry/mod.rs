//! Text entry: a line of text and the on-screen keyboard that types it
//! (`docs/design/keyboard.md`).
//!
//! [`TextEntry::handle`] takes one [`Input`] at a given time, changes the
//! text at once and returns a [`Reply`]; the view then reads the rest. The
//! keyboard is a grid of [`COLUMNS`] by [`ROWS`]: positions of keys, of the
//! variants and of the focus are cells of it.
//!
//! Buttons, fingers and the keys of a hardware keyboard may be held
//! together. Each shows its key pressed, but only the last press repeats or
//! opens the variants of its letter: another press ends the wait of the one
//! before, as on a hardware keyboard. The letter whose variants show is thus
//! always where it was typed.
//!
//! Over a program ([`TextEntry::over_program`]) there is no text here: what is
//! typed is taken with [`TextEntry::take_typed`] and sent to the program.

mod keys;
#[cfg(test)]
mod tests;
mod text;
#[cfg(feature = "qt")]
pub(crate) mod view;

use std::fmt;

use crate::navigation::{Direction, Repeat};
use text::Text;

#[cfg(feature = "qt")]
pub use crate::text_entry_bridge::{HardwareKey, TextEntryView, TouchPhase};
use keys::Page;
pub use keys::{Arrangement, COLUMNS, Face, Key, Placed, ROWS, characters};
#[cfg(feature = "qt")]
pub use view::char_index;

/// The last character typed in a password shows for this long.
const PASSWORD_REVEAL_MS: u64 = 1000;

/// What a hidden character of a password shows as.
pub(crate) const DOT: char = '•';

/// What a screen asks for.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Request {
    /// The starting text, which must respect `max` and `charset`: characters
    /// that break them are left out, as if typed. The caret starts at its end.
    pub text: String,
    pub kind: Kind,
    /// Done waits for this many characters; those of a name are counted
    /// without the spaces at both ends.
    pub min_chars: usize,
    pub max: Limit,
    pub charset: Charset,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Its first letter is a capital, and spaces at both ends are dropped
    /// when it is given back.
    Name,
    /// Taken as typed.
    Text,
    /// Taken as typed, and hidden.
    Password,
    /// Taken as typed: a web address. The keyboard has ":" in place of Space,
    /// for [`Charset::VisibleAscii`].
    Address,
    /// Typed into a program, which has the field.
    Program,
}

/// What a program is sent, in order.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Typed {
    Char(char),
    Edit(Edit),
    Enter,
}

/// The most a text holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Limit {
    /// In Rust `char`s.
    Chars(usize),
    /// In bytes of UTF-8.
    Bytes(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Charset {
    /// All but control characters, line breaks and what changes the direction
    /// of the text.
    Any,
    PrintableAscii,
    /// Printable ASCII but the space.
    VisibleAscii,
}

/// A button of a controller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Button {
    Move(Direction),
    Accept,
    Back,
    /// The left face button.
    Context,
    /// The top face button.
    Action,
    /// ≡.
    Option,
    L1,
    R1,
    L2,
    R2,
}

/// Something that happened, in the order it happened.
#[derive(Clone, Copy, PartialEq)]
pub enum Input {
    Pressed(Button),
    Released(Button),
    /// A finger on the keyboard, whose sides are 0 and 1. Outside it, the
    /// nearest key counts.
    Touch {
        finger: i32,
        phase: Phase,
        x: f64,
        y: f64,
    },
    /// A finger on the field puts the caret before this character, or at the
    /// end.
    PlaceCaret(usize),
    /// A character of a hardware keyboard, in the case it gives.
    Typed(char),
    /// An editing key of a hardware keyboard, without its own repeat: this
    /// state repeats a held key itself, until its release.
    Edit {
        edit: Edit,
        pressed: bool,
    },
    /// Enter of a hardware keyboard.
    Done,
    /// Escape of a hardware keyboard, or a touch on the Cancel button.
    Cancel,
    /// The releases of what is held will not come: the program no longer gets
    /// the input.
    ReleaseAll,
    /// The time given to [`TextEntry::handle`] has come.
    Tick,
}

// The text may be a password: what holds it, or tells which key was pressed,
// prints without it.

impl fmt::Debug for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Request")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for Input {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Pressed(_) => "Pressed",
            Self::Released(_) => "Released",
            Self::Touch { .. } => "Touch",
            Self::PlaceCaret(_) => "PlaceCaret",
            Self::Typed(_) => "Typed",
            Self::Edit { .. } => "Edit",
            Self::Done => "Done",
            Self::Cancel => "Cancel",
            Self::ReleaseAll => "ReleaseAll",
            Self::Tick => "Tick",
        })
    }
}

impl fmt::Debug for Typed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Typed")
    }
}

impl fmt::Debug for Reply {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Nothing => f.write_str("Nothing"),
            Self::Boundary(direction) => f.debug_tuple("Boundary").field(direction).finish(),
            Self::Done(_) => f.write_str("Done"),
            Self::Arranged(arrangement) => write!(f, "Arranged({arrangement:?})"),
            Self::SideChanged => f.write_str("SideChanged"),
            Self::Cancelled => f.write_str("Cancelled"),
        }
    }
}

impl fmt::Debug for TextEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TextEntry")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for Variants {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Variants").finish_non_exhaustive()
    }
}

impl Input {
    /// What a key of a hardware keyboard does: `text` is what it types. Not
    /// for the repeats that the system makes of a held key: the state repeats
    /// it itself.
    #[cfg(feature = "qt")]
    pub fn of_key(key: HardwareKey, text: &str, pressed: bool) -> Vec<Self> {
        let edit = |edit| vec![Self::Edit { edit, pressed }];
        match key {
            HardwareKey::Backspace => edit(Edit::Backspace),
            HardwareKey::Delete => edit(Edit::Delete),
            HardwareKey::Left => edit(Edit::Left),
            HardwareKey::Right => edit(Edit::Right),
            HardwareKey::Home => edit(Edit::Home),
            HardwareKey::End => edit(Edit::End),
            _ if !pressed => Vec::new(),
            HardwareKey::Return | HardwareKey::Enter => vec![Self::Done],
            HardwareKey::Escape => vec![Self::Cancel],
            // The other keys without a character give none, or a control one.
            _ => text
                .chars()
                .filter(|c| !c.is_control())
                .map(Self::Typed)
                .collect(),
        }
    }

    /// Whether the player acts, rather than lets go or time passes.
    pub fn is_press(self) -> bool {
        match self {
            Self::Pressed(_) | Self::PlaceCaret(_) | Self::Typed(_) | Self::Done | Self::Cancel => {
                true
            }
            Self::Touch { phase, .. } => phase == Phase::Down,
            Self::Edit { pressed, .. } => pressed,
            Self::Released(_) | Self::ReleaseAll | Self::Tick => false,
        }
    }
}

/// The key that a button presses, wherever the focus is.
fn key_of(button: Button, kind: Kind) -> Option<Key> {
    match button {
        Button::Context => Some(Key::Backspace),
        Button::Action if kind == Kind::Address => Some(Key::Colon),
        Button::Action => Some(Key::Space),
        Button::Option if kind == Kind::Program => Some(Key::Enter),
        Button::Option => Some(Key::Done),
        Button::L1 => Some(Key::Left),
        Button::R1 => Some(Key::Right),
        Button::L2 => Some(Key::Shift),
        Button::R2 => Some(Key::Page),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Phase {
    Down,
    Moved,
    Up,
    /// The finger no longer counts; what it typed stays.
    Cancelled,
}

/// A change at the caret.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Edit {
    Backspace,
    Delete,
    Left,
    Right,
    Home,
    End,
}

impl Edit {
    fn repeats(self) -> bool {
        !matches!(self, Self::Home | Self::End)
    }
}

/// What an input leads to, besides what the view reads.
#[derive(Clone, PartialEq, Eq)]
pub enum Reply {
    Nothing,
    /// With a direction, the focus cannot move this way: the focused key, or
    /// the chosen variant, nudges. Without one, the press has nothing to do
    /// or its character is refused: the field nudges.
    Boundary(Option<Direction>),
    /// The letters now stand this way.
    Arranged(Arrangement),
    /// The keyboard over a program goes to the other side of the screen.
    SideChanged,
    /// The text is given back and the screen closes.
    Done(String),
    /// The screen closes and gives nothing back.
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shift {
    Off,
    /// The next letter is a capital.
    Once,
    /// Letters are capitals until Shift is pressed again.
    Lock,
}

/// The forms of a letter, in a row over it. They are one column wide and
/// cover the keys under them.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Variants {
    pub row: u8,
    /// The column of the first form.
    pub column: u8,
    /// The plain letter, then its accented forms, in its case.
    pub forms: Vec<char>,
    /// An index in `forms`.
    pub chosen: usize,
}

impl Variants {
    /// The row over `letter`, moved left where it would leave the keyboard.
    fn over(letter: Placed, forms: Vec<char>) -> Self {
        let last = usize::from(COLUMNS).saturating_sub(forms.len());
        Self {
            row: letter.row.saturating_sub(1),
            column: letter.column.min(last as u8),
            forms,
            chosen: 0,
        }
    }

    /// The index of the form in a cell.
    fn at(&self, (row, column): (u8, u8)) -> Option<usize> {
        let index = usize::from(column.checked_sub(self.column)?);
        (row == self.row && index < self.forms.len()).then_some(index)
    }
}

/// What holds a key.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Source {
    Button(Button),
    Finger(i32),
    Hardware(Edit),
}

/// The last press, while it is held and has something to do again.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Held {
    source: Source,
    repeat: Repeat,
    does: Does,
}

/// What a held press does once the repeat delay has passed.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Does {
    Move(Direction),
    Edit(Edit),
    /// Opens the variants, once.
    Open {
        letter: Placed,
        /// What it typed, and where in the text.
        plain: char,
        index: usize,
        /// The cell under the finger, which may have slid.
        over: (u8, u8),
    },
}

/// The open variants.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Open {
    /// What opened them, or the finger that landed on them since.
    source: Source,
    /// Where the letter they replace is in the text.
    index: usize,
    variants: Variants,
}

/// The last character typed in a password.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct LastTyped {
    index: usize,
    until_ms: u64,
}

/// The state of the text entry screen.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct TextEntry {
    now_ms: u64,
    kind: Kind,
    min_chars: usize,
    text: Text,
    arrangement: Arrangement,
    page: Page,
    /// The keys of `page`.
    keys: Vec<Placed>,
    shift: Shift,
    /// Shift comes on by itself when the text is empty: so it does for a
    /// name, unless the player turned it off there.
    starts_with_capital: bool,
    /// The row and the column of the focus. Across a wide key it keeps the
    /// column it came from.
    focus: (u8, u8),
    touch_last: bool,
    revealed: bool,
    last_typed: Option<LastTyped>,
    /// The keys drawn pressed, in the order they were.
    pressed: Vec<(Source, Placed)>,
    held: Option<Held>,
    open: Option<Open>,
    /// What the program is yet to be sent.
    typed: Vec<Typed>,
}

impl TextEntry {
    pub fn new(request: Request, arrangement: Arrangement) -> Self {
        let page = Page::Letters;
        let mut entry = Self {
            now_ms: 0,
            kind: request.kind,
            min_chars: request.min_chars,
            text: Text::new(&request.text, request.max, request.charset),
            arrangement,
            page,
            keys: keys::layout(arrangement, page, request.kind),
            shift: Shift::Off,
            starts_with_capital: request.kind == Kind::Name,
            focus: keys::START,
            touch_last: false,
            revealed: false,
            last_typed: None,
            pressed: Vec::new(),
            held: None,
            open: None,
            typed: Vec::new(),
        };
        entry.arm_capital();
        entry
    }

    /// The keyboard over a program, whose field holds the text.
    pub fn over_program(arrangement: Arrangement) -> Self {
        let request = Request {
            text: String::new(),
            kind: Kind::Program,
            min_chars: 0,
            max: Limit::Chars(usize::MAX),
            charset: Charset::Any,
        };
        Self::new(request, arrangement)
    }

    /// What the last inputs typed into the program.
    pub fn take_typed(&mut self) -> Vec<Typed> {
        std::mem::take(&mut self.typed)
    }

    /// The keys that show, row by row from the left.
    pub fn keys(&self) -> &[Placed] {
        &self.keys
    }

    pub fn arrangement(&self) -> Arrangement {
        self.arrangement
    }

    pub fn shift(&self) -> Shift {
        self.shift
    }

    /// The face that shows: letters follow the shift.
    pub fn face(&self) -> Face {
        match (self.page, self.shift) {
            (Page::Symbols, _) => Face::Symbols,
            (Page::Letters, Shift::Off) => Face::Letters,
            (Page::Letters, Shift::Once | Shift::Lock) => Face::Capitals,
        }
    }

    /// The keys of a face, [`TextEntry::keys`] when it shows.
    pub fn keys_of(&self, face: Face) -> Vec<Placed> {
        keys::layout(self.arrangement, face.page(), self.kind)
    }

    /// The focused key, as an index in [`TextEntry::keys`]; none while touch
    /// was the last to act.
    pub fn focus(&self) -> Option<usize> {
        if self.touch_last {
            return None;
        }
        keys::at(&self.keys, self.focus)
    }

    /// Whether holding the focused key opens the accented forms of its letter.
    pub fn focus_has_forms(&self) -> bool {
        self.focus()
            .is_some_and(|index| match self.keys[index].key {
                Key::Char(c) => keys::forms(c).chars().any(|form| self.text.accepts(form)),
                _ => false,
            })
    }

    /// The keys that a finger or a button holds, as indices in
    /// [`TextEntry::keys`].
    pub fn pressed(&self) -> Vec<usize> {
        (0..)
            .zip(&self.keys)
            .filter(|(_, key)| self.pressed.iter().any(|(_, pressed)| pressed == *key))
            .map(|(index, _)| index)
            .collect()
    }

    /// What the field shows: the text, or a dot for each character of a
    /// password that is hidden.
    pub fn text(&self) -> String {
        let hidden = self.kind == Kind::Password && !self.revealed;
        let shown = self.last_typed.map(|last| last.index);
        (0..)
            .zip(self.text.chars())
            .map(|(index, &c)| {
                if hidden && shown != Some(index) {
                    DOT
                } else {
                    c
                }
            })
            .collect()
    }

    /// How many characters of [`TextEntry::text`], in `char`s, are before the
    /// caret.
    pub fn caret(&self) -> usize {
        self.text.caret()
    }

    /// The open row of variants.
    pub fn variants(&self) -> Option<&Variants> {
        self.open.as_ref().map(|open| &open.variants)
    }

    /// Whether Done gives the text back.
    pub fn ready(&self) -> bool {
        self.given_back().chars().count() >= self.min_chars
    }

    /// The least number of characters Done waits for.
    pub fn min_chars(&self) -> usize {
        self.min_chars
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    pub fn is_password(&self) -> bool {
        self.kind == Kind::Password
    }

    /// Whether the text may hold `c`, however long it is.
    pub fn allows(&self, c: char) -> bool {
        self.text.allows(c)
    }

    pub fn charset(&self) -> Charset {
        self.text.charset()
    }

    /// Whether there is nothing to give back: a name of spaces is empty.
    pub fn is_empty(&self) -> bool {
        self.given_back().is_empty()
    }

    /// Whether the eye shows the whole password.
    pub fn revealed(&self) -> bool {
        self.revealed
    }

    /// Whether a finger was the last to act, rather than a controller.
    pub fn touch_last(&self) -> bool {
        self.touch_last
    }

    /// When the main loop must send the next `Tick`, if ever.
    pub fn next_deadline_ms(&self) -> Option<u64> {
        [
            self.held.map(|held| held.repeat.next_ms()),
            self.last_typed.map(|last| last.until_ms),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    pub fn handle(&mut self, now_ms: u64, input: Input) -> Reply {
        self.now_ms = now_ms;
        self.last_typed = self.last_typed.filter(|last| now_ms < last.until_ms);
        match input {
            Input::Pressed(button) => self.press_button(button),
            Input::Released(button) => {
                self.release(Source::Button(button));
                Reply::Nothing
            }
            Input::Touch {
                finger,
                phase,
                x,
                y,
            } => self.touch(Source::Finger(finger), phase, keys::cell(x, y)),
            Input::PlaceCaret(index) => {
                self.settle();
                self.touch_last = true;
                self.text.place_caret(index);
                Reply::Nothing
            }
            Input::Typed(c) => {
                self.settle();
                field_reply(self.insert(c))
            }
            Input::Edit {
                edit,
                pressed: true,
            } => {
                self.settle();
                self.press_edit(Source::Hardware(edit), edit)
            }
            Input::Edit {
                edit,
                pressed: false,
            } => {
                self.release(Source::Hardware(edit));
                Reply::Nothing
            }
            Input::Done => self.done(),
            Input::Cancel => Reply::Cancelled,
            Input::ReleaseAll => {
                self.settle();
                self.pressed.clear();
                Reply::Nothing
            }
            Input::Tick => {
                self.repeat();
                Reply::Nothing
            }
        }
    }

    fn press_button(&mut self, button: Button) -> Reply {
        self.held = None;
        let focus_hidden = std::mem::replace(&mut self.touch_last, false);
        let source = Source::Button(button);
        if let Button::Move(direction) = button {
            // A focus that did not show is shown before it moves.
            if (focus_hidden && self.open.is_none()) || self.step(direction) {
                self.hold(source, Does::Move(direction));
                return Reply::Nothing;
            }
            return Reply::Boundary(Some(direction));
        }
        if self.open.is_some() {
            return match button {
                Button::Accept => {
                    self.take_variant();
                    Reply::Nothing
                }
                Button::Back => {
                    self.open = None;
                    Reply::Nothing
                }
                _ => Reply::Boundary(None),
            };
        }
        let key = match button {
            Button::Back => return Reply::Cancelled,
            Button::Accept if focus_hidden => return Reply::Nothing,
            Button::Accept => self.focus().map(|index| self.keys[index]),
            _ => self
                .keys
                .iter()
                .copied()
                .find(|placed| Some(placed.key) == key_of(button, self.kind)),
        };
        // The symbols have no Shift.
        key.map_or(Reply::Boundary(None), |key| self.press_key(source, key))
    }

    fn touch(&mut self, finger: Source, phase: Phase, cell: (u8, u8)) -> Reply {
        match phase {
            Phase::Down => {
                self.touch_last = true;
                if self.slide_over_variants(cell) {
                    self.held = None;
                    if let Some(open) = &mut self.open {
                        open.source = finger;
                    }
                    return Reply::Nothing;
                }
                self.settle();
                return keys::at(&self.keys, cell)
                    .map_or(Reply::Nothing, |key| self.press_key(finger, self.keys[key]));
            }
            Phase::Moved if self.opened_variants(finger) => {
                self.slide_over_variants(cell);
            }
            Phase::Moved => {
                if let Some(Held {
                    source,
                    does: Does::Open { over, .. },
                    ..
                }) = &mut self.held
                    && *source == finger
                {
                    *over = cell;
                }
            }
            Phase::Up => {
                if self.opened_variants(finger) {
                    self.take_variant();
                }
                self.release(finger);
            }
            Phase::Cancelled => {
                if self.opened_variants(finger) {
                    self.open = None;
                }
                self.release(finger);
            }
        }
        Reply::Nothing
    }

    /// Does what a key does, and holds it.
    fn press_key(&mut self, source: Source, placed: Placed) -> Reply {
        self.release(source);
        self.pressed.push((source, placed));
        match placed.key {
            Key::Char(c) => {
                let index = self.text.caret();
                let plain = self.face().label(c);
                let typed = self.insert(plain);
                if typed && !keys::forms(c).is_empty() {
                    let over = (placed.row, placed.column);
                    self.hold(
                        source,
                        Does::Open {
                            letter: placed,
                            plain,
                            index,
                            over,
                        },
                    );
                }
                field_reply(typed)
            }
            Key::Space => field_reply(self.insert(' ')),
            Key::Colon => field_reply(self.insert(':')),
            Key::Backspace => self.press_edit(source, Edit::Backspace),
            Key::Left => self.press_edit(source, Edit::Left),
            Key::Right => self.press_edit(source, Edit::Right),
            Key::Shift => {
                self.press_shift();
                Reply::Nothing
            }
            Key::Page => {
                self.page = self.page.other();
                self.keys = keys::layout(self.arrangement, self.page, self.kind);
                Reply::Nothing
            }
            Key::Arrangement => {
                self.arrangement = self.arrangement.next();
                self.keys = keys::layout(self.arrangement, self.page, self.kind);
                Reply::Arranged(self.arrangement)
            }
            Key::Reveal => {
                self.revealed = !self.revealed;
                Reply::Nothing
            }
            Key::Done | Key::Enter => self.done(),
            Key::Side => Reply::SideChanged,
        }
    }

    /// Edits, and again while held.
    fn press_edit(&mut self, source: Source, edit: Edit) -> Reply {
        let edited = self.edit(edit);
        if edited && edit.repeats() {
            self.hold(source, Does::Edit(edit));
        }
        field_reply(edited)
    }

    fn press_shift(&mut self) {
        self.shift = match self.shift {
            Shift::Off => Shift::Once,
            Shift::Once => Shift::Lock,
            Shift::Lock => Shift::Off,
        };
        if self.kind == Kind::Name && self.text.chars().is_empty() {
            self.starts_with_capital = self.shift != Shift::Off;
        }
    }

    fn done(&mut self) -> Reply {
        if self.kind == Kind::Program {
            self.typed.push(Typed::Enter);
            Reply::Nothing
        } else if self.ready() {
            Reply::Done(self.given_back())
        } else {
            Reply::Boundary(None)
        }
    }

    /// The text as Done gives it back, a password included. A program may keep
    /// what was typed when the player cancels.
    pub fn given_back(&self) -> String {
        let text: String = self.text.chars().iter().collect();
        match self.kind {
            Kind::Name => text.trim().to_owned(),
            Kind::Text | Kind::Password | Kind::Address | Kind::Program => text,
        }
    }

    fn hold(&mut self, source: Source, does: Does) {
        self.held = Some(Held {
            source,
            repeat: Repeat::pressed(self.now_ms),
            does,
        });
    }

    fn release(&mut self, source: Source) {
        self.pressed.retain(|(pressed, _)| *pressed != source);
        self.held = self.held.filter(|held| held.source != source);
    }

    /// Ends the wait of the last press, and closes the variants on the plain
    /// letter: something else acts.
    fn settle(&mut self) {
        self.held = None;
        self.open = None;
    }

    /// Repeats the last press, which stops without a boundary where it has
    /// nothing left to do, or opens the variants of its letter.
    fn repeat(&mut self) {
        let Some(held) = &mut self.held else {
            return;
        };
        if !held.repeat.due(self.now_ms) {
            return;
        }
        let Held { source, does, .. } = *held;
        let again = match does {
            Does::Move(direction) => self.step(direction),
            Does::Edit(edit) => self.edit(edit),
            Does::Open {
                letter,
                plain,
                index,
                over,
            } => {
                self.open_variants(source, letter, plain, index);
                self.slide_over_variants(over);
                false
            }
        };
        if !again {
            self.held = None;
        }
    }

    /// Moves the focus to the next key, or the choice to the next variant;
    /// false at an edge.
    fn step(&mut self, direction: Direction) -> bool {
        if let Some(Open { variants, .. }) = &mut self.open {
            let next = match direction {
                Direction::Left => variants.chosen.checked_sub(1),
                Direction::Right => Some(variants.chosen + 1),
                Direction::Up | Direction::Down => None,
            };
            return next
                .filter(|&next| next < variants.forms.len())
                .inspect(|&next| variants.chosen = next)
                .is_some();
        }
        let next = self.next_focus(direction);
        next.inspect(|&focus| self.focus = focus).is_some()
    }

    fn next_focus(&self, direction: Direction) -> Option<(u8, u8)> {
        let (row, column) = self.focus;
        let beside = |column| {
            let index = keys::at(&self.keys, (row, column))?;
            Some((row, self.keys[index].middle()))
        };
        let focused = self.keys[keys::at(&self.keys, self.focus)?];
        match direction {
            Direction::Up => Some((row.checked_sub(1)?, column)),
            Direction::Down => Some((row + 1, column)).filter(|&(row, _)| row < ROWS),
            Direction::Left => beside(focused.column.checked_sub(1)?),
            Direction::Right => beside(focused.column + focused.columns),
        }
    }

    /// Types a character at the caret; false when it is refused.
    fn insert(&mut self, c: char) -> bool {
        let index = self.text.caret();
        let typed = if self.kind == Kind::Program {
            self.typed.push(Typed::Char(c));
            true
        } else {
            self.text.insert(c)
        };
        if typed {
            self.typed_at(index);
            if self.shift == Shift::Once && c.is_alphabetic() {
                self.shift = Shift::Off;
            }
        }
        typed
    }

    /// False when there is nothing to do.
    fn edit(&mut self, edit: Edit) -> bool {
        if self.kind == Kind::Program {
            self.typed.push(Typed::Edit(edit));
            return true;
        }
        let edited = self.text.edit(edit);
        if edited && matches!(edit, Edit::Backspace | Edit::Delete) {
            self.last_typed = None;
            self.arm_capital();
        }
        edited
    }

    fn arm_capital(&mut self) {
        if self.starts_with_capital && self.text.chars().is_empty() && self.shift == Shift::Off {
            self.shift = Shift::Once;
        }
    }

    fn typed_at(&mut self, index: usize) {
        if self.kind == Kind::Password {
            self.last_typed = Some(LastTyped {
                index,
                until_ms: self.now_ms + PASSWORD_REVEAL_MS,
            });
        }
    }

    /// Opens the variants of the letter that typed `plain` at `index`, if one
    /// of them can replace it. They take its case, whatever became of the shift.
    fn open_variants(&mut self, source: Source, letter: Placed, plain: char, index: usize) {
        let Key::Char(c) = letter.key else {
            return;
        };
        let mut forms = vec![plain];
        forms.extend(
            keys::forms(c)
                .chars()
                .map(|form| {
                    if plain == c {
                        form
                    } else {
                        keys::capital(form)
                    }
                })
                .filter(|&form| self.kind == Kind::Program || self.text.can_replace(index, form)),
        );
        if forms.len() > 1 {
            self.open = Some(Open {
                source,
                index,
                variants: Variants::over(letter, forms),
            });
        }
    }

    fn opened_variants(&self, source: Source) -> bool {
        self.open.as_ref().is_some_and(|open| open.source == source)
    }

    /// Chooses the variant in a cell; false when there is none.
    fn slide_over_variants(&mut self, cell: (u8, u8)) -> bool {
        let Some(Open { variants, .. }) = &mut self.open else {
            return false;
        };
        let form = variants.at(cell);
        form.inspect(|&form| variants.chosen = form).is_some()
    }

    /// Puts the chosen form in the place of the letter.
    fn take_variant(&mut self) {
        if let Some(Open {
            index, variants, ..
        }) = self.open.take()
        {
            let form = variants.forms[variants.chosen];
            if self.kind != Kind::Program {
                self.text.replace(index, form);
                self.typed_at(index);
            } else if variants.chosen > 0 {
                self.typed
                    .extend([Typed::Edit(Edit::Backspace), Typed::Char(form)]);
            }
        }
    }
}

/// The field nudges when a press did nothing to it.
fn field_reply(acted: bool) -> Reply {
    if acted {
        Reply::Nothing
    } else {
        Reply::Boundary(None)
    }
}
