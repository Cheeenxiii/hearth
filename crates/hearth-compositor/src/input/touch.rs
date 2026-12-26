//! Touch screens (ADR 0011, ADR 0035): which toplevel each finger touches.
//!
//! A touch screen covers the panel of one display. A finger that lands goes
//! to the surface under it, of the toplevel that takes input there, and
//! stays with that surface until it lifts. When that toplevel stops being
//! the one that takes input where the finger landed, the touch is cancelled
//! and the finger reaches nobody until it lifts.
//!
//! `wl_touch.cancel` ends every touch of the client it is sent to, so the
//! touches of a client are cancelled together.
//!
//! The events go straight from here to the `wl_touch` objects of the client,
//! and are flushed at each frame of the touch screen. Smithay's
//! `TouchHandle` only gives the seat its capability: its `cancel` skips a
//! finger whose last event was followed by a frame, and cannot be limited to
//! one client.

use std::collections::HashMap;

use smithay::backend::input::TouchSlot;
use smithay::input::touch::{DownEvent, MotionEvent, TouchTarget, UpEvent};
use smithay::output::Output;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Raw, SERIAL_COUNTER, Size, Transform};

use crate::retained::ToplevelId;
use crate::state::{Hearth, State, logical_size};

/// The smallest distance `wl_touch` tells apart.
const FIXED_STEP: f64 = 1.0 / 256.0;

/// The touch screens present and the touches clients hold.
#[derive(Debug, Default)]
pub struct Touch {
    screens: Vec<TouchScreen>,
    /// The fingers down that reach a client. Slots are unique across the
    /// touch screens.
    fingers: HashMap<TouchSlot, Finger>,
    /// The surfaces sent an event since the last frame.
    unframed: Vec<WlSurface>,
    /// Whether a touch screen covers the primary output, as the shell was told.
    on_primary: bool,
}

impl Touch {
    pub fn on_primary(&self) -> bool {
        self.on_primary
    }
}

#[derive(Debug)]
struct TouchScreen {
    device: String,
    /// The connector of the display the device says it covers.
    connector: Option<String>,
}

/// A finger down, and the surface it touches.
#[derive(Debug)]
struct Finger {
    device: String,
    output: Output,
    /// Where it landed on `output`.
    landed: Point<f64, Logical>,
    toplevel: ToplevelId,
    surface: WlSurface,
    /// Where `surface` is in the toplevel's root surface.
    offset: Point<f64, Logical>,
}

/// The place on an output that shows `size` through `transform` of a `point`
/// of its panel, from 0 to 1 across the panel's native width and height. It
/// is always on the output: the far edges belong to its last pixels.
fn output_position(
    point: Point<f64, Raw>,
    transform: Transform,
    size: Size<i32, Logical>,
) -> Point<f64, Logical> {
    let upright = transform.transform_point_in(point, &Size::from((1.0, 1.0)));
    let along = |position: f64, length: i32| {
        let length = f64::from(length);
        (position * length).min(length - FIXED_STEP).max(0.0)
    };
    Point::from((along(upright.x, size.w), along(upright.y, size.h)))
}

fn position_on(output: &Output, point: Point<f64, Raw>) -> Point<f64, Logical> {
    output_position(point, output.current_transform(), logical_size(output))
}

impl Hearth {
    /// The output the touch screen `device` covers, unless its display is
    /// disabled.
    fn touched_output(&self, device: &str) -> Option<&Output> {
        let screen = self.touch.screens.iter().find(|s| s.device == device)?;
        self.output_of(self.displays.touched_by(screen.connector.as_deref())?)
    }

    /// Tells the shell whether a touch screen covers the primary output, once
    /// that has changed.
    pub fn follow_primary_touch(&mut self) {
        let primary = self.primary_output();
        let screens = &self.touch.screens;
        let on_primary = primary.is_some()
            && screens
                .iter()
                .any(|screen| self.touched_output(&screen.device) == primary);
        if on_primary == self.touch.on_primary {
            return;
        }
        self.touch.on_primary = on_primary;
        if let Some(shell) = &self.shell {
            shell.primary_touch(on_primary.into());
        }
    }

