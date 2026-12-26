//! The console without a controller: who can drive it, and how a gamepad
//! nobody could choose comes to do so (`docs/design/feedback.md`, "No
//! controller" and "Pairing without a controller").
//!
//! While nothing drives the interface, every gamepad in pairing mode is
//! paired. Each one is a claim until its first press, which tells the
//! player's from a neighbour's; the others lose their pairing.

use std::collections::{BTreeMap, BTreeSet};

use hearth_wireless::bluetooth::{Adapter, Command, Device, DeviceId, Event, Failure};

use super::controllers::{Connection, Controller};

/// After the first screen shows and after waking, controllers have this long to
/// come back before one is missed, or announced.
pub const GRACE_MS: u64 = 5000;
/// The same when InputPlumber went away: its unit starts it again within 15 s.
pub const INTERRUPTED_GRACE_MS: u64 = 15_000 + GRACE_MS;
/// After a film, the next one has this long to start before the console waits
/// for a controller, which would pause it.
pub const FILM_GRACE_MS: u64 = 30_000;
/// A gamepad found has this long to be connected as a controller.
pub const CONNECT_MS: u64 = 30_000;
/// It then has this long to be pressed.
pub const PRESS_MS: u64 = 30_000;
/// How long a failure shows, unless another gamepad is found.
pub const FAILED_MS: u64 = 10_000;

/// The `hearth_shell_v1` events about keyboards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyboardEvent {
    Connected {
        id: u32,
        connection: Connection,
        /// Of its Bluetooth device, once known.
        address: Option<String>,
    },
    Removed {
        id: u32,
    },
}

/// What the no-controller state tells the player.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Prompt {
    /// Only a cable can bring a controller: Bluetooth cannot search.
    Cable,
    Searching,
    Connecting(String),
    /// Paired, and waits for its first press; no name when several do.
    Press(Option<String>),
    Failed(String),
}

/// The player numbers of the controllers that came and went.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Changes {
    pub(super) connected: Vec<u32>,
    pub(super) disconnected: Vec<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// BlueZ pairs it, which ends by itself.
    Pairing,
    /// Paired; the compositor has yet to report the controller.
    Paired { until_ms: u64 },
    /// It drives the console at its first press.
    Waiting { until_ms: u64 },
}

/// A gamepad paired here that nobody has pressed yet.
#[derive(Debug, Clone)]
struct Claim {
    device: DeviceId,
    name: String,
    address: String,
    found_ms: u64,
    phase: Phase,
}

#[derive(Debug, Clone)]
struct Failed {
    name: String,
    until_ms: u64,
}

#[derive(Debug, Clone, Copy)]
struct Keyboard {
    connection: Connection,
    /// Whether it drives the interface while it is on.
    drives: bool,
}

impl Keyboard {
    fn is_built_in(&self) -> bool {
        self.connection == Connection::BuiltIn
    }
}

/// A controller that drives the interface.
#[derive(Debug, Clone, Copy)]
struct Driver {
    player: u32,
    connection: Connection,
}

#[derive(Debug, Clone, Default)]
pub(super) struct NoController {
    /// Until the first screen, no controller is missed.
    started: bool,
    grace_until_ms: Option<u64>,
    /// The time that the app in front has to go on with the next film.
    film_grace_until_ms: Option<u64>,
    /// The controllers that drive the interface.
    drivers: BTreeMap<u32, Driver>,
    /// Those that do not before their first press.
    strangers: BTreeSet<u32>,
    keyboards: BTreeMap<u32, Keyboard>,
    built_in_keyboards_off: bool,
    /// Whether automatic pairing was asked for.
    listening: bool,
    open: bool,
    adapter: Option<Adapter>,
    search_failure: Option<Failure>,
    found: Vec<Device>,
    paired: Vec<Device>,
    claims: Vec<Claim>,
    /// The gamepads found since pairing started.
    seen: BTreeSet<DeviceId>,
    failed: Option<Failed>,
}

impl NoController {
    /// The first screen shows.
    pub(super) fn start(&mut self, now_ms: u64) {
        self.started = true;
        self.grace_until_ms = Some(now_ms + GRACE_MS);
    }

    pub(super) fn woke(&mut self, now_ms: u64) {
        self.grace_until_ms = self.started.then_some(now_ms + GRACE_MS);
    }

