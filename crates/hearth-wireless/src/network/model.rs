//! What NetworkManager says, turned into what the shell shows, and what the player asks for,
//! turned into calls. Nothing here touches the bus.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{Duration, Instant};

use zbus::{OwnedObjectPath, OwnedVariant};

use super::profile::{self, Purpose, Settings};
use super::state::{
    Command, Connection, Failure, JoinFailure, Link, Network, NetworkId, Passphrase, Refusal,
    Security, Signal, Ssid, State, Wifi, Wired, WiredLink,
};

pub const MANAGER: &str = "org.freedesktop.NetworkManager";
pub const DEVICE: &str = "org.freedesktop.NetworkManager.Device";
pub const WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";
pub const WIRED: &str = "org.freedesktop.NetworkManager.Device.Wired";
pub const ACCESS_POINT: &str = "org.freedesktop.NetworkManager.AccessPoint";
pub const ACTIVE: &str = "org.freedesktop.NetworkManager.Connection.Active";
pub const PROFILE: &str = "org.freedesktop.NetworkManager.Settings.Connection";

type Path = OwnedObjectPath;
pub type Properties = HashMap<String, OwnedVariant>;
/// The properties of an object, by interface.
pub type Interfaces = HashMap<String, Properties>;

/// Something that happened in NetworkManager.
#[derive(Debug)]
pub enum Change {
    Added(Path, Interfaces),
    /// An object lost these interfaces.
    Removed(Path, Vec<String>),
    Properties(Path, String, Properties),
    /// A device entered a state, for a reason (`NMDeviceState`, `NMDeviceStateReason`).
    DeviceState(Path, u32, u32),
    /// So did an active connection (`NMActiveConnectionState`,
    /// `NMActiveConnectionStateReason`).
    ActiveState(Path, u32, u32),
    /// The settings of a profile changed.
    ProfileUpdated(Path),
}

/// A call that carries out a command.
#[derive(Debug)]
pub enum Call {
    SetWifi(bool),
    /// Connects a device to a known network.
    Activate {
        profile: Path,
        device: Path,
    },
    /// Connects a device through a new volatile profile.
    AddAndActivate {
        settings: Settings,
        device: Path,
        access_point: Option<Path>,
    },
    /// Ends an active connection.
    Deactivate(Path),
    /// Turns off the `autoconnect` of a known network, then ends its connection.
    Leave {
        profile: Path,
        active: Path,
    },
    Delete(Vec<Path>),
    /// Adds a profile and saves it.
    Add(Settings),
}

/// What is to be done beside the commands. Nothing waits for its end.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Task {
    /// Saves the volatile profile of a network that works.
    Save(Path),
    /// Deletes a profile that a newer one of the same network replaces.
    Delete(Path),
    /// Turns on the `autoconnect` of a network in use again.
    Autoconnect(Path),
    /// Ends the active connection of a join that takes too long.
    GiveUp(Path),
    /// Looks for a network by its name.
    Scan { device: Path, ssid: Ssid },
}

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// For a join, and for a search by name.
    pub join: Duration,
    /// How long after the end of a scan its last access points come.
    pub results: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Kind {
    Wired,
    Wifi,
    #[default]
    Other,
}

#[derive(Debug, Default)]
struct Device {
    kind: Kind,
    state: u32,
    /// Its active connection, or `/`.
    active: Path,
    access_points: Vec<Path>,
    /// Whether a cable is plugged in.
    carrier: bool,
}

/// `NMDeviceState`: disconnected, and ready to connect.
const DEVICE_DISCONNECTED: u32 = 30;
const DEVICE_ACTIVATED: u32 = 100;
const DEVICE_FAILED: u32 = 120;

impl Device {
    fn is_activating(&self) -> bool {
        (DEVICE_DISCONNECTED + 1..DEVICE_ACTIVATED).contains(&self.state)
    }

    /// How far it is on the way to a connection.
    fn progress(&self) -> u8 {
        match self.state {
            DEVICE_ACTIVATED => 3,
            _ if self.is_activating() => 2,
            DEVICE_DISCONNECTED.. => 1,
            _ => 0,
        }
    }
}

#[derive(Debug, Default)]
struct AccessPoint {
    ssid: Vec<u8>,
    strength: u8,
    /// `NM80211Mode`.
    mode: u32,
    /// `NM80211ApFlags`.
    flags: u32,
    /// `NM80211ApSecurityFlags`, of WPA and of RSN.
    wpa: u32,
    rsn: u32,
}

const MODE_INFRASTRUCTURE: u32 = 2;
const FLAG_PRIVACY: u32 = 0x1;
const KEY_PSK: u32 = 0x100;
const KEY_SAE: u32 = 0x400;
const KEY_OWE: u32 = 0x800;
const KEY_OWE_TRANSITION: u32 = 0x1000;

impl AccessPoint {
    fn security(&self) -> Security {
        let keys = self.wpa | self.rsn;
        if keys & (KEY_PSK | KEY_SAE) != 0 {
            Security::Passphrase
        } else if keys & (KEY_OWE | KEY_OWE_TRANSITION) != 0 {
            Security::Open
        } else if keys != 0 {
            Security::Enterprise
        } else if self.flags & FLAG_PRIVACY != 0 {
            Security::Outdated
        } else {
            Security::Open
        }
    }

    fn takes_wpa3(&self) -> bool {
        self.rsn & KEY_SAE != 0
    }

    /// Whether it takes a password, but not over WPA2.
    fn is_wpa3_only(&self) -> bool {
        self.takes_wpa3() && (self.wpa | self.rsn) & KEY_PSK == 0
    }

