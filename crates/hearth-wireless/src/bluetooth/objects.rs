//! What BlueZ publishes, as far as the console uses it.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use tracing::warn;
use zbus::fdo::ManagedObjects;
use zbus::names::{OwnedInterfaceName, OwnedUniqueName};
use zbus::{Array, Message, OwnedObjectPath, OwnedVariant};

use super::{Device, DeviceId, Kind};
use crate::names::clean;

pub const ADAPTER: &str = "org.bluez.Adapter1";
pub const DEVICE: &str = "org.bluez.Device1";

/// The bits of `AdvertisingFlags` a low energy device sets in pairing mode: limited and general
/// discoverable.
const DISCOVERABLE: u8 = 0b11;

type Properties = HashMap<String, OwnedVariant>;
type Interfaces = HashMap<OwnedInterfaceName, Properties>;

/// A signal of BlueZ.
pub struct Signal {
    pub sender: OwnedUniqueName,
    path: OwnedObjectPath,
    change: Change,
}

enum Change {
    Added(Interfaces),
    Removed(Vec<OwnedInterfaceName>),
    Properties {
        interface: OwnedInterfaceName,
        changed: Properties,
        invalidated: Vec<String>,
    },
}

impl Signal {
    /// None for a signal of no interest.
    pub fn read(message: &Message) -> Option<Signal> {
        let header = message.header();
        let sender = header.sender()?.to_owned().into();
        let body = message.body();
        let read = match (header.interface()?.as_str(), header.member()?.as_str()) {
            ("org.freedesktop.DBus.ObjectManager", "InterfacesAdded") => body
                .deserialize()
                .map(|(path, interfaces)| (path, Change::Added(interfaces))),
            ("org.freedesktop.DBus.ObjectManager", "InterfacesRemoved") => body
                .deserialize()
                .map(|(path, interfaces)| (path, Change::Removed(interfaces))),
            ("org.freedesktop.DBus.Properties", "PropertiesChanged") => {
                let path = header.path()?.to_owned().into();
                body.deserialize().map(|(interface, changed, invalidated)| {
                    let change = Change::Properties {
                        interface,
                        changed,
                        invalidated,
                    };
                    (path, change)
                })
            }
            _ => return None,
        };
        match read {
            Ok((path, change)) => Some(Signal {
                sender,
                path,
                change,
            }),
            Err(error) => {
                warn!(%error, "a signal of BlueZ cannot be read");
                None
            }
        }
    }
}

/// What the client switches on an adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Switch {
    Power,
    /// Whether it takes part in new pairings.
    Pairable,
}

impl Switch {
    pub fn property(self) -> &'static str {
        match self {
            Self::Power => "Powered",
            Self::Pairable => "Pairable",
        }
    }
}

#[derive(Debug, Default)]
pub struct AdapterObject {
    pub powered: bool,
    /// A switch of the device keeps it off.
    pub blocked: bool,
    pub pairable: bool,
    pub discovering: bool,
}

impl AdapterObject {
    fn update(&mut self, properties: &Properties) {
        for (name, value) in properties {
            match name.as_str() {
                "Powered" => self.powered = flag(value),
                "PowerState" => self.blocked = text(value) == Some("off-blocked"),
                "Pairable" => self.pairable = flag(value),
                "Discovering" => self.discovering = flag(value),
                _ => {}
            }
        }
    }
}

#[derive(Debug, Default)]
pub struct DeviceObject {
    alias: String,
    address: String,
    pub kind: Option<Kind>,
    pub paired: bool,
    pub trusted: bool,
    pub connected: bool,
    /// Only low energy devices have them.
    advertising: Option<u8>,
    /// The strength of its signal, for one in range.
    pub rssi: Option<i16>,
    /// When the search under way first saw it.
    pub seen: Option<Instant>,
    /// When that search last saw it in pairing mode.
    last_in_pairing_mode: Option<Instant>,
    /// How long that search has seen it in pairing mode without a connection.
    pub pairing_mode_for: Duration,
}