    /// Whether `finger` holds a toplevel that no longer takes input where it
    /// landed.
    fn is_misplaced(&self, finger: &Finger) -> bool {
        self.touched_output(&finger.device) != Some(&finger.output)
            || self
                .touch_target(&finger.output, finger.landed)
                .is_none_or(|index| self.toplevels[index].id != finger.toplevel)
    }
}

impl State {
    /// Follows a touch screen that appeared: `device` names it, `connector`
    /// is the display it says it covers. The seat has the touch capability
    /// while there is one.
    pub fn touch_screen_added(&mut self, device: &str, connector: Option<&str>) {
        tracing::info!(device, connector, "touch screen connected");
        if self.hearth.touch.screens.is_empty() {
            self.hearth.seat.add_touch();
        }
        self.hearth.touch.screens.push(TouchScreen {
            device: device.to_owned(),
            connector: connector.map(str::to_owned),
        });
    }

    /// Follows the removal of the input device `device`, if it is a touch
    /// screen.
    pub fn touch_screen_removed(&mut self, device: &str) {
        let screens = &self.hearth.touch.screens;
        let Some(index) = screens.iter().position(|s| s.device == device) else {
            return;
        };
        self.cancel_touches_where(|_, finger| finger.device == device);
        self.hearth.touch.screens.remove(index);
        if self.hearth.touch.screens.is_empty() {
            self.hearth.seat.remove_touch();
        }
        tracing::info!(device, "touch screen disconnected");
    }

    /// A finger landed on `device` at `point`, from 0 to 1 across the panel
    /// in its native orientation.
    pub fn touch_down(
        &mut self,
        device: &str,
        slot: TouchSlot,
        point: Point<f64, Raw>,
        time_ms: u32,
    ) {
        self.hearth.player_active();
        // A cancellation that is due would also end the touch that starts.
        self.cancel_misplaced_touches();
        let hearth = &self.hearth;
        let Some(output) = hearth.touched_output(device) else {
            return;
        };
        let landed = position_on(output, point);
        let Some(index) = hearth.touch_target(output, landed) else {
            return;
        };
        let Some(position) = hearth.root_position(index, landed) else {
            return;
        };
        let toplevel = &hearth.toplevels[index];
        let Some((surface, offset)) = toplevel.surface_under(position) else {
            return;
        };
        let finger = Finger {
            device: device.to_owned(),
            output: output.clone(),
            landed,
            toplevel: toplevel.id,
            surface: surface.clone(),
            offset,
        };
        self.hearth.touch.fingers.insert(slot, finger);
        self.hearth.touch.unframed.push(surface.clone());
        let serial = SERIAL_COUNTER.next_serial();
        let event = DownEvent {
            slot,
            location: position - offset,
            serial,
            time: time_ms,
        };
        let seat = self.hearth.seat.clone();
        TouchTarget::down(&surface, &seat, self, &event, serial);
    }

    pub fn touch_motion(&mut self, slot: TouchSlot, point: Point<f64, Raw>, time_ms: u32) {
        self.hearth.player_active();
        let Some(finger) = self.hearth.touch.fingers.get(&slot) else {
            return;
        };
        let hearth = &self.hearth;
        let position = hearth
            .toplevels
            .iter()
            .position(|t| t.id == finger.toplevel)
            .and_then(|index| hearth.root_position(index, position_on(&finger.output, point)));
        let Some(position) = position else {
            return;
        };
        let event = MotionEvent {
            slot,
            location: position - finger.offset,
            time: time_ms,
        };
        let surface = finger.surface.clone();
        self.hearth.touch.unframed.push(surface.clone());
        let seat = self.hearth.seat.clone();
        TouchTarget::motion(&surface, &seat, self, &event, SERIAL_COUNTER.next_serial());
    }

    pub fn touch_up(&mut self, slot: TouchSlot, time_ms: u32) {
        self.hearth.player_active();
        let Some(finger) = self.hearth.touch.fingers.remove(&slot) else {
            return;
        };
        self.hearth.touch.unframed.push(finger.surface.clone());
        let serial = SERIAL_COUNTER.next_serial();
        let event = UpEvent {
            slot,
            serial,
            time: time_ms,
        };
        let seat = self.hearth.seat.clone();
        TouchTarget::up(&finger.surface, &seat, self, &event, serial);
    }