    /// The network it belongs to, unless it hides its name.
    fn network(&self) -> Option<NetworkId> {
        if self.mode != MODE_INFRASTRUCTURE || self.ssid.iter().all(|byte| *byte == 0) {
            return None;
        }
        Some(NetworkId {
            ssid: Ssid::new(self.ssid.as_slice()).ok()?,
            security: self.security(),
        })
    }
}

#[derive(Debug, Default)]
struct Active {
    profile: Path,
    /// `NMActiveConnectionState`.
    state: u32,
    /// The player left it or gave it up: whatever becomes of it no longer counts.
    leaving: bool,
    /// It came up, and the `autoconnect` of its profile was seen to then. Whoever turns it off
    /// later is leaving the network.
    autoconnect_settled: bool,
    /// The tasks it called for but [`Task::Autoconnect`], whatever came of them.
    tasks: HashSet<Task>,
}

const ACTIVE_ACTIVATING: u32 = 1;
const ACTIVE_ACTIVATED: u32 = 2;
const ACTIVE_DEACTIVATED: u32 = 4;

/// How far the settings of a profile are read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Reading {
    #[default]
    Due,
    UnderWay,
    Done,
}

#[derive(Debug, Default)]
struct Profile {
    /// `NMSettingsConnectionFlags`.
    flags: u32,
    reading: Reading,
    purpose: Option<Purpose>,
}

const PROFILE_GENERATED: u32 = 0x2;
const PROFILE_VOLATILE: u32 = 0x4;
const PROFILE_EXTERNAL: u32 = 0x8;

impl Profile {
    fn is_kept(&self) -> bool {
        self.flags & (PROFILE_GENERATED | PROFILE_VOLATILE | PROFILE_EXTERNAL) == 0
    }

    /// Whether it is one of Hearth's, not saved yet.
    fn is_on_trial(&self) -> bool {
        self.flags & (PROFILE_GENERATED | PROFILE_VOLATILE | PROFILE_EXTERNAL) == PROFILE_VOLATILE
    }

    fn network(&self) -> Option<&NetworkId> {
        match &self.purpose {
            Some(Purpose::Wifi { network, .. }) => Some(network),
            _ => None,
        }
    }
}

/// The saved profile of a network.
struct Known<'a> {
    profile: &'a Path,
    /// The network is looked for by name.
    hidden: bool,
    /// It is joined over WPA3 only.
    wpa3: bool,
}

/// A join the player asked for, until it succeeds or fails.
#[derive(Debug)]
struct Attempt {
    network: NetworkId,
    /// Its active connection, once NetworkManager has accepted it.
    active: Option<Path>,
    until: Instant,
}

/// A search by name under way.
#[derive(Debug)]
struct Search {
    ssid: Ssid,
    until: Instant,
    /// A scan is to be asked for.
    scan: bool,
    /// One was: the network was not in range before the search.
    scanned: bool,
    /// The scans that ended since.
    ended: u8,
}

/// A scan asked for during another one, which NetworkManager's own may be, is lost. The second
/// one, asked for as the first ends, looks for the name for sure.
const SEARCH_SCANS: u8 = 2;

/// NetworkManager's objects, and the search or join under way.
#[derive(Debug)]
pub struct Model {
    limits: Limits,
    wifi_enabled: bool,
    wifi_hardware_enabled: bool,
    devices: HashMap<Path, Device>,
    access_points: HashMap<Path, AccessPoint>,
    actives: HashMap<Path, Active>,
    profiles: HashMap<Path, Profile>,
    attempt: Option<Attempt>,
    failure: Option<JoinFailure>,
    search: Option<Search>,
    /// The end of a search, not told yet.
    found: Option<(Ssid, Option<NetworkId>)>,
    /// The networks that only a search by name found, and whether they are to be joined over
    /// WPA3 only. Their access points go soon after it.
    hidden: HashMap<NetworkId, bool>,
    /// The signal steps last shown.
    signals: HashMap<NetworkId, Signal>,
}

/// Replaces `field` with a property, if it is there with the right type.
fn update<T: TryFrom<OwnedVariant>>(field: &mut T, properties: &mut Properties, name: &str) {
    if let Some(value) = properties.remove(name).and_then(|v| T::try_from(v).ok()) {
        *field = value;
    }
}

impl Model {
    pub fn new(objects: HashMap<Path, Interfaces>, limits: Limits) -> Model {
        let mut model = Model {
            limits,
            wifi_enabled: false,
            wifi_hardware_enabled: false,
            devices: HashMap::new(),
            access_points: HashMap::new(),
            actives: HashMap::new(),
            profiles: HashMap::new(),
            attempt: None,
            failure: None,
            search: None,
            found: None,
            hidden: HashMap::new(),
            signals: HashMap::new(),
        };
        for (path, interfaces) in objects {
            model.apply(Change::Added(path, interfaces));
        }
        model
    }

    pub fn apply(&mut self, change: Change) {
        match change {
            Change::Added(path, interfaces) => {
                for (interface, properties) in interfaces {
                    match interface.as_str() {
                        DEVICE | WIRELESS | WIRED => {
                            self.devices.entry(path.clone()).or_default();
                        }
                        ACCESS_POINT => {
                            self.access_points.entry(path.clone()).or_default();
                        }
                        ACTIVE => {
                            self.actives.entry(path.clone()).or_default();
                        }
                        PROFILE => {
                            self.profiles.entry(path.clone()).or_default();
                        }
                        _ => {}
                    }
                    self.set_properties(&path, &interface, properties);
                }
            }
            Change::Removed(path, interfaces) => {
                for interface in interfaces {
                    match interface.as_str() {
                        DEVICE => drop(self.devices.remove(&path)),
                        ACCESS_POINT => drop(self.access_points.remove(&path)),
                        ACTIVE => drop(self.actives.remove(&path)),
                        PROFILE => drop(self.profiles.remove(&path)),
                        _ => {}
                    }
                }
            }
            Change::Properties(path, interface, properties) => {
                self.set_properties(&path, &interface, properties);
            }
            Change::DeviceState(path, state, reason) => {
                if state == DEVICE_FAILED
                    && let Some(device) = self.devices.get(&path)
                    && device.kind == Kind::Wifi
                {
                    self.fail(device.active.clone(), device_failure(reason));
                }
            }
            Change::ActiveState(path, state, reason) => {
                if state == ACTIVE_DEACTIVATED && self.is_attempt(&path) {
                    self.fail(path, active_failure(reason));
                }
            }
            Change::ProfileUpdated(path) => {
                if let Some(profile) = self.profiles.get_mut(&path) {
                    profile.reading = Reading::Due;
                }
            }
        }
        self.settle();
    }