impl DeviceObject {
    fn update(&mut self, properties: &Properties) {
        for (name, value) in properties {
            match name.as_str() {
                "Alias" => self.alias = clean(text(value).unwrap_or_default()),
                "Address" => {
                    self.address = text(value).unwrap_or_default().to_ascii_lowercase();
                }
                "Icon" => self.kind = text(value).and_then(kind),
                "Paired" => self.paired = flag(value),
                "Trusted" => self.trusted = flag(value),
                "Connected" => self.connected = flag(value),
                "RSSI" => self.rssi = i16::try_from(&**value).ok(),
                "AdvertisingFlags" => {
                    self.advertising = <&Array<'_>>::try_from(&**value)
                        .ok()
                        .and_then(|flags| flags.get(0).ok().flatten());
                }
                _ => {}
            }
        }
    }

    fn invalidate(&mut self, properties: &[String]) {
        for name in properties {
            match name.as_str() {
                "Icon" => self.kind = None,
                "RSSI" => self.rssi = None,
                "AdvertisingFlags" => self.advertising = None,
                _ => {}
            }
        }
    }

    /// The search sees it `now`. Two sightings in pairing mode count for the time between them,
    /// `longest_gap` at most.
    fn sight(&mut self, now: Instant, longest_gap: Duration) {
        self.seen.get_or_insert(now);
        if self.in_pairing_mode() {
            let last = self.last_in_pairing_mode.replace(now);
            let gap = last.map_or(Duration::ZERO, |last| now.saturating_duration_since(last));
            self.pairing_mode_for += gap.min(longest_gap);
        }
    }

    /// Only a sighting from now on counts, or none but `seen`.
    fn forget_sightings(&mut self, seen: Option<Instant>) {
        self.seen = seen;
        self.last_in_pairing_mode = None;
        self.pairing_mode_for = Duration::ZERO;
    }

    /// Whether the search saw it in pairing mode. A classic device answers a search in no other
    /// mode; a low energy one says so.
    pub fn in_pairing_mode(&self) -> bool {
        self.seen.is_some()
            && self
                .advertising
                .is_none_or(|flags| flags & DISCOVERABLE != 0)
    }

    /// Its name, or none while only its address is known or if there is nothing to see in it.
    pub fn name(&self) -> Option<&str> {
        (!self.alias.is_empty() && !is_address(&self.alias)).then_some(&self.alias)
    }

    pub fn describe(&self, id: &DeviceId, kind: Kind) -> Device {
        Device {
            id: id.clone(),
            name: self.name().unwrap_or(&self.address).to_owned(),
            address: self.address.clone(),
            kind,
            connected: self.connected,
            trusted: self.trusted,
        }
    }
}

/// The last two bytes of the address in the path of a device, for the log: the whole of it is
/// personal data.
pub fn short(path: &str) -> &str {
    path.get(path.len().saturating_sub(5)..).unwrap_or_default()
}

impl DeviceId {
    /// The last part of the object path, which BlueZ makes from the address: `dev_` and six
    /// bytes. It keeps it when a device reveals another address by pairing.
    pub fn of(path: &OwnedObjectPath) -> DeviceId {
        let name = path.rsplit_once('/').map_or("", |(_, name)| name);
        DeviceId(name.to_owned())
    }

    pub fn path(&self, adapter: &OwnedObjectPath) -> Option<OwnedObjectPath> {
        OwnedObjectPath::try_from(format!("{}/{}", adapter.as_str(), self.0)).ok()
    }
}

#[derive(Debug)]
pub struct Objects {
    adapters: HashMap<OwnedObjectPath, AdapterObject>,
    devices: HashMap<OwnedObjectPath, DeviceObject>,
    /// The longest time between two sightings of a device that counts as time in pairing mode.
    longest_gap: Duration,
}