    /// The controllers that go now come back by themselves.
    pub(super) fn interrupted(&mut self, now_ms: u64) {
        // Without any, a pairing may be under way.
        if self.started && !self.is_alone() {
            self.grace_until_ms = Some(now_ms + INTERRUPTED_GRACE_MS);
        }
    }

    /// A film ended, whose player may have let the controllers turn off.
    pub(super) fn film_ended(&mut self, now_ms: u64) {
        if self.is_alone() {
            self.film_grace_until_ms = Some(now_ms + FILM_GRACE_MS);
        }
    }

    /// The app that showed films is no longer in front.
    pub(super) fn film_left(&mut self) {
        self.film_grace_until_ms = None;
    }

    /// Whether controllers still have the time to come back.
    pub(super) fn in_grace(&self) -> bool {
        !self.started || self.grace_until_ms.is_some() || self.film_grace_until_ms.is_some()
    }

    /// Whether a controller drives the interface.
    pub(super) fn has_controller(&self) -> bool {
        !self.drivers.is_empty()
    }

    /// Whether a controller or a keyboard drives the interface.
    pub(super) fn is_driven(&self) -> bool {
        self.has_controller() || self.driving_keyboards().next().is_some()
    }

    /// The keyboards that drive the interface.
    fn driving_keyboards(&self) -> impl Iterator<Item = &Keyboard> {
        self.keyboards
            .values()
            .filter(|keyboard| self.is_driving(keyboard))
    }

    fn is_driving(&self, keyboard: &Keyboard) -> bool {
        keyboard.drives && !(keyboard.is_built_in() && self.built_in_keyboards_off)
    }

    pub(super) fn has_built_in_keyboard(&self) -> bool {
        self.keyboards.values().any(Keyboard::is_built_in)
    }

    pub(super) fn turn_off_built_in_keyboards(&mut self, off: bool) {
        self.built_in_keyboards_off = off;
    }

    pub(super) fn built_in_keyboards_off(&self) -> bool {
        self.built_in_keyboards_off
    }

    /// Whether turning Bluetooth off would take away the controller `active`,
    /// used last, or without one everything that drives the interface.
    pub(super) fn needs_bluetooth(&self, active: Option<u32>) -> bool {
        if let Some(driver) = active.and_then(|id| self.drivers.get(&id)) {
            return driver.connection == Connection::Bluetooth;
        }
        let drivers = self.drivers.values().map(|driver| driver.connection);
        drivers
            .chain(self.driving_keyboards().map(|keyboard| keyboard.connection))
            .all(|connection| connection == Connection::Bluetooth)
    }

    pub(super) fn adapter(&self) -> Adapter {
        self.adapter.unwrap_or(Adapter::Absent)
    }

    /// Why no search can start.
    pub(super) fn search_failure(&self) -> Option<Failure> {
        self.search_failure
    }

    pub(super) fn found(&self) -> &[Device] {
        &self.found
    }

    pub(super) fn paired(&self) -> &[Device] {
        &self.paired
    }

    /// Whether nothing drives the interface, nor is waited for.
    pub(super) fn is_alone(&self) -> bool {
        !self.in_grace() && !self.is_driven()
    }

    pub(super) fn is_listening(&self) -> bool {
        self.listening
    }

    pub(super) fn is_open(&self) -> bool {
        self.open
    }

    /// Opens or closes the layer; returns whether that changes it.
    pub(super) fn set_open(&mut self, open: bool) -> bool {
        std::mem::replace(&mut self.open, open) != open
    }

    /// Starts or stops automatic pairing. The gamepads nobody pressed lose
    /// their pairing when it stops.
    pub(super) fn listen(&mut self, listening: bool) -> Vec<Command> {
        if std::mem::replace(&mut self.listening, listening) == listening {
            return Vec::new();
        }
        if listening {
            self.seen.clear();
            return vec![Command::StartAutomaticPairing];
        }
        self.failed = None;
        let mut commands = vec![Command::StopAutomaticPairing];
        commands.extend(self.forget_claims());
        commands
    }

    fn forget_claims(&mut self) -> impl Iterator<Item = Command> + use<> {
        let claims = std::mem::take(&mut self.claims);
        claims
            .into_iter()
            .map(|claim| Command::Release(claim.device))
    }

    /// Whether a device that comes drives the interface at once: over
    /// Bluetooth, only one the player paired before. One that BlueZ does not
    /// name can only be that while no other pairing is there.
    fn is_known(&self, connection: Connection, address: Option<&str>) -> bool {
        connection != Connection::Bluetooth
            || match self.paired_at(address) {
                Some(device) => device.trusted,
                None => self.claims.is_empty() && self.paired.iter().all(|device| device.trusted),
            }
    }

