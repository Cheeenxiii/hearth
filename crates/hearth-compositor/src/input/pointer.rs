//! The pointer of a program that has one (ADR 0056).
//!
//! The seat has a pointer exactly while such a program has the controller
//! focus. InputPlumber's virtual mouse moves it on the primary output, and it
//! goes to the surface under it, in the same toplevel a finger would touch.
//! While a button is held, it stays with the surface it was pressed on.
//!
//! The compositor has no picture of a pointer: it shows the surface the
//! program gives it, at the scale of the window under it.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::sync::Mutex;

use smithay::backend::input::ButtonState;
use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::input::pointer::{
    ButtonEvent, CursorImageAttributes, CursorImageStatus, MotionEvent, PointerHandle,
};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Client, Resource};
use smithay::utils::{Logical, Point, SERIAL_COUNTER, Size};
use smithay::wayland::compositor::with_states;

use crate::input::{ControllerFocus, monotonic_ms};
use crate::layout::Cursor;
use crate::retained::ToplevelId;
use crate::stage::Foreground;
use crate::state::{Hearth, State, logical_size};

/// The lines of the output on which a unit of motion is one line: the pointer
/// crosses any other in the same time.
const REFERENCE_HEIGHT: f64 = 1080.0;

/// The surface under the pointer, and where it is in the toplevel's root
/// surface.
type Focus = Option<(WlSurface, Point<f64, Logical>)>;

/// The pointer, and what the program was told of it.
#[derive(Debug, Default)]
pub struct Pointer {
    /// The program that had it last, and where it left it on the primary
    /// output.
    last: Option<(String, Point<f64, Logical>)>,
    /// The buttons down, each with the number of mice that hold it.
    held: HashMap<u32, u32>,
    /// Where the first of them was pressed.
    pressed: Option<Target>,
    told: Option<Target>,
    /// The picture the program gave it last.
    cursor: Option<WlSurface>,
}

/// What the pointer is on.
#[derive(Debug, Clone, PartialEq)]
struct Target {
    toplevel: Option<ToplevelId>,
    focus: Focus,
    /// Where the pointer is in the toplevel's root surface.
    location: Point<f64, Logical>,
}

/// `position` on an output of `size`, or the nearest point of it.
fn clamped(position: Point<f64, Logical>, size: Size<i32, Logical>) -> Point<f64, Logical> {
    let along = |position: f64, length: i32| position.min(f64::from(length - 1)).max(0.0);
    Point::from((along(position.x, size.w), along(position.y, size.h)))
}

impl Hearth {
    /// Where the pointer is on the primary output: where the program in front
    /// left it, or in the middle for another program.
    fn pointer_position(&self) -> Option<Point<f64, Logical>> {
        let size = logical_size(self.primary_output()?);
        let Foreground::Game(program) = self.stage.foreground() else {
            return None;
        };
        let position = match &self.pointer.last {
            Some((last, position)) if last == program => *position,
            _ => size.to_f64().to_point().downscale(2.0),
        };
        Some(clamped(position, size))
    }

    /// What the pointer at `position` is on. The toplevel a button was pressed
    /// on keeps it until the button is released.
    fn pointer_target(&self, position: Point<f64, Logical>) -> Option<Target> {
        if let Some(pressed) = &self.pointer.pressed
            && let Some(index) = self
                .toplevels
                .iter()
                .position(|t| Some(t.id) == pressed.toplevel)
        {
            return Some(Target {
                location: self.root_position(index, position)?,
                ..pressed.clone()
            });
        }
        let nothing = Target {
            toplevel: None,
            focus: None,
            location: position,
        };
        let Some(index) = self.touch_target(self.primary_output()?, position) else {
            return Some(nothing);
        };
        let location = self.root_position(index, position)?;
        let toplevel = &self.toplevels[index];
        Some(Target {
            toplevel: Some(toplevel.id),
            focus: toplevel.surface_under(location),
            location,
        })
    }

