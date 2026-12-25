//! Which displays are on, and which one shows the picture
//! (`docs/design/multi-screen.md`, "Display modes" and "Hotplug").
//!
//! The compositor reports the displays and the configuration in effect; the
//! policy here answers with the configuration it wants. The compositor
//! carries out or refuses each request, in order, and answers each one. Until
//! then what the policy wants is compared with what the last request will
//! bring, not with what is in effect. The answers settle the changes: nothing
//! is told to the player, nor remembered, before them.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

/// After waking, a display that returns this soon gets back what it had.
pub const RETURN_MS: u64 = 5000;
/// A mode chosen in a Screen row applies once it has rested this long.
pub const REST_MS: u64 = 1000;
/// Displays whose mode is remembered.
const REMEMBERED: usize = 16;

/// Which screens are on beside an external display.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    /// The external display alone.
    External,
    /// The built-in panel alone.
    ThisScreen,
    /// Both, the picture on the external display.
    Both,
}

impl Mode {
    /// The mode after this one in a Screen row, or before it.
    fn step(self, forward: bool) -> Self {
        match (self, forward) {
            (Self::External, true) | (Self::Both, false) => Self::ThisScreen,
            (Self::ThisScreen, true) | (Self::External, false) => Self::Both,
            (Self::Both, true) | (Self::ThisScreen, false) => Self::External,
        }
    }
}

/// What a display's EDID says it is.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Identity {
    pub make: String,
    pub model: String,
    pub serial: String,
}

/// What a display is remembered by.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Key {
    Identity(Identity),
    /// The connector, for a display with no EDID.
    Connector(String),
}

/// A connected display, from `hearth_display_v1`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Display {
    pub id: u32,
    pub connector: String,
    pub built_in: bool,
    pub identity: Option<Identity>,
}

impl Display {
    fn key(&self) -> Key {
        match &self.identity {
            Some(identity) => Key::Identity(identity.clone()),
            None => Key::Connector(self.connector.clone()),
        }
    }

    /// The name a notice gives it.
    fn name(&self) -> DisplayName {
        if self.built_in {
            return DisplayName::ThisScreen;
        }
        let Some(identity) = &self.identity else {
            return DisplayName::External;
        };
        let parts = [identity.make.trim(), identity.model.trim()];
        let name = parts.map(str::to_owned).join(" ").trim().to_owned();
        if name.is_empty() {
            DisplayName::External
        } else {
            DisplayName::Display(name)
        }
    }
}

/// How a notice names a display.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DisplayName {
    ThisScreen,
    External,
    Display(String),
}

/// The enabled displays, in connection order, and the primary one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Configuration {
    pub enabled: Vec<u32>,
    pub primary: Option<u32>,
}

/// What the policy needs to know, in the order it happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DisplayEvent {
    Connected(Display),
    Removed(u32),
    /// `output_configuration`; it closes every change.
    Configured {
        serial: u32,
        configuration: Configuration,
    },
    LidClosed(bool),
    GoingToSleep,
    Woke,
}

/// What follows an event, in the order to run it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DisplayEffect {
    /// `configure_outputs`.
    Configure {
        serial: u32,
        enabled: Vec<u32>,
        primary: u32,
    },
    /// The picture moved without the player asking: "Now showing on".
    Moved(DisplayName),
    /// The display that went is back: the notice of its loss goes.
    Returned,
    /// "The console couldn't switch screens".
    Refused,
    /// [`Displays::memory`] changed, to be stored.
    Remember,
}

/// The mode of each external display, the most recently used first.
pub type Memory = Vec<(Key, Mode)>;

/// The roles of the displays when the system went to sleep, by key: a display
/// that returns is a new one to the compositor.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Roles {
    connected: Vec<Key>,
    in_use: Option<Key>,
    primary: Option<Key>,
}

/// A configuration the policy asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Target {
    enabled: Vec<u32>,
    primary: u32,
}

impl Target {
    fn is(&self, configuration: &Configuration) -> bool {
        self.enabled == configuration.enabled && Some(self.primary) == configuration.primary
    }
}

/// What a change does once it is in effect.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Outcome {
    /// The modes the change brings to external displays, to be remembered.
    remember: Vec<(Key, Mode)>,
    /// The player knows where the picture goes: they chose it, or it was
    /// there before.
    silent: bool,
}

/// A request the compositor has not answered.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Request {
    serial: u32,
    target: Target,
    /// The external display in use with it.
    in_use: Option<u32>,
    outcome: Outcome,
}

/// A display that came or went, in effect at the next configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Change {
    Connected(Display),
    Removed(u32),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Displays {
    /// In connection order.
    connected: Vec<Display>,
    /// What came and went since the last configuration, which closes the
    /// change.
    changes: Vec<Change>,
    configuration: Configuration,
    memory: Memory,
    /// The external display the mode applies to, beside a built-in panel.
    in_use: Option<u32>,
    /// The one in use with the last change carried out.
    used: Option<u32>,
    /// In the order the compositor answers them.
    requests: VecDeque<Request>,
    /// Displays the compositor could not light, and has not lit since. Without
    /// a built-in panel, where every display is on, they are left out until
    /// they connect again.
    unlit: Vec<u32>,
    last_serial: u32,
    /// The display the player last knew to show the picture; None before the
    /// first.
    shown: Option<Key>,
    /// None until logind has told.
    lid_closed: Option<bool>,
    /// Until [`RETURN_MS`] after the wake.
    before_sleep: Option<Roles>,
    /// None while asleep.
    woke_ms: Option<u64>,
    /// The mode a Screen row shows and that has not applied yet, and when it
    /// does.
    resting: Option<(Mode, u64)>,
    /// Whether the compositor has reported a configuration.
    configured: bool,
    /// Whether the first change has settled: the displays and the lid are
    /// known.
    started: bool,
}

impl Displays {
    pub fn new(memory: Memory) -> Self {
        Self {
            memory,
            ..Self::default()
        }
    }

    pub fn memory(&self) -> &Memory {
        &self.memory
    }

    /// The mode a Screen row shows: the one chosen, from the press until it is
    /// in effect. None while there is no choice to make (`screen-choice` in
    /// `docs/design/navigation.md`).
    pub fn mode(&self) -> Option<Mode> {
        self.has_choice().then(|| match self.resting {
            Some((mode, _)) => mode,
            None => self.requested_mode().unwrap_or(self.enabled_mode()),
        })
    }

    /// The mode the enabled displays make; None while there is no choice to
    /// make.
    pub fn mode_in_effect(&self) -> Option<Mode> {
        self.has_choice().then(|| self.enabled_mode())
    }

    /// The connectors of the panels of the machine.
    pub fn panels(&self) -> impl Iterator<Item = &str> {
        self.connected
            .iter()
            .filter(|d| d.built_in)
            .map(|d| d.connector.as_str())
    }

    pub fn has_panel(&self) -> bool {
        self.built_in().is_some()
    }

    /// Whether the console's own panel shows the picture: no external display
    /// is on.
    pub fn picture_on_panel(&self) -> bool {
        self.has_panel()
            && self
                .externals()
                .all(|display| !self.configuration.enabled.contains(&display.id))
    }

    /// Whether the console's own panel is on.
    pub fn panel_enabled(&self) -> bool {
        self.built_in()
            .is_some_and(|panel| self.configuration.enabled.contains(&panel.id))
    }

    /// The displays that are on.
    pub fn enabled(&self) -> &[u32] {
        &self.configuration.enabled
    }

    /// When [`Displays::tick`] has something to do.
    pub fn next_deadline_ms(&self) -> Option<u64> {
        self.resting.map(|(_, at)| at)
    }