    /// The touch screen took back the touch of `slot`, as for a palm.
    pub fn touch_cancel(&mut self, slot: TouchSlot) {
        self.cancel_touches_where(|cancelled, _| *cancelled == slot);
    }

    /// Ends a group of events of a touch screen and sends it at once, ahead
    /// of the drawing that may be due in the same dispatch.
    pub fn touch_frame(&mut self) {
        let surfaces = std::mem::take(&mut self.hearth.touch.unframed);
        if surfaces.is_empty() {
            return;
        }
        // One serial for all: a client gets one frame, whatever the number
        // of its surfaces.
        let serial = SERIAL_COUNTER.next_serial();
        let seat = self.hearth.seat.clone();
        for surface in &surfaces {
            TouchTarget::frame(surface, &seat, self, serial);
        }
        self.flush_clients();
    }

    /// Cancels every touch, as when another session takes the devices.
    pub fn cancel_touches(&mut self) {
        self.cancel_touches_where(|_, _| true);
    }

    /// Cancels the touches whose toplevel no longer takes input where they
    /// landed.
    pub fn cancel_misplaced_touches(&mut self) {
        let hearth = &self.hearth;
        let misplaced: Vec<TouchSlot> = hearth
            .touch
            .fingers
            .iter()
            .filter(|(_, finger)| hearth.is_misplaced(finger))
            .map(|(slot, _)| *slot)
            .collect();
        if !misplaced.is_empty() {
            self.cancel_touches_where(|slot, _| misplaced.contains(slot));
        }
    }

    /// Cancels the touches that satisfy `matches`, with the others of their
    /// clients.
    fn cancel_touches_where(&mut self, matches: impl Fn(&TouchSlot, &Finger) -> bool) {
        let seat = self.hearth.seat.clone();
        loop {
            let touch = &mut self.hearth.touch;
            let Some(surface) = touch
                .fingers
                .iter()
                .find(|(slot, finger)| matches(slot, finger))
                .map(|(_, finger)| finger.surface.clone())
            else {
                return;
            };
            let client = surface.id();
            let is_other = |s: &WlSurface| !s.id().same_client_as(&client);
            touch.fingers.retain(|_, finger| is_other(&finger.surface));
            touch.unframed.retain(is_other);
            TouchTarget::cancel(&surface, &seat, self, SERIAL_COUNTER.next_serial());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orientation::PanelOrientation;

    /// Where a touch on an 800x1280 panel mounted as `orientation` lands.
    fn on_deck(orientation: PanelOrientation, x: f64, y: f64) -> (f64, f64) {
        let transform = orientation.transform();
        let size = transform.transform_size(Size::from((800, 1280)));
        let position = output_position(Point::from((x, y)), transform, size);
        (position.x, position.y)
    }

    #[test]
    fn a_touch_lands_where_the_panel_shows_the_picture() {
        for (orientation, expected) in [
            (PanelOrientation::Normal, (200.0, 160.0)),
            (PanelOrientation::UpsideDown, (600.0, 1120.0)),
            // The native left edge is at the top, the top edge on the right.
            (PanelOrientation::LeftSideUp, (1120.0, 200.0)),
            // The native right edge is at the top, the top edge on the left.
            (PanelOrientation::RightSideUp, (160.0, 600.0)),
        ] {
            assert_eq!(on_deck(orientation, 0.25, 0.125), expected, "{orientation}");
        }
    }

    #[test]
    fn a_touch_on_an_edge_of_the_panel_is_on_the_output() {
        let (right, bottom) = (1280.0 - FIXED_STEP, 800.0 - FIXED_STEP);
        for (orientation, first, last) in [
            (PanelOrientation::LeftSideUp, (right, 0.0), (0.0, bottom)),
            (PanelOrientation::RightSideUp, (0.0, bottom), (right, 0.0)),
        ] {
            assert_eq!(on_deck(orientation, 0.0, 0.0), first, "{orientation}");
            assert_eq!(on_deck(orientation, 1.0, 1.0), last, "{orientation}");
        }
    }
}