    fn paired_at(&self, address: Option<&str>) -> Option<&Device> {
        let address = address?;
        self.paired.iter().find(|device| device.address == address)
    }

    /// Whether `controller` must be pressed while nothing else drives the
    /// interface before it does.
    pub(super) fn is_stranger(&self, id: u32) -> bool {
        self.strangers.contains(&id)
    }

    /// The connected controllers changed, or what BlueZ says of them.
    pub(super) fn controllers_changed(&mut self, connected: &[Controller], now_ms: u64) -> Changes {
        let mut changes = Changes::default();
        self.drivers.retain(|id, driver| {
            let stays = connected.iter().any(|controller| controller.id == *id);
            if !stays {
                changes.disconnected.push(driver.player);
            }
            stays
        });
        self.strangers
            .retain(|id| connected.iter().any(|controller| controller.id == *id));
        for controller in connected {
            let is_trusted = self
                .paired_at(controller.address.as_deref())
                .is_some_and(|device| device.trusted);
            if is_trusted {
                self.strangers.remove(&controller.id);
            } else if self.strangers.contains(&controller.id) {
                continue;
            }
            let is_new = !self.drivers.contains_key(&controller.id);
            if is_new && !self.is_known(controller.connection, controller.address.as_deref()) {
                self.strangers.insert(controller.id);
                continue;
            }
            self.drivers.insert(controller.id, Driver::of(controller));
            if is_new {
                changes.connected.push(controller.number);
            }
        }
        self.await_presses(connected, now_ms);
        changes
    }

    /// The gamepads just paired wait for their first press while the
    /// compositor reports them as controllers.
    pub(super) fn await_presses(&mut self, connected: &[Controller], now_ms: u64) {
        for claim in &mut self.claims {
            let reported = connected
                .iter()
                .any(|controller| controller.address.as_ref() == Some(&claim.address));
            claim.phase = match claim.phase {
                Phase::Paired { .. } if reported => Phase::Waiting {
                    until_ms: now_ms + PRESS_MS,
                },
                Phase::Waiting { until_ms } if !reported => Phase::Paired { until_ms },
                phase => phase,
            };
        }
    }

    /// `controller` was pressed while nothing drove the interface: it does
    /// from now on, its pairing lasts, and the other gamepads paired here lose
    /// theirs. The press does nothing if the pairing is being removed, or if
    /// which one it is cannot be told yet.
    pub(super) fn adopt(&mut self, controller: &Controller) -> Option<Vec<Command>> {
        let address = controller.address.as_deref();
        let own = self
            .claims
            .iter()
            .position(|claim| Some(claim.address.as_str()) == address);
        let is_removed = self
            .paired_at(address)
            .is_some_and(|device| !device.trusted);
        if own.is_none() && (is_removed || !self.claims.is_empty()) {
            return None;
        }
        self.strangers.remove(&controller.id);
        self.drivers.insert(controller.id, Driver::of(controller));
        let own = own.map(|index| Command::Keep(self.claims.remove(index).device));
        Some(own.into_iter().chain(self.forget_claims()).collect())
    }

    /// Returns whether a keyboard that drives the interface connected.
    pub(super) fn keyboard(&mut self, event: KeyboardEvent) -> bool {
        match event {
            KeyboardEvent::Connected {
                id,
                connection,
                address,
            } => {
                let drives = self.is_known(connection, address.as_deref());
                let keyboard = Keyboard { connection, drives };
                let is_driving = self.is_driving(&keyboard);
                self.keyboards.insert(id, keyboard);
                is_driving
            }
            KeyboardEvent::Removed { id } => {
                self.keyboards.remove(&id);
                false
            }
        }
    }

    /// Whether `event` is the first try to pair a gamepad while nothing drives
    /// the interface.
    pub(super) fn finds_gamepad(&mut self, event: &Event) -> bool {
        match event {
            Event::PairingStarted(device) if self.listening => self.seen.insert(device.clone()),
            _ => false,
        }
    }

    /// Whether no pairing of `device` was tried since pairing started.
    #[cfg(test)]
    pub(super) fn is_new(&self, device: &DeviceId) -> bool {
        !self.seen.contains(device)
    }