impl Objects {
    pub fn new(objects: ManagedObjects, longest_gap: Duration) -> Objects {
        let mut known = Objects {
            adapters: HashMap::new(),
            devices: HashMap::new(),
            longest_gap,
        };
        for (path, interfaces) in objects {
            known.add(path, interfaces);
        }
        known
    }

    fn add(&mut self, path: OwnedObjectPath, interfaces: Interfaces) {
        for (interface, properties) in interfaces {
            match interface.as_str() {
                ADAPTER => {
                    let mut adapter = AdapterObject::default();
                    adapter.update(&properties);
                    self.adapters.insert(path.clone(), adapter);
                }
                DEVICE => {
                    let mut device = DeviceObject::default();
                    device.update(&properties);
                    self.devices.insert(path.clone(), device);
                }
                _ => {}
            }
        }
    }

    /// Takes in `signal`; during a search, notes that a device is seen `now`.
    pub fn apply(&mut self, signal: Signal, searching: bool, now: Instant) {
        let Signal { path, change, .. } = signal;
        let seen = match change {
            Change::Added(interfaces) => {
                self.add(path.clone(), interfaces);
                true
            }
            Change::Removed(interfaces) => {
                for interface in interfaces {
                    match interface.as_str() {
                        ADAPTER => drop(self.adapters.remove(&path)),
                        DEVICE => drop(self.devices.remove(&path)),
                        _ => {}
                    }
                }
                false
            }
            Change::Properties {
                interface,
                changed,
                invalidated,
            } => match interface.as_str() {
                ADAPTER => {
                    if let Some(adapter) = self.adapters.get_mut(&path) {
                        adapter.update(&changed);
                    }
                    false
                }
                DEVICE => {
                    if let Some(device) = self.devices.get_mut(&path) {
                        device.update(&changed);
                        device.invalidate(&invalidated);
                    }
                    changed.contains_key("RSSI")
                }
                _ => false,
            },
        };
        if let Some(device) = self.devices.get_mut(&path) {
            if seen && searching {
                device.sight(now, self.longest_gap);
            }
            if device.connected {
                device.last_in_pairing_mode = None;
                device.pairing_mode_for = Duration::ZERO;
            }
        }
    }

    /// Starts a search: only the devices in range now count as seen.
    pub fn forget_sightings(&mut self, now: Instant) {
        for device in self.devices.values_mut() {
            device.forget_sightings(device.rssi.map(|_| now));
        }
    }

    pub fn adapter(&self, path: &OwnedObjectPath) -> Option<&AdapterObject> {
        self.adapters.get(path)
    }

    /// The adapters by number. The kernel numbers them as it finds them, so that an adapter may
    /// have another number after a restart.
    pub fn adapters(&self) -> Vec<(&OwnedObjectPath, &AdapterObject)> {
        let mut adapters: Vec<_> = self.adapters.iter().collect();
        adapters.sort_by_key(|(path, _)| {
            let digits = path.trim_start_matches(|c: char| !c.is_ascii_digit());
            (digits.parse().unwrap_or(u32::MAX), path.as_str())
        });
        adapters
    }

    /// Takes in what BlueZ was just asked and did: its signal may come after its answer.
    pub fn set_switch(&mut self, adapter: &OwnedObjectPath, switch: Switch, on: bool) {
        if let Some(adapter) = self.adapters.get_mut(adapter) {
            match switch {
                Switch::Power => adapter.powered = on,
                Switch::Pairable => adapter.pairable = on,
            }
        }
    }

    /// The device just paired left its pairing mode: only a new sighting counts.
    pub fn forget_sighting(&mut self, device: &OwnedObjectPath) {
        if let Some(device) = self.devices.get_mut(device) {
            device.forget_sightings(None);
        }
    }

    /// Whether the adapter that knows the device at `device` is on.
    pub fn is_on(&self, device: &OwnedObjectPath) -> bool {
        self.adapters.iter().any(|(path, adapter)| {
            adapter.powered && DeviceId::of(device).path(path).as_ref() == Some(device)
        })
    }

