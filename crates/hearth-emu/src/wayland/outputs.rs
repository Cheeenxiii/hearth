//! The outputs the compositor has and the one each screen of the game is shown
//! on.

use std::collections::BTreeMap;

use crate::video::{OutputGeometry, Screen};

/// What the compositor said about its outputs, keyed by the registry name of
/// each, which stays the same while the others come and go. `P` is what keeps
/// an output bound: its `wl_output` proxy.
#[derive(Debug)]
pub struct Outputs<P> {
    outputs: BTreeMap<u32, Output<P>>,
    /// Where each toplevel of the game is, by its screen.
    toplevels: Vec<Toplevel>,
}

#[derive(Clone, Copy, Debug, Default)]
struct Toplevel {
    /// The output the toplevel's surface last entered, if the compositor said.
    /// It stays on it until it enters another or this one goes away: a move
    /// sends `leave` of the old output before `enter` of the new one, and no
    /// screen lies between them.
    entered: Option<u32>,
    /// The screen last reported, once the toplevel has entered an output.
    reported: Option<Screen>,
}

#[derive(Debug)]
struct Output<P> {
    proxy: P,
    geometry: OutputGeometry,
    /// Refreshes per second of the current mode, if it has a fixed rate.
    refresh_rate: Option<f64>,
}

impl<P> Outputs<P> {
    /// For a game of `toplevels` toplevels.
    pub fn new(toplevels: usize) -> Outputs<P> {
        Outputs {
            outputs: BTreeMap::new(),
            toplevels: vec![Toplevel::default(); toplevels],
        }
    }

    /// The output `toplevel` is shown on: the one its surface entered or, when
    /// the compositor has not said, the only one there is.
    pub fn screen(&self, toplevel: usize) -> Screen {
        self.shown_on(toplevel).map_or(Screen::UNKNOWN, |output| {
            Screen::from_output(&output.geometry)
        })
    }

    /// The refreshes per second of the output `toplevel` is shown on.
    pub fn refresh_rate(&self, toplevel: usize) -> Option<f64> {
        self.shown_on(toplevel)?.refresh_rate
    }