    fn set_properties(&mut self, path: &Path, interface: &str, mut properties: Properties) {
        let new = &mut properties;
        match interface {
            MANAGER => {
                update(&mut self.wifi_enabled, new, "WirelessEnabled");
                update(
                    &mut self.wifi_hardware_enabled,
                    new,
                    "WirelessHardwareEnabled",
                );
            }
            DEVICE | WIRELESS | WIRED => {
                let Some(device) = self.devices.get_mut(path) else {
                    return;
                };
                if let Some(kind) = new.remove("DeviceType") {
                    device.kind = match u32::try_from(kind) {
                        Ok(1) => Kind::Wired,
                        Ok(2) => Kind::Wifi,
                        _ => Kind::Other,
                    };
                }
                update(&mut device.state, new, "State");
                update(&mut device.active, new, "ActiveConnection");
                update(&mut device.access_points, new, "AccessPoints");
                if new.contains_key("LastScan")
                    && let Some(search) = self.search.as_mut().filter(|search| search.scanned)
                {
                    search.ended = search.ended.saturating_add(1);
                    search.scan = search.ended < SEARCH_SCANS;
                }
                update(&mut device.carrier, new, "Carrier");
            }
            ACCESS_POINT => {
                let Some(access_point) = self.access_points.get_mut(path) else {
                    return;
                };
                update(&mut access_point.ssid, new, "Ssid");
                update(&mut access_point.strength, new, "Strength");
                update(&mut access_point.mode, new, "Mode");
                update(&mut access_point.flags, new, "Flags");
                update(&mut access_point.wpa, new, "WpaFlags");
                update(&mut access_point.rsn, new, "RsnFlags");
            }
            ACTIVE => {
                let Some(active) = self.actives.get_mut(path) else {
                    return;
                };
                update(&mut active.profile, new, "Connection");
                update(&mut active.state, new, "State");
            }
            PROFILE => {
                if let Some(profile) = self.profiles.get_mut(path) {
                    update(&mut profile.flags, new, "Flags");
                }
            }
            _ => {}
        }
    }

    /// Ends the search that has found its network and the attempt that has succeeded, or that
    /// failed with its active connection gone, and drops the failure that no longer holds.
    fn settle(&mut self) {
        if let Some(search) = &self.search
            && let Some(network) = self.in_range(&search.ssid)
        {
            if search.scanned {
                let wpa3 = self
                    .access_point(&network, false)
                    .is_some_and(|(_, access_point)| access_point.is_wpa3_only());
                self.hidden.insert(network.clone(), wpa3);
            }
            self.found = Some((search.ssid.clone(), Some(network)));
            self.search = None;
        }
        let attempted = self.attempt.as_ref().and_then(|it| it.active.clone());
        if let Some(path) = attempted {
            match self.actives.get(&path) {
                Some(active) if active.state == ACTIVE_ACTIVATED => self.attempt = None,
                Some(_) => {}
                None => self.fail(path, Failure::Other),
            }
        }
        if let (Some(failure), Some((active, _))) = (&self.failure, self.wifi_active())
            && active.state == ACTIVE_ACTIVATED
            && self.network_of(active) == Some(&failure.network)
        {
            self.failure = None;
        }
    }

    fn is_attempt(&self, active: &Path) -> bool {
        self.attempt
            .as_ref()
            .is_some_and(|attempt| attempt.active.as_ref() == Some(active))
    }

    /// The network of this name in range: the strongest that can be joined, if any can.
    fn in_range(&self, ssid: &Ssid) -> Option<NetworkId> {
        let (_, adapter) = self.device(Kind::Wifi)?;
        adapter
            .access_points
            .iter()
            .filter_map(|path| self.access_points.get(path))
            .filter_map(|access_point| Some((access_point.network()?, access_point.strength)))
            .filter(|(network, _)| network.ssid == *ssid)
            .max_by_key(|(network, strength)| (network.security.is_supported(), *strength))
            .map(|(network, _)| network)
    }

    /// Takes in that an active connection failed, which counts if it is the player's attempt.
    fn fail(&mut self, active: Path, reason: Failure) {
        let network = self
            .actives
            .get(&active)
            .and_then(|active| self.network_of(active))
            .cloned();
        let attempted = self.attempt.take_if(|attempt| match &attempt.active {
            Some(attempted) => *attempted == active,
            // NetworkManager's answer is not read yet.
            None => network.as_ref().is_none_or(|it| *it == attempt.network),
        });
        if let Some(Attempt { network, .. }) = attempted {
            self.failure = Some(JoinFailure { network, reason });
        }
    }

    fn network_of(&self, active: &Active) -> Option<&NetworkId> {
        self.profiles.get(&active.profile)?.network()
    }

    /// The device of a kind that Hearth uses: the one that is connected or closest to it,
    /// otherwise the first.
    fn device(&self, kind: Kind) -> Option<(&Path, &Device)> {
        self.devices
            .iter()
            .filter(|(_, device)| device.kind == kind)
            .min_by(|a, b| {
                let rank = |device: &Device| (Reverse(device.progress()), !device.carrier);
                rank(a.1)
                    .cmp(&rank(b.1))
                    .then_with(|| a.0.as_str().cmp(b.0.as_str()))
            })
    }

