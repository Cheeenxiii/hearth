//! The controllers, read on a thread of their own. Directions come from the
//! directional pad and the left stick; the bottom button confirms and the right
//! one goes back, or the other way round on a controller with the labels of
//! Nintendo.

use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use gilrs::{Axis, Event, EventType, Gamepad, Gilrs, MappingSource};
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

/// What the buttons of a controller do for the program.
#[derive(Debug, Clone, Copy)]
struct Meanings {
    hand: Hand,
    top: gilrs::Button,
    used: &'static [Button],
}

impl Meanings {
    fn of_button(&self, button: gilrs::Button) -> Option<Button> {
        let meaning = match button {
            gilrs::Button::DPadUp => Button::Up,
            gilrs::Button::DPadDown => Button::Down,
            gilrs::Button::DPadLeft => Button::Left,
            gilrs::Button::DPadRight => Button::Right,
            gilrs::Button::South if self.hand.confirms_right => Button::Back,
            gilrs::Button::East if self.hand.confirms_right => Button::Confirm,
            gilrs::Button::South => Button::Confirm,
            gilrs::Button::East => Button::Back,
            gilrs::Button::Start => Button::Menu,
            gilrs::Button::LeftTrigger => Button::Previous,
            gilrs::Button::RightTrigger => Button::Next,
            gilrs::Button::LeftTrigger2 => Button::LeftTrigger,
            gilrs::Button::RightTrigger2 => Button::RightTrigger,
            gilrs::Button::North | gilrs::Button::West if button == self.top => Button::Action,
            gilrs::Button::North | gilrs::Button::West => Button::Context,
            _ => return None,
        };
        self.used.contains(&meaning).then_some(meaning)
    }

    fn of_stick(&self, axis: Axis, value: f32) -> Option<Button> {
        direction(axis, value).filter(|button| self.used.contains(button))
    }
}

/// USB vendor id of Sony.
const SONY: u16 = 0x054c;

/// The top button of a controller. One that SDL does not list has the names of
/// the kernel, whose drivers give that of the left one to the top one, except
/// for the controllers of Sony.
fn top(source: MappingSource, vendor: Option<u16>) -> gilrs::Button {
    if source == MappingSource::SdlMappings || vendor == Some(SONY) {
        gilrs::Button::North
    } else {
        gilrs::Button::West
    }
}

/// Which buttons are down on a controller, and what holds each: a direction
/// can be held on the pad and on the stick at once.
#[derive(Debug, Default)]
struct Down(HashMap<Source, Button>);

impl Down {
    fn handle(&mut self, event: EventType, meanings: &Meanings) -> Vec<Change> {
        match event {
            EventType::ButtonPressed(button, _) => {
                self.set(Source::Button(button), meanings.of_button(button))
            }
            EventType::ButtonReleased(button, _) => self.set(Source::Button(button), None),
            EventType::AxisChanged(axis, value, _) => self.push(axis, value, meanings),
            EventType::Disconnected => self.let_go(),
            _ => Vec::new(),
        }
    }