    /// The picture of the pointer on the primary output, while it has one.
    pub fn cursor(&self) -> Option<Cursor> {
        self.seat.get_pointer()?;
        let surface = self.pointer.cursor.clone().filter(Resource::is_alive)?;
        with_renderer_surface_state(&surface, |state| state.buffer().is_some())
            .filter(|&has_picture| has_picture)?;
        let position = self.pointer_position()?;
        let index = self.touch_target(self.primary_output()?, position)?;
        let scale = self.fit(index, self.toplevels[index].placement?.rect).scale;
        let hotspot = with_states(&surface, |states| {
            let attributes = states.data_map.get::<Mutex<CursorImageAttributes>>()?;
            Some(attributes.lock().ok()?.hotspot)
        })?;
        Some(Cursor {
            surface,
            origin: (position - hotspot.to_f64().upscale(scale)).to_i32_round(),
            scale,
        })
    }

    /// Takes the picture the program gives the pointer. One that names a usual
    /// shape comes from Smithay as the pointer leaves a surface: the last
    /// picture stays until the program gives another.
    pub fn set_cursor(&mut self, image: CursorImageStatus) {
        self.pointer.cursor = match image {
            CursorImageStatus::Surface(surface) => Some(surface),
            CursorImageStatus::Hidden => None,
            CursorImageStatus::Named(_) => return,
        };
        self.queue_redraw_primary();
    }

    /// Follows a commit on `surface`, if it is the picture of the pointer.
    pub fn cursor_committed(&mut self, surface: &WlSurface) {
        if self.pointer.cursor.as_ref() == Some(surface) {
            self.queue_redraw_primary();
        }
    }

    fn queue_redraw_primary(&mut self) {
        if let Some(primary) = self.primary_output().cloned() {
            self.queue_redraw(&primary);
        }
    }
}

impl State {
    /// A mouse moved by `delta`, in lines of an output of
    /// [`REFERENCE_HEIGHT`].
    pub fn pointer_motion(&mut self, delta: Point<f64, Logical>, time_ms: u32) {
        let Some(pointer) = self.hearth.seat.get_pointer() else {
            return;
        };
        self.hearth.player_active();
        let hearth = &self.hearth;
        let (Some(position), Some(primary), Foreground::Game(program)) = (
            hearth.pointer_position(),
            hearth.primary_output(),
            hearth.stage.foreground(),
        ) else {
            return;
        };
        let size = logical_size(primary);
        let moved = position + delta.upscale(f64::from(size.h) / REFERENCE_HEIGHT);
        self.hearth.pointer.last = Some((program.clone(), clamped(moved, size)));
        self.send_pointer_position(&pointer, time_ms);
        self.hearth.queue_redraw_primary();
    }

    /// The button `code` of a mouse, one of the kernel's, went down or up. The
    /// program sees the first press of a button and the last release.
    pub fn pointer_button(&mut self, code: u32, state: ButtonState, time_ms: u32) {
        let Some(pointer) = self.hearth.seat.get_pointer() else {
            return;
        };
        self.hearth.player_active();
        self.send_pointer_position(&pointer, time_ms);
        let own = &mut self.hearth.pointer;
        match (state, own.held.entry(code)) {
            (ButtonState::Pressed, Entry::Vacant(button)) => {
                button.insert(1);
                if own.pressed.is_none() {
                    own.pressed.clone_from(&own.told);
                }
                self.send_pointer_button(&pointer, code, state, time_ms);
            }
            (ButtonState::Released, Entry::Occupied(button)) if *button.get() == 1 => {
                button.remove();
                self.send_pointer_button(&pointer, code, state, time_ms);
                if self.hearth.pointer.held.is_empty() {
                    self.hearth.pointer.pressed = None;
                    self.send_pointer_position(&pointer, time_ms);
                }
            }
            (ButtonState::Pressed, Entry::Occupied(mut button)) => *button.get_mut() += 1,
            (ButtonState::Released, Entry::Occupied(mut button)) => *button.get_mut() -= 1,
            (ButtonState::Released, Entry::Vacant(_)) => {}
        }
    }

