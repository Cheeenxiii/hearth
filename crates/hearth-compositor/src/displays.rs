//! The connected displays and which of them are enabled (ADR 0026).
//!
//! A display is a connector with something plugged into it. It becomes an
//! output, with a `wl_output`, only while it is enabled. The shell decides
//! which displays are enabled and which one is primary once it has taken the
//! output policy; until then the compositor applies the default of
//! `Displays::settled`. Whoever decides, one connected display is always
//! enabled and primary, as long as the backend can light one.

use smithay::output::Output;

use crate::shell_protocol;
use crate::state::{Hearth, State};

/// Identifies a connected display: never 0, never used again.
pub type DisplayId = u32;

/// The connector types that carry a machine's own panel, as the kernel
/// names them.
const PANEL_CONNECTORS: [&str; 4] = ["eDP", "LVDS", "DSI", "DPI"];

/// What a display's EDID says it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub make: String,
    pub model: String,
    pub serial: String,
}

/// A connected display, as the backend describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Description {
    /// The kernel's connector name, such as `eDP-1` or `HDMI-A-1`.
    pub connector: String,
    /// Whether it is the machine's own panel.
    pub built_in: bool,
    /// None when the display has no readable EDID.
    pub identity: Option<Identity>,
}

/// Whether the type of `connector` is one that carries a built-in panel.
pub fn is_panel_connector(connector: &str) -> bool {
    connector
        .rsplit_once('-')
        .is_some_and(|(kind, _)| PANEL_CONNECTORS.contains(&kind))
}

#[derive(Debug)]
pub struct Display {
    pub id: DisplayId,
    pub description: Description,
}

/// Which displays are enabled, in connection order, and which of them is
/// primary: none only when none is enabled.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Configuration {
    pub enabled: Vec<DisplayId>,
    pub primary: Option<DisplayId>,
}

/// The connected displays, in connection order, and their configuration,
/// which outlives the shell.
#[derive(Debug, Default)]
pub struct Displays {
    connected: Vec<Display>,
    last_id: DisplayId,
    configuration: Configuration,
    /// Whether the shell object that exists has taken the output policy.
    policy_taken: bool,
    /// Displays that connected while no shell had the policy and could not
    /// be lit, which the next display that comes or goes has tried again.
    unlit: Vec<DisplayId>,
    /// Whether the last primary output was at level 0, or fading to it,
    /// when the last display went.
    left_dark: bool,
}

impl Displays {
    pub fn connected(&self) -> impl Iterator<Item = &Display> {
        self.connected.iter()
    }

    pub fn configuration(&self) -> &Configuration {
        &self.configuration
    }

    /// Leaves the choice of the enabled displays to the shell.
    pub fn take_policy(&mut self) {
        self.policy_taken = true;
        self.unlit.clear();
    }

    pub fn policy_taken(&self) -> bool {
        self.policy_taken
    }

    /// Forgets what the shell object that was destroyed had set, but the
    /// configuration.
    pub fn shell_gone(&mut self) {
        self.policy_taken = false;
        self.left_dark = false;
    }

    /// The display a touch screen covers: the one on `connector` if the
    /// device names one, else the machine's own panel, else the primary
    /// display.
    pub fn touched_by(&self, connector: Option<&str>) -> Option<DisplayId> {
        let display = self.connected().find(|d| match connector {
            Some(connector) => d.description.connector == connector,
            None => d.description.built_in,
        });
        match connector {
            Some(_) => display.map(|d| d.id),
            None => display.map(|d| d.id).or(self.configuration.primary),
        }
    }

    fn get(&self, id: DisplayId) -> Option<&Display> {
        self.connected.iter().find(|d| d.id == id)
    }

    fn connect(&mut self, description: Description) -> DisplayId {
        self.last_id += 1;
        self.connected.push(Display {
            id: self.last_id,
            description,
        });
        self.last_id
    }

    fn disconnect(&mut self, connector: &str) -> Option<DisplayId> {
        let index = self
            .connected
            .iter()
            .position(|d| d.description.connector == connector)?;
        let id = self.connected.remove(index).id;
        self.configuration.enabled.retain(|&e| e != id);
        self.unlit.retain(|&u| u != id);
        if self.configuration.primary == Some(id) {
            self.configuration.primary = None;
        }
        Some(id)
    }

    /// The configuration `enabled` and `primary` ask for, unless it enables
    /// nothing, enables a display that is not connected, or has a primary it
    /// does not enable.
    fn requested(&self, enabled: &[DisplayId], primary: DisplayId) -> Option<Configuration> {
        let all_connected = enabled.iter().all(|&id| self.get(id).is_some());
        (all_connected && enabled.contains(&primary)).then(|| Configuration {
            enabled: self.in_connection_order(enabled),
            primary: Some(primary),
        })
    }

