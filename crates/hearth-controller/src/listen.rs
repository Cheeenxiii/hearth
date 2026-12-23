//! The controllers, read on a thread of their own. Directions come from the
//! directional pad and the left stick; the bottom button confirms and the right
//! one goes back, or the other way round on a controller with the labels of
//! Nintendo.

use std::collections::HashMap;
use std::io;
use std::mem;
use std::thread;

use gilrs::{Axis, Event, EventType, Gamepad, Gilrs};
use tracing::warn;

use crate::buttons::{Button, Device};
use crate::labels::{self, Labels};

/// A stick at rest may drift: it counts as a direction once pushed past the
/// first distance, until it is back under the second.
const STICK_PUSHED: f32 = 0.7;
const STICK_RELEASED: f32 = 0.4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Source {
    Button(gilrs::Button),
    Stick(Axis),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Pressed(Button),
    Released(Button),
}

/// What a controller tells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heard {
    Button(Device, Change),
    /// The viewer has another controller in hand.
    Hand(Hand),
}

/// What is printed on a controller, and which of its buttons confirms.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Hand {
    pub labels: Labels,
    /// The right button confirms, and the bottom one goes back.
    pub confirms_right: bool,
}

impl Hand {
    fn new(labels: Labels, follows_labels: bool) -> Self {
        Self {
            labels,
            confirms_right: follows_labels && labels == Labels::Nintendo,
        }
    }
}

/// Which buttons are down on a controller, and what holds each: a direction
/// can be held on the pad and on the stick at once.
#[derive(Debug, Default)]
struct Down(HashMap<Source, Button>);

impl Down {
    fn handle(&mut self, event: EventType, hand: Hand, used: &[Button]) -> Vec<Change> {
        match event {
            EventType::ButtonPressed(button, _) => {
                let meaning = meaning(button, hand).filter(|it| used.contains(it));
                self.set(Source::Button(button), meaning)
            }
            EventType::ButtonReleased(button, _) => self.set(Source::Button(button), None),
            EventType::AxisChanged(axis, value, _) => self.push(axis, value),
            EventType::Disconnected => self.let_go(),
            _ => Vec::new(),
        }
    }

    fn push(&mut self, axis: Axis, value: f32) -> Vec<Change> {
        let source = Source::Stick(axis);
        let held = self.0.get(&source).copied();
        let button = direction(axis, value).filter(|button| {
            value.abs() >= STICK_PUSHED || (held == Some(*button) && value.abs() > STICK_RELEASED)
        });
        self.set(source, button)
    }

    fn let_go(&mut self) -> Vec<Change> {
        let sources: Vec<Source> = self.0.keys().copied().collect();
        sources
            .into_iter()
            .flat_map(|source| self.set(source, None))
            .collect()
    }

    fn set(&mut self, source: Source, button: Option<Button>) -> Vec<Change> {
        let before = self.0.remove(&source);
        if before == button {
            self.0.extend(button.map(|button| (source, button)));
            return Vec::new();
        }
        let released = before.filter(|button| !self.holds(*button));
        let pressed = button.filter(|button| !self.holds(*button));
        self.0.extend(button.map(|button| (source, button)));
        released
            .map(Change::Released)
            .into_iter()
            .chain(pressed.map(Change::Pressed))
            .collect()
    }

    fn holds(&self, button: Button) -> bool {
        self.0.values().any(|held| *held == button)
    }
}

/// What a button does, whether the program uses it or not.
fn meaning(button: gilrs::Button, hand: Hand) -> Option<Button> {
    match button {
        gilrs::Button::DPadUp => Some(Button::Up),
        gilrs::Button::DPadDown => Some(Button::Down),
        gilrs::Button::DPadLeft => Some(Button::Left),
        gilrs::Button::DPadRight => Some(Button::Right),
        gilrs::Button::South if hand.confirms_right => Some(Button::Back),
        gilrs::Button::East if hand.confirms_right => Some(Button::Confirm),
        gilrs::Button::South => Some(Button::Confirm),
        gilrs::Button::East => Some(Button::Back),
        gilrs::Button::North => Some(Button::Action),
        gilrs::Button::Start => Some(Button::Menu),
        gilrs::Button::LeftTrigger => Some(Button::Previous),
        gilrs::Button::RightTrigger => Some(Button::Next),
        _ => None,
    }
}

fn direction(axis: Axis, value: f32) -> Option<Button> {
    match axis {
        Axis::LeftStickX if value < 0.0 => Some(Button::Left),
        Axis::LeftStickX => Some(Button::Right),
        Axis::LeftStickY if value < 0.0 => Some(Button::Down),
        Axis::LeftStickY => Some(Button::Up),
        _ => None,
    }
}

