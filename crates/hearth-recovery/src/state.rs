//! What the failure screen shows, and what each input does to it. No Qt and
//! no system here: the effects are carried out by the caller.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

/// The buttons that mean something here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Accept,
    Back,
    Up,
    Down,
    Left,
    Right,
    /// Pressed or held, or the button of the quick menu.
    Home,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    /// What is in front, a game or home, as the compositor tells on bind and
    /// after each change.
    Foreground {
        game: bool,
    },
    Pressed(Button),
    /// No game runs any more, as far as one could be stopped.
    GamesStopped,
    /// The restart or the factory reset will not happen.
    RequestRefused,
    /// The console restarts or powers off.
    ShuttingDown,
    /// It does not after all.
    ShutdownCancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// Let the game in front go on, if the shell left it paused under its menu.
    ResumeGame,
    /// Stop every game, which lets its engine write its save.
    StopGames,
    Restart,
    /// Request the factory reset, which restarts the console.
    Reset,
    /// Let the restart or the power off go on.
    AllowShutdown,
    /// Hold the next one back until it is allowed.
    DelayShutdown,
    /// The focused element was pressed, and acts.
    Press,
    /// A press that had nowhere to go; no direction for a button that does
    /// nothing here.
    Boundary(Option<Direction>),
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Scene {
    /// Nothing of its own: the player may be playing.
    #[default]
    Hidden,
    /// Nothing yet: the game is being stopped.
    StoppingGame,
    /// The failure screen.
    Failure,
    /// The boot scene, until the console restarts or powers off.
    ShuttingDown,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    #[default]
    Restart,
    FactoryReset,
}

/// A button of the dialog that confirms the factory reset.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    #[default]
    Cancel,
    Erase,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Recovery {
    pub scene: Scene,
    pub row: Row,
    /// The focus in the dialog, while it is open.
    pub dialog: Option<Answer>,
    /// A request was sent, and holds the screen until its answer.
    pub pending: bool,
}

impl Recovery {
    pub fn handle(&mut self, input: Input) -> Vec<Effect> {
        match (input, self.scene) {
            (Input::Foreground { game: true }, Scene::Hidden) => vec![Effect::ResumeGame],
            (Input::Foreground { game: false }, Scene::Hidden) => {
                self.scene = Scene::Failure;
                // One may wait behind home.
                vec![Effect::StopGames]
            }
            (Input::Pressed(Button::Home), Scene::Hidden) => {
                self.scene = Scene::StoppingGame;
                vec![Effect::StopGames]
            }
            (Input::GamesStopped, Scene::StoppingGame) => {
                self.scene = Scene::Failure;
                Vec::new()
            }
            (Input::Pressed(button), Scene::Failure) if !self.pending => self.press(button),
            (Input::RequestRefused, Scene::Failure) => {
                self.pending = false;
                Vec::new()
            }
            (Input::ShuttingDown, Scene::Hidden | Scene::StoppingGame | Scene::Failure) => {
                self.scene = Scene::ShuttingDown;
                vec![Effect::StopGames]
            }
            (Input::GamesStopped, Scene::ShuttingDown) => vec![Effect::AllowShutdown],
            (Input::ShutdownCancelled, Scene::ShuttingDown) => {
                *self = Self {
                    scene: Scene::Failure,
                    ..Self::default()
                };
                vec![Effect::DelayShutdown]
            }
            _ => Vec::new(),
        }
    }

    fn press(&mut self, button: Button) -> Vec<Effect> {
        match (button, self.dialog, self.row) {
            (Button::Home, ..) => Vec::new(),
            (Button::Accept, None, Row::Restart) => self.request(Effect::Restart),
            (Button::Accept, None, Row::FactoryReset) => {
                self.dialog = Some(Answer::default());
                vec![Effect::Press]
            }
            (Button::Accept, Some(Answer::Erase), _) => self.request(Effect::Reset),
            (Button::Accept, Some(Answer::Cancel), _) => {
                self.dialog = None;
                vec![Effect::Press]
            }
            (Button::Back, Some(_), _) => {
                self.dialog = None;
                Vec::new()
            }
            (Button::Down, None, Row::Restart) => {
                self.row = Row::FactoryReset;
                Vec::new()
            }
            (Button::Up, None, Row::FactoryReset) => {
                self.row = Row::Restart;
                Vec::new()
            }
            (Button::Right, Some(Answer::Cancel), _) => {
                self.dialog = Some(Answer::Erase);
                Vec::new()
            }
            (Button::Left, Some(Answer::Erase), _) => {
                self.dialog = Some(Answer::Cancel);
                Vec::new()
            }
            (Button::Back, None, _) => vec![Effect::Boundary(None)],
            (Button::Up, ..) => vec![Effect::Boundary(Some(Direction::Up))],
            (Button::Down, ..) => vec![Effect::Boundary(Some(Direction::Down))],
            (Button::Left, ..) => vec![Effect::Boundary(Some(Direction::Left))],
            (Button::Right, ..) => vec![Effect::Boundary(Some(Direction::Right))],
        }
    }

