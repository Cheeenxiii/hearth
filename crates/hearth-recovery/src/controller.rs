//! Carries the state machine to the views and the system.

use std::pin::Pin;

use async_channel::Sender;
use cxx::UniquePtr;
use cxx_qt::CxxQtType;
use hearth_design::bridge::{ButtonLabels, Direction};
use hearth_shell_client::Button;
use tracing::{error, info};

use crate::bridge::controller::{RecoveryController, RecoverySetup, new_recovery_controller};
use crate::state::{self, Answer, Effect, Input, Recovery, Row, Scene};
use crate::system::Command;

pub struct RecoveryControllerRust {
    recovery: Recovery,
    commands: Sender<Command>,
    pub(crate) shown: bool,
    pub(crate) shutting_down: bool,
    pub(crate) row: i32,
    pub(crate) confirming: bool,
    pub(crate) answer: i32,
    pub(crate) pending: bool,
    pub(crate) button_labels: ButtonLabels,
    pub(crate) confirms_right: bool,
}

impl cxx_qt::Constructor<(RecoverySetup,)> for RecoveryController {
    type NewArguments = (RecoverySetup,);
    type BaseArguments = ();
    type InitializeArguments = ();

    fn route_arguments(
        arguments: (RecoverySetup,),
    ) -> (
        Self::NewArguments,
        Self::BaseArguments,
        Self::InitializeArguments,
    ) {
        (arguments, (), ())
    }

    fn new((setup,): (RecoverySetup,)) -> RecoveryControllerRust {
        *setup.state
    }
}

impl RecoveryController {
    pub fn create(commands: Sender<Command>) -> UniquePtr<Self> {
        new_recovery_controller(RecoverySetup {
            state: Box::new(RecoveryControllerRust {
                recovery: Recovery::default(),
                commands,
                shown: false,
                shutting_down: false,
                row: 0,
                confirming: false,
                answer: 0,
                pending: false,
                button_labels: ButtonLabels::Position,
                confirms_right: false,
            }),
        })
    }

    pub(crate) fn press(self: Pin<&mut Self>, button: Button, _controller: i64) {
        self.handle(Input::Pressed(match button {
            Button::Accept => state::Button::Accept,
            Button::Back => state::Button::Back,
            Button::Up => state::Button::Up,
            Button::Down => state::Button::Down,
            Button::Left => state::Button::Left,
            Button::Right => state::Button::Right,
            Button::Home | Button::Quick => state::Button::Home,
            _ => return,
        }));
    }

    pub(crate) fn foreground(self: Pin<&mut Self>, game: bool) {
        self.handle(Input::Foreground { game });
    }

    pub(crate) fn hints(mut self: Pin<&mut Self>, labels: ButtonLabels, confirms_right: bool) {
        self.as_mut().set_button_labels(labels);
        self.set_confirms_right(confirms_right);
    }

    pub(crate) fn drawn(self: Pin<&mut Self>) {
        if self.rust().recovery.scene == Scene::Failure {
            info!("failure screen shown");
        }
    }

    pub fn handle(mut self: Pin<&mut Self>, input: Input) {
        let before = self.rust().recovery;
        let effects = self.as_mut().rust_mut().recovery.handle(input);
        let recovery = self.rust().recovery;
        if recovery.scene != before.scene {
            info!(scene = ?recovery.scene, "scene");
        }
        // Before the focus moves: the element that acts is the focused one.
        for effect in effects {
            match effect {
                Effect::ResumeGame => self.command(Command::ResumeGame),
                Effect::StopGames => self.command(Command::StopGames),
                Effect::Restart => self.command(Command::Restart),
                Effect::Reset => self.command(Command::Reset),
                Effect::AllowShutdown => self.command(Command::AllowShutdown),
                Effect::DelayShutdown => self.command(Command::DelayShutdown),
                Effect::Press => self.as_mut().element_pressed(),
                Effect::Boundary(direction) => {
                    self.as_mut().boundary_reached(match direction {
                        Some(state::Direction::Up) => Direction::Up,
                        Some(state::Direction::Down) => Direction::Down,
                        Some(state::Direction::Left) => Direction::Left,
                        Some(state::Direction::Right) => Direction::Right,
                        None => Direction::InPlace,
                    });
                }
            }
        }
        self.publish(recovery);
    }

    fn publish(mut self: Pin<&mut Self>, recovery: Recovery) {
        let shown = matches!(recovery.scene, Scene::Failure | Scene::ShuttingDown);
        self.as_mut()
            .set_shutting_down(recovery.scene == Scene::ShuttingDown);
        self.as_mut().set_row(match recovery.row {
            Row::Restart => 0,
            Row::FactoryReset => 1,
        });
        // The dialog keeps its focus as it fades out.
        if let Some(answer) = recovery.dialog {
            self.as_mut().set_answer(match answer {
                Answer::Cancel => 0,
                Answer::Erase => 1,
            });
        }
        self.as_mut().set_confirming(recovery.dialog.is_some());
        self.as_mut().set_pending(recovery.pending);
        if shown && !self.rust().shown {
            self.as_mut().show_requested();
        }
        self.set_shown(shown);
    }

    fn command(&self, command: Command) {
        if self.rust().commands.try_send(command).is_err() {
            error!(?command, "nothing serves the commands");
        }
    }
}