    /// The Wi-Fi connection under way or established, with its path; not one being left.
    fn wifi_active(&self) -> Option<(&Active, &Path)> {
        let (_, device) = self.device(Kind::Wifi)?;
        let active = self.actives.get(&device.active)?;
        // A device that fails says so before its active connection does.
        (device.state <= DEVICE_ACTIVATED
            && !active.leaving
            && matches!(active.state, ACTIVE_ACTIVATING | ACTIVE_ACTIVATED))
        .then_some((active, &device.active))
    }

    /// The profiles whose settings are to be read; the caller reads each of them once and
    /// gives it to [`Model::profile_read`].
    pub fn profiles_to_read(&mut self) -> Vec<Path> {
        self.profiles
            .iter_mut()
            .filter(|(_, profile)| profile.reading == Reading::Due)
            .map(|(path, profile)| {
                profile.reading = Reading::UnderWay;
                path.clone()
            })
            .collect()
    }

    /// Takes in the settings of a profile, `None` if they could not be read.
    pub fn profile_read(&mut self, path: &Path, purpose: Option<Purpose>) {
        if let Some(profile) = self.profiles.get_mut(path) {
            profile.purpose = purpose;
            if profile.reading == Reading::UnderWay {
                profile.reading = Reading::Done;
            }
        }
        self.settle();
    }

    /// Whether every profile has been read: until then, a known network may look unknown.
    pub fn is_complete(&self) -> bool {
        self.profiles
            .values()
            .all(|profile| profile.reading == Reading::Done)
    }

    /// What there is to do now beside the commands, each thing once.
    pub fn take_tasks(&mut self, now: Instant) -> Vec<Task> {
        let mut tasks = self.maintenance();
        if let Some(Attempt {
            network,
            active: Some(active),
            ..
        }) = self
            .attempt
            .take_if(|it| it.active.is_some() && it.until <= now)
        {
            self.leave(&active);
            self.failure = Some(JoinFailure {
                network,
                reason: Failure::Other,
            });
            tasks.push(Task::GiveUp(active));
        }
        let device = self.scanner().cloned();
        if let Some(search) = &mut self.search {
            if search.ended >= SEARCH_SCANS {
                search.until = search.until.min(now + self.limits.results);
            }
            if let Some(device) = device.filter(|_| search.scan) {
                search.scan = false;
                search.scanned = true;
                let ssid = search.ssid.clone();
                tasks.push(Task::Scan { device, ssid });
            }
        }
        if let Some(Search { ssid, .. }) = self.search.take_if(|search| search.until <= now) {
            self.found = Some((ssid, None));
        }
        tasks
    }

