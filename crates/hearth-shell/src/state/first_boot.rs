//! The first boot: six steps, one per screen, each recorded once left
//! (`docs/design/lifecycle.md`, "First boot").

use std::collections::BTreeSet;

use super::{ClockRow, Controllers, Direction, step_in};
use crate::language::Language;
use crate::settings::UiScale;

pub use crate::first_boot::Step;

/// An element of the step of the profile, in its order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum ProfileElement {
    Name,
    Picture,
    #[default]
    Next,
}

impl ProfileElement {
    pub const ALL: [Self; 3] = [Self::Name, Self::Picture, Self::Next];
}

/// A button of the last step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GamesButton {
    PrepareDrive,
    /// Shown while the drives hold new games.
    Import,
    Home,
}

impl GamesButton {
    /// Those that show with `games` new games on the drives.
    pub fn shown(games: usize) -> &'static [Self] {
        if games > 0 {
            &[Self::PrepareDrive, Self::Import, Self::Home]
        } else {
            &[Self::PrepareDrive, Self::Home]
        }
    }
}

/// The step that shows and where its focus is.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FirstBoot {
    step: Step,
    /// The furthest step completed, which going back does not undo.
    completed: Option<Step>,
    language: Language,
    /// The controller whose row is focused; none before the player moves or
    /// checks one, when it is the first.
    controller: Option<u32>,
    /// The controllers whose confirm button answered.
    responding: BTreeSet<u32>,
    pub(super) clock_row: ClockRow,
    ui_scale: UiScale,
    profile_element: ProfileElement,
    /// The button the player moved to; none before, when it is the one that
    /// goes on: Import while it shows, or else Home.
    games_button: Option<GamesButton>,
    /// Whether the help on preparing a drive shows over the last step.
    pub(super) help: bool,
}

impl FirstBoot {
    /// Starts at `step`, those before it completed.
    pub(super) fn new(step: Step, language: Language, ui_scale: UiScale) -> Self {
        Self {
            step,
            completed: step_in(&Step::ALL, Some(step), Direction::Up),
            language,
            controller: None,
            responding: BTreeSet::new(),
            clock_row: ClockRow::default(),
            ui_scale,
            profile_element: ProfileElement::default(),
            games_button: None,
            help: false,
        }
    }

    pub fn step(&self) -> Step {
        self.step
    }

    /// The focused language.
    pub fn language(&self) -> Language {
        self.language
    }

    /// The focused size.
    pub fn ui_scale(&self) -> UiScale {
        self.ui_scale
    }

    pub fn clock_row(&self) -> ClockRow {
        self.clock_row
    }

    /// The focused element of the step of the profile.
    pub fn profile_element(&self) -> ProfileElement {
        self.profile_element
    }

    /// The focused button of the last step, with `games` new games on the
    /// drives.
    pub fn games_button(&self, games: usize) -> GamesButton {
        let shown = GamesButton::shown(games);
        self.games_button
            .filter(|button| shown.contains(button))
            .unwrap_or(if games > 0 {
                GamesButton::Import
            } else {
                GamesButton::Home
            })
    }

    pub fn help(&self) -> bool {
        self.help
    }

    /// The controller whose row is focused, the first one when that of the
    /// last press is gone.
    pub fn controller(&self, controllers: &Controllers) -> Option<u32> {
        let ids = controllers.ids();
        self.controller
            .filter(|id| ids.contains(id))
            .or(ids.first().copied())
    }

    pub fn responds(&self, controller: u32) -> bool {
        self.responding.contains(&controller)
    }

    /// The step that shows is done; returns it the first time.
    pub(super) fn complete(&mut self) -> Option<Step> {
        if self.completed >= Some(self.step) {
            return None;
        }
        self.completed = Some(self.step);
        self.completed
    }

    /// Goes on to the step after, as if never seen. What led on keeps its
    /// focus for the way back.
    pub(super) fn enter_next(&mut self, step: Step, language: Language, ui_scale: UiScale) {
        self.step = step;
        self.focus_choices(language, ui_scale);
        match step {
            Step::Controller => {
                self.controller = None;
                self.responding.clear();
            }
            Step::DateAndTime => self.clock_row = ClockRow::default(),
            Step::Profile => self.profile_element = ProfileElement::default(),
            Step::Games => self.games_button = None,
            Step::Language | Step::InterfaceSize => {}
        }
    }

    /// Back to the step before, on its current value or on what led on from
    /// it, or as if never seen when the first boot started after it; false
    /// from the first.
    pub(super) fn back(&mut self, language: Language, ui_scale: UiScale) -> bool {
        let Some(step) = step_in(&Step::ALL, Some(self.step), Direction::Up) else {
            return false;
        };
        self.step = step;
        self.focus_choices(language, ui_scale);
        true
    }

    /// Focuses the current value of the steps that choose one.
    pub(super) fn focus_choices(&mut self, language: Language, ui_scale: UiScale) {
        self.language = language;
        self.ui_scale = ui_scale;
    }

    /// Up or down the rows of the step, with `games` new games on the drives;
    /// false at an end.
    pub(super) fn move_focus(
        &mut self,
        direction: Direction,
        controllers: &Controllers,
        games: usize,
    ) -> bool {
        match self.step {
            Step::Language => {
                let languages: Vec<_> = Language::all().collect();
                step_in(&languages, Some(self.language), direction)
                    .inspect(|&language| self.language = language)
                    .is_some()
            }
            Step::Controller => {
                let ids = controllers.ids();
                step_in(&ids, self.controller(controllers), direction)
                    .inspect(|&id| self.controller = Some(id))
                    .is_some()
            }
            Step::DateAndTime => step_in(&ClockRow::ALL, Some(self.clock_row), direction)
                .inspect(|&row| self.clock_row = row)
                .is_some(),
            Step::InterfaceSize => step_in(&UiScale::ALL, Some(self.ui_scale), direction)
                .inspect(|&scale| self.ui_scale = scale)
                .is_some(),
            Step::Profile => step_in(&ProfileElement::ALL, Some(self.profile_element), direction)
                .inspect(|&element| self.profile_element = element)
                .is_some(),
            Step::Games => {
                let shown = GamesButton::shown(games);
                step_in(shown, Some(self.games_button(games)), direction)
                    .inspect(|&button| self.games_button = Some(button))
                    .is_some()
            }
        }
    }

    /// A on the controller step: whether it goes on, pressed on a controller
    /// that is focused and has answered, or without any, on a keyboard.
    /// Otherwise the controller pressed answers and takes the focus.
    pub(super) fn check_controller(&mut self, controllers: &Controllers) -> bool {
        let focused = self.controller(controllers);
        let Some(pressed) = controllers.active().or(focused) else {
            return true;
        };
        if Some(pressed) == focused && self.responds(pressed) {
            return true;
        }
        self.responding.insert(pressed);
        self.controller = Some(pressed);
        false
    }
}