    fn push(&mut self, axis: Axis, value: f32, meanings: &Meanings) -> Vec<Change> {
        let source = Source::Stick(axis);
        let held = self.0.get(&source).copied();
        let button = meanings.of_stick(axis, value).filter(|button| {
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

fn direction(axis: Axis, value: f32) -> Option<Button> {
    match axis {
        Axis::LeftStickX if value < 0.0 => Some(Button::Left),
        Axis::LeftStickX => Some(Button::Right),
        Axis::LeftStickY if value < 0.0 => Some(Button::Down),
        Axis::LeftStickY => Some(Button::Up),
        _ => None,
    }
}

/// Which controller is in hand, and whether what is printed on it counts.
#[derive(Debug, Default)]
struct Hold {
    labels: Labels,
    follows_labels: bool,
    /// The program wants no more reports.
    is_over: bool,
}

impl Hold {
    fn hand(&self) -> Hand {
        Hand::new(self.labels, self.follows_labels)
    }

    /// Makes this change, and tells the hand if it does not show as before.
    fn change(&mut self, change: impl FnOnce(&mut Self)) -> Option<Heard> {
        let before = self.hand();
        change(self);
        let hand = self.hand();
        (before != hand).then_some(Heard::Hand(hand))
    }
}

/// Listens to the controllers, from a thread of its own.
pub struct Listener {
    /// Held during the reports, so that they come in the order of the changes.
    hold: Mutex<Hold>,
    report: Box<dyn Fn(Heard) -> bool + Send + Sync>,
}

impl Listener {
    /// Sets whether the right button confirms on a controller of Nintendo. A
    /// button that is down is released as what it was pressed as.
    pub fn follow_labels(&self, follows_labels: bool) {
        self.tell(|hold| {
            hold.change(|hold| hold.follows_labels = follows_labels)
                .into_iter()
                .collect()
        });
    }

    /// Reports what `hear` gives. False once the program wants no more.
    fn tell(&self, hear: impl FnOnce(&mut Hold) -> Vec<Heard>) -> bool {
        let mut hold = self.hold.lock().unwrap_or_else(PoisonError::into_inner);
        if !hold.is_over {
            hold.is_over = !hear(&mut hold).into_iter().all(&self.report);
        }
        !hold.is_over
    }

    fn listen(&self, used: &'static [Button]) {
        let mut controllers = match Gilrs::new() {
            Ok(controllers) => controllers,
            Err(error) => {
                warn!(%error, "no controller can be read");
                return;
            }
        };
        let mut down = HashMap::<usize, Down>::new();
        // Only those plugged in from now on tell it themselves.
        let first = controllers.gamepads().next();
        let first = first.map(|(_, controller)| labels_of(&controller));
        let mut is_wanted = self.tell(|hold| {
            let hand = first.and_then(|labels| hold.change(|hold| hold.labels = labels));
            hand.into_iter().collect()
        });
        while is_wanted {
            // Also wakes up without an event, such as when a device that is
            // not a controller is plugged in.
            let Some(Event { id, event, .. }) = controllers.next_event_blocking(None) else {
                continue;
            };
            let controller = controllers.gamepad(id);
            let labels = labels_of(&controller);
            let top = top(controller.mapping_source(), controller.vendor_id());
            let id = id.into();
            is_wanted = self.tell(|hold| {
                let meanings = Meanings {
                    hand: Hand::new(labels, hold.follows_labels),
                    top,
                    used,
                };
                let changes = down.entry(id).or_default().handle(event, &meanings);
                let is_used = event == EventType::Connected
                    || changes.iter().any(|it| matches!(it, Change::Pressed(_)));
                let hand = is_used
                    .then(|| hold.change(|hold| hold.labels = labels))
                    .flatten();
                let device = Device::Controller(id);
                let buttons = changes
                    .into_iter()
                    .map(|change| Heard::Button(device, change));
                hand.into_iter().chain(buttons).collect()
            });
        }
    }
}

fn labels_of(controller: &Gamepad) -> Labels {
    labels::of(controller.vendor_id(), controller.product_id())
}

/// Calls `report` with every press and release, and with the controller that was
/// last pressed or plugged in, from another thread, as long as it returns true.
/// Only the buttons that the program uses are heard: one of the others held down
/// must not silence them. `follows_labels` is that of
/// [`Listener::follow_labels`], which calls `report` too: `report` must neither
/// call it nor wait for a thread that does.
pub fn listen(
    used: &'static [Button],
    follows_labels: bool,
    report: impl Fn(Heard) -> bool + Send + Sync + 'static,
) -> io::Result<Arc<Listener>> {
    let listener = Arc::new(Listener {
        hold: Mutex::new(Hold {
            follows_labels,
            ..Hold::default()
        }),
        report: Box::new(report),
    });
    let listening = Arc::clone(&listener);
    thread::Builder::new()
        .name("controller".into())
        .spawn(move || listening.listen(used))?;
    Ok(listener)
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    const ALL: &[Button] = &[
        Button::Up,
        Button::Down,
        Button::Left,
        Button::Right,
        Button::Confirm,
        Button::Back,
        Button::Action,
        Button::Context,
        Button::LeftTrigger,
        Button::RightTrigger,
        Button::Menu,
        Button::Previous,
        Button::Next,
    ];

    const MEANINGS: Meanings = Meanings {
        hand: Hand {
            labels: Labels::Xbox,
            confirms_right: false,
        },
        top: gilrs::Button::North,
        used: ALL,
    };

    #[test]
    fn the_triggers_are_under_the_shoulder_buttons() {
        for (button, meaning) in [
            (gilrs::Button::LeftTrigger, Button::Previous),
            (gilrs::Button::RightTrigger, Button::Next),
            (gilrs::Button::LeftTrigger2, Button::LeftTrigger),
            (gilrs::Button::RightTrigger2, Button::RightTrigger),
        ] {
            assert_eq!(MEANINGS.of_button(button), Some(meaning));
        }
    }

    #[test]
    fn a_stick_is_a_direction_until_it_is_back_near_the_middle() {
        let mut down = Down::default();
        assert_eq!(down.push(Axis::LeftStickX, 0.6, &MEANINGS), []);
        assert_eq!(
            down.push(Axis::LeftStickX, 0.8, &MEANINGS),
            [Change::Pressed(Button::Right)]
        );
        assert_eq!(down.push(Axis::LeftStickX, 0.5, &MEANINGS), []);
        assert_eq!(
            down.push(Axis::LeftStickX, 0.3, &MEANINGS),
            [Change::Released(Button::Right)]
        );
        assert_eq!(down.push(Axis::RightStickX, 1.0, &MEANINGS), []);
    }

    #[test]
    fn a_stick_thrown_to_the_other_side_releases_the_first() {
        let mut down = Down::default();
        down.push(Axis::LeftStickY, 1.0, &MEANINGS);
        assert_eq!(
            down.push(Axis::LeftStickY, -1.0, &MEANINGS),
            [Change::Released(Button::Up), Change::Pressed(Button::Down)]
        );
    }

    #[test]
    fn a_controller_that_goes_away_releases_its_buttons() {
        let mut down = Down::default();
        down.push(Axis::LeftStickX, 1.0, &MEANINGS);
        assert_eq!(down.let_go(), [Change::Released(Button::Right)]);
        assert_eq!(down.let_go(), []);
    }

    #[test]
    fn a_direction_held_twice_is_released_once_both_are_up() {
        let pad = Source::Button(gilrs::Button::DPadRight);
        let mut down = Down::default();
        assert_eq!(
            down.push(Axis::LeftStickX, 1.0, &MEANINGS),
            [Change::Pressed(Button::Right)]
        );
        assert_eq!(down.set(pad, Some(Button::Right)), []);
        assert_eq!(down.push(Axis::LeftStickX, 0.0, &MEANINGS), []);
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
            let meanings = Meanings {
                hand: Hand::new(labels, follows_labels),
                ..MEANINGS
            };
            assert_eq!(meanings.of_button(confirm), Some(Button::Confirm));
            assert_eq!(meanings.of_button(back), Some(Button::Back));
        }
    }

    #[test]
    fn the_buttons_trade_places_while_the_program_runs() {
        let (sender, heard) = mpsc::channel();
        let listener = Listener {
            hold: Mutex::new(Hold {
                labels: Labels::Nintendo,
                follows_labels: true,
                is_over: false,
            }),
            report: Box::new(move |it| sender.send(it).is_ok()),
        };
        for follows_labels in [true, false, true] {
            listener.follow_labels(follows_labels);
        }
        let hands = [false, true].map(|confirms_right| {
            Heard::Hand(Hand {
                labels: Labels::Nintendo,
                confirms_right,
            })
        });
        assert_eq!(heard.try_iter().collect::<Vec<_>>(), hands);
    }

    #[test]
    fn a_program_that_wants_no_more_hears_nothing_more() {
        let (sender, heard) = mpsc::channel();
        let listener = Listener {
            hold: Mutex::new(Hold {
                labels: Labels::Nintendo,
                ..Hold::default()
            }),
            report: Box::new(move |it| {
                let _ = sender.send(it);
                false
            }),
        };
        listener.follow_labels(true);
        listener.follow_labels(false);
        assert_eq!(heard.try_iter().count(), 1);
    }

    #[test]
    fn a_button_is_released_as_what_it_was_pressed_as() {
        let south = Source::Button(gilrs::Button::South);
        let [followed, ignored] = [true, false].map(|follows_labels| Meanings {
            hand: Hand::new(Labels::Nintendo, follows_labels),
            ..MEANINGS
        });
        let mut down = Down::default();
        let pressed = down.set(south, ignored.of_button(gilrs::Button::South));
        assert_eq!(pressed, [Change::Pressed(Button::Confirm)]);
        assert_eq!(followed.of_button(gilrs::Button::South), Some(Button::Back));
        assert_eq!(down.set(south, None), [Change::Released(Button::Confirm)]);
    }

    #[test]
    fn the_action_is_on_the_top_button_and_the_context_on_the_left_one() {
        use gilrs::Button::{North, West};
        const MICROSOFT: u16 = 0x045e;
        for (source, vendor, top_button, left_button) in [
            (MappingSource::SdlMappings, MICROSOFT, North, West),
            (MappingSource::Driver, MICROSOFT, West, North),
            (MappingSource::Driver, SONY, North, West),
        ] {
            let meanings = Meanings {
                top: top(source, Some(vendor)),
                ..MEANINGS
            };
            assert_eq!(meanings.of_button(top_button), Some(Button::Action));
            assert_eq!(meanings.of_button(left_button), Some(Button::Context));
        }
    }

    #[test]
    fn what_the_program_does_not_use_is_not_heard() {
        let meanings = Meanings {
            used: &[Button::Confirm],
            ..MEANINGS
        };
        let mut down = Down::default();
        assert_eq!(down.push(Axis::LeftStickX, 1.0, &meanings), []);
        assert_eq!(meanings.of_button(gilrs::Button::Start), None);
        assert_eq!(meanings.of_button(gilrs::Button::DPadLeft), None);
        assert_eq!(
            meanings.of_button(gilrs::Button::South),
            Some(Button::Confirm)
        );
    }
}
