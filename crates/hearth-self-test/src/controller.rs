//! Carries the course of the tests to the views, the compositor and the file
//! of the outcomes.

use std::path::PathBuf;
use std::pin::Pin;
use std::time::Instant;

use cxx::UniquePtr;
use cxx_qt::CxxQtType;
use cxx_qt_lib::{QList, QStringList};
use hearth_design::bridge::{ButtonLabels, ControllerButton};
use hearth_design::sounds::Sound;
use hearth_shell_client::{Axis, Button};
use hearth_sounds::{Play, SoundSender};
use tracing::{error, info};

use crate::bridge::controller::{
    Screen, SelfTestController, SelfTestSetup, new_self_test_controller,
};
use crate::outcomes;
use crate::state::{CONTROLS, Control, Controller, Effect, Input, Scene, SelfTest, Verdict};
use crate::sticks::Stick;

/// The longest of the sounds, and how loud its loudest sample is on one
/// speaker, in decibels of full scale: louder than in the interface, for a
/// machine whose volume is not known.
const TEST_SOUND: Sound = Sound::Launch;
const TEST_PEAK_DB: f32 = -3.0;

pub struct SelfTestControllerRust {
    test: SelfTest,
    started: Instant,
    sounds: SoundSender,
    outcomes: PathBuf,
    pub(crate) screen: Screen,
    pub(crate) answer: i32,
    pub(crate) control: ControllerButton,
    pub(crate) right_stick: bool,
    pub(crate) any_connected: bool,
    pub(crate) again: bool,
    pub(crate) step: i32,
    pub(crate) steps: i32,
    pub(crate) seconds_left: i32,
    pub(crate) not_passed: i32,
    pub(crate) button_labels: ButtonLabels,
    pub(crate) confirms_right: bool,
}

impl cxx_qt::Constructor<(SelfTestSetup,)> for SelfTestController {
    type NewArguments = (SelfTestSetup,);
    type BaseArguments = ();
    type InitializeArguments = ();

    fn route_arguments(
        arguments: (SelfTestSetup,),
    ) -> (
        Self::NewArguments,
        Self::BaseArguments,
        Self::InitializeArguments,
    ) {
        (arguments, (), ())
    }

    fn new((setup,): (SelfTestSetup,)) -> SelfTestControllerRust {
        *setup.state
    }
}

impl SelfTestController {
    /// `outcomes` is the file that they are written to.
    pub fn create(outcomes: PathBuf, sounds: SoundSender) -> UniquePtr<Self> {
        new_self_test_controller(SelfTestSetup {
            state: Box::new(SelfTestControllerRust {
                test: SelfTest::default(),
                started: Instant::now(),
                sounds,
                outcomes,
                screen: Screen::Welcome,
                answer: 0,
                control: ControllerButton::BottomButton,
                right_stick: false,
                any_connected: false,
                again: false,
                step: 0,
                steps: 0,
                seconds_left: 0,
                not_passed: 0,
                button_labels: ButtonLabels::Position,
                confirms_right: false,
            }),
        })
    }

    pub(crate) fn press(self: Pin<&mut Self>, button: Button, controller: i64) {
        self.handle(Input::Pressed {
            button,
            // Negative for a keyboard.
            controller: controller.try_into().ok(),
        });
    }

    /// Home, on bind: no game runs before the tests.
    pub(crate) fn foreground(self: Pin<&mut Self>, _game: bool) {
        self.show_requested();
    }

    pub(crate) fn hints(mut self: Pin<&mut Self>, labels: ButtonLabels, confirms_right: bool) {
        self.as_mut().set_button_labels(labels);
        self.set_confirms_right(confirms_right);
    }

    pub(crate) fn drawn(self: Pin<&mut Self>) {
        info!("first test shown");
    }