    pub(super) fn bluetooth(&mut self, event: Event, now_ms: u64) -> Option<Command> {
        match event {
            Event::Adapter(adapter) => self.adapter = Some(adapter),
            Event::SearchFailed(failure) => self.search_failure = Some(failure),
            Event::SearchRecovered => self.search_failure = None,
            Event::Found(found) => self.found = found,
            Event::Paired(paired) => {
                for claim in &mut self.claims {
                    if let Some(device) = paired.iter().find(|device| device.id == claim.device) {
                        claim.address.clone_from(&device.address);
                    }
                }
                self.paired = paired;
            }
            Event::PairingStarted(device) => return self.pairing_started(device, now_ms),
            Event::PairingEnded { device, result } => {
                self.pairing_ended(&device, result.is_ok(), now_ms);
            }
            // Gamepads pair without a code.
            Event::Confirm { .. }
            | Event::ShowCode { .. }
            | Event::CodeWithdrawn
            | Event::ForgetFailed { .. } => {}
        }
        None
    }

    fn pairing_started(&mut self, device: DeviceId, now_ms: u64) -> Option<Command> {
        if !self.listening {
            // It began before the client heard that nobody waits for it.
            return Some(Command::Release(device));
        }
        self.failed = None;
        self.claims.retain(|claim| claim.device != device);
        let found = self.found.iter().find(|found| found.id == device);
        self.claims.push(Claim {
            name: found.map(|found| found.name.clone()).unwrap_or_default(),
            address: found.map(|found| found.address.clone()).unwrap_or_default(),
            device,
            found_ms: now_ms,
            phase: Phase::Pairing,
        });
        None
    }

    fn pairing_ended(&mut self, device: &DeviceId, paired: bool, now_ms: u64) {
        let Some(index) = self.claims.iter().position(|claim| claim.device == *device) else {
            return;
        };
        if paired {
            let claim = &mut self.claims[index];
            claim.phase = Phase::Paired {
                until_ms: claim.found_ms + CONNECT_MS,
            };
        } else {
            let claim = self.claims.remove(index);
            self.fail(claim.name, now_ms);
        }
    }

    fn fail(&mut self, name: String, now_ms: u64) {
        self.failed = Some(Failed {
            name,
            until_ms: now_ms + FAILED_MS,
        });
    }

    pub(super) fn tick(&mut self, now_ms: u64) -> Vec<Command> {
        for grace in [&mut self.grace_until_ms, &mut self.film_grace_until_ms] {
            grace.take_if(|until| now_ms >= *until);
        }
        self.failed.take_if(|failed| now_ms >= failed.until_ms);
        let (late, claims) = std::mem::take(&mut self.claims)
            .into_iter()
            .partition(|claim| claim.until_ms().is_some_and(|until| now_ms >= until));
        self.claims = claims;
        let late: Vec<Claim> = late;
        late.into_iter()
            .map(|claim| {
                if matches!(claim.phase, Phase::Paired { .. }) {
                    self.fail(claim.name.clone(), now_ms);
                }
                Command::Release(claim.device)
            })
            .collect()
    }

    pub(super) fn next_deadline_ms(&self) -> Option<u64> {
        let claims = self.claims.iter().filter_map(Claim::until_ms);
        self.grace_until_ms
            .into_iter()
            .chain(self.film_grace_until_ms)
            .chain(self.failed.as_ref().map(|failed| failed.until_ms))
            .chain(claims)
            .min()
    }

    pub(super) fn prompt(&self) -> Prompt {
        let mut waiting = self
            .claims
            .iter()
            .filter(|claim| matches!(claim.phase, Phase::Waiting { .. }));
        if let Some(claim) = waiting.next() {
            return Prompt::Press(waiting.next().is_none().then(|| claim.name.clone()));
        }
        if let Some(claim) = self.claims.last() {
            Prompt::Connecting(claim.name.clone())
        } else if let Some(failed) = &self.failed {
            Prompt::Failed(failed.name.clone())
        } else if self.adapter() != Adapter::Absent && self.search_failure.is_none() {
            Prompt::Searching
        } else {
            Prompt::Cable
        }
    }
}

impl Driver {
    fn of(controller: &Controller) -> Self {
        Self {
            player: controller.number,
            connection: controller.connection,
        }
    }
}

impl Claim {
    fn until_ms(&self) -> Option<u64> {
        match self.phase {
            Phase::Pairing => None,
            Phase::Paired { until_ms } | Phase::Waiting { until_ms } => Some(until_ms),
        }
    }
}