    /// When [`Model::take_tasks`] is due, if nothing happens before.
    pub fn wake(&self) -> Option<Instant> {
        let attempt = self.attempt.as_ref().filter(|it| it.active.is_some());
        let search = self.search.as_ref();
        [
            attempt.map(|attempt| attempt.until),
            search.map(|search| search.until),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// The end of a search by name, once.
    pub fn take_found(&mut self) -> Option<(Ssid, Option<NetworkId>)> {
        self.found.take()
    }

    /// What the profiles call for, given the network in use.
    fn maintenance(&mut self) -> Vec<Task> {
        let Some((active, path)) = self.wifi_active() else {
            return Vec::new();
        };
        if active.state != ACTIVE_ACTIVATED {
            return Vec::new();
        }
        let Some(current) = self.profiles.get(&active.profile) else {
            return Vec::new();
        };
        let mut due = Vec::new();
        let mut settled = active.autoconnect_settled;
        let mut turn_on = None;
        if current.is_on_trial() {
            settled = true;
            due.push(Task::Save(active.profile.clone()));
        } else if current.is_kept()
            && let Some(Purpose::Wifi {
                network,
                autoconnect,
                ..
            }) = &current.purpose
        {
            if !settled && current.reading == Reading::Done {
                settled = true;
                if !autoconnect {
                    turn_on = Some(Task::Autoconnect(active.profile.clone()));
                }
            }
            due.extend(
                self.profiles
                    .iter()
                    .filter(|(path, _)| **path != active.profile)
                    .filter(|(_, it)| it.is_kept() && it.network() == Some(network))
                    .map(|(path, _)| Task::Delete(path.clone())),
            );
        }
        let path = path.clone();
        if let Some(active) = self.actives.get_mut(&path) {
            active.autoconnect_settled = settled;
            due.retain(|task| active.tasks.insert(task.clone()));
        }
        due.extend(turn_on);
        due
    }

    /// The saved profile of a network that worked last.
    fn known(&self, network: &NetworkId) -> Option<Known<'_>> {
        self.profiles
            .iter()
            .filter(|(_, profile)| profile.is_kept())
            .filter_map(|(path, profile)| match &profile.purpose {
                Some(Purpose::Wifi {
                    network: of,
                    last_used,
                    hidden,
                    wpa3,
                    ..
                }) if of == network => {
                    let (hidden, wpa3) = (*hidden, *wpa3);
                    let known = Known {
                        profile: path,
                        hidden,
                        wpa3,
                    };
                    Some((last_used, known))
                }
                _ => None,
            })
            .max_by_key(|(last_used, _)| *last_used)
            .map(|(_, known)| known)
    }

    /// The device to scan with, if it can.
    fn scanner(&self) -> Option<&Path> {
        let (path, device) = self.device(Kind::Wifi)?;
        (self.wifi_enabled && device.state >= DEVICE_DISCONNECTED).then_some(path)
    }

    /// The device to look for all networks with; none during a join or a search by name.
    pub fn idle_scanner(&self) -> Option<&Path> {
        self.scanner()
            .filter(|_| self.attempt.is_none() && self.search.is_none())
    }

    /// Whether Wi-Fi can be used.
    fn check_wifi(&self) -> Result<(), Refusal> {
        let usable = self.wifi_enabled && self.wifi_hardware_enabled;
        match self.device(Kind::Wifi) {
            Some(_) if usable => Ok(()),
            _ => Err(Refusal::Unavailable),
        }
    }

    /// Nothing that `active` does counts from now on.
    fn leave(&mut self, active: &Path) {
        if let Some(active) = self.actives.get_mut(active) {
            active.leaving = true;
        }
    }

    /// Turns a command into a call, `None` if there is nothing to ask of NetworkManager. The
    /// answer to a join is to be given to [`Model::join_accepted`], and a refusal of any
    /// command to [`Model::refused`].
    pub fn plan(&mut self, command: &Command, now: Instant) -> Result<Option<Call>, Refusal> {
        match command {
            Command::SetWifi(on) => {
                self.failure = None;
                Ok(Some(Call::SetWifi(*on)))
            }
            Command::Scan(_) => Ok(None),
            Command::Join {
                network,
                passphrase,
            } => self.join(network, passphrase.as_ref(), now).map(Some),
            Command::Find(ssid) => {
                self.check_wifi()?;
                self.failure = None;
                self.search = Some(Search {
                    ssid: ssid.clone(),
                    until: now + self.limits.join,
                    scan: true,
                    scanned: false,
                    ended: 0,
                });
                self.settle();
                Ok(None)
            }
            Command::CancelJoin => {
                self.search = None;
                let active = self.attempt.take().and_then(|attempt| attempt.active);
                if let Some(active) = &active {
                    self.leave(active);
                }
                Ok(active.map(Call::Deactivate))
            }
            Command::Disconnect => {
                let Some((current, path)) = self.wifi_active().filter(|_| self.attempt.is_none())
                else {
                    return Ok(None);
                };
                let (profile, active) = (current.profile.clone(), path.clone());
                self.failure = None;
                self.leave(&active);
                let kept = self.profiles.get(&profile).is_some_and(Profile::is_kept);
                Ok(Some(if kept {
                    Call::Leave { profile, active }
                } else {
                    Call::Deactivate(active)
                }))
            }
            Command::Forget(network) => {
                self.failure.take_if(|failure| failure.network == *network);
                let profiles: Vec<Path> = self
                    .profiles
                    .iter()
                    .filter(|(_, profile)| profile.network() == Some(network))
                    .map(|(path, _)| path.clone())
                    .collect();
                Ok((!profiles.is_empty()).then_some(Call::Delete(profiles)))
            }
            Command::SetWired(on) => {
                let profile = self.wired_profile().cloned();
                Ok(match (on, profile) {
                    (true, None) => Some(Call::Add(profile::wired())),
                    (false, Some(path)) => Some(Call::Delete(vec![path])),
                    _ => None,
                })
            }
        }
    }

    fn join(
        &mut self,
        network: &NetworkId,
        passphrase: Option<&Passphrase>,
        now: Instant,
    ) -> Result<Call, Refusal> {
        self.check_wifi()?;
        let (device, _) = self.device(Kind::Wifi).ok_or(Refusal::Unavailable)?;
        let device = device.clone();
        let known = self.known(network);
        let found = self.hidden.get(network);
        // What was joined or found over WPA3 is not joined over WPA2 without a word.
        let wpa3 = found == Some(&true) || known.as_ref().is_some_and(|known| known.wpa3);
        let access_point = self.access_point(network, wpa3);
        if access_point.is_none() && self.access_point(network, false).is_some() {
            return Err(Refusal::LessProtected);
        }
        let call = if let (Some(known), None) = (&known, passphrase) {
            Call::Activate {
                profile: known.profile.clone(),
                device,
            }
        } else {
            let passphrase = match (network.security, passphrase) {
                (Security::Open, _) => None,
                (Security::Passphrase, None) => return Err(Refusal::PassphraseNeeded),
                (Security::Passphrase, passphrase) => passphrase,
                (Security::Enterprise | Security::Outdated, _) => {
                    return Err(Refusal::Unsupported);
                }
            };
            let hidden = found.is_some() || known.as_ref().is_some_and(|known| known.hidden);
            let wpa3 = wpa3 || access_point.is_some_and(|(_, it)| it.is_wpa3_only());
            let access_point = access_point.map(|(path, _)| path.clone());
            if access_point.is_none() && known.is_none() && !hidden {
                return Err(Refusal::OutOfRange);
            }
            let in_range = access_point.is_some();
            Call::AddAndActivate {
                settings: profile::wifi(&network.ssid, passphrase, in_range, hidden, wpa3),
                device,
                access_point,
            }
        };
        self.failure = None;
        self.search = None;
        self.attempt = Some(Attempt {
            network: network.clone(),
            active: None,
            until: now + self.limits.join,
        });
        Ok(call)
    }

    /// The access point that stands for a network, of those that take WPA3 if `wpa3` says so:
    /// the strongest, so that a weak one that offers only WPA2 does not lower the protection.
    fn access_point(&self, network: &NetworkId, wpa3: bool) -> Option<(&Path, &AccessPoint)> {
        let (_, adapter) = self.device(Kind::Wifi)?;
        adapter
            .access_points
            .iter()
            .filter_map(|path| Some((path, self.access_points.get(path)?)))
            .filter(|(_, access_point)| access_point.network().as_ref() == Some(network))
            .filter(|(_, access_point)| !wpa3 || access_point.takes_wpa3())
            .max_by_key(|(_, access_point)| (access_point.strength, access_point.is_wpa3_only()))
    }

    /// Takes in that NetworkManager started the join, as an active connection.
    pub fn join_accepted(&mut self, active: Path) {
        let ended = self
            .actives
            .get(&active)
            .is_none_or(|active| active.state == ACTIVE_DEACTIVATED);
        if let Some(attempt) = &mut self.attempt {
            attempt.active = Some(active.clone());
            if ended {
                self.fail(active, Failure::Other);
            }
        }
        self.settle();
    }

    /// Takes in that NetworkManager did not carry out a command.
    pub fn refused(&mut self, command: &Command) {
        match command {
            Command::Join { .. } => self.attempt = None,
            Command::CancelJoin | Command::Disconnect => {
                for active in self.actives.values_mut() {
                    active.leaving = false;
                    // It may have been turned off before the refusal.
                    active.autoconnect_settled = false;
                }
            }
            _ => {}
        }
    }

    fn wired_profile(&self) -> Option<&Path> {
        self.profiles
            .iter()
            .find(|(_, profile)| profile.purpose == Some(Purpose::Wired))
            .map(|(path, _)| path)
    }

    /// What the shell shows.
    pub fn state(&mut self) -> State {
        let networks = self.networks();
        State {
            wifi: self.device(Kind::Wifi).map(|_| Wifi {
                enabled: self.wifi_enabled,
                hardware_blocked: !self.wifi_hardware_enabled,
                networks,
                connection: self.connection(),
                failure: self.failure.clone(),
            }),
            wired: self.device(Kind::Wired).map(|(_, device)| Wired {
                enabled: self.wired_profile().is_some(),
                link: match device.progress() {
                    3 => WiredLink::Connected,
                    2 => WiredLink::Connecting,
                    _ if device.carrier => WiredLink::Disconnected,
                    _ => WiredLink::Unplugged,
                },
            }),
        }
    }

    fn connection(&self) -> Option<Connection> {
        if let Some(attempt) = &self.attempt {
            return Some(Connection {
                network: attempt.network.clone(),
                link: Link::Connecting,
            });
        }
        let (active, _) = self.wifi_active()?;
        Some(Connection {
            network: self.network_of(active)?.clone(),
            link: if active.state == ACTIVE_ACTIVATED {
                Link::Connected
            } else {
                Link::Connecting
            },
        })
    }

    fn networks(&mut self) -> Vec<Network> {
        let mut strengths = BTreeMap::<NetworkId, u8>::new();
        if let Some((_, adapter)) = self.device(Kind::Wifi) {
            for access_point in &adapter.access_points {
                if let Some(access_point) = self.access_points.get(access_point)
                    && let Some(network) = access_point.network()
                {
                    let strength = strengths.entry(network).or_default();
                    *strength = access_point.strength.max(*strength);
                }
            }
        }
        self.signals = strengths
            .into_iter()
            .map(|(network, strength)| {
                let shown = self.signals.get(&network).copied();
                (network, Signal::follow(shown, strength))
            })
            .collect();
        let known: HashSet<&NetworkId> = self
            .profiles
            .values()
            .filter(|profile| profile.is_kept())
            .filter_map(Profile::network)
            .collect();
        let in_range = self.signals.iter().map(|(id, signal)| Network {
            id: id.clone(),
            signal: Some(*signal),
            known: known.contains(id),
        });
        let out_of_range = known
            .iter()
            .filter(|id| !self.signals.contains_key(**id))
            .map(|id| Network {
                id: (*id).clone(),
                signal: None,
                known: true,
            });
        let mut networks: Vec<Network> = in_range.chain(out_of_range).collect();
        let used = self.connection().map(|connection| connection.network);
        networks.sort_by(|a, b| {
            let rank =
                |network: &Network| Reverse((Some(&network.id) == used.as_ref(), network.signal));
            rank(a).cmp(&rank(b)).then_with(|| a.id.cmp(&b.id))
        });
        networks
    }
}

/// What `NMDeviceStateReason` means for a Wi-Fi connection that failed.
fn device_failure(reason: u32) -> Failure {
    match reason {
        // No secrets: the password was refused, and there is no agent to give another.
        7 => Failure::WrongPassphrase,
        // The network was not found.
        53 => Failure::OutOfRange,
        // IP configuration unavailable or expired; DHCP and link-local addressing failed;
        // duplicate address.
        5 | 6 | 15..=17 | 20..=22 | 64 => Failure::NoAddress,
        _ => Failure::Other,
    }
}

/// What `NMActiveConnectionStateReason` means for a connection that ended without its device
/// failing.
fn active_failure(reason: u32) -> Failure {
    match reason {
        5 => Failure::NoAddress,
        // No secrets; login failed.
        9 | 10 => Failure::WrongPassphrase,
        // Among them, what ended it from outside: its device, its profile or another program.
        _ => Failure::Other,
    }
}

#[cfg(test)]
mod tests {
    use zbus::Variant;

