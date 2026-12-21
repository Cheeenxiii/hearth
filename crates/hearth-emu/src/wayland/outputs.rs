//! The outputs the compositor has and the one the game is shown on.

use std::collections::BTreeMap;

use crate::video::{OutputGeometry, Screen};

/// What the compositor said about its outputs, keyed by the registry name of
/// each, which stays the same while the others come and go.
#[derive(Debug, Default)]
pub struct Outputs {
    geometry: BTreeMap<u32, OutputGeometry>,
    /// The output the toplevel's surface entered, if the compositor said.
    entered: Option<u32>,
    /// The screen last reported, once the game has entered an output.
    reported: Option<Screen>,
}

impl Outputs {
    /// The output the game is shown on: the one its surface entered or, when
    /// the compositor has not said, the only one there is.
    pub fn screen(&self) -> Screen {
        let output = match (self.entered, self.only()) {
            (Some(name), _) => self.geometry.get(&name),
            (None, only) => only,
        };
        output.map_or(Screen::UNKNOWN, Screen::from_output)
    }

    fn only(&self) -> Option<&OutputGeometry> {
        match self.geometry.len() {
            1 => self.geometry.values().next(),
            _ => None,
        }
    }

    pub fn add(&mut self, name: u32) {
        self.geometry.insert(name, OutputGeometry::default());
    }

    pub fn geometry_mut(&mut self, name: u32) -> Option<&mut OutputGeometry> {
        self.geometry.get_mut(&name)
    }

    /// The surface entered `output`, which is `None` when it is not one this
    /// client bound. Always reported: it is how the game learns it is placed.
    pub fn enter(&mut self, output: Option<u32>) -> Screen {
        self.entered = output;
        let screen = self.screen();
        self.reported = Some(screen);
        screen
    }

    /// The surface left `name`. Returns the screen when it is no longer the
    /// one last reported.
    pub fn leave(&mut self, name: u32) -> Option<Screen> {
        if self.entered == Some(name) {
            self.entered = None;
        }
        self.changed()
    }

    /// `name` is gone. Returns the screen when it is no longer the one last
    /// reported.
    pub fn remove(&mut self, name: u32) -> Option<Screen> {
        self.geometry.remove(&name);
        if self.entered == Some(name) {
            self.entered = None;
        }
        self.changed()
    }

    /// Returns the screen if it is no longer the one last reported. Nothing
    /// is reported before the game has entered an output.
    pub fn changed(&mut self) -> Option<Screen> {
        let screen = self.screen();
        self.reported
            .filter(|reported| *reported != screen)
            .map(|_| {
                self.reported = Some(screen);
                screen
            })
    }
}

#[cfg(test)]
mod tests {
    use wayland_client::protocol::wl_output::Subpixel;

    use super::*;

    const BUILT_IN: u32 = 1;
    const EXTERNAL: u32 = 2;

    fn geometry(connector: &str) -> OutputGeometry {
        OutputGeometry {
            name: Some(connector.to_owned()),
            subpixel: Some(Subpixel::HorizontalRgb),
            transform: None,
        }
    }

    fn built_in() -> Screen {
        Screen::from_output(&geometry("eDP-1"))
    }

    fn external() -> Screen {
        Screen::from_output(&geometry("HDMI-A-1"))
    }

    fn two_outputs() -> Outputs {
        let mut outputs = Outputs::default();
        for (name, connector) in [(BUILT_IN, "eDP-1"), (EXTERNAL, "HDMI-A-1")] {
            outputs.add(name);
            if let Some(output) = outputs.geometry_mut(name) {
                *output = geometry(connector);
            }
        }
        outputs
    }

    #[test]
    fn nothing_is_known_before_an_output_appears() {
        assert_eq!(Outputs::default().screen(), Screen::UNKNOWN);
    }

    #[test]
    fn the_only_output_is_the_screen_until_the_game_enters_one() {
        let mut outputs = Outputs::default();
        outputs.add(BUILT_IN);
        if let Some(output) = outputs.geometry_mut(BUILT_IN) {
            *output = geometry("eDP-1");
        }
        assert_eq!(outputs.screen(), built_in());
        outputs.add(EXTERNAL);
        assert_eq!(outputs.screen(), Screen::UNKNOWN);
    }

    #[test]
    fn the_screen_is_the_output_the_game_entered() {
        let mut outputs = two_outputs();
        assert_eq!(outputs.enter(Some(BUILT_IN)), built_in());
        assert_eq!(outputs.enter(Some(EXTERNAL)), external());
        assert_eq!(outputs.screen(), external());
    }

    #[test]
    fn an_output_that_is_not_bound_is_an_unknown_screen() {
        assert_eq!(two_outputs().enter(None), Screen::UNKNOWN);
    }

    #[test]
    fn leaving_the_output_the_game_entered_falls_back() {
        let mut outputs = two_outputs();
        outputs.enter(Some(EXTERNAL));
        assert_eq!(outputs.leave(EXTERNAL), Some(Screen::UNKNOWN));
        assert_eq!(outputs.screen(), Screen::UNKNOWN);
    }

    #[test]
    fn a_move_reports_the_new_screen_once() {
        let mut outputs = two_outputs();
        outputs.enter(Some(BUILT_IN));
        assert_eq!(outputs.enter(Some(EXTERNAL)), external());
        // The compositor leaves the old output after entering the new one.
        assert_eq!(outputs.leave(BUILT_IN), None);
    }

    #[test]
    fn leaving_another_output_changes_nothing() {
        let mut outputs = two_outputs();
        outputs.enter(Some(EXTERNAL));
        assert_eq!(outputs.leave(BUILT_IN), None);
    }

    #[test]
    fn removing_the_output_the_game_is_on_leaves_the_other_one_identified() {
        let mut outputs = two_outputs();
        outputs.enter(Some(EXTERNAL));
        // The only output left is the screen, and it is still the same one.
        assert_eq!(outputs.remove(EXTERNAL), Some(built_in()));
        assert_eq!(outputs.enter(Some(BUILT_IN)), built_in());
    }

    #[test]
    fn removing_another_output_changes_nothing() {
        let mut outputs = two_outputs();
        outputs.enter(Some(BUILT_IN));
        assert_eq!(outputs.remove(EXTERNAL), None);
        assert_eq!(outputs.screen(), built_in());
    }

    #[test]
    fn nothing_is_reported_before_the_game_enters_an_output() {
        let mut outputs = two_outputs();
        assert_eq!(outputs.remove(EXTERNAL), None);
        assert_eq!(outputs.changed(), None);
    }

    #[test]
    fn a_new_geometry_of_the_output_the_game_is_on_is_reported() {
        let mut outputs = two_outputs();
        outputs.enter(Some(BUILT_IN));
        assert_eq!(outputs.changed(), None);
        if let Some(output) = outputs.geometry_mut(BUILT_IN) {
            output.subpixel = Some(Subpixel::HorizontalBgr);
        }
        assert!(outputs.changed().is_some());
        assert_eq!(outputs.changed(), None);
    }
}
