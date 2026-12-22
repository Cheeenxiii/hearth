//! The outputs the compositor has and the one the game is shown on.

use std::collections::BTreeMap;

use crate::video::{OutputGeometry, Screen};

/// What the compositor said about its outputs, keyed by the registry name of
/// each, which stays the same while the others come and go. `P` is what keeps
/// an output bound: its `wl_output` proxy.
#[derive(Debug)]
pub struct Outputs<P> {
    outputs: BTreeMap<u32, Output<P>>,
    /// The output the toplevel's surface last entered, if the compositor said.
    /// The game stays on it until it enters another or this one goes away: a
    /// move sends `leave` of the old output before `enter` of the new one,
    /// and no screen lies between them.
    entered: Option<u32>,
    /// The screen last reported, once the game has entered an output.
    reported: Option<Screen>,
}

#[derive(Debug)]
struct Output<P> {
    proxy: P,
    geometry: OutputGeometry,
    /// Refreshes per second of the current mode, if it has a fixed rate.
    refresh_rate: Option<f64>,
}

impl<P> Default for Outputs<P> {
    fn default() -> Self {
        Outputs {
            outputs: BTreeMap::new(),
            entered: None,
            reported: None,
        }
    }
}

impl<P> Outputs<P> {
    /// The output the game is shown on: the one its surface entered or, when
    /// the compositor has not said, the only one there is.
    pub fn screen(&self) -> Screen {
        self.shown_on().map_or(Screen::UNKNOWN, |output| {
            Screen::from_output(&output.geometry)
        })
    }

    /// The refreshes per second of the output the game is shown on.
    pub fn refresh_rate(&self) -> Option<f64> {
        self.shown_on()?.refresh_rate
    }

    fn shown_on(&self) -> Option<&Output<P>> {
        match self.entered {
            Some(name) => self.outputs.get(&name),
            None => self.only(),
        }
    }

    fn only(&self) -> Option<&Output<P>> {
        match self.outputs.len() {
            1 => self.outputs.values().next(),
            _ => None,
        }
    }

    pub fn contains(&self, name: u32) -> bool {
        self.outputs.contains_key(&name)
    }

    pub fn add(&mut self, name: u32, proxy: P) {
        self.outputs.insert(
            name,
            Output {
                proxy,
                geometry: OutputGeometry::default(),
                refresh_rate: None,
            },
        );
    }

    pub fn geometry_mut(&mut self, name: u32) -> Option<&mut OutputGeometry> {
        self.outputs
            .get_mut(&name)
            .map(|output| &mut output.geometry)
    }

    /// The current mode of an output refreshes at `millihertz`; zero is no
    /// fixed rate.
    pub fn set_refresh(&mut self, name: u32, millihertz: i32) {
        if let Some(output) = self.outputs.get_mut(&name) {
            output.refresh_rate = (millihertz > 0).then(|| f64::from(millihertz) / 1000.0);
        }
    }

    /// The surface entered `output`, which is `None` when it is not one this
    /// client bound. The caller reports the screen, even one that is the same:
    /// it is how the game learns it is placed.
    pub fn enter(&mut self, output: Option<u32>) {
        self.entered = output;
        self.reported = Some(self.screen());
    }

    /// `name` is gone: returns what kept it bound. Whether the screen changed
    /// is told by [`Outputs::changed`].
    pub fn remove(&mut self, name: u32) -> Option<P> {
        if self.entered == Some(name) {
            self.entered = None;
        }
        self.outputs.remove(&name).map(|output| output.proxy)
    }