    /// Moves a Screen row to its next value, or the one before.
    pub fn step(&mut self, forward: bool, now_ms: u64) {
        if let Some(mode) = self.mode() {
            self.resting = Some((mode.step(forward), now_ms + REST_MS));
        }
    }

    pub fn tick(&mut self, now_ms: u64) -> Vec<DisplayEffect> {
        match self.resting {
            Some((_, at)) if at <= now_ms => self.apply_resting(),
            _ => Vec::new(),
        }
    }

    /// Applies the mode a Screen row shows: focus left the row, or the row
    /// closed.
    pub fn apply_resting(&mut self) -> Vec<DisplayEffect> {
        let mut effects = Vec::new();
        if let Some((mode, _)) = self.resting.take()
            && let Some(target) = self.target(Some(mode), None)
        {
            let outcome = Outcome {
                remember: self
                    .key_in_use()
                    .map(|key| (key, mode))
                    .into_iter()
                    .collect(),
                silent: true,
            };
            self.change_to(target, outcome, &mut effects);
        }
        effects
    }

    pub fn handle(&mut self, event: DisplayEvent, now_ms: u64) -> Vec<DisplayEffect> {
        let mut effects = Vec::new();
        match event {
            DisplayEvent::Connected(display) => {
                self.resting = None;
                self.changes.push(Change::Connected(display));
            }
            DisplayEvent::Removed(id) => {
                self.resting = None;
                self.changes.push(Change::Removed(id));
            }
            DisplayEvent::Configured {
                serial,
                configuration,
            } => {
                self.unlit.retain(|id| !configuration.enabled.contains(id));
                self.configuration = configuration;
                self.configured = true;
                if serial == 0 {
                    self.settle(now_ms, &mut effects);
                } else {
                    self.answered(serial, &mut effects);
                }
            }
            DisplayEvent::LidClosed(closed) => {
                if self.lid_closed != Some(closed) {
                    self.lid_closed = Some(closed);
                    self.resting = None;
                    if self.started {
                        self.follow(None, &mut effects);
                    } else {
                        self.settle(now_ms, &mut effects);
                    }
                }
            }
            DisplayEvent::GoingToSleep => {
                self.resting = None;
                self.before_sleep = Some(self.roles(now_ms));
                self.woke_ms = None;
            }
            DisplayEvent::Woke => {
                self.woke_ms = Some(now_ms);
            }
        }
        effects
    }

    fn get(&self, id: u32) -> Option<&Display> {
        self.connected.iter().find(|d| d.id == id)
    }

    fn built_in(&self) -> Option<&Display> {
        self.connected.iter().find(|d| d.built_in)
    }

    fn externals(&self) -> impl DoubleEndedIterator<Item = &Display> {
        self.connected.iter().filter(|d| !d.built_in)
    }

    fn has_choice(&self) -> bool {
        self.built_in().is_some() && self.in_use.is_some() && self.lid_closed == Some(false)
    }

    fn key_of(&self, id: u32) -> Option<Key> {
        self.get(id).map(Display::key)
    }

    fn key_in_use(&self) -> Option<Key> {
        self.in_use.and_then(|id| self.key_of(id))
    }

    /// The roles to give back after a sleep that starts now. A display still
    /// awaited from the sleep before keeps its own, unless a new display has
    /// taken over since.
    fn roles(&mut self, now_ms: u64) -> Roles {
        let mut roles = Roles {
            connected: self.connected.iter().map(Display::key).collect(),
            in_use: self.key_in_use(),
            primary: self.primary_to_come().and_then(|id| self.key_of(id)),
        };
        self.end_return(now_ms);
        if let Some(before) = self.before_sleep.take() {
            let taken_over = roles
                .in_use
                .as_ref()
                .is_some_and(|key| !before.connected.contains(key));
            let awaited: Vec<Key> = before
                .connected
                .into_iter()
                .filter(|key| !roles.connected.contains(key))
                .collect();
            let given_back = |role: Option<Key>| role.filter(|key| awaited.contains(key));
            if !taken_over {
                roles.in_use = given_back(before.in_use).or(roles.in_use);
            }
            roles.primary = given_back(before.primary).or(roles.primary);
            roles.connected.extend(awaited);
        }
        roles
    }

    /// Forgets the roles before the sleep once the time to return is over.
    fn end_return(&mut self, now_ms: u64) {
        if self.woke_ms.is_some_and(|woke| now_ms >= woke + RETURN_MS) {
            self.before_sleep = None;
        }
    }

    /// The enabled displays once the compositor has answered every request.
    fn enabled_to_come(&self) -> &[u32] {
        match self.requests.back() {
            Some(request) => &request.target.enabled,
            None => &self.configuration.enabled,
        }
    }

    /// The primary display once the compositor has answered every request.
    fn primary_to_come(&self) -> Option<u32> {
        match self.requests.back() {
            Some(request) => Some(request.target.primary),
            None => self.configuration.primary,
        }
    }

    /// The mode the requests bring to the display in use.
    fn requested_mode(&self) -> Option<Mode> {
        let in_use = self.key_in_use()?;
        self.requests
            .iter()
            .rev()
            .flat_map(|request| request.outcome.remember.iter().rev())
            .find(|(key, _)| *key == in_use)
            .map(|&(_, mode)| mode)
    }

    fn enabled_mode(&self) -> Mode {
        let on = |id: Option<u32>| id.is_some_and(|id| self.configuration.enabled.contains(&id));
        match (on(self.built_in().map(|d| d.id)), on(self.in_use)) {
            (true, true) => Mode::Both,
            (true, false) => Mode::ThisScreen,
            (false, _) => Mode::External,
        }
    }

    /// Follows a change the compositor reported by itself: chooses the
    /// external display in use, then asks for the configuration it calls
    /// for. The first change waits for the lid: a closed one leaves the
    /// panel off from the start.
    fn settle(&mut self, now_ms: u64, effects: &mut Vec<DisplayEffect>) {
        if !self.configured || self.lid_closed.is_none() {
            return;
        }
        self.end_return(now_ms);
        let mut returned_primary = None;
        for change in std::mem::take(&mut self.changes) {
            match change {
                Change::Connected(display) => {
                    let (id, key) = (display.id, display.key());
                    let role = self
                        .before_sleep
                        .as_ref()
                        .filter(|roles| roles.connected.contains(&key));
                    if role.is_some_and(|roles| roles.primary.as_ref() == Some(&key)) {
                        returned_primary = Some(id);
                    }
                    let takes_over = role.is_none_or(|roles| roles.in_use.as_ref() == Some(&key));
                    if self.started && !display.built_in && takes_over {
                        self.in_use = Some(id);
                    }
                    self.connected.push(display);
                }
                Change::Removed(id) => {
                    self.connected.retain(|d| d.id != id);
                    self.in_use.take_if(|in_use| *in_use == id);
                    self.used.take_if(|used| *used == id);
                    self.unlit.retain(|unlit| *unlit != id);
                }
            }
        }
        if self.in_use.is_none() {
            self.in_use = self.external_to_use();
        }
        self.started = true;
        self.follow(returned_primary, effects);
    }

    /// The external display in use when none is yet: the only one enabled,
    /// at the start; else the most recently used; else the first.
    fn external_to_use(&self) -> Option<u32> {
        if !self.started {
            let mut enabled = self
                .externals()
                .filter(|d| self.configuration.enabled.contains(&d.id));
            if let (Some(only), None) = (enabled.next(), enabled.next()) {
                return Some(only.id);
            }
        }
        self.memory
            .iter()
            .find_map(|(key, _)| self.externals().find(|d| d.key() == *key))
            .or(self.externals().next())
            .map(|d| d.id)
    }