    fn request(&mut self, request: Effect) -> Vec<Effect> {
        self.pending = true;
        vec![Effect::Press, request]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTHING: [Effect; 0] = [];

    /// The failure screen, as it comes up over home.
    fn failure() -> Recovery {
        let mut recovery = Recovery::default();
        let effects = recovery.handle(Input::Foreground { game: false });
        assert_eq!(effects, [Effect::StopGames]);
        assert_eq!(recovery.scene, Scene::Failure);
        recovery
    }

    fn press(recovery: &mut Recovery, button: Button) -> Vec<Effect> {
        recovery.handle(Input::Pressed(button))
    }

    #[test]
    fn a_game_is_played_on_until_home_is_pressed() {
        let mut recovery = Recovery::default();
        assert_eq!(
            recovery.handle(Input::Foreground { game: true }),
            [Effect::ResumeGame]
        );
        for button in [Button::Accept, Button::Back, Button::Down] {
            assert_eq!(press(&mut recovery, button), NOTHING);
        }
        assert_eq!(recovery, Recovery::default());
        assert_eq!(press(&mut recovery, Button::Home), [Effect::StopGames]);
        assert_eq!(press(&mut recovery, Button::Home), NOTHING);
        assert_eq!(recovery.handle(Input::Foreground { game: false }), NOTHING);
        assert_eq!(recovery.scene, Scene::StoppingGame);
        recovery.handle(Input::GamesStopped);
        assert_eq!(recovery.scene, Scene::Failure);
    }

    #[test]
    fn the_end_of_the_game_brings_the_screen() {
        let mut recovery = Recovery::default();
        recovery.handle(Input::Foreground { game: true });
        recovery.handle(Input::Foreground { game: false });
        assert_eq!(recovery.scene, Scene::Failure);
    }

    #[test]
    fn a_request_holds_the_screen_until_it_is_refused() {
        let mut recovery = failure();
        assert_eq!(
            press(&mut recovery, Button::Accept),
            [Effect::Press, Effect::Restart]
        );
        assert_eq!(press(&mut recovery, Button::Accept), NOTHING);
        assert_eq!(press(&mut recovery, Button::Down), NOTHING);
        recovery.handle(Input::RequestRefused);
        assert_eq!(recovery, failure());
    }

    #[test]
    fn pressing_a_again_and_again_erases_nothing() {
        let mut recovery = failure();
        press(&mut recovery, Button::Down);
        for _ in 0..8 {
            assert_eq!(press(&mut recovery, Button::Accept), [Effect::Press]);
        }
    }

    #[test]
    fn the_reset_is_confirmed_on_erase() {
        let mut recovery = failure();
        press(&mut recovery, Button::Down);
        press(&mut recovery, Button::Accept);
        assert_eq!(recovery.dialog, Some(Answer::Cancel));
        press(&mut recovery, Button::Back);
        assert_eq!((recovery.dialog, recovery.row), (None, Row::FactoryReset));
        press(&mut recovery, Button::Accept);
        press(&mut recovery, Button::Right);
        assert_eq!(
            press(&mut recovery, Button::Accept),
            [Effect::Press, Effect::Reset]
        );
        assert_eq!(press(&mut recovery, Button::Back), NOTHING);
        assert_eq!(recovery.dialog, Some(Answer::Erase));
        recovery.handle(Input::RequestRefused);
        assert_eq!(recovery.dialog, Some(Answer::Erase));
        press(&mut recovery, Button::Back);
        assert_eq!(recovery.dialog, None);
    }

    #[test]
    fn a_press_with_nowhere_to_go_is_answered() {
        let mut recovery = failure();
        for (button, direction) in [
            (Button::Up, Some(Direction::Up)),
            (Button::Left, Some(Direction::Left)),
            (Button::Right, Some(Direction::Right)),
            (Button::Back, None),
        ] {
            assert_eq!(press(&mut recovery, button), [Effect::Boundary(direction)]);
        }
        assert_eq!(press(&mut recovery, Button::Home), NOTHING);
        assert_eq!(recovery, failure());
    }

    #[test]
    fn a_shutdown_waits_for_the_games_and_covers_everything_until_it_is_cancelled() {
        let mut stopping = Recovery::default();
        press(&mut stopping, Button::Home);
        for mut recovery in [Recovery::default(), stopping, failure()] {
            assert_eq!(recovery.handle(Input::ShuttingDown), [Effect::StopGames]);
            assert_eq!(recovery.scene, Scene::ShuttingDown);
            assert_eq!(press(&mut recovery, Button::Accept), NOTHING);
            assert_eq!(recovery.handle(Input::ShuttingDown), NOTHING);
            assert_eq!(
                recovery.handle(Input::GamesStopped),
                [Effect::AllowShutdown]
            );
            assert_eq!(
                recovery.handle(Input::ShutdownCancelled),
                [Effect::DelayShutdown]
            );
            assert_eq!(recovery, failure());
        }
    }
}