    use super::*;

    type Outcome<T> = Result<T, Box<dyn std::error::Error>>;
    type TestResult = Outcome<()>;

    fn path(name: &str) -> Result<Path, zbus::Error> {
        Path::try_from(format!("/{name}"))
    }

    fn added(name: &str, interface: &str, list: &[(&str, Variant<'_>)]) -> zbus::Result<Change> {
        let properties = list
            .iter()
            .map(|(name, value)| Ok(((*name).to_owned(), value.try_to_owned()?)))
            .collect::<zbus::Result<_>>()?;
        let interfaces = Interfaces::from([(interface.to_owned(), properties)]);
        Ok(Change::Added(path(name)?, interfaces))
    }

    const LIMITS: Limits = Limits {
        join: Duration::from_secs(60),
        results: Duration::from_secs(1),
    };

    /// An adapter that connects as `active`, which does not exist yet, next to "Net".
    fn model() -> Result<(Model, NetworkId), Box<dyn std::error::Error>> {
        let mut model = Model::new(HashMap::new(), LIMITS);
        for change in [
            added(
                "manager",
                MANAGER,
                &[
                    ("WirelessEnabled", true.into()),
                    ("WirelessHardwareEnabled", true.into()),
                ],
            )?,
            added(
                "device",
                DEVICE,
                &[
                    ("DeviceType", 2_u32.into()),
                    ("State", 50_u32.into()),
                    ("ActiveConnection", path("active")?.into()),
                ],
            )?,
            added(
                "device",
                WIRELESS,
                &[("AccessPoints", vec![path("ap")?].into())],
            )?,
            added(
                "ap",
                ACCESS_POINT,
                &[
                    ("Ssid", b"Net".to_vec().into()),
                    ("Mode", MODE_INFRASTRUCTURE.into()),
                    ("RsnFlags", KEY_PSK.into()),
                ],
            )?,
        ] {
            model.apply(change);
        }
        let network = NetworkId {
            ssid: Ssid::new("Net")?,
            security: Security::Passphrase,
        };
        Ok((model, network))
    }

    fn join(model: &mut Model, network: &NetworkId) -> TestResult {
        let command = Command::Join {
            network: network.clone(),
            passphrase: Some(Passphrase::new("a password")?),
        };
        let call = model.plan(&command, Instant::now());
        // A call is logged, but never its password.
        assert!(!format!("{call:?}").contains("a password"));
        match call {
            Ok(Some(Call::AddAndActivate { .. })) => Ok(()),
            call => Err(format!("{call:?}").into()),
        }
    }

    fn failure(model: &Model) -> Option<Failure> {
        model.failure.as_ref().map(|failure| failure.reason)
    }

    #[test]
    fn access_points_are_sorted_by_what_joining_them_takes() {
        const EAP: u32 = 0x200;
        const EAP_SUITE_B: u32 = 0x2000;
        for (flags, wpa, rsn, expected) in [
            (0, 0, 0, Security::Open),
            (0, 0, KEY_OWE, Security::Open),
            (0, 0, KEY_OWE_TRANSITION, Security::Open),
            (FLAG_PRIVACY, 0, 0, Security::Outdated),
            (FLAG_PRIVACY, KEY_PSK, 0, Security::Passphrase),
            (FLAG_PRIVACY, 0, KEY_PSK | KEY_SAE, Security::Passphrase),
            (FLAG_PRIVACY, 0, KEY_SAE, Security::Passphrase),
            (FLAG_PRIVACY, 0, EAP, Security::Enterprise),
            (FLAG_PRIVACY, 0, EAP_SUITE_B, Security::Enterprise),
        ] {
            let access_point = AccessPoint {
                flags,
                wpa,
                rsn,
                ..AccessPoint::default()
            };
            assert_eq!(access_point.security(), expected, "{access_point:?}");
        }
    }

    #[test]
    fn hidden_and_ad_hoc_access_points_are_no_networks() {
        for (ssid, mode) in [
            (vec![], MODE_INFRASTRUCTURE),
            (vec![0; 8], MODE_INFRASTRUCTURE),
            (b"Printer".to_vec(), 1),
            (vec![b'a'; 33], MODE_INFRASTRUCTURE),
        ] {
            let access_point = AccessPoint {
                ssid,
                mode,
                ..AccessPoint::default()
            };
            assert_eq!(access_point.network(), None);
        }
    }

    #[test]
    fn a_join_that_ends_before_its_answer_is_read_has_failed() -> TestResult {
        let (mut model, network) = model()?;
        join(&mut model, &network)?;
        model.apply(Change::DeviceState(path("device")?, DEVICE_FAILED, 7));
        model.join_accepted(path("active")?);
        assert_eq!(failure(&model), Some(Failure::WrongPassphrase));
        assert_eq!(model.connection(), None);

        join(&mut model, &network)?;
        assert_eq!(failure(&model), None);
        model.join_accepted(path("active")?);
        assert_eq!(failure(&model), Some(Failure::Other));
        assert_eq!(model.connection(), None);
        Ok(())
    }

    #[test]
    fn a_join_can_fail_without_its_device() -> TestResult {
        for (reason, expected) in [
            (0, Failure::Other),
            (5, Failure::NoAddress),
            (9, Failure::WrongPassphrase),
            (2, Failure::Other),
            (3, Failure::Other),
            (11, Failure::Other),
        ] {
            let (mut model, network) = model()?;
            join(&mut model, &network)?;
            model.apply(added("active", ACTIVE, &[("State", 1_u32.into())])?);
            model.join_accepted(path("active")?);
            model.apply(Change::ActiveState(
                path("active")?,
                ACTIVE_DEACTIVATED,
                reason,
            ));
            assert_eq!(failure(&model), Some(expected), "{reason}");
            assert!(model.attempt.is_none());
        }
        Ok(())
    }

    /// A join under way as `active`, through the volatile profile `trial`.
    fn joining() -> Result<Model, Box<dyn std::error::Error>> {
        let (mut model, network) = model()?;
        join(&mut model, &network)?;
        let active = [
            ("Connection", path("trial")?.into()),
            ("State", ACTIVE_ACTIVATING.into()),
        ];
        model.apply(added("active", ACTIVE, &active)?);
        let flags = [("Flags", PROFILE_VOLATILE.into())];
        model.apply(added("trial", PROFILE, &flags)?);
        model.join_accepted(path("active")?);
        Ok(model)
    }

    /// The join of [`joining`] succeeds.
    fn activated() -> zbus::Result<Change> {
        let state = (
            "State".to_owned(),
            Variant::from(ACTIVE_ACTIVATED).try_into()?,
        );
        Ok(Change::Properties(
            path("active")?,
            ACTIVE.into(),
            Properties::from([state]),
        ))
    }

    #[test]
    fn a_join_given_up_as_it_succeeds_is_not_kept() -> TestResult {
        let mut model = joining()?;
        model.apply(activated()?);
        assert_eq!(
            model.take_tasks(Instant::now()),
            [Task::Save(path("trial")?)]
        );

        let mut model = joining()?;
        let call = model.plan(&Command::CancelJoin, Instant::now());
        assert!(matches!(call, Ok(Some(Call::Deactivate(_)))), "{call:?}");
        model.apply(activated()?);
        assert_eq!(model.take_tasks(Instant::now()), []);
        assert_eq!((model.connection(), failure(&model)), (None, None));
        Ok(())
    }

    fn kept(network: &NetworkId, autoconnect: bool) -> Purpose {
        Purpose::Wifi {
            network: network.clone(),
            last_used: 0,
            autoconnect,
            hidden: false,
            wpa3: false,
        }
    }

    /// The settings of the profile `trial` change, and are read.
    fn updated(model: &mut Model, purpose: Purpose) -> TestResult {
        let trial = path("trial")?;
        model.apply(Change::ProfileUpdated(trial.clone()));
        assert_eq!(model.profiles_to_read(), std::slice::from_ref(&trial));
        model.profile_read(&trial, Some(purpose));
        Ok(())
    }

    #[test]
    fn a_network_that_another_client_leaves_stays_left() -> TestResult {
        let (_, network) = model()?;
        let mut model = joining()?;
        model.apply(activated()?);
        let trial = path("trial")?;
        assert_eq!(
            model.take_tasks(Instant::now()),
            [Task::Save(trial.clone())]
        );
        model.apply(added("trial", PROFILE, &[("Flags", 0_u32.into())])?);
        // It is turned off before the connection ends.
        updated(&mut model, kept(&network, false))?;
        assert_eq!(model.take_tasks(Instant::now()), []);
        Ok(())
    }

    #[test]
    fn a_network_that_could_not_be_left_stays_automatic() -> TestResult {
        let (_, network) = model()?;
        let mut model = joining()?;
        let trial = path("trial")?;
        model.apply(added("trial", PROFILE, &[("Flags", 0_u32.into())])?);
        updated(&mut model, kept(&network, true))?;
        model.apply(activated()?);
        assert_eq!(model.take_tasks(Instant::now()), []);

        let call = model.plan(&Command::Disconnect, Instant::now());
        assert!(matches!(call, Ok(Some(Call::Leave { .. }))), "{call:?}");
        model.apply(Change::ProfileUpdated(trial.clone()));
        model.refused(&Command::Disconnect);
        // What was last read no longer holds.
        assert_eq!(model.take_tasks(Instant::now()), []);
        updated(&mut model, kept(&network, false))?;
        assert_eq!(model.take_tasks(Instant::now()), [Task::Autoconnect(trial)]);
        Ok(())
    }

    #[test]
    fn a_join_has_a_limit() -> TestResult {
        let mut model = joining()?;
        let limit = model.wake().ok_or("no limit")?;
        assert_eq!(model.take_tasks(limit - Duration::from_millis(1)), []);
        assert_eq!(model.take_tasks(limit), [Task::GiveUp(path("active")?)]);
        assert_eq!(model.connection(), None);
        assert_eq!(failure(&model), Some(Failure::Other));
        assert_eq!(model.wake(), None);
        // The connection that ends, or even succeeds, changes nothing.
        model.apply(activated()?);
        assert_eq!(model.take_tasks(limit), []);
        assert_eq!(failure(&model), Some(Failure::Other));
        Ok(())
    }

    #[test]
    fn a_search_by_name_ends_with_its_second_scan() -> TestResult {
        let (mut model, net) = model()?;
        let now = Instant::now();
        let mut find = |ssid: &str| -> Outcome<Ssid> {
            let ssid = Ssid::new(ssid)?;
            let call = model.plan(&Command::Find(ssid.clone()), now);
            assert!(matches!(call, Ok(None)), "{call:?}");
            Ok(ssid)
        };
        let ssid = find("Net")?;
        let elsewhere = find("Elsewhere")?;
        // The first one was in range.
        assert_eq!(model.take_found(), Some((ssid, Some(net))));

        assert!(model.idle_scanner().is_none());
        let scan = [Task::Scan {
            device: path("device")?,
            ssid: elsewhere.clone(),
        }];
        for tasks in [&scan[..], &scan[..], &[]] {
            assert_eq!(model.wake(), Some(now + LIMITS.join));
            assert_eq!(model.take_tasks(now), tasks);
            assert_eq!(model.take_tasks(now), []);
            let ended = added("device", WIRELESS, &[("LastScan", 1_i64.into())])?;
            model.apply(ended);
        }
        // What the last scan found may still come.
        let end = now + LIMITS.results;
        assert_eq!(model.wake(), Some(end));
        assert_eq!(model.take_found(), None);
        assert_eq!(model.take_tasks(end), []);
        assert_eq!(model.take_found(), Some((elsewhere, None)));
        assert_eq!(model.wake(), None);
        Ok(())
    }

    #[test]
    fn properties_of_the_wrong_type_are_ignored() -> TestResult {
        let (mut model, _) = model()?;
        let before = model.state();
        model.apply(added("ap", ACCESS_POINT, &[("Ssid", 7_u32.into())])?);
        model.apply(added(
            "manager",
            MANAGER,
            &[("WirelessEnabled", "no".into())],
        )?);
        model.apply(Change::Properties(
            path("unknown")?,
            DEVICE.into(),
            Properties::new(),
        ));
        assert_eq!(model.state(), before);
        Ok(())
    }
}