    /// The mode of the display in use: the one requested, else the one
    /// remembered, External for a display never seen.
    fn mode_to_follow(&self) -> Option<Mode> {
        let key = self.key_in_use()?;
        let known = || self.memory.iter().find(|(k, _)| *k == key);
        self.requested_mode()
            .or_else(|| Some(known().map_or(Mode::External, |&(_, mode)| mode)))
    }

    /// Records a use of a display, with its mode.
    fn remember(&mut self, key: Key, mode: Mode, effects: &mut Vec<DisplayEffect>) {
        if self
            .memory
            .first()
            .is_some_and(|(k, m)| *k == key && *m == mode)
        {
            return;
        }
        self.memory.retain(|(k, _)| *k != key);
        self.memory.truncate(REMEMBERED - 1);
        self.memory.insert(0, (key, mode));
        effects.push(DisplayEffect::Remember);
    }

    /// The configuration for `mode`, or for the mode of the display in use;
    /// None when no display is connected. `primary` is given its place back
    /// where no mode chooses the primary.
    fn target(&self, mode: Option<Mode>, primary: Option<u32>) -> Option<Target> {
        let Some(built_in) = self.built_in().map(|d| d.id) else {
            return self.every_display(primary);
        };
        let Some(external) = self.in_use else {
            return Some(Target {
                enabled: vec![built_in],
                primary: built_in,
            });
        };
        let mode = if self.lid_closed == Some(true) {
            Mode::External
        } else {
            mode.or(self.mode_to_follow())?
        };
        Some(match mode {
            Mode::External => Target {
                enabled: vec![external],
                primary: external,
            },
            Mode::ThisScreen => Target {
                enabled: vec![built_in],
                primary: built_in,
            },
            Mode::Both => Target {
                enabled: self
                    .connected
                    .iter()
                    .map(|d| d.id)
                    .filter(|&id| id == built_in || id == external)
                    .collect(),
                primary: external,
            },
        })
    }

    /// The configuration without a built-in panel, where every display is on:
    /// the displays on, and one more. They light one by one, so that a
    /// refusal tells which one cannot. `primary` is lit first.
    fn every_display(&self, primary: Option<u32>) -> Option<Target> {
        let on = self.enabled_to_come();
        let dark = |id: &u32| !on.contains(id);
        let next = primary.filter(dark).or_else(|| {
            let mut ids = self.connected.iter().map(|d| d.id);
            ids.find(|id| dark(id) && !self.unlit.contains(id))
        });
        let enabled: Vec<u32> = self
            .connected
            .iter()
            .map(|d| d.id)
            .filter(|id| on.contains(id) || next == Some(*id))
            .collect();
        let primary = [primary, self.primary_to_come(), self.configuration.primary]
            .into_iter()
            .flatten()
            .find(|id| enabled.contains(id))
            .or(enabled.first().copied())?;
        Some(Target { enabled, primary })
    }

    /// Brings the configuration the displays call for. `returned_primary`
    /// had the picture before the sleep.
    fn follow(&mut self, returned_primary: Option<u32>, effects: &mut Vec<DisplayEffect>) {
        let Some(target) = self.target(None, returned_primary) else {
            // With no display to light, the answers still to come say nothing.
            self.requests.clear();
            return;
        };
        let silent = returned_primary == Some(target.primary);
        if silent {
            effects.push(DisplayEffect::Returned);
        }
        // A closed lid overrides the mode: there is none to remember.
        let mode = if self.has_choice() {
            self.mode_to_follow()
        } else {
            None
        };
        let outcome = Outcome {
            remember: self.key_in_use().zip(mode).into_iter().collect(),
            silent,
        };
        self.change_to(target, outcome, effects);
    }

    /// Brings `target`, then `outcome`: now if it is in effect and no request
    /// is unanswered, else with the compositor's answer.
    fn change_to(&mut self, target: Target, outcome: Outcome, effects: &mut Vec<DisplayEffect>) {
        match self.requests.back_mut() {
            Some(last) if last.target == target => {
                last.in_use = self.in_use;
                last.outcome.remember.extend(outcome.remember);
                last.outcome.silent |= outcome.silent;
                return;
            }
            None if target.is(&self.configuration) => {
                self.settled(self.in_use, outcome, effects);
                return;
            }
            _ => {}
        }
        // 0 is the serial of what the compositor reports by itself.
        self.last_serial = self.last_serial.checked_add(1).unwrap_or(1);
        effects.push(DisplayEffect::Configure {
            serial: self.last_serial,
            enabled: target.enabled.clone(),
            primary: target.primary,
        });
        self.requests.push_back(Request {
            serial: self.last_serial,
            target,
            in_use: self.in_use,
            outcome,
        });
    }

    /// Follows the compositor's answer to the request `serial`.
    fn answered(&mut self, serial: u32, effects: &mut Vec<DisplayEffect>) {
        let Some(request) = self.requests.pop_front_if(|r| r.serial == serial) else {
            return;
        };
        if request.target.is(&self.configuration) {
            self.settled(request.in_use, request.outcome, effects);
            if self.requests.is_empty() {
                self.follow(None, effects);
            }
            return;
        }
        self.note_unlit(&request.target);
        // A refusal that another request follows is not told: the screens have
        // changed since.
        if !self.requests.is_empty() {
            return;
        }
        // A display that cannot be lit is not in use: the one before it still
        // is, and the lid may have changed since what is in effect.
        self.in_use = self.used.or(self.in_use);
        self.shown = self.shown_now().or(self.shown.take());
        effects.push(DisplayEffect::Refused);
        if self.target(None, None) != Some(request.target) {
            self.follow(None, effects);
        }
    }

    /// Notes the display that `refused` was to light. A request that builds on
    /// others lights several, and does not tell which one cannot: they are
    /// asked for again one by one.
    fn note_unlit(&mut self, refused: &Target) {
        let mut dark = refused
            .enabled
            .iter()
            .filter(|id| !self.configuration.enabled.contains(id));
        if let (Some(&id), None) = (dark.next(), dark.next()) {
            self.unlit.push(id);
        }
    }

    /// Follows a change that is in effect, with `in_use` the external display
    /// in use.
    fn settled(&mut self, in_use: Option<u32>, outcome: Outcome, effects: &mut Vec<DisplayEffect>) {
        self.used = in_use.filter(|&id| self.get(id).is_some());
        for (key, mode) in outcome.remember {
            self.remember(key, mode, effects);
        }
        if outcome.silent {
            self.shown = self.shown_now().or(self.shown.take());
        } else if self.requests.is_empty() {
            self.show(effects);
        }
    }

    fn shown_now(&self) -> Option<Key> {
        self.configuration.primary.and_then(|id| self.key_of(id))
    }

