//! The page that tests a controller: what its buttons and axes report
//! (`docs/design/content.md`, "Controller test").

use std::collections::BTreeSet;

use super::{Act, ControllerRow, Effect, NoticeKind, Place, Screen, Shell, Sleep, Subject};

/// How far, in percent, a stick or a trigger moves before it counts as use of
/// the console: one that trembles at rest would keep it awake.
const USED_FROM: i8 = 50;

/// A button of `hearth_controller_input_v1`, by its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TestButton {
    South,
    East,
    North,
    West,
    L1,
    R1,
    L3,
    R3,
    Select,
    Start,
    DpadUp,
    DpadDown,
    DpadLeft,
    DpadRight,
}

/// An axis of `hearth_controller_input_v1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestAxis {
    LeftX,
    LeftY,
    RightX,
    RightY,
    L2,
    R2,
}

/// An event of `hearth_controller_input_v1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestEvent {
    /// Whether the right button of the controller confirms, and not the bottom
    /// one, which then goes back.
    ConfirmsRight(bool),
    Button {
        button: TestButton,
        pressed: bool,
    },
    /// In percent.
    Axis {
        axis: TestAxis,
        value: i8,
    },
    /// The stream carries nothing more.
    Ended,
}

/// The controller tested, while its page is in front.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ControllerTest {
    controller: u32,
    confirms_right: bool,
    held: BTreeSet<TestButton>,
    axes: [i8; 6],
}

impl ControllerTest {
    fn new(controller: u32) -> Self {
        Self {
            controller,
            confirms_right: false,
            held: BTreeSet::new(),
            axes: [0; 6],
        }
    }

    pub fn holds(&self, button: TestButton) -> bool {
        self.held.contains(&button)
    }

    /// In percent: right and down are positive.
    pub fn axis(&self, axis: TestAxis) -> i8 {
        self.axes[axis as usize]
    }

    fn goes_back(&self, button: TestButton) -> bool {
        button
            == if self.confirms_right {
                TestButton::South
            } else {
                TestButton::East
            }
    }
}

impl Shell {
    /// What the controller tested reports; none while its page is closed or
    /// covered.
    pub fn controller_test(&self) -> Option<&ControllerTest> {
        self.test.as_ref()
    }

    /// The game that keeps the buttons from being tested, and whether it is
    /// closing.
    pub fn test_blocked_by(&self) -> Option<(usize, bool)> {
        let session = self.session.as_ref()?;
        Some((session.game, session.stopping.is_some()))
    }

    /// A on "Test buttons".
    pub(super) fn act_test_buttons(&mut self) -> Vec<Effect> {
        match self.test_blocked_by() {
            Some((game, true)) => self.notify(NoticeKind::GameClosing, Subject::Game(game)),
            Some((game, false)) => self.notify(NoticeKind::CloseToTest, Subject::Game(game)),
            None => {
                self.settings_screen.place = Place::ControllerTest;
                self.stop_repeat();
            }
        }
        Vec::new()
    }

    /// The button that goes back on the controller tested leaves the page. The
    /// others only show.
    pub(super) fn tested(&mut self, event: TestEvent) -> Vec<Effect> {
        let Some(test) = &mut self.test else {
            return Vec::new();
        };
        match event {
            TestEvent::ConfirmsRight(right) => test.confirms_right = right,
            TestEvent::Button { button, pressed } => {
                if pressed {
                    test.held.insert(button);
                } else {
                    test.held.remove(&button);
                }
                let leaves = pressed && test.goes_back(button);
                let unused = self.swallowed() || self.idle.activity(self.now_ms);
                if leaves && !unused {
                    return self.act(Act::Back, false);
                }
            }
            TestEvent::Axis { axis, value } => {
                test.axes[axis as usize] = value;
                if value.saturating_abs() >= USED_FROM {
                    self.idle.activity(self.now_ms);
                }
            }
            TestEvent::Ended => {
                // One that goes closes the page with its row.
                if self.controllers.is_connected(test.controller) && self.session.is_none() {
                    self.notify(NoticeKind::TestFailed, Subject::Console);
                }
                self.leave_test();
            }
        }
        Vec::new()
    }

    /// The test closes without the player asking for it.
    fn leave_test(&mut self) {
        self.settings_screen.place = Place::Controller(ControllerRow::Test);
        self.swallow_settings_accept();
    }

    /// The raw input is read while the page is in front, and no game is there
    /// to receive it too.
    pub(super) fn follow_test(&mut self) -> Vec<Effect> {
        let place = self.settings_screen.place();
        if place == Place::ControllerTest && self.session.is_some() {
            self.leave_test();
        }
        let in_front = self.screen == Screen::SETTINGS
            && self.settings_screen.place() == Place::ControllerTest
            && !self.system_layer_open()
            && !self.no_controller.is_open()
            && self.sleep != Sleep::Asleep;
        let wanted = self
            .focused_controller()
            .filter(|_| in_front)
            .map(|controller| controller.id);
        let tested = self.test.as_ref().map(|test| test.controller);
        if wanted == tested {
            return Vec::new();
        }
        self.test = wanted.map(ControllerTest::new);
        let stop = tested.map(|_| Effect::StopTest);
        let start = wanted.map(Effect::StartTest);
        stop.into_iter().chain(start).collect()
    }
}
