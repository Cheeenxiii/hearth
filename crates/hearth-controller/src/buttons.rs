//! Which presses count. A controller left on a sofa must not drive the program: a
//! button that stays down acts once, and silences the others of its controller.
//! Another controller still works.

use std::collections::HashMap;
use std::time::Duration;

const REPEAT_DELAY: Duration = Duration::from_millis(400);
const REPEAT_PERIOD: Duration = Duration::from_millis(120);
/// How long a button is held before its repeats lengthen their steps.
const LONG_AFTER: Duration = Duration::from_millis(1500);
/// A button pressed just before the previous one is let go still counts: two
/// thumbs overlap.
const OVERLAP: Duration = Duration::from_millis(150);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Up,
    Down,
    Left,
    Right,
    Confirm,
    Back,
    /// The top button: the one action that a screen has beside the others.
    Action,
    /// The left face button.
    Context,
    /// The triggers, under the shoulder buttons.
    LeftTrigger,
    RightTrigger,
    /// The button on the right of the middle, which opens the options.
    Menu,
    /// The shoulder buttons.
    Previous,
    Next,
}

/// What a button belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Device {
    Keyboard,
    Controller(usize),
}

/// A press that a button held down repeats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Repeat {
    pub button: Button,
    pub long: bool,
}

#[derive(Debug, Clone, Copy)]
struct Press {
    button: Button,
    at: Duration,
}

/// The buttons of every device.
#[derive(Debug, Default)]
pub struct Buttons {
    devices: HashMap<Device, DeviceButtons>,
    /// The device whose press repeats: the last that acted.
    repeating: Option<Device>,
}

impl Buttons {
    /// Whether this press acts.
    pub fn press(&mut self, device: Device, button: Button, now: Duration) -> bool {
        self.repeating = None;
        self.devices.entry(device).or_default().press(button, now)
    }

    /// The button that acts now that this one is up.
    pub fn release(&mut self, device: Device, button: Button, now: Duration) -> Option<Button> {
        self.devices.get_mut(&device)?.release(button, now)
    }

    /// Repeats the press of this device that acts, as long as its button is
    /// down and no other is pressed.
    pub fn repeat(&mut self, device: Device) {
        if let Some(buttons) = self.devices.get_mut(&device) {
            buttons.repeat();
            self.repeating = Some(device);
        }
    }

    /// Whether a press that is held will repeat.
    pub fn repeats(&self) -> bool {
        self.repeating
            .and_then(|device| self.devices.get(&device))
            .is_some_and(|buttons| buttons.next_repeat.is_some())
    }

    /// The next repeat that is due.
    pub fn due(&mut self, now: Duration) -> Option<Repeat> {
        self.devices.get_mut(&self.repeating?)?.due(now)
    }

    /// How many repeats a button held for `time` makes.
    pub fn repeats_within(time: Duration) -> f64 {
        time.as_secs_f64() / REPEAT_PERIOD.as_secs_f64()
    }
}

#[derive(Debug, Default)]
struct DeviceButtons {
    down: Vec<Button>,
    /// The press that acted last, while its button is down.
    acting: Option<Press>,
    /// The press that came while another button was down.
    waiting: Option<Press>,
    next_repeat: Option<Duration>,
}

impl DeviceButtons {
    /// Whether this press acts.
    fn press(&mut self, button: Button, now: Duration) -> bool {
        if self.down.contains(&button) {
            return false;
        }
        self.down.push(button);
        self.next_repeat = None;
        let press = Press { button, at: now };
        if self.down.len() > 1 {
            self.waiting = Some(press);
            return false;
        }
        self.acting = Some(press);
        true
    }

    /// The button that acts now that this one is up.
    fn release(&mut self, button: Button, now: Duration) -> Option<Button> {
        self.down.retain(|down| *down != button);
        if self.acting.is_some_and(|press| press.button == button) {
            self.acting = None;
            self.next_repeat = None;
        }
        let waiting = self.waiting.take()?;
        if waiting.button == button || self.down.len() > 1 {
            return None;
        }
        if now.saturating_sub(waiting.at) > OVERLAP {
            return None;
        }
        self.acting = Some(Press { at: now, ..waiting });
        Some(waiting.button)
    }