    /// What BlueZ just accepted: its signal comes later.
    pub fn set_trusted(&mut self, device: &OwnedObjectPath) {
        if let Some(device) = self.devices.get_mut(device) {
            device.trusted = true;
        }
    }

    pub fn device(&self, path: &OwnedObjectPath) -> Option<&DeviceObject> {
        self.devices.get(path)
    }

    /// Every pairing of a device that the console has a use for, by path: a device may have one
    /// on each adapter.
    pub fn paired(&self) -> Vec<(&OwnedObjectPath, DeviceId, Kind, &DeviceObject)> {
        let mut paired: Vec<_> = self
            .devices
            .iter()
            .filter(|(_, device)| device.paired)
            .filter_map(|(path, device)| Some((path, DeviceId::of(path), device.kind?, device)))
            .collect();
        paired.sort_by_key(|(path, ..)| path.as_str());
        paired
    }

    /// The devices of `adapter` that the console has a use for.
    pub fn devices(
        &self,
        adapter: &OwnedObjectPath,
    ) -> impl Iterator<Item = (DeviceId, Kind, &DeviceObject)> {
        self.devices.iter().filter_map(move |(path, device)| {
            let (parent, _) = path.rsplit_once('/')?;
            (parent == adapter.as_str()).then_some((DeviceId::of(path), device.kind?, device))
        })
    }
}

fn flag(value: &OwnedVariant) -> bool {
    bool::try_from(&**value).unwrap_or_default()
}

fn text(value: &OwnedVariant) -> Option<&str> {
    <&str>::try_from(&**value).ok()
}

fn kind(icon: &str) -> Option<Kind> {
    match icon {
        "input-gaming" => Some(Kind::Gamepad),
        "input-keyboard" => Some(Kind::Keyboard),
        "audio-headset" | "audio-headphones" | "audio-card" => Some(Kind::Audio),
        _ => None,
    }
}

/// Whether `name` is an address and nothing else, as BlueZ names a device whose name it does
/// not know.
fn is_address(name: &str) -> bool {
    let mut bytes = 0;
    let all = name.split(['-', ':']).all(|byte| {
        bytes += 1;
        byte.len() == 2 && byte.bytes().all(|digit| digit.is_ascii_hexdigit())
    });
    all && bytes == 6
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_not_a_name() {
        assert!(is_address("AA-BB-CC-DD-EE-FF"));
        assert!(is_address("aa:bb:cc:00:11:22"));
        assert!(!is_address("AA-BB-CC-DD-EE"));
        assert!(!is_address("Pad-BB-CC-DD-EE-FF"));
        assert!(!is_address(""));
    }

    #[test]
    fn icons_tell_the_kinds_of_use_to_the_console() {
        assert_eq!(kind("input-gaming"), Some(Kind::Gamepad));
        assert_eq!(kind("input-keyboard"), Some(Kind::Keyboard));
        assert_eq!(kind("audio-headphones"), Some(Kind::Audio));
        assert_eq!(kind("input-mouse"), None);
        assert_eq!(kind("phone"), None);
    }

    #[test]
    fn adapters_are_sorted_by_number() -> zbus::Result<()> {
        let mut objects = Objects::new(ManagedObjects::new(), Duration::ZERO);
        for path in ["/org/bluez/hci10", "/org/bluez/hci2"] {
            let path = OwnedObjectPath::try_from(path)?;
            objects.adapters.insert(path, AdapterObject::default());
        }
        let paths: Vec<&str> = objects.adapters().iter().map(|it| it.0.as_str()).collect();
        assert_eq!(paths, ["/org/bluez/hci2", "/org/bluez/hci10"]);
        Ok(())
    }

    #[test]
    fn a_name_with_nothing_to_see_is_no_name() {
        let named = |alias: &str| DeviceObject {
            alias: clean(alias),
            ..DeviceObject::default()
        };
        assert_eq!(named("\u{61c} Pad\u{200b}").name(), Some("Pad"));
        assert_eq!(named("\u{61c}\u{3164}").name(), None);
    }
}
