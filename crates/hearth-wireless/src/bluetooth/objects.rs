//! What BlueZ publishes, as far as the console uses it.

use std::collections::HashMap;
use std::time::Instant;

use tracing::warn;
use zbus::fdo::ManagedObjects;
use zbus::names::{OwnedInterfaceName, OwnedUniqueName};
use zbus::{Array, Message, OwnedObjectPath, OwnedVariant};

use super::{Device, DeviceId, Kind};

pub const ADAPTER: &str = "org.bluez.Adapter1";
pub const DEVICE: &str = "org.bluez.Device1";

/// The longest name kept, in characters.
const NAME_LIMIT: usize = 64;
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

#[derive(Debug, Default)]
pub struct AdapterObject {
    pub powered: bool,
    pub pairable: bool,
    pub discovering: bool,
}

impl AdapterObject {
    fn update(&mut self, properties: &Properties) {
        for (name, value) in properties {
            match name.as_str() {
                "Powered" => self.powered = flag(value),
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

    /// Whether the search saw it in pairing mode. A classic device answers a search in no other
    /// mode; a low energy one says so.
    pub fn in_pairing_mode(&self) -> bool {
        self.seen.is_some()
            && self
                .advertising
                .is_none_or(|flags| flags & DISCOVERABLE != 0)
    }

    /// Its name, or none while only its address is known.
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
        }
    }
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

#[derive(Debug, Default)]
pub struct Objects {
    adapters: HashMap<OwnedObjectPath, AdapterObject>,
    devices: HashMap<OwnedObjectPath, DeviceObject>,
}

impl Objects {
    pub fn new(objects: ManagedObjects) -> Objects {
        let mut known = Objects::default();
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

    /// Takes in `signal`; during a search, notes `now` as the time a device was first seen.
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
        if seen
            && searching
            && let Some(device) = self.devices.get_mut(&path)
        {
            device.seen.get_or_insert(now);
        }
    }

    /// Starts a search: only the devices in range now count as seen.
    pub fn forget_sightings(&mut self, now: Instant) {
        for device in self.devices.values_mut() {
            device.seen = device.rssi.map(|_| now);
        }
    }

    /// The adapter in use. Numbers depend on the order the kernel finds adapters in, which is
    /// the same at each boot, and not on which was there first.
    pub fn adapter(&self) -> Option<(&OwnedObjectPath, &AdapterObject)> {
        self.adapters.iter().min_by_key(|(path, _)| {
            let digits = path.trim_start_matches(|c: char| !c.is_ascii_digit());
            (digits.parse().unwrap_or(u32::MAX), path.as_str())
        })
    }

    /// Takes in what BlueZ was just asked and did: its signal may come after its answer.
    pub fn set_pairable(&mut self, adapter: &OwnedObjectPath, on: bool) {
        if let Some(adapter) = self.adapters.get_mut(adapter) {
            adapter.pairable = on;
        }
    }

    /// The device just paired left its pairing mode: only a new sighting counts.
    pub fn forget_sighting(&mut self, device: &OwnedObjectPath) {
        if let Some(device) = self.devices.get_mut(device) {
            device.seen = None;
        }
    }

    pub fn has_adapter(&self, path: &OwnedObjectPath) -> bool {
        self.adapters.contains_key(path)
    }

    pub fn device(&self, path: &OwnedObjectPath) -> Option<&DeviceObject> {
        self.devices.get(path)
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

/// Characters that change how the text around them reads, or that nothing shows.
fn is_invisible(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
}

/// A name from outside, on one line and of bounded length.
pub fn clean(name: &str) -> String {
    let spaced: String = name
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| !is_invisible(*c))
        .collect();
    let words = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = words.chars().take(NAME_LIMIT).collect();
    short.trim_end().to_owned()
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
    fn names_are_one_clean_line_of_bounded_length() {
        assert_eq!(clean("  8BitDo\tPro\n2 "), "8BitDo Pro 2");
        assert_eq!(clean("Pad\u{0}\u{1b}[31m\u{202e}x"), "Pad[31mx");
        assert_eq!(clean(&"é".repeat(300)).chars().count(), NAME_LIMIT);
        assert_eq!(clean("\u{7}\n"), "");
    }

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
    fn the_adapter_in_use_has_the_lowest_number() -> zbus::Result<()> {
        let mut objects = Objects::default();
        assert!(objects.adapter().is_none());
        for path in ["/org/bluez/hci10", "/org/bluez/hci2"] {
            let path = OwnedObjectPath::try_from(path)?;
            objects.adapters.insert(path, AdapterObject::default());
        }
        let (path, _) = objects.adapter().ok_or(zbus::Error::MissingField)?;
        assert_eq!(path.as_str(), "/org/bluez/hci2");
        Ok(())
    }
}