/// Calls `report` with every press and release, and with the controller that was
/// last pressed or plugged in, from another thread, as long as it returns true.
/// Only the buttons that the program uses are heard: one of the others held down
/// must not silence them. `follows_labels` tells whether the right button confirms
/// on a controller of Nintendo.
pub fn listen(
    used: &'static [Button],
    follows_labels: bool,
    report: impl Fn(Heard) -> bool + Send + 'static,
) -> io::Result<()> {
    thread::Builder::new()
        .name("controller".into())
        .spawn(move || {
            let mut controllers = match Gilrs::new() {
                Ok(controllers) => controllers,
                Err(error) => {
                    warn!(%error, "no controller can be read");
                    return;
                }
            };
            let mut down = HashMap::<usize, Down>::new();
            // Only those plugged in from now on tell it themselves.
            let mut in_hand = Hand::default();
            let hand_of = |controller: &Gamepad| {
                let labels = labels::of(controller.vendor_id(), controller.product_id());
                Hand::new(labels, follows_labels)
            };
            let first = controllers.gamepads().next().map(|(_, it)| hand_of(&it));
            if !first
                .and_then(|hand| change(&mut in_hand, hand))
                .is_none_or(&report)
            {
                return;
            }
            loop {
                // Also wakes up without an event, such as when a device that is
                // not a controller is plugged in.
                let Some(Event { id, event, .. }) = controllers.next_event_blocking(None) else {
                    continue;
                };
                let hand = hand_of(&controllers.gamepad(id));
                let id = id.into();
                let changes = down.entry(id).or_default().handle(event, hand, used);
                let is_used = event == EventType::Connected
                    || changes.iter().any(|it| matches!(it, Change::Pressed(_)));
                let new = is_used.then(|| change(&mut in_hand, hand)).flatten();
                let device = Device::Controller(id);
                let buttons = changes
                    .into_iter()
                    .map(|change| Heard::Button(device, change));
                if !new.into_iter().chain(buttons).all(&report) {
                    return;
                }
            }
        })?;
    Ok(())
}

/// Tells the controller in hand when it does not show as the one before.
fn change(in_hand: &mut Hand, hand: Hand) -> Option<Heard> {
    let before = mem::replace(in_hand, hand);
    (before != hand).then_some(Heard::Hand(hand))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stick_is_a_direction_until_it_is_back_near_the_middle() {
        let mut down = Down::default();
        assert_eq!(down.push(Axis::LeftStickX, 0.6), []);
        assert_eq!(
            down.push(Axis::LeftStickX, 0.8),
            [Change::Pressed(Button::Right)]
        );
        assert_eq!(down.push(Axis::LeftStickX, 0.5), []);
        assert_eq!(
            down.push(Axis::LeftStickX, 0.3),
            [Change::Released(Button::Right)]
        );
        assert_eq!(down.push(Axis::RightStickX, 1.0), []);
    }

    #[test]
    fn a_stick_thrown_to_the_other_side_releases_the_first() {
        let mut down = Down::default();
        down.push(Axis::LeftStickY, 1.0);
        assert_eq!(
            down.push(Axis::LeftStickY, -1.0),
            [Change::Released(Button::Up), Change::Pressed(Button::Down)]
        );
    }

    #[test]
    fn a_controller_that_goes_away_releases_its_buttons() {
        let mut down = Down::default();
        down.push(Axis::LeftStickX, 1.0);
        assert_eq!(down.let_go(), [Change::Released(Button::Right)]);
        assert_eq!(down.let_go(), []);
    }

    #[test]
    fn a_direction_held_twice_is_released_once_both_are_up() {
        let pad = Source::Button(gilrs::Button::DPadRight);
        let mut down = Down::default();
        assert_eq!(
            down.push(Axis::LeftStickX, 1.0),
            [Change::Pressed(Button::Right)]
        );
        assert_eq!(down.set(pad, Some(Button::Right)), []);
        assert_eq!(down.push(Axis::LeftStickX, 0.0), []);
        assert_eq!(down.set(pad, None), [Change::Released(Button::Right)]);
    }

    #[test]
    fn the_right_button_confirms_on_the_controllers_of_nintendo() {
        use gilrs::Button::{East, South};
        for (labels, follows_labels, confirm, back) in [
            (Labels::Nintendo, true, East, South),
            (Labels::Nintendo, false, South, East),
            (Labels::Xbox, true, South, East),
            (Labels::Position, true, South, East),
        ] {
            let hand = Hand::new(labels, follows_labels);
            assert_eq!(meaning(confirm, hand), Some(Button::Confirm));
            assert_eq!(meaning(back, hand), Some(Button::Back));
        }
    }
}