    fn in_connection_order(&self, ids: &[DisplayId]) -> Vec<DisplayId> {
        self.connected
            .iter()
            .map(|d| d.id)
            .filter(|id| ids.contains(id))
            .collect()
    }

    /// What the configuration becomes by itself after the displays `added`
    /// connected and others may have gone. `failed` are those the backend
    /// could not light.
    ///
    /// Without a primary, the built-in panel is it, else the first enabled
    /// display, else the first connected one. While the shell has not taken
    /// the output policy, a new display is enabled too, and an external one
    /// is primary on a machine that has a built-in panel.
    fn settled(&self, added: &[DisplayId], failed: &[DisplayId]) -> Configuration {
        let usable = || self.connected.iter().filter(|d| !failed.contains(&d.id));
        let built_in = usable().find(|d| d.description.built_in);
        let mut enabled = self.configuration.enabled.clone();
        let mut primary = self
            .configuration
            .primary
            .or(built_in.map(|d| d.id))
            .or(enabled.first().copied())
            .or(usable().next().map(|d| d.id));
        if !self.policy_taken {
            let mut new = usable().filter(|d| added.contains(&d.id));
            enabled.extend(new.clone().map(|d| d.id));
            if built_in.is_some()
                && let Some(external) = new.find(|d| !d.description.built_in)
            {
                primary = Some(external.id);
            }
        }
        enabled.extend(primary);
        Configuration {
            enabled: self.in_connection_order(&enabled),
            primary,
        }
    }
}

/// The part of a backend that lights displays.
pub trait DisplayDriver {
    /// Lights `display` and returns its output, configured but not announced
    /// to clients. A `dark` one is left as if turned off.
    fn enable(
        &mut self,
        hearth: &mut Hearth,
        display: &Description,
        dark: bool,
    ) -> anyhow::Result<Output>;

    /// Turns `output` off and forgets it. Its display may be gone already,
    /// and another one may have taken its connector.
    fn disable(&mut self, output: &Output);
}

impl Hearth {
    /// Follows displays that came and went, those on the connectors
    /// `removed` first, as one change. A display replaced by another on the
    /// same connector is in both lists.
    pub fn displays_changed(
        &mut self,
        driver: &mut impl DisplayDriver,
        removed: &[String],
        connected: Vec<Description>,
    ) {
        let dark = self.starts_dark();
        let changed = !removed.is_empty() || !connected.is_empty();
        let mut gone = Vec::new();
        for connector in removed {
            let Some(id) = self.displays.disconnect(connector) else {
                continue;
            };
            tracing::info!(connector, "display disconnected");
            if let Some(output) = self.output_of(id).cloned() {
                driver.disable(&output);
                gone.push(output);
            }
            shell_protocol::send_display_removed(self, id);
        }
        let mut added = Vec::new();
        for description in connected {
            tracing::info!(
                connector = description.connector,
                built_in = description.built_in,
                identity = ?description.identity,
                "display connected"
            );
            added.push(self.displays.connect(description));
        }
        for &id in &added {
            shell_protocol::send_display(self, id);
        }
        if changed {
            added.append(&mut self.displays.unlit);
        }

        let mut lit = Vec::new();
        let mut failed = Vec::new();
        let target = loop {
            let target = self.displays.settled(&added, &failed);
            match self.light(driver, &target, &mut lit, dark) {
                Ok(()) => break target,
                Err(id) => failed.push(id),
            }
        };
        if changed && !self.displays.policy_taken {
            failed.retain(|id| added.contains(id));
            self.displays.unlit = failed;
        }
        if changed || target != self.displays.configuration {
            self.apply_configuration(driver, target, lit, gone, dark, 0);
        }
    }

    /// Enables the displays `enabled`, and no other, with `primary` as the
    /// primary one. A request that makes no valid configuration, or that the
    /// backend cannot carry out, changes nothing. The shell is told the
    /// configuration that results.
    pub fn configure_outputs(
        &mut self,
        driver: &mut impl DisplayDriver,
        enabled: &[DisplayId],
        primary: DisplayId,
        serial: u32,
    ) {
        if let Some(target) = self.displays.requested(enabled, primary) {
            let dark = self.starts_dark();
            let mut lit = Vec::new();
            if self.light(driver, &target, &mut lit, dark).is_ok() {
                self.apply_configuration(driver, target, lit, Vec::new(), dark, serial);
                return;
            }
            for (_, output) in &lit {
                driver.disable(output);
            }
        } else {
            tracing::warn!(?enabled, primary, "output configuration refused");
        }
        shell_protocol::send_output_configuration(self, serial);
    }