    pub(crate) fn controllers(
        self: Pin<&mut Self>,
        ids: &QList<u32>,
        names: &QStringList,
        vibrating: &QList<u32>,
    ) {
        let controllers = ids.iter().zip(names.iter()).map(|(&id, name)| Controller {
            id,
            name: name.to_string(),
            vibrates: vibrating.contains(&id),
        });
        self.handle(Input::Controllers(controllers.collect()));
    }

    pub(crate) fn input_started(self: Pin<&mut Self>) {
        self.handle(Input::Started);
    }

    pub(crate) fn raw_press(self: Pin<&mut Self>, button: ControllerButton) {
        self.handle(Input::RawPress(button));
    }

    pub(crate) fn raw_axis(self: Pin<&mut Self>, axis: Axis, value: f64) {
        self.handle(Input::RawAxis(axis, value));
    }

    pub fn handle(mut self: Pin<&mut Self>, input: Input) {
        let now = self.rust().started.elapsed();
        let effects = self.as_mut().rust_mut().test.handle(now, input);
        for effect in effects {
            match effect {
                Effect::Judged(place) => {
                    info!(outcome = ?self.rust().test.report().outcomes[place], "tested");
                    self.write();
                }
                Effect::Finished => {
                    info!("the tests are over");
                    self.write();
                }
                Effect::Sound { right } => {
                    let play = Play::on_one_side(TEST_SOUND, right, TEST_PEAK_DB);
                    if self.rust().sounds.send(play).is_err() {
                        error!("nothing plays the sounds");
                    }
                }
                Effect::StartInput(id) => self.as_mut().input_requested(id),
                Effect::Vibrate(id) => self.as_mut().vibration_requested(id),
                Effect::StopInput => self.as_mut().input_not_needed(),
                Effect::Leave => self.as_mut().leave_requested(),
                Effect::Press => self.as_mut().element_pressed(),
                Effect::Boundary(direction) => self.as_mut().boundary_reached(direction),
            }
        }
        self.publish();
    }

    fn write(&self) {
        let state = self.rust();
        if let Err(error) = outcomes::write(&state.outcomes, state.test.report()) {
            error!(%error, "cannot write the outcomes");
        }
    }

    fn publish(mut self: Pin<&mut Self>) {
        let test = &self.rust().test;
        let left = i32::try_from(test.left().as_secs()).unwrap_or(i32::MAX);
        let not_passed = test
            .report()
            .outcomes
            .iter()
            .filter(|outcome| matches!(outcome.verdict, Verdict::Failed | Verdict::Blocked))
            .count();
        let any_connected = test.any_connected();
        let (scene, answer, again) = (test.scene, test.answer, test.again);
        self.as_mut().set_seconds_left(left);
        self.as_mut().set_not_passed(count(not_passed));
        self.as_mut().set_answer(count(answer));
        self.as_mut().set_any_connected(any_connected);
        self.as_mut().set_again(again);
        let screen = match scene {
            Scene::Welcome => Screen::Welcome,
            Scene::Picture => Screen::Picture,
            Scene::Sound { right } => {
                self.as_mut().set_step(1 + i32::from(right));
                self.as_mut().set_steps(2);
                Screen::Sound
            }
            Scene::Vibration => Screen::Vibration,
            Scene::NoController(_) => Screen::NoController,
            Scene::Control(place) => {
                self.as_mut().set_step(count(place + 1));
                self.as_mut().set_steps(count(CONTROLS.len()));
                match CONTROLS[place] {
                    Control::Button(button) => {
                        self.as_mut().set_control(button);
                        Screen::PressControl
                    }
                    Control::Stick(stick) => {
                        self.as_mut().set_right_stick(stick == Stick::Right);
                        Screen::TurnStick
                    }
                }
            }
            Scene::End => Screen::End,
            Scene::Leaving => Screen::Leaving,
        };
        self.set_screen(screen);
    }
}

/// For the views, whose numbers are signed.
fn count(number: usize) -> i32 {
    i32::try_from(number).unwrap_or(i32::MAX)
}