    /// Gives the seat its pointer or takes it, as the controller focus says,
    /// and tells the program what is under it now.
    pub fn follow_pointer(&mut self) {
        let has_pointer = self.hearth.controller_focus == ControllerFocus::Pointer;
        match self.hearth.seat.get_pointer() {
            Some(pointer) if has_pointer => self.send_pointer_position(&pointer, monotonic_ms()),
            Some(pointer) => self.remove_pointer(&pointer),
            None if has_pointer => {
                let pointer = self.hearth.seat.add_pointer();
                tracing::info!("pointer shown");
                self.send_pointer_position(&pointer, monotonic_ms());
            }
            None => {}
        }
    }

    /// `client` asks for the pointer of the seat, maybe after the pointer
    /// entered its window: the pointer leaves and enters again, which Smithay
    /// does not tell a new `wl_pointer` by itself. Not during a drag.
    pub fn pointer_requested(&mut self, client: &Client) {
        let own = &self.hearth.pointer;
        let is_on_client = own.told.as_ref().is_some_and(|told| {
            told.focus
                .as_ref()
                .is_some_and(|(surface, _)| surface.client().as_ref() == Some(client))
        });
        if is_on_client
            && own.held.is_empty()
            && let Some(pointer) = self.hearth.seat.get_pointer()
        {
            self.leave_pointer_focus(&pointer);
        }
    }

    /// The pointer leaves what it is on.
    fn leave_pointer_focus(&mut self, pointer: &PointerHandle<State>) {
        let event = MotionEvent {
            location: Point::default(),
            serial: SERIAL_COUNTER.next_serial(),
            time: monotonic_ms(),
        };
        pointer.motion(self, None, &event);
        self.hearth.pointer.told = None;
    }

    /// Takes the pointer from the seat. The program sees its buttons released
    /// and the pointer gone from its windows.
    fn remove_pointer(&mut self, pointer: &PointerHandle<State>) {
        let time = monotonic_ms();
        let held = std::mem::take(&mut self.hearth.pointer.held);
        for code in held.into_keys() {
            self.send_pointer_button(pointer, code, ButtonState::Released, time);
        }
        self.leave_pointer_focus(pointer);
        self.hearth.seat.remove_pointer();
        self.hearth.pointer.pressed = None;
        self.hearth.pointer.cursor = None;
        tracing::info!("pointer gone");
        self.hearth.queue_redraw_primary();
    }

    /// Tells the program where the pointer is, unless it was told already.
    fn send_pointer_position(&mut self, pointer: &PointerHandle<State>, time: u32) {
        let hearth = &self.hearth;
        let target = hearth
            .pointer_position()
            .and_then(|position| hearth.pointer_target(position));
        let Some(target) = target.filter(|target| hearth.pointer.told.as_ref() != Some(target))
        else {
            return;
        };
        self.hearth.pointer.told = Some(target.clone());
        let event = MotionEvent {
            location: target.location,
            serial: SERIAL_COUNTER.next_serial(),
            time,
        };
        pointer.motion(self, target.focus, &event);
        pointer.frame(self);
    }

    fn send_pointer_button(
        &mut self,
        pointer: &PointerHandle<State>,
        button: u32,
        state: ButtonState,
        time: u32,
    ) {
        let event = ButtonEvent {
            serial: SERIAL_COUNTER.next_serial(),
            time,
            button,
            state,
        };
        pointer.button(self, &event);
        pointer.frame(self);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pointer_stays_on_the_output() {
        let size = Size::from((1280, 800));
        for (position, expected) in [
            ((640.5, 400.0), (640.5, 400.0)),
            ((-3.0, 900.0), (0.0, 799.0)),
            ((1280.0, -0.5), (1279.0, 0.0)),
        ] {
            assert_eq!(clamped(position.into(), size), expected.into());
        }
    }
}