    /// Lights the displays of `target` that have no output, beside those of
    /// `lit`, and adds them to `lit`. Stops at the first that fails.
    fn light(
        &mut self,
        driver: &mut impl DisplayDriver,
        target: &Configuration,
        lit: &mut Vec<(DisplayId, Output)>,
        dark: bool,
    ) -> Result<(), DisplayId> {
        for &id in &target.enabled {
            if self.output_of(id).is_some() || lit.iter().any(|(l, _)| *l == id) {
                continue;
            }
            let Some(description) = self.displays.get(id).map(|d| d.description.clone()) else {
                return Err(id);
            };
            match driver.enable(self, &description, dark) {
                Ok(output) => lit.push((id, output)),
                Err(error) => {
                    let connector = &description.connector;
                    tracing::error!("cannot light {connector}: {error:#}");
                    return Err(id);
                }
            }
        }
        Ok(())
    }

    /// Makes `target` the configuration and tells the shell, in answer to the
    /// request `serial` or to none. The outputs `lit` for it, already on, are
    /// announced; then those it leaves out and those of the displays that are
    /// `gone` are withdrawn, so that no client is left without an output in
    /// between; then everything is placed again, once.
    fn apply_configuration(
        &mut self,
        driver: &mut impl DisplayDriver,
        target: Configuration,
        lit: Vec<(DisplayId, Output)>,
        gone: Vec<Output>,
        dark: bool,
        serial: u32,
    ) {
        let before = self.primary_output().cloned();
        let left_out: Vec<Output> = self
            .displays
            .configuration
            .enabled
            .iter()
            .filter(|id| !target.enabled.contains(id))
            .filter_map(|&id| self.output_of(id).cloned())
            .collect();
        for (id, output) in lit {
            if target.enabled.contains(&id) {
                self.add_output(id, output, dark);
            } else {
                driver.disable(&output);
            }
        }
        for output in left_out.iter().chain(&gone) {
            self.remove_output(output);
        }
        if target.primary.is_none() {
            self.displays.left_dark = dark;
        }
        self.displays.configuration = target;
        shell_protocol::send_output_configuration(self, serial);
        self.outputs_changed(before.as_ref());
        for output in &left_out {
            driver.disable(output);
        }
    }

    /// Whether an output that becomes enabled now starts at level 0: the
    /// shell had turned the primary output off, or was about to.
    fn starts_dark(&self) -> bool {
        self.shell_bound()
            && match self.primary_output() {
                Some(primary) => self.unsettled_level(primary) == Some(0.0),
                None => self.displays.left_dark,
            }
    }
}