    fn repeat(&mut self) {
        self.next_repeat = self.acting.map(|press| press.at + REPEAT_DELAY);
    }

    fn due(&mut self, now: Duration) -> Option<Repeat> {
        let press = self.acting?;
        let due = self.next_repeat.filter(|due| *due <= now)?;
        self.next_repeat = Some(due + REPEAT_PERIOD);
        Some(Repeat {
            button: press.button,
            long: due.saturating_sub(press.at) >= LONG_AFTER,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(milliseconds: u64) -> Duration {
        Duration::from_millis(milliseconds)
    }

    #[test]
    fn a_button_acts_once_until_it_is_released() {
        let mut buttons = DeviceButtons::default();
        assert!(buttons.press(Button::Confirm, at(0)));
        assert!(!buttons.press(Button::Confirm, at(500)));
        assert_eq!(buttons.release(Button::Confirm, at(900)), None);
        assert!(buttons.press(Button::Confirm, at(1000)));
    }

    #[test]
    fn a_stuck_button_silences_the_others() {
        let mut buttons = DeviceButtons::default();
        assert!(buttons.press(Button::Left, at(0)));
        for now in [1000, 2000, 3000] {
            assert!(!buttons.press(Button::Confirm, at(now)));
            assert_eq!(buttons.release(Button::Confirm, at(now + 100)), None);
        }
        assert_eq!(buttons.release(Button::Left, at(5000)), None);
        assert!(buttons.press(Button::Confirm, at(6000)));
    }

    #[test]
    fn overlapping_thumbs_both_act() {
        let mut buttons = DeviceButtons::default();
        assert!(buttons.press(Button::Right, at(0)));
        assert!(!buttons.press(Button::Confirm, at(200)));
        assert_eq!(
            buttons.release(Button::Right, at(300)),
            Some(Button::Confirm)
        );
        assert!(!buttons.press(Button::Back, at(400)));
        assert_eq!(buttons.release(Button::Confirm, at(600)), None);
    }

    #[test]
    fn a_held_button_repeats_until_another_is_pressed() {
        let mut buttons = DeviceButtons::default();
        buttons.press(Button::Right, at(0));
        assert_eq!(buttons.due(at(5000)), None);
        buttons.repeat();
        assert_eq!(buttons.due(at(399)), None);
        let short = Repeat {
            button: Button::Right,
            long: false,
        };
        assert_eq!(buttons.due(at(520)), Some(short));
        assert_eq!(buttons.due(at(520)), Some(short));
        assert_eq!(buttons.due(at(520)), None);
        while let Some(repeat) = buttons.due(at(3000)) {
            assert_eq!(repeat.button, Button::Right);
        }
        assert_eq!(
            buttons.due(at(3100)),
            Some(Repeat {
                button: Button::Right,
                long: true
            })
        );
        buttons.press(Button::Up, at(3200));
        assert_eq!(buttons.due(at(9000)), None);
    }

    #[test]
    fn a_stuck_button_silences_only_its_own_controller() {
        let (sofa, hand) = (Device::Controller(0), Device::Controller(1));
        let mut buttons = Buttons::default();
        assert!(buttons.press(sofa, Button::Back, at(0)));
        assert!(buttons.press(hand, Button::Back, at(1000)));
        assert_eq!(buttons.release(hand, Button::Back, at(1100)), None);
        assert!(!buttons.press(sofa, Button::Confirm, at(2000)));
    }

    #[test]
    fn a_press_on_another_controller_ends_the_repeats() {
        let (sofa, hand) = (Device::Controller(0), Device::Controller(1));
        let mut buttons = Buttons::default();
        buttons.press(sofa, Button::Right, at(0));
        buttons.repeat(sofa);
        assert!(buttons.due(at(500)).is_some());
        buttons.press(hand, Button::Left, at(600));
        assert_eq!(buttons.due(at(5000)), None);
    }
}
