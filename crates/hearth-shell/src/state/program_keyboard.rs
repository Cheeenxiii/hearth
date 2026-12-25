//! The on-screen keyboard over a program (`docs/design/keyboard.md`, "Over a
//! program"). The program keeps its field and goes on; the compositor gives the
//! controllers to the shell while the keyboard shows.

use hearth_design::text_entry::{self, Reply, TextEntry};
use hearth_games::SystemId;

use super::{Effect, Shell, Sleep};

/// An app that gets the focus back enables the field it had again within this
/// time; the player did not choose it then.
const RETURN_MS: u64 = 500;

#[derive(Debug, Clone, Default)]
pub(super) struct ProgramKeyboard {
    entry: Option<TextEntry>,
    /// Whether it is at the top of the screen, off a field at the bottom. The
    /// next one opens there too while the program runs.
    at_top: bool,
    /// Whether the open program is an app whose recipe says that it asks for the
    /// keyboard.
    on_request: bool,
    /// Whether the last the shell heard is that a field is enabled.
    enabled: bool,
    /// Whether the program had a field to type into when it last had the focus.
    pub(super) has_field: bool,
    has_focus: bool,
    /// When a program that had a field got the focus back.
    returned_ms: Option<u64>,
    mapped: bool,
}

impl Shell {
    /// The keyboard over the program in front, while it is open.
    pub fn program_keyboard(&self) -> Option<&TextEntry> {
        self.program_keyboard.entry.as_ref()
    }

    pub fn program_keyboard_at_top(&self) -> bool {
        self.program_keyboard.at_top
    }

    /// Whether quick access offers the keyboard: over a program, which reads one.
    pub(super) fn program_keyboard_offered(&self) -> bool {
        self.program_keyboard.entry.is_none()
            && self.screen.shows_the_game()
            && (self.session_installer().is_some()
                || self
                    .session_game()
                    .and_then(|game| self.library.get(game))
                    .is_some_and(|game| game.system == SystemId::Pc || game.program.is_some()))
    }

    /// Whether the program in front has the keyboard focus: nothing of the shell
    /// is over it but its keyboard.
    pub(super) fn program_has_focus(&self) -> bool {
        self.playing() && !self.no_controller.is_open() && self.sleep != Sleep::Asleep
    }

    /// Whether buttons and fingers type into the program.
    pub(super) fn types_in_program(&self) -> bool {
        self.program_keyboard.entry.is_some() && self.program_has_focus()
    }

    pub(super) fn open_program_keyboard(&mut self) {
        let arrangement = self.arrangement();
        self.program_keyboard.entry = Some(TextEntry::over_program(arrangement));
    }

    pub(super) fn type_in_program(&mut self, input: text_entry::Input) -> Vec<Effect> {
        let Some(entry) = &mut self.program_keyboard.entry else {
            return Vec::new();
        };
        let reply = entry.handle(self.now_ms, input);
        let typed = entry.take_typed();
        self.sound = Self::text_answer(input, &reply).or(self.sound);
        let mut effects = Vec::new();
        if !typed.is_empty() {
            effects.push(Effect::Type(typed));
        }
        match reply {
            Reply::Nothing | Reply::Done(_) => {}
            Reply::Boundary(direction) => effects.push(Effect::Boundary(direction)),
            Reply::Arranged(arrangement) => effects.extend(self.arrange_keyboard(arrangement)),
            Reply::SideChanged => self.program_keyboard.at_top = !self.program_keyboard.at_top,
            Reply::Cancelled => self.program_keyboard.entry = None,
        }
        effects
    }

    /// A program starts, or is found running: whether it asks for the keyboard.
    pub(super) fn program_asks_for_keyboard(&mut self, on_request: bool) {
        self.program_keyboard = ProgramKeyboard {
            on_request,
            mapped: self.program_keyboard.mapped,
            ..ProgramKeyboard::default()
        };
    }

    /// The program enabled a field, or has none any more. What comes of the
    /// focus that leaves it says nothing of its fields, nor does the word that
    /// it has none, said again as the focus comes back.
    pub(super) fn program_field(&mut self, enabled: bool) {
        let was_enabled = std::mem::replace(&mut self.program_keyboard.enabled, enabled);
        if !self.program_has_focus() || !enabled && !was_enabled {
            return;
        }
        let keyboard = &mut self.program_keyboard;
        keyboard.has_field = enabled;
        let returned = keyboard
            .returned_ms
            .take()
            .is_some_and(|at| self.now_ms < at + RETURN_MS);
        if !keyboard.on_request {
            return;
        }
        if !enabled {
            keyboard.entry = None;
        } else if !returned && keyboard.entry.is_none() {
            self.open_program_keyboard();
        }
    }

    /// Follows what the other inputs did to the program: the keyboard closes
    /// when it leaves the front.
    pub(super) fn follow_program_keyboard(&mut self) -> Vec<Effect> {
        if !self.screen.shows_the_game() {
            self.program_keyboard.entry = None;
        }
        let has_focus = self.program_has_focus();
        let keyboard = &mut self.program_keyboard;
        if has_focus && !keyboard.has_focus {
            keyboard.returned_ms = keyboard.has_field.then_some(self.now_ms);
        }
        keyboard.has_focus = has_focus;
        let mut effects = Vec::new();
        let wanted = keyboard.entry.is_some();
        if wanted != std::mem::replace(&mut keyboard.mapped, wanted) {
            effects.push(if wanted {
                Effect::MapKeyboard
            } else {
                Effect::UnmapKeyboard
            });
        }
        // The releases of what is held go to the layer over it.
        if !self.types_in_program() {
            effects.extend(self.type_in_program(text_entry::Input::ReleaseAll));
        }
        effects
    }
}