    fn shown_on(&self, toplevel: usize) -> Option<&Output<P>> {
        match self.toplevels[toplevel].entered {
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

    /// The surface of `toplevel` entered `output`, which is `None` when it is
    /// not one this client bound. The caller reports the screen, even one that
    /// is the same: it is how the game learns it is placed.
    pub fn enter(&mut self, toplevel: usize, output: Option<u32>) {
        self.toplevels[toplevel].entered = output;
        self.toplevels[toplevel].reported = Some(self.screen(toplevel));
    }

    /// Whether the compositor has placed every toplevel on an output.
    pub fn placed(&self) -> bool {
        self.toplevels
            .iter()
            .all(|toplevel| toplevel.reported.is_some())
    }

    /// `name` is gone: returns what kept it bound. Whether the screen changed
    /// is told by [`Outputs::changed`].
    pub fn remove(&mut self, name: u32) -> Option<P> {
        for toplevel in &mut self.toplevels {
            if toplevel.entered == Some(name) {
                toplevel.entered = None;
            }
        }
        self.outputs.remove(&name).map(|output| output.proxy)
    }

    /// Whether the screen of a toplevel is no longer the one last reported.
    /// Nothing is reported before the toplevel has entered an output.
    pub fn changed(&mut self) -> bool {
        let mut changed = false;
        for toplevel in 0..self.toplevels.len() {
            let screen = self.screen(toplevel);
            let reported = &mut self.toplevels[toplevel].reported;
            if reported.is_some_and(|reported| reported != screen) {
                *reported = Some(screen);
                changed = true;
            }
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
        let mut outputs = Outputs::new(1);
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
        assert_eq!(Outputs::<()>::new(1).screen(0), Screen::UNKNOWN);
    }

    #[test]
    fn the_only_output_is_the_screen_until_the_game_enters_one() {
        let mut outputs = Outputs::new(1);
        outputs.add(BUILT_IN, ());
        if let Some(output) = outputs.geometry_mut(BUILT_IN) {
            *output = geometry("eDP-1");
        }
        assert_eq!(outputs.screen(0), built_in());
        outputs.add(EXTERNAL, ());
        assert_eq!(outputs.screen(0), Screen::UNKNOWN);
    }

    #[test]
    fn the_screen_is_the_output_the_game_entered() {
        let mut outputs = two_outputs();
        outputs.enter(0, Some(BUILT_IN));
        assert_eq!(outputs.screen(0), built_in());
        outputs.enter(0, Some(EXTERNAL));
        assert_eq!(outputs.screen(0), external());
    }

    #[test]
    fn an_output_that_is_not_bound_is_an_unknown_screen() {
        let mut outputs = two_outputs();
        outputs.enter(0, None);
        assert_eq!(outputs.screen(0), Screen::UNKNOWN);
    }

    #[test]
    fn a_move_is_one_change_to_the_new_screen() {
        // The compositor enters the new output after the old one is left;
        // the `leave` changes nothing here.
        let mut outputs = two_outputs();
        outputs.enter(0, Some(BUILT_IN));
        outputs.enter(0, Some(EXTERNAL));
        assert_eq!(outputs.screen(0), external());
        assert!(!outputs.changed());
    }

    #[test]
    fn an_unplug_falls_back_to_the_output_that_is_left() {
        let mut outputs = two_outputs();
        outputs.enter(0, Some(EXTERNAL));
        assert_eq!(outputs.screen(0), external());
        assert!(outputs.remove(EXTERNAL).is_some());
        assert!(outputs.changed());
        assert_eq!(outputs.screen(0), built_in());
        assert!(!outputs.changed());
    }

    #[test]
    fn removing_another_output_changes_nothing() {
        let mut outputs = two_outputs();
        outputs.enter(0, Some(BUILT_IN));
        assert!(outputs.remove(EXTERNAL).is_some());
        assert!(!outputs.changed());
        assert_eq!(outputs.screen(0), built_in());
    }

    #[test]
    fn two_toplevels_are_each_on_their_own_output() {
        let mut outputs = Outputs::<()>::new(2);
        for (name, connector) in [(BUILT_IN, "eDP-1"), (EXTERNAL, "HDMI-A-1")] {
            outputs.add(name, ());
            if let Some(output) = outputs.geometry_mut(name) {
                *output = geometry(connector);
            }
        }
        outputs.set_refresh(BUILT_IN, 90_000);
        outputs.set_refresh(EXTERNAL, 59_940);
        outputs.enter(1, Some(EXTERNAL));
        assert!(!outputs.placed());
        outputs.enter(0, Some(BUILT_IN));
        assert!(outputs.placed());
        assert_eq!(outputs.screen(0), built_in());
        assert_eq!(outputs.screen(1), external());
        assert_eq!(outputs.refresh_rate(0), Some(90.0));
        assert_eq!(outputs.refresh_rate(1), Some(59.94));
        assert!(outputs.remove(EXTERNAL).is_some());
        assert!(outputs.changed());
        assert_eq!(outputs.screen(1), built_in());
        assert_eq!(outputs.refresh_rate(1), Some(90.0));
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
        outputs.enter(0, Some(BUILT_IN));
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
        outputs.enter(0, Some(BUILT_IN));
        assert_eq!(outputs.refresh_rate(0), None);
        outputs.set_refresh(BUILT_IN, 90_000);
        outputs.set_refresh(EXTERNAL, 59_940);
        assert_eq!(outputs.refresh_rate(0), Some(90.0));
        outputs.enter(0, Some(EXTERNAL));
        assert_eq!(outputs.refresh_rate(0), Some(59.94));
        outputs.set_refresh(EXTERNAL, 119_880);
        assert_eq!(outputs.refresh_rate(0), Some(119.88));
        outputs.set_refresh(EXTERNAL, 0);
        assert_eq!(outputs.refresh_rate(0), None);
    }
}