impl State {
    /// Answers `configure_outputs`.
    pub fn configure_outputs(&mut self, enabled: &[DisplayId], primary: DisplayId, serial: u32) {
        self.hearth
            .configure_outputs(&mut self.backend, enabled, primary, serial);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The displays on `connectors`, connected one after the other with
    /// nothing failing.
    fn displays(connectors: &[&str]) -> Displays {
        let mut displays = Displays::default();
        for connector in connectors {
            plug(&mut displays, connector);
        }
        displays
    }

    fn plug(displays: &mut Displays, connector: &str) -> DisplayId {
        let id = displays.connect(Description {
            connector: (*connector).to_owned(),
            built_in: is_panel_connector(connector),
            identity: None,
        });
        displays.configuration = displays.settled(&[id], &[]);
        id
    }

    fn unplug(displays: &mut Displays, connector: &str) {
        displays.disconnect(connector);
        displays.configuration = displays.settled(&[], &[]);
    }

    fn configuration(enabled: &[DisplayId], primary: DisplayId) -> Configuration {
        Configuration {
            enabled: enabled.to_vec(),
            primary: Some(primary),
        }
    }

    #[test]
    fn panel_connectors_are_told_by_their_type() {
        for connector in ["eDP-1", "LVDS-1", "DSI-2", "DPI-1"] {
            assert!(is_panel_connector(connector), "{connector}");
        }
        for connector in ["HDMI-A-1", "DP-3", "DVI-D-1", "Virtual-1", "eDP", ""] {
            assert!(!is_panel_connector(connector), "{connector}");
        }
    }

    #[test]
    fn an_external_display_is_primary_beside_a_built_in_panel_in_any_order() {
        assert_eq!(
            displays(&["eDP-1", "HDMI-A-1"]).configuration,
            configuration(&[1, 2], 2)
        );
        assert_eq!(
            displays(&["HDMI-A-1", "eDP-1"]).configuration,
            configuration(&[1, 2], 1)
        );
    }

    #[test]
    fn displays_found_together_settle_as_one_after_the_other() {
        let mut displays = Displays::default();
        for connector in ["eDP-1", "HDMI-A-1"] {
            displays.connect(Description {
                connector: connector.to_owned(),
                built_in: is_panel_connector(connector),
                identity: None,
            });
        }
        assert_eq!(displays.settled(&[1, 2], &[]), configuration(&[1, 2], 2));
    }

    #[test]
    fn without_a_built_in_panel_the_primary_stays() {
        assert_eq!(
            displays(&["HDMI-A-1", "DP-1"]).configuration,
            configuration(&[1, 2], 1)
        );
    }

    #[test]
    fn a_new_display_changes_nothing_while_the_shell_has_the_policy() {
        let mut displays = displays(&["eDP-1"]);
        displays.take_policy();
        plug(&mut displays, "HDMI-A-1");
        assert_eq!(displays.configuration, configuration(&[1], 1));
    }

    #[test]
    fn the_built_in_panel_replaces_a_primary_that_goes() {
        let mut displays = displays(&["HDMI-A-1", "eDP-1", "DP-1"]);
        displays.take_policy();
        displays.configuration = configuration(&[1, 3], 1);
        unplug(&mut displays, "HDMI-A-1");
        assert_eq!(displays.configuration, configuration(&[2, 3], 2));
    }

    #[test]
    fn without_a_built_in_panel_the_first_enabled_display_replaces_the_primary() {
        let mut displays = displays(&["HDMI-A-1", "DP-1", "DP-2"]);
        displays.take_policy();
        displays.configuration = configuration(&[1, 3], 1);
        unplug(&mut displays, "HDMI-A-1");
        assert_eq!(displays.configuration, configuration(&[3], 3));
        unplug(&mut displays, "DP-2");
        assert_eq!(displays.configuration, configuration(&[2], 2));
        unplug(&mut displays, "DP-1");
        assert_eq!(displays.configuration, Configuration::default());
    }

    #[test]
    fn a_connection_with_nothing_enabled_enables_it_whoever_has_the_policy() {
        let mut displays = Displays {
            policy_taken: true,
            ..Displays::default()
        };
        plug(&mut displays, "HDMI-A-1");
        assert_eq!(displays.configuration, configuration(&[1], 1));
    }

    #[test]
    fn a_display_that_cannot_be_lit_is_passed_over() {
        let mut displays = displays(&["eDP-1", "HDMI-A-1", "DP-1"]);
        displays.configuration = Configuration::default();
        assert_eq!(displays.settled(&[], &[1]), configuration(&[2], 2));
        assert_eq!(displays.settled(&[], &[1, 2]), configuration(&[3], 3));
        assert_eq!(displays.settled(&[], &[1, 2, 3]), Configuration::default());
    }

    #[test]
    fn only_a_connected_primary_among_the_enabled_displays_is_accepted() {
        let displays = displays(&["eDP-1", "HDMI-A-1"]);
        assert_eq!(
            displays.requested(&[2, 1], 2),
            Some(configuration(&[1, 2], 2))
        );
        assert_eq!(displays.requested(&[2], 2), Some(configuration(&[2], 2)));
        assert_eq!(displays.requested(&[], 1), None);
        assert_eq!(displays.requested(&[1], 2), None);
        assert_eq!(displays.requested(&[1, 3], 1), None);
        assert_eq!(displays.requested(&[1], 0), None);
    }

    #[test]
    fn a_touch_screen_covers_the_display_it_names_or_the_built_in_panel() {
        let mut displays = displays(&["HDMI-A-1", "eDP-1", "DP-1"]);
        displays.configuration = configuration(&[1], 1);
        assert_eq!(displays.touched_by(Some("DP-1")), Some(3));
        assert_eq!(displays.touched_by(Some("DP-2")), None);
        assert_eq!(displays.touched_by(None), Some(2));
    }

    #[test]
    fn without_a_built_in_panel_a_touch_screen_covers_the_primary_display() {
        let mut displays = displays(&["HDMI-A-1", "DP-1"]);
        displays.configuration = configuration(&[1, 2], 2);
        assert_eq!(displays.touched_by(None), Some(2));
        assert_eq!(Displays::default().touched_by(None), None);
    }

    #[test]
    fn a_display_that_returns_is_another_one() {
        let mut displays = displays(&["eDP-1", "HDMI-A-1"]);
        unplug(&mut displays, "HDMI-A-1");
        assert_eq!(plug(&mut displays, "HDMI-A-1"), 3);
    }
}