    /// Whether the screen is no longer the one last reported. Nothing is
    /// reported before the game has entered an output.
    pub fn changed(&mut self) -> bool {
        let screen = self.screen();
        let changed = self.reported.is_some_and(|reported| reported != screen);
        if changed {
            self.reported = Some(screen);
        }
        changed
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

    fn two_outputs() -> Outputs<()> {
        let mut outputs = Outputs::default();
        for (name, connector) in [(BUILT_IN, "eDP-1"), (EXTERNAL, "HDMI-A-1")] {
            outputs.add(name, ());
            if let Some(output) = outputs.geometry_mut(name) {
                *output = geometry(connector);
            }
        }
        outputs
    }

    #[test]
    fn nothing_is_known_before_an_output_appears() {
        assert_eq!(Outputs::<()>::default().screen(), Screen::UNKNOWN);
    }

    #[test]
    fn the_only_output_is_the_screen_until_the_game_enters_one() {
        let mut outputs = Outputs::default();
        outputs.add(BUILT_IN, ());
        if let Some(output) = outputs.geometry_mut(BUILT_IN) {
            *output = geometry("eDP-1");
        }
        assert_eq!(outputs.screen(), built_in());
        outputs.add(EXTERNAL, ());
        assert_eq!(outputs.screen(), Screen::UNKNOWN);
    }

    #[test]
    fn the_screen_is_the_output_the_game_entered() {
        let mut outputs = two_outputs();
        outputs.enter(Some(BUILT_IN));
        assert_eq!(outputs.screen(), built_in());
        outputs.enter(Some(EXTERNAL));
        assert_eq!(outputs.screen(), external());
    }

    #[test]
    fn an_output_that_is_not_bound_is_an_unknown_screen() {
        let mut outputs = two_outputs();
        outputs.enter(None);
        assert_eq!(outputs.screen(), Screen::UNKNOWN);
    }

    #[test]
    fn a_move_is_one_change_to_the_new_screen() {
        // The compositor enters the new output after the old one is left;
        // the `leave` changes nothing here.
        let mut outputs = two_outputs();
        outputs.enter(Some(BUILT_IN));
        outputs.enter(Some(EXTERNAL));
        assert_eq!(outputs.screen(), external());
        assert!(!outputs.changed());
    }

    #[test]
    fn an_unplug_falls_back_to_the_output_that_is_left() {
        let mut outputs = two_outputs();
        outputs.enter(Some(EXTERNAL));
        assert_eq!(outputs.screen(), external());
        assert!(outputs.remove(EXTERNAL).is_some());
        assert!(outputs.changed());
        assert_eq!(outputs.screen(), built_in());
        assert!(!outputs.changed());
    }

    #[test]
    fn removing_another_output_changes_nothing() {
        let mut outputs = two_outputs();
        outputs.enter(Some(BUILT_IN));
        assert!(outputs.remove(EXTERNAL).is_some());
        assert!(!outputs.changed());
        assert_eq!(outputs.screen(), built_in());
    }

    #[test]
    fn nothing_is_reported_before_the_game_enters_an_output() {
        let mut outputs = two_outputs();
        outputs.remove(EXTERNAL);
        assert!(!outputs.changed());
    }

    #[test]
    fn a_new_geometry_of_the_output_the_game_is_on_is_reported() {
        let mut outputs = two_outputs();
        outputs.enter(Some(BUILT_IN));
        assert!(!outputs.changed());
        if let Some(output) = outputs.geometry_mut(BUILT_IN) {
            output.subpixel = Some(Subpixel::HorizontalBgr);
        }
        assert!(outputs.changed());
        assert!(!outputs.changed());
    }

    #[test]
    fn the_refresh_rate_is_that_of_the_output_the_game_is_on() {
        let mut outputs = two_outputs();
        outputs.enter(Some(BUILT_IN));
        assert_eq!(outputs.refresh_rate(), None);
        outputs.set_refresh(BUILT_IN, 90_000);
        outputs.set_refresh(EXTERNAL, 59_940);
        assert_eq!(outputs.refresh_rate(), Some(90.0));
        outputs.enter(Some(EXTERNAL));
        assert_eq!(outputs.refresh_rate(), Some(59.94));
        outputs.set_refresh(EXTERNAL, 119_880);
        assert_eq!(outputs.refresh_rate(), Some(119.88));
        outputs.set_refresh(EXTERNAL, 0);
        assert_eq!(outputs.refresh_rate(), None);
    }
}
