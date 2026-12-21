//! The shell's stable journal lines, which the level 3 scenarios wait for
//! (`ARCHITECTURE.md`, "Shell contract"). The controller derives them from
//! what one input changed in the state and the effects it returned; the
//! state machine knows nothing of them.

use tracing::{error, info};

use crate::library::Library;
use crate::state::{Effect, Screen, Shell};

/// A transition the scenarios observe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Milestone {
    /// The compositor reports home as the foreground, at startup or after
    /// a game was in front.
    HomeShown,
    /// The started game is brought to the front for the first time, its
    /// first toplevel mapped.
    GameLaunched { game: usize },
    /// The suspended game resumes in front, back from home or from the
    /// HOME menu.
    GameResumed { game: usize },
}

/// What the milestones depend on, taken before and after an input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moment {
    pub home_in_front: bool,
    pub playing: bool,
    pub game: Option<usize>,
}

impl Moment {
    pub fn of(shell: &Shell) -> Self {
        Self {
            home_in_front: shell.home_in_front(),
            playing: shell.screen() == &Screen::Playing,
            game: shell.session_game(),
        }
    }
}

/// The milestones of one input, from the moments around it and the
/// effects it returned. A game is launched by the effects of its first
/// mapping, which ask for it in front; a game adopted after a shell
/// restart is shown without being asked for, and launches nothing.
pub fn milestones(before: &Moment, after: &Moment, effects: &[Effect]) -> Vec<Milestone> {
    let mut milestones = Vec::new();
    if after.home_in_front && !before.home_in_front {
        milestones.push(Milestone::HomeShown);
    }
    let asks_for_a_game = effects
        .iter()
        .any(|effect| matches!(effect, Effect::ShowGame { .. }));
    if let Some(game) = after.game {
        if asks_for_a_game && effects.contains(&Effect::GameShown) {
            milestones.push(Milestone::GameLaunched { game });
        }
        if after.playing && effects.contains(&Effect::ResumeGame) {
            milestones.push(Milestone::GameResumed { game });
        }
    }
    milestones
}

impl Milestone {
    /// Logs the milestone's line, with the id of the game it names.
    pub fn log(self, library: &Library) {
        match self {
            Self::HomeShown => info!("home shown"),
            Self::GameLaunched { game } => {
                if let Some(id) = game_id(library, game) {
                    info!(game = %id, "game launched");
                }
            }
            Self::GameResumed { game } => {
                if let Some(id) = game_id(library, game) {
                    info!(game = %id, "game resumed");
                }
            }
        }
    }
}

fn game_id(library: &Library, game: usize) -> Option<String> {
    let id = library.get(game).map(|title| title.id.to_string());
    if id.is_none() {
        error!(game, "no such title to log");
    }
    id
}

#[cfg(test)]
mod tests {
    use hearth_games::InvalidGameId;

    use super::*;
    use crate::library::tests::library;
    use crate::state::{Action, Input};

    const UNIT: &str = "hearth-game-1.service";

    fn moment(home_in_front: bool, playing: bool, game: Option<usize>) -> Moment {
        Moment {
            home_in_front,
            playing,
            game,
        }
    }

    fn show(instance: &str) -> Effect {
        Effect::ShowGame {
            instance: instance.into(),
        }
    }

    #[test]
    fn home_is_shown_when_it_comes_to_the_front() {
        let game = moment(false, true, Some(0));
        let home = moment(true, false, Some(0));
        assert_eq!(
            milestones(&game, &home, &[]),
            [Milestone::HomeShown],
            "from a game, or from no foreground at startup"
        );
        assert_eq!(
            milestones(&home, &home, &[]),
            [],
            "home was already in front"
        );
    }

    #[test]
    fn a_game_launches_when_its_first_mapping_asks_for_it() {
        let launching = moment(true, false, Some(2));
        let playing = moment(true, true, Some(2));
        assert_eq!(
            milestones(&launching, &playing, &[show(UNIT), Effect::GameShown]),
            [Milestone::GameLaunched { game: 2 }]
        );
        assert_eq!(
            milestones(
                &launching,
                &moment(true, false, Some(2)),
                &[show(UNIT), Effect::GameShown, Effect::PauseGame]
            ),
            [Milestone::GameLaunched { game: 2 }],
            "under the HOME menu, when HOME was pressed during the launch"
        );
        assert_eq!(
            milestones(
                &moment(false, false, None),
                &moment(false, true, Some(2)),
                &[Effect::GameShown]
            ),
            [],
            "a game adopted after a shell restart"
        );
    }

    #[test]
    fn a_game_resumes_when_it_plays_again() {
        let away = moment(true, false, Some(1));
        let playing = moment(false, true, Some(1));
        assert_eq!(
            milestones(&away, &playing, &[Effect::ResumeGame]),
            [Milestone::GameResumed { game: 1 }]
        );
        assert_eq!(
            milestones(&away, &moment(true, false, Some(1)), &[Effect::ResumeGame]),
            [],
            "an adopted game that was paused resumes before it shows"
        );
        assert_eq!(milestones(&away, &playing, &[show(UNIT)]), []);
    }

    /// Feeds inputs to a shell and collects the milestones, as the
    /// controller does.
    struct Observer {
        shell: Shell,
    }

    impl Observer {
        fn input(&mut self, input: Input) -> Vec<Milestone> {
            let before = Moment::of(&self.shell);
            let effects = self.shell.handle(0, input);
            milestones(&before, &Moment::of(&self.shell), &effects)
        }

        fn press(&mut self, action: Action) -> Vec<Milestone> {
            let mut milestones = self.input(Input::Pressed(action));
            milestones.extend(self.input(Input::Released(action)));
            milestones
        }
    }

    #[test]
    fn each_transition_has_its_line_once() -> Result<(), InvalidGameId> {
        let mut observer = Observer {
            shell: Shell::new(library(20)?),
        };
        assert_eq!(observer.input(Input::LibraryColumns(6)), []);
        assert_eq!(
            observer.input(Input::Foreground(None)),
            [Milestone::HomeShown]
        );
        assert_eq!(observer.input(Input::Foreground(None)), []);
        assert_eq!(observer.input(Input::Recovered(None)), []);

        // A on the Library tile, then on the first game.
        assert_eq!(observer.press(Action::Accept), []);
        assert_eq!(observer.press(Action::Accept), []);
        let started = Input::GameStarted {
            instance: UNIT.into(),
        };
        assert_eq!(observer.input(started), []);
        assert_eq!(
            observer.input(Input::GameMapped(UNIT.into())),
            [Milestone::GameLaunched { game: 0 }]
        );
        assert_eq!(observer.input(Input::Foreground(Some(UNIT.into()))), []);

        // HOME, then Resume.
        assert_eq!(observer.press(Action::Guide), []);
        assert_eq!(
            observer.press(Action::Back),
            [Milestone::GameResumed { game: 0 }]
        );

        // HOME, Home, then A on the suspended game.
        observer.press(Action::Guide);
        observer.press(Action::Down);
        assert_eq!(observer.press(Action::Accept), []);
        assert_eq!(
            observer.input(Input::Foreground(None)),
            [Milestone::HomeShown]
        );
        assert_eq!(observer.press(Action::Accept), []);
        assert_eq!(
            observer.input(Input::Foreground(Some(UNIT.into()))),
            [Milestone::GameResumed { game: 0 }]
        );
        Ok(())
    }
}