    /// Tells the player which display shows the picture, when it is another
    /// than the last one they knew.
    fn show(&mut self, effects: &mut Vec<DisplayEffect>) {
        let Some(display) = self.configuration.primary.and_then(|id| self.get(id)) else {
            return;
        };
        let (key, name) = (display.key(), display.name());
        if self.shown.as_ref().is_some_and(|shown| *shown != key) {
            effects.push(DisplayEffect::Moved(name));
        }
        self.shown = Some(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PANEL: u32 = 1;
    const TV: u32 = 2;

    fn panel() -> Display {
        Display {
            id: PANEL,
            connector: "eDP-1".to_owned(),
            built_in: true,
            identity: None,
        }
    }

    fn external(id: u32, model: &str) -> Display {
        Display {
            id,
            connector: format!("HDMI-A-{id}"),
            built_in: false,
            identity: Some(Identity {
                make: "Acme".to_owned(),
                model: model.to_owned(),
                serial: "1".to_owned(),
            }),
        }
    }

    fn configuration(enabled: &[u32], primary: u32) -> Configuration {
        Configuration {
            enabled: enabled.to_vec(),
            primary: Some(primary),
        }
    }

    /// The policy with a compositor that answers as the real one does.
    #[derive(Debug)]
    struct Console {
        displays: Displays,
        now_ms: u64,
        /// Those the compositor knows; it refuses a request that names
        /// another.
        connected: Vec<u32>,
        /// Those it cannot light.
        broken: Vec<u32>,
        /// Requests it has not answered.
        requests: VecDeque<(u32, Configuration)>,
        /// Whether it leaves the requests unanswered.
        busy: bool,
        /// The configuration it holds.
        held: Configuration,
    }

    impl Console {
        fn start(displays: &[Display], enabled: &[u32], primary: u32, memory: Memory) -> Self {
            let mut console = Self {
                displays: Displays::new(memory),
                now_ms: 0,
                connected: Vec::new(),
                broken: Vec::new(),
                requests: VecDeque::new(),
                busy: false,
                held: Configuration::default(),
            };
            console.event(DisplayEvent::LidClosed(false));
            for display in displays {
                console.event(DisplayEvent::Connected(display.clone()));
            }
            console.report(configuration(enabled, primary));
            console
        }

        fn handheld() -> Self {
            Self::start(&[panel()], &[PANEL], PANEL, Memory::new())
        }

        fn event(&mut self, event: DisplayEvent) -> Vec<DisplayEffect> {
            match &event {
                DisplayEvent::Connected(display) => self.connected.push(display.id),
                DisplayEvent::Removed(id) => self.connected.retain(|c| c != id),
                _ => {}
            }
            let effects = self.displays.handle(event, self.now_ms);
            self.answer(effects)
        }

        /// Takes the requests of `effects`, and answers them unless it is
        /// busy; returns the other effects, and those of the answers.
        fn answer(&mut self, effects: Vec<DisplayEffect>) -> Vec<DisplayEffect> {
            let mut rest = Vec::new();
            for effect in effects {
                if let DisplayEffect::Configure {
                    serial,
                    enabled,
                    primary,
                } = effect
                {
                    self.requests
                        .push_back((serial, configuration(&enabled, primary)));
                } else {
                    rest.push(effect);
                }
            }
            if !self.busy {
                while let Some(effects) = self.answer_next() {
                    rest.extend(effects);
                }
            }
            rest
        }

        fn answer_next(&mut self) -> Option<Vec<DisplayEffect>> {
            let (serial, asked) = self.requests.pop_front()?;
            let lights = |id: &u32| {
                self.connected.contains(id)
                    && (!self.broken.contains(id) || self.held.enabled.contains(id))
            };
            if asked.enabled.iter().all(lights) {
                self.held = asked;
            }
            let event = DisplayEvent::Configured {
                serial,
                configuration: self.held.clone(),
            };
            Some(self.event(event))
        }

        /// Answers every request left while busy.
        fn answer_all(&mut self) -> Vec<DisplayEffect> {
            self.busy = false;
            self.answer(Vec::new())
        }

        fn report(&mut self, configuration: Configuration) -> Vec<DisplayEffect> {
            self.held = configuration.clone();
            self.event(DisplayEvent::Configured {
                serial: 0,
                configuration,
            })
        }

        /// Connects `display`, which stays off until the policy enables it.
        fn plug(&mut self, display: Display) -> Vec<DisplayEffect> {
            self.event(DisplayEvent::Connected(display));
            self.report(self.held.clone())
        }

        /// Disconnects display `id`, after which the compositor falls back
        /// to `configuration`.
        fn unplug(&mut self, id: u32, configuration: Configuration) -> Vec<DisplayEffect> {
            self.event(DisplayEvent::Removed(id));
            self.report(configuration)
        }

        fn choose(&mut self, mode: Mode) -> Vec<DisplayEffect> {
            while self.displays.mode() != Some(mode) {
                self.displays.step(true, self.now_ms);
            }
            let effects = self.displays.apply_resting();
            self.answer(effects)
        }

        fn in_effect(&self) -> &Configuration {
            &self.held
        }
    }

    fn moved(name: &str) -> DisplayEffect {
        DisplayEffect::Moved(DisplayName::Display(name.to_owned()))
    }

    #[test]
    fn a_display_never_seen_takes_the_picture_and_gives_it_back() {
        let mut console = Console::handheld();
        assert_eq!(console.displays.mode(), None);
        let effects = console.plug(external(TV, "TV"));
        assert_eq!(effects, [DisplayEffect::Remember, moved("Acme TV")]);
        assert_eq!(*console.in_effect(), configuration(&[TV], TV));
        assert_eq!(console.displays.mode(), Some(Mode::External));

        let effects = console.unplug(TV, configuration(&[PANEL], PANEL));
        assert_eq!(effects, [DisplayEffect::Moved(DisplayName::ThisScreen)]);
        assert_eq!(console.displays.mode(), None);
    }

    #[test]
    fn the_mode_chosen_is_remembered_for_that_display_only() {
        let mut console = Console::handheld();
        console.plug(external(TV, "TV"));
        assert_eq!(console.choose(Mode::Both), [DisplayEffect::Remember]);
        assert_eq!(*console.in_effect(), configuration(&[PANEL, TV], TV));
        assert_eq!(console.choose(Mode::ThisScreen), [DisplayEffect::Remember]);
        assert_eq!(*console.in_effect(), configuration(&[PANEL], PANEL));

        console.unplug(TV, configuration(&[PANEL], PANEL));
        assert_eq!(
            console.plug(external(3, "Monitor")),
            [DisplayEffect::Remember, moved("Acme Monitor")]
        );
        console.unplug(3, configuration(&[PANEL], PANEL));
        assert_eq!(console.plug(external(4, "TV")), [DisplayEffect::Remember]);
        assert_eq!(*console.in_effect(), configuration(&[PANEL], PANEL));
        assert_eq!(console.displays.mode(), Some(Mode::ThisScreen));
    }

    #[test]
    fn a_choice_applies_once_it_has_rested() {
        let mut console = Console::handheld();
        console.plug(external(TV, "TV"));
        console.displays.step(true, 100);
        console.displays.step(true, 600);
        assert_eq!(console.displays.mode(), Some(Mode::Both));
        assert_eq!(console.displays.next_deadline_ms(), Some(1600));
        assert_eq!(console.displays.tick(1599), []);
        let effects = console.displays.tick(1600);
        assert!(matches!(effects[..], [DisplayEffect::Configure { .. }]));
        console.answer(effects);
        assert_eq!(*console.in_effect(), configuration(&[PANEL, TV], TV));
    }

    #[test]
    fn sleep_a_change_of_displays_and_the_lid_discard_a_choice() {
        for event in [
            DisplayEvent::GoingToSleep,
            DisplayEvent::Connected(external(3, "Monitor")),
            DisplayEvent::LidClosed(true),
        ] {
            let mut console = Console::handheld();
            console.plug(external(TV, "TV"));
            console.displays.step(true, 0);
            console.event(event);
            assert_eq!(console.displays.next_deadline_ms(), None);
        }
    }

    #[test]
    fn a_refusal_keeps_the_mode_in_effect_and_the_memory() {
        let mut console = Console::handheld();
        console.plug(external(TV, "TV"));
        let memory = console.displays.memory().clone();
        console.broken = vec![PANEL];
        assert_eq!(console.choose(Mode::Both), [DisplayEffect::Refused]);
        assert_eq!(console.displays.mode(), Some(Mode::External));
        assert_eq!(*console.displays.memory(), memory);
    }

    #[test]
    fn a_display_that_returns_at_wake_gets_its_mode_back_with_no_notice() {
        let mut console = Console::handheld();
        console.plug(external(TV, "TV"));
        console.choose(Mode::Both);
        console.event(DisplayEvent::GoingToSleep);
        console.now_ms = 10_000;
        console.event(DisplayEvent::Woke);
        let effects = console.unplug(TV, configuration(&[PANEL], PANEL));
        assert_eq!(effects, [DisplayEffect::Moved(DisplayName::ThisScreen)]);
        console.now_ms += RETURN_MS - 1;
        assert_eq!(console.plug(external(3, "TV")), [DisplayEffect::Returned]);
        assert_eq!(*console.in_effect(), configuration(&[PANEL, 3], 3));

        console.unplug(3, configuration(&[PANEL], PANEL));
        console.now_ms += 1;
        assert_eq!(console.plug(external(4, "TV")), [moved("Acme TV")]);
    }

    #[test]
    fn a_display_that_was_off_stays_off_when_it_returns_at_wake() {
        let mut console = Console::handheld();
        console.plug(external(TV, "TV"));
        console.plug(external(3, "Monitor"));
        assert_eq!(*console.in_effect(), configuration(&[3], 3));
        console.event(DisplayEvent::GoingToSleep);
        console.event(DisplayEvent::Woke);
        console.unplug(TV, configuration(&[3], 3));
        assert_eq!(console.plug(external(4, "TV")), []);
        assert_eq!(*console.in_effect(), configuration(&[3], 3));
    }

    #[test]
    fn the_most_recently_used_display_replaces_the_one_in_use() {
        let mut console = Console::handheld();
        console.plug(external(TV, "TV"));
        console.plug(external(3, "Monitor"));
        console.plug(external(4, "Projector"));
        assert_eq!(
            console.unplug(4, configuration(&[PANEL], PANEL)),
            [DisplayEffect::Remember, moved("Acme Monitor")]
        );
        assert_eq!(*console.in_effect(), configuration(&[3], 3));
    }

    #[test]
    fn a_closed_lid_leaves_the_external_display_alone() {
        let mut console = Console::handheld();
        console.plug(external(TV, "TV"));
        console.choose(Mode::ThisScreen);
        assert_eq!(
            console.event(DisplayEvent::LidClosed(true)),
            [moved("Acme TV")]
        );
        assert_eq!(*console.in_effect(), configuration(&[TV], TV));
        assert_eq!(console.displays.mode(), None);
        assert_eq!(
            console.event(DisplayEvent::LidClosed(false)),
            [DisplayEffect::Moved(DisplayName::ThisScreen)]
        );
        assert_eq!(*console.in_effect(), configuration(&[PANEL], PANEL));
    }

    #[test]
    fn a_shell_that_restarts_keeps_the_only_external_display_enabled() {
        let tv = external(TV, "TV");
        let monitor = external(3, "Monitor");
        let memory = vec![(monitor.key(), Mode::External), (tv.key(), Mode::Both)];
        let console = Console::start(
            &[panel(), tv.clone(), monitor.clone()],
            &[PANEL, TV],
            TV,
            memory.clone(),
        );
        assert_eq!(*console.in_effect(), configuration(&[PANEL, TV], TV));

        // After a boot every display is on: the last used one is chosen.
        let console = Console::start(&[panel(), tv, monitor], &[PANEL, TV, 3], TV, memory);
        assert_eq!(*console.in_effect(), configuration(&[3], 3));
    }

    #[test]
    fn without_a_built_in_panel_every_display_is_on_and_the_primary_stays() {
        let mut console = Console::start(&[external(TV, "TV")], &[TV], TV, Memory::new());
        assert_eq!(console.plug(external(3, "Monitor")), []);
        assert_eq!(*console.in_effect(), configuration(&[TV, 3], TV));
        assert_eq!(console.displays.mode(), None);
        assert_eq!(*console.displays.memory(), []);
        assert_eq!(
            console.unplug(TV, configuration(&[3], 3)),
            [moved("Acme Monitor")]
        );
        assert_eq!(console.plug(external(4, "TV")), []);
        assert_eq!(*console.in_effect(), configuration(&[3, 4], 3));
    }

    #[test]
    fn without_a_built_in_panel_a_primary_that_returns_at_wake_is_primary_again() {
        let mut console = Console::start(
            &[external(TV, "TV"), external(3, "Monitor")],
            &[TV, 3],
            TV,
            Memory::new(),
        );
        console.event(DisplayEvent::GoingToSleep);
        console.unplug(TV, configuration(&[3], 3));
        assert_eq!(console.plug(external(4, "TV")), [DisplayEffect::Returned]);
        assert_eq!(*console.in_effect(), configuration(&[3, 4], 4));
    }

    #[test]
    fn a_picture_that_comes_back_after_every_display_went_is_told_where() {
        let mut console = Console::start(&[external(TV, "TV")], &[TV], TV, Memory::new());
        assert_eq!(console.unplug(TV, Configuration::default()), []);
        console.event(DisplayEvent::Connected(external(3, "Monitor")));
        assert_eq!(
            console.report(configuration(&[3], 3)),
            [moved("Acme Monitor")]
        );
    }

    #[test]
    fn the_memory_keeps_the_displays_last_used() {
        let mut console = Console::handheld();
        for id in 2..=20 {
            console.plug(external(id, &id.to_string()));
            console.unplug(id, configuration(&[PANEL], PANEL));
        }
        let memory = console.displays.memory();
        assert_eq!(memory.len(), REMEMBERED);
        assert_eq!(memory[0].0, external(20, "20").key());
        assert_eq!(memory[REMEMBERED - 1].0, external(5, "5").key());
    }

    #[test]
    fn a_display_with_no_name_is_the_external_display() {
        let mut display = external(TV, "");
        assert_eq!(display.name(), DisplayName::Display("Acme".to_owned()));
        display.identity = None;
        assert_eq!(display.name(), DisplayName::External);
        assert_eq!(display.key(), Key::Connector("HDMI-A-2".to_owned()));
    }

    /// A handheld with the television connected in `mode`, then a compositor
    /// that leaves the requests unanswered.
    fn busy(mode: Mode) -> Console {
        let mut console = Console::handheld();
        console.plug(external(TV, "TV"));
        console.choose(mode);
        console.busy = true;
        console
    }

    fn remembered(console: &Console, model: &str) -> Option<Mode> {
        let key = external(0, model).key();
        let memory = console.displays.memory();
        memory.iter().find(|(k, _)| *k == key).map(|(_, m)| *m)
    }

    #[test]
    fn a_lid_that_closes_before_the_answer_to_its_opening_turns_the_panel_off() {
        let mut console = Console::handheld();
        console.plug(external(TV, "TV"));
        console.choose(Mode::Both);
        console.event(DisplayEvent::LidClosed(true));
        console.busy = true;
        console.event(DisplayEvent::LidClosed(false));
        assert_eq!(console.displays.mode(), Some(Mode::Both));
        console.event(DisplayEvent::LidClosed(true));
        assert_eq!(console.answer_all(), []);
        assert_eq!(*console.in_effect(), configuration(&[TV], TV));
        console.event(DisplayEvent::LidClosed(false));
        assert_eq!(*console.in_effect(), configuration(&[PANEL, TV], TV));
    }

    #[test]
    fn a_choice_unanswered_outlives_the_loss_of_another_display() {
        let mut console = Console::handheld();
        console.plug(external(3, "Monitor"));
        console.plug(external(TV, "TV"));
        console.busy = true;
        console.choose(Mode::Both);
        console.unplug(3, configuration(&[TV], TV));
        assert_eq!(console.requests.len(), 1);
        assert_eq!(console.answer_all(), [DisplayEffect::Remember]);
        assert_eq!(*console.in_effect(), configuration(&[PANEL, TV], TV));
        assert_eq!(remembered(&console, "TV"), Some(Mode::Both));
    }

    #[test]
    fn a_choice_carried_out_is_remembered_though_another_display_follows() {
        let mut console = busy(Mode::External);
        console.choose(Mode::Both);
        console.plug(external(3, "Monitor"));
        console.answer_all();
        assert_eq!(*console.in_effect(), configuration(&[3], 3));
        assert_eq!(remembered(&console, "TV"), Some(Mode::Both));
        assert_eq!(remembered(&console, "Monitor"), Some(Mode::External));
    }

    #[test]
    fn a_choice_refused_is_not_remembered_though_the_lid_follows() {
        let mut console = busy(Mode::External);
        console.broken = vec![PANEL];
        console.choose(Mode::Both);
        console.event(DisplayEvent::LidClosed(true));
        console.answer_all();
        assert_eq!(remembered(&console, "TV"), Some(Mode::External));
    }

    #[test]
    fn a_choice_for_a_display_that_goes_is_neither_remembered_nor_told() {
        let mut console = busy(Mode::External);
        console.choose(Mode::Both);
        console.unplug(TV, configuration(&[PANEL], PANEL));
        assert_eq!(
            console.answer_all(),
            [DisplayEffect::Moved(DisplayName::ThisScreen)]
        );
        assert_eq!(remembered(&console, "TV"), Some(Mode::External));
    }

    #[test]
    fn the_last_choice_carried_out_is_the_one_remembered() {
        let mut console = busy(Mode::External);
        console.choose(Mode::ThisScreen);
        console.answer_next();
        console.broken = vec![TV];
        console.choose(Mode::Both);
        assert_eq!(console.answer_all(), [DisplayEffect::Refused]);
        assert_eq!(console.displays.mode(), Some(Mode::ThisScreen));
        assert_eq!(remembered(&console, "TV"), Some(Mode::ThisScreen));
    }

    #[test]
    fn the_row_shows_the_choice_until_it_is_in_effect() {
        let mut console = busy(Mode::External);
        console.choose(Mode::Both);
        assert_eq!(console.displays.mode(), Some(Mode::Both));
        assert_eq!(console.displays.mode_in_effect(), Some(Mode::External));
        console.displays.step(true, 0);
        assert_eq!(console.displays.mode(), Some(Mode::External));
        console.answer_all();
        assert_eq!(console.displays.mode_in_effect(), Some(Mode::Both));
    }

    #[test]
    fn a_display_that_cannot_be_lit_leaves_the_one_before_it_in_use() {
        for mode in [Mode::External, Mode::ThisScreen] {
            let mut console = Console::handheld();
            console.plug(external(TV, "TV"));
            console.choose(mode);
            let memory = console.displays.memory().clone();
            console.broken = vec![3];
            assert_eq!(
                console.plug(external(3, "Monitor")),
                [DisplayEffect::Refused]
            );
            assert_eq!(*console.displays.memory(), memory);
            assert_eq!(console.displays.mode(), Some(mode));
            console.choose(Mode::Both);
            assert_eq!(*console.in_effect(), configuration(&[PANEL, TV], TV));
        }
    }

    #[test]
    fn a_change_shows_once_the_compositor_closes_it() {
        let mut console = busy(Mode::Both);
        console.event(DisplayEvent::Removed(TV));
        assert_eq!(console.displays.mode(), Some(Mode::Both));
        console.event(DisplayEvent::Connected(external(3, "TV")));
        assert_eq!(console.displays.mode(), Some(Mode::Both));
        console.report(configuration(&[PANEL], PANEL));
        assert_eq!(console.displays.mode(), Some(Mode::Both));
    }

    #[test]
    fn displays_that_return_in_turn_at_wake_get_back_what_they_had() {
        let mut console = Console::handheld();
        console.plug(external(3, "Monitor"));
        console.plug(external(TV, "TV"));
        console.event(DisplayEvent::GoingToSleep);
        console.event(DisplayEvent::Woke);
        console.unplug(TV, configuration(&[PANEL], PANEL));
        console.unplug(3, configuration(&[PANEL], PANEL));
        console.plug(external(4, "TV"));
        assert_eq!(console.plug(external(5, "Monitor")), []);
        assert_eq!(*console.in_effect(), configuration(&[4], 4));

        let displays = [external(TV, "TV"), external(3, "Monitor")];
        let mut console = Console::start(&displays, &[TV, 3], TV, Memory::new());
        console.event(DisplayEvent::GoingToSleep);
        console.event(DisplayEvent::Woke);
        console.unplug(TV, configuration(&[3], 3));
        console.unplug(3, Configuration::default());
        console.event(DisplayEvent::Connected(external(4, "TV")));
        console.report(configuration(&[4], 4));
        assert_eq!(console.plug(external(5, "Monitor")), []);
        assert_eq!(*console.in_effect(), configuration(&[4, 5], 4));
    }

    #[test]
    fn a_display_awaited_from_a_wake_is_still_awaited_after_another_sleep() {
        let mut console = Console::handheld();
        console.plug(external(TV, "TV"));
        console.event(DisplayEvent::GoingToSleep);
        console.event(DisplayEvent::Woke);
        console.unplug(TV, configuration(&[PANEL], PANEL));
        console.event(DisplayEvent::GoingToSleep);
        console.now_ms = 60_000;
        console.event(DisplayEvent::Woke);
        assert_eq!(console.plug(external(3, "TV")), [DisplayEffect::Returned]);

        let displays = [external(TV, "TV"), external(3, "Monitor")];
        let mut console = Console::start(&displays, &[TV, 3], TV, Memory::new());
        console.event(DisplayEvent::GoingToSleep);
        console.unplug(TV, configuration(&[3], 3));
        console.event(DisplayEvent::Woke);
        console.event(DisplayEvent::GoingToSleep);
        assert_eq!(console.plug(external(4, "TV")), [DisplayEffect::Returned]);
        assert_eq!(*console.in_effect(), configuration(&[3, 4], 4));
    }

    #[test]
    fn a_lid_that_moves_before_a_refusal_is_followed() {
        let mut console = busy(Mode::Both);
        console.broken = vec![3];
        console.plug(external(3, "Monitor"));
        console.event(DisplayEvent::LidClosed(true));
        assert_eq!(console.answer_all(), [DisplayEffect::Refused]);
        assert_eq!(*console.in_effect(), configuration(&[TV], TV));

        let mut console = busy(Mode::ThisScreen);
        console.busy = false;
        console.event(DisplayEvent::LidClosed(true));
        console.busy = true;
        console.broken = vec![3];
        console.plug(external(3, "Monitor"));
        console.event(DisplayEvent::LidClosed(false));
        console.answer_all();
        assert_eq!(*console.in_effect(), configuration(&[PANEL], PANEL));
        assert_eq!(console.displays.mode(), Some(Mode::ThisScreen));
    }

    #[test]
    fn without_a_built_in_panel_a_display_that_cannot_be_lit_keeps_no_other_off() {
        for busy in [false, true] {
            let mut console = Console::start(&[external(TV, "TV")], &[TV], TV, Memory::new());
            console.broken = vec![3];
            console.busy = busy;
            let mut effects = console.plug(external(3, "Monitor"));
            effects.extend(console.plug(external(4, "Projector")));
            effects.extend(console.answer_all());
            assert_eq!(effects, [DisplayEffect::Refused], "told once");
            assert_eq!(*console.in_effect(), configuration(&[TV, 4], TV));

            console.event(DisplayEvent::Removed(3));
            console.broken = Vec::new();
            console.event(DisplayEvent::Connected(external(5, "Monitor")));
            console.report(configuration(&[TV, 4], TV));
            assert_eq!(*console.in_effect(), configuration(&[TV, 4, 5], TV));
        }
    }

    #[test]
    fn without_a_built_in_panel_each_display_that_cannot_be_lit_is_asked_once() {
        let mut console = Console::start(&[external(TV, "TV")], &[TV], TV, Memory::new());
        console.broken = vec![3, 4];
        console.event(DisplayEvent::Connected(external(3, "Monitor")));
        console.event(DisplayEvent::Connected(external(4, "Projector")));
        assert_eq!(
            console.report(configuration(&[TV], TV)),
            [DisplayEffect::Refused, DisplayEffect::Refused]
        );

        // The compositor may light one by itself: it stays on.
        console.broken = vec![4, 5];
        console.unplug(TV, configuration(&[3], 3));
        assert_eq!(
            console.plug(external(5, "Broken")),
            [DisplayEffect::Refused]
        );
        console.plug(external(6, "TV"));
        assert_eq!(*console.in_effect(), configuration(&[3, 6], 3));
    }

    #[test]
    fn without_a_built_in_panel_displays_that_connect_at_once_are_all_lit() {
        let mut console = Console::start(&[external(TV, "TV")], &[TV], TV, Memory::new());
        console.event(DisplayEvent::Connected(external(3, "Monitor")));
        console.event(DisplayEvent::Connected(external(4, "Projector")));
        assert_eq!(console.report(configuration(&[TV], TV)), []);
        assert_eq!(*console.in_effect(), configuration(&[TV, 3, 4], TV));

        // Two return at once, the primary the last.
        console.event(DisplayEvent::GoingToSleep);
        console.event(DisplayEvent::Woke);
        console.event(DisplayEvent::Removed(TV));
        console.unplug(3, configuration(&[4], 4));
        console.event(DisplayEvent::Connected(external(5, "Monitor")));
        console.event(DisplayEvent::Connected(external(6, "TV")));
        assert_eq!(
            console.report(configuration(&[4], 4)),
            [DisplayEffect::Returned]
        );
        assert_eq!(*console.in_effect(), configuration(&[4, 5, 6], 6));
    }

    #[test]
    fn without_a_built_in_panel_a_request_builds_on_the_one_before() {
        let displays = [
            external(TV, "TV"),
            external(3, "Monitor"),
            external(4, "Projector"),
        ];
        let mut console = Console::start(&displays, &[TV, 3, 4], 4, Memory::new());
        console.event(DisplayEvent::GoingToSleep);
        console.unplug(4, configuration(&[TV, 3], 3));
        console.busy = true;
        console.plug(external(5, "Projector"));
        console.plug(external(6, "Beamer"));
        let asked: Vec<_> = console.requests.iter().map(|(_, asked)| asked).collect();
        assert_eq!(
            asked,
            [
                &configuration(&[TV, 3, 5], 5),
                &configuration(&[TV, 3, 5, 6], 5)
            ]
        );
        console.unplug(5, configuration(&[TV, 3], 3));
        console.answer_all();
        assert_eq!(*console.in_effect(), configuration(&[TV, 3, 6], 3));
    }

    #[test]
    fn a_display_lit_at_last_is_as_any_other() {
        let mut console = Console::start(&[external(TV, "TV")], &[TV], TV, Memory::new());
        console.broken = vec![3];
        console.plug(external(3, "Monitor"));
        console.broken = Vec::new();
        console.busy = true;
        console.plug(external(4, "Projector"));
        console.unplug(TV, configuration(&[3], 3));
        console.answer_all();
        assert_eq!(*console.in_effect(), configuration(&[3, 4], 3));
    }

    #[test]
    fn a_new_display_that_took_over_after_a_wake_keeps_its_role_at_the_next() {
        let mut console = Console::handheld();
        console.plug(external(3, "Projector"));
        console.plug(external(TV, "TV"));
        console.event(DisplayEvent::GoingToSleep);
        console.event(DisplayEvent::Woke);
        console.unplug(TV, configuration(&[PANEL], PANEL));
        console.plug(external(4, "Monitor"));
        console.event(DisplayEvent::GoingToSleep);
        console.event(DisplayEvent::Woke);
        console.unplug(4, configuration(&[PANEL], PANEL));
        console.plug(external(5, "Monitor"));
        assert_eq!(*console.in_effect(), configuration(&[5], 5));
    }

    #[test]
    fn an_awaited_display_takes_its_place_back_from_the_one_that_stood_in() {
        let mut console = Console::handheld();
        console.plug(external(3, "Projector"));
        console.plug(external(TV, "TV"));
        console.event(DisplayEvent::GoingToSleep);
        console.event(DisplayEvent::Woke);
        console.unplug(TV, configuration(&[PANEL], PANEL));
        assert_eq!(*console.in_effect(), configuration(&[3], 3));
        console.event(DisplayEvent::GoingToSleep);
        console.event(DisplayEvent::Woke);
        console.plug(external(4, "TV"));
        assert_eq!(*console.in_effect(), configuration(&[4], 4));

        // Not when the time to return was over before the second sleep.
        console.unplug(4, configuration(&[PANEL], PANEL));
        console.now_ms += RETURN_MS;
        console.event(DisplayEvent::GoingToSleep);
        assert_eq!(
            console.plug(external(5, "TV")).last(),
            Some(&moved("Acme TV"))
        );
    }

    /// xorshift64: the same changes at every run.
    struct Random(u64);

    impl Random {
        fn below(&mut self, limit: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            usize::try_from(self.0 >> 40).unwrap_or(0) % limit
        }
    }

    impl Console {
        /// The compositor's invariant: one display is always on and primary.
        fn fall_back(&mut self) -> Configuration {
            let mut held = self.held.clone();
            held.enabled.retain(|id| self.connected.contains(id));
            if held.primary.is_none_or(|id| !held.enabled.contains(&id)) {
                let mut lights = self.connected.iter().filter(|id| !self.broken.contains(id));
                let panel = self.connected.contains(&PANEL).then_some(PANEL);
                held.primary = panel
                    .or(held.enabled.first().copied())
                    .or(lights.next().copied());
                if let Some(id) = held.primary.filter(|id| !held.enabled.contains(id)) {
                    held.enabled.push(id);
                    held.enabled.sort_unstable();
                }
            }
            held
        }

        /// One change at random; `next_id` is that of the next display.
        fn change(&mut self, random: &mut Random, next_id: &mut u32, breaks: bool) {
            const MODELS: [&str; 4] = ["Broken", "Broken too", "TV", "Monitor"];
            self.now_ms += 1000 * u64::from(random.below(3) == 0);
            match random.below(9) {
                0 | 1 => {
                    for _ in 0..=random.below(2) {
                        let model = MODELS[random.below(MODELS.len())];
                        let display = external(*next_id, model);
                        let key = display.key();
                        let mut changes = self.displays.changes.iter();
                        if self.displays.connected.iter().any(|d| d.key() == key)
                            || changes.any(
                                |change| matches!(change, Change::Connected(d) if d.key() == key),
                            )
                        {
                            continue;
                        }
                        if breaks && model.starts_with("Broken") {
                            self.broken.push(*next_id);
                        }
                        *next_id += 1;
                        self.event(DisplayEvent::Connected(display));
                    }
                    let held = self.fall_back();
                    self.report(held);
                }
                2 => {
                    let externals: Vec<u32> = self
                        .connected
                        .iter()
                        .copied()
                        .filter(|&id| id != PANEL)
                        .collect();
                    if !externals.is_empty() {
                        let id = externals[random.below(externals.len())];
                        self.event(DisplayEvent::Removed(id));
                        let held = self.fall_back();
                        self.report(held);
                    }
                }
                3 if self.connected.contains(&PANEL) => {
                    let closed = self.displays.lid_closed == Some(true);
                    self.event(DisplayEvent::LidClosed(!closed));
                }
                4 => {
                    self.displays.step(random.below(2) == 0, self.now_ms);
                    let effects = self.displays.apply_resting();
                    self.answer(effects);
                }
                5 => {
                    let asleep =
                        self.displays.before_sleep.is_some() && self.displays.woke_ms.is_none();
                    self.event(if asleep {
                        DisplayEvent::Woke
                    } else {
                        DisplayEvent::GoingToSleep
                    });
                }
                _ => {
                    self.answer_next();
                }
            }
        }
    }

    #[test]
    fn changes_at_random_end_on_what_the_displays_call_for() {
        for case in 0..40_000 {
            let (panel, breaks) = (case % 2 == 0, case % 4 < 2);
            let mut random = Random(0x9E37_79B9_7F4A_7C15 ^ (case + 1));
            let mut console = if panel {
                Console::handheld()
            } else {
                Console::start(&[], &[], PANEL, Memory::new())
            };
            let held = console.fall_back();
            console.report(held);
            console.busy = true;
            let mut next_id = TV;
            for _ in 0..4 + case % 20 {
                console.change(&mut random, &mut next_id, breaks);
            }
            let mut effects = Vec::new();
            while let Some(more) = console.answer_next() {
                effects.extend(more);
            }

            let displays = &console.displays;
            let held = console.in_effect();
            assert_eq!(displays.configuration, *held, "case {case}");
            assert!(displays.requests.is_empty(), "case {case}");
            if held.primary.is_some() {
                assert_eq!(displays.shown, displays.shown_now(), "case {case}");
            }
            let lights = |id: &&u32| !console.broken.contains(id);
            if !panel {
                let all: Vec<u32> = console.connected.iter().filter(lights).copied().collect();
                assert_eq!(held.enabled, all, "case {case}: every display is on");
            } else if displays.in_use.is_none_or(|id| lights(&&id)) {
                let target = displays.target(None, None);
                assert!(
                    target.is_some_and(|t| t.is(held)),
                    "case {case}: {console:?}"
                );
                let known = displays.key_in_use().and_then(|key| {
                    let memory = displays.memory.iter();
                    memory.filter(|(k, _)| *k == key).map(|(_, m)| *m).next()
                });
                if displays.mode().is_some() {
                    assert_eq!(displays.mode(), known, "case {case}");
                }
            }
            if !breaks {
                assert!(!effects.contains(&DisplayEffect::Refused), "case {case}");
            }
        }
    }

    #[test]
    fn a_choice_unanswered_stays_the_player_s() {
        let mut console = Console::handheld();
        console.plug(external(3, "Monitor"));
        console.plug(external(TV, "TV"));
        console.busy = true;
        console.choose(Mode::ThisScreen);
        console.unplug(3, configuration(&[TV], TV));
        assert_eq!(console.answer_all(), [DisplayEffect::Remember]);

        let mut console = Console::handheld();
        console.busy = true;
        console.plug(external(TV, "TV"));
        for _ in 0..3 {
            console.displays.step(true, 0);
        }
        let effects = console.displays.apply_resting();
        console.answer(effects);
        assert_eq!(console.answer_all(), [DisplayEffect::Remember]);
    }

    #[test]
    fn only_the_last_place_of_the_picture_is_told() {
        let mut console = Console::handheld();
        console.busy = true;
        console.plug(external(3, "Monitor"));
        console.plug(external(4, "Projector"));
        let effects = console.answer_all();
        let told = effects.iter().filter(|e| **e != DisplayEffect::Remember);
        assert_eq!(told.collect::<Vec<_>>(), [&moved("Acme Projector")]);
    }

    #[test]
    fn a_display_in_use_with_an_unanswered_request_is_the_one_kept() {
        let monitor = external(3, "Monitor");
        let mut console = Console::start(
            &[panel()],
            &[PANEL],
            PANEL,
            vec![(monitor.key(), Mode::ThisScreen)],
        );
        console.plug(external(TV, "TV"));
        console.busy = true;
        console.choose(Mode::ThisScreen);
        console.plug(monitor);
        console.broken = vec![4];
        console.plug(external(4, "Projector"));
        console.answer_all();
        assert_eq!(console.displays.in_use, Some(3));
    }

    #[test]
    fn a_primary_given_back_stays_primary_before_the_answer() {
        let displays = [external(TV, "TV"), external(3, "Monitor")];
        let mut console = Console::start(&displays, &[TV, 3], TV, Memory::new());
        console.event(DisplayEvent::GoingToSleep);
        console.unplug(TV, configuration(&[3], 3));
        console.event(DisplayEvent::Woke);
        console.busy = true;
        console.plug(external(4, "TV"));
        console.plug(external(5, "Projector"));
        console.event(DisplayEvent::GoingToSleep);
        console.answer_all();
        assert_eq!(*console.in_effect(), configuration(&[3, 4, 5], 4));

        console.unplug(4, configuration(&[3, 5], 3));
        console.plug(external(6, "TV"));
        assert_eq!(*console.in_effect(), configuration(&[3, 5, 6], 6));
    }

    #[test]
    fn a_new_display_is_told_though_another_returns() {
        let mut console = Console::handheld();
        console.plug(external(TV, "TV"));
        console.event(DisplayEvent::GoingToSleep);
        console.unplug(TV, configuration(&[PANEL], PANEL));
        console.event(DisplayEvent::Connected(external(4, "TV")));
        assert_eq!(
            console.plug(external(5, "Monitor")),
            [DisplayEffect::Remember, moved("Acme Monitor")]
        );
    }

    #[test]
    fn a_display_that_went_before_the_sleep_does_not_return() {
        let mut console = Console::handheld();
        console.plug(external(3, "Monitor"));
        console.plug(external(TV, "TV"));
        console.unplug(3, configuration(&[TV], TV));
        console.event(DisplayEvent::GoingToSleep);
        console.plug(external(4, "Monitor"));
        assert_eq!(*console.in_effect(), configuration(&[4], 4));
    }

    #[test]
    fn the_same_display_back_with_the_picture_says_nothing() {
        let mut console = Console::start(&[external(TV, "TV")], &[TV], TV, Memory::new());
        console.unplug(TV, Configuration::default());
        console.event(DisplayEvent::Connected(external(3, "TV")));
        assert_eq!(console.report(configuration(&[3], 3)), []);
    }

    #[test]
    fn the_first_display_of_a_console_says_nothing() {
        let mut console = Console::start(&[], &[], PANEL, Memory::new());
        console.event(DisplayEvent::Connected(external(TV, "TV")));
        assert_eq!(console.report(configuration(&[TV], TV)), []);
    }

    #[test]
    fn a_shell_that_starts_waits_for_the_lid_and_says_nothing() {
        let tv = external(TV, "TV");
        for (closed, enabled) in [(true, TV), (false, PANEL)] {
            let mut displays = Displays::new(vec![(tv.key(), Mode::ThisScreen)]);
            displays.handle(DisplayEvent::Connected(panel()), 0);
            displays.handle(DisplayEvent::Connected(tv.clone()), 0);
            let first = DisplayEvent::Configured {
                serial: 0,
                configuration: configuration(&[PANEL, TV], TV),
            };
            assert_eq!(displays.handle(first, 0), []);
            assert_eq!(displays.mode(), None);
            assert_eq!(
                displays.handle(DisplayEvent::LidClosed(closed), 0),
                [DisplayEffect::Configure {
                    serial: 1,
                    enabled: vec![enabled],
                    primary: enabled,
                }]
            );
            let answer = DisplayEvent::Configured {
                serial: 1,
                configuration: configuration(&[enabled], enabled),
            };
            assert_eq!(displays.handle(answer, 0), []);
        }
    }
}
