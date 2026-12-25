//! The devices of a home: a list that each of its consoles holds whole, and that has no
//! master ([ADR 0070](../../../docs/adr/0070-one-home-of-paired-devices.md#the-devices-of-a-home)).
//!
//! An entry adds a device and a removal takes one out for ever. Each is a [`Statement`]
//! signed by the device that made it. Two devices that meet give each other all they hold,
//! and each judges what it receives by what it knows itself:
//!
//! - an entry counts when a console that this device accepts signed it;
//! - a removal counts when a console or a home service that this device ever accepted signed
//!   it, even one that was removed since: two consoles that removed each other are both out;
//! - nothing that a removed device signed is accepted after its removal is known. A device
//!   that no console still in vouches for is [set aside](DeviceList::undecided), until one
//!   signs its entry again or removes it.
//!
//! The entries of removed devices stay in the list, since they lead to the devices they added.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::key::{PublicKey, SecretKey, Signature};

/// Entries and removals that a list holds at most, far above what a home needs.
pub const MAX_STATEMENTS: usize = 1024;

/// Bytes of the text of a statement at most.
const MAX_BODY: usize = 2048;

/// Characters of the name of a device at most.
pub const MAX_DEVICE_NAME: usize = 32;

/// What a device is, as the player decided on the console that added it. Its rights follow.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DeviceKind {
    Console,
    HomeService,
    /// A phone, a tablet, an e-reader or a computer that runs an application.
    Application,
    /// One that a newer version knows. It is passed on, and has no rights here.
    #[serde(other)]
    Unknown,
}

impl DeviceKind {
    /// Whether it holds the whole list and exchanges saves and games.
    pub fn is_keeper(self) -> bool {
        matches!(self, Self::Console | Self::HomeService)
    }
}

/// A device of the home.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Device {
    /// The key that names the device, and that signs its statements.
    pub key: PublicKey,
    /// The key by which it proves itself on the network. The program that faces the network
    /// holds this one alone.
    pub transport: PublicKey,
    pub kind: DeviceKind,
    pub name: String,
    /// Grows each time the entry of the device is written again.
    pub version: u32,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
struct RemovedDevice {
    key: PublicKey,
}

/// A text and who signed it. The text is kept as it came, so that what a newer version adds
/// to it is passed on.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize, Deserialize)]
pub struct Statement {
    pub by: PublicKey,
    pub body: String,
    pub signature: Signature,
}

const ENTRY: &str = "entry";
const REMOVAL: &str = "removal";

impl Statement {
    fn sign(key: &SecretKey, context: &str, said: &impl Serialize) -> Result<Self, ListError> {
        let body = serde_json::to_string(said).map_err(|_| ListError::Invalid)?;
        Ok(Self {
            by: key.public(),
            signature: key.sign(context, body.as_bytes()),
            body,
        })
    }

    /// What it says, if it was signed for the use `context`.
    fn read<'a, T: Deserialize<'a>>(&'a self, context: &str) -> Option<T> {
        if self.body.len() > MAX_BODY
            || !self
                .by
                .verifies(context, self.body.as_bytes(), &self.signature)
        {
            return None;
        }
        serde_json::from_str(&self.body).ok()
    }
}

/// All that a list holds, as two devices give it to each other and as it is stored.
#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct Statements {
    pub entries: Vec<Statement>,
    pub removals: Vec<Statement>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
pub enum ListError {
    #[error("not the entry of a device")]
    Invalid,
    #[error("this device was removed, and comes back only with a new key")]
    Removed,
    #[error("no such device in the home")]
    Unknown,
    #[error("the list of devices is full")]
    Full,
}

/// What a list learnt from another.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub struct Changes {
    pub added: Vec<Device>,
    pub removed: Vec<Device>,
    /// Whether anything is to be stored, and passed on.
    pub changed: bool,
}

/// The entries of one device, one for each device that signed one.
type Entries = BTreeMap<PublicKey, (Device, Statement)>;

/// The devices of the home, as one of them knows them.
#[derive(Clone, Debug)]
pub struct DeviceList {
    own: PublicKey,
    entries: BTreeMap<PublicKey, Entries>,
    /// Each removed device, with the removals of it by who signed them.
    removals: BTreeMap<PublicKey, BTreeMap<PublicKey, Statement>>,
    /// The console that a home service was paired with first: it signs no entry of its own
    /// to begin from.
    anchor: Option<PublicKey>,
}

impl DeviceList {
    /// The list of the device `own`, which knows no other yet.
    pub fn new(own: PublicKey) -> Self {
        Self {
            own,
            entries: BTreeMap::new(),
            removals: BTreeMap::new(),
            anchor: None,
        }
    }

    /// The list of a device that signs no entry, such as the home service: it believes what
    /// `anchor`, the console it was paired with, says.
    pub fn anchored(own: PublicKey, anchor: PublicKey) -> Self {
        Self {
            anchor: Some(anchor),
            ..Self::new(own)
        }
    }

    /// The list that the device stored. What is damaged is left out.
    pub fn restore(own: PublicKey, anchor: Option<PublicKey>, stored: Statements) -> Self {
        let mut list = Self {
            anchor,
            ..Self::new(own)
        };
        // Everything stored was accepted when it came, whatever was removed since.
        for statement in stored.entries {
            if let Some(device) = read_entry(&statement) {
                list.insert(device, statement);
            }
        }
        for statement in stored.removals {
            if let Some(key) = read_removal(&statement) {
                list.removals
                    .entry(key)
                    .or_default()
                    .insert(statement.by, statement);
            }
        }
        list
    }

    /// Everything the list holds.
    pub fn statements(&self) -> Statements {
        Statements {
            entries: self
                .entries
                .values()
                .flat_map(BTreeMap::values)
                .map(|(_, statement)| statement.clone())
                .collect(),
            removals: self
                .removals
                .values()
                .flat_map(BTreeMap::values)
                .cloned()
                .collect(),
        }
    }

    pub fn own(&self) -> PublicKey {
        self.own
    }

    /// The other devices of the home, those set aside left out.
    pub fn devices(&self) -> impl Iterator<Item = &Device> {
        let vouched = self.vouched();
        self.known()
            .filter(move |device| vouched.contains(&device.key))
    }

    /// The device of the home that proves itself with `transport`.
    pub fn by_transport(&self, transport: &PublicKey) -> Option<&Device> {
        self.devices().find(|device| device.transport == *transport)
    }

    pub fn device(&self, key: &PublicKey) -> Option<&Device> {
        self.devices().find(|device| device.key == *key)
    }

    /// The devices that nobody still in vouches for, each with those that had added it.
    /// Nothing is exchanged with them until a console [keeps](Self::keep) or
    /// [removes](Self::remove) them.
    pub fn undecided(&self) -> impl Iterator<Item = (&Device, Vec<&Device>)> {
        let vouched = self.vouched();
        self.known()
            .filter(move |device| !self.is_removed(&device.key) && !vouched.contains(&device.key))
            .map(|device| (device, self.added_by(&device.key)))
    }

    /// The devices that would be set aside without `key`.
    pub fn depending_on(&self, key: &PublicKey) -> impl Iterator<Item = &Device> {
        let mut without = self.clone();
        // Never kept: only who would be out of the list counts here.
        without.removals.entry(*key).or_default();
        let vouched = without.vouched();
        let key = *key;
        self.devices()
            .filter(move |device| device.key != key && !vouched.contains(&device.key))
    }

    /// Whether the device of this key was removed.
    pub fn is_removed(&self, key: &PublicKey) -> bool {
        self.removals.contains_key(key)
    }

    /// Whether `transport` is the key of a device that was removed.
    pub fn is_removed_transport(&self, transport: &PublicKey) -> bool {
        self.known()
            .any(|device| device.transport == *transport && self.is_removed(&device.key))
    }

    /// Adds a device that was just paired, or writes the entry of one again, under another
    /// name for instance. The player confirmed it on this console.
    pub fn add(&mut self, key: &SecretKey, device: &Device) -> Result<Device, ListError> {
        if self.is_removed(&device.key) {
            return Err(ListError::Removed);
        }
        if key.public() != self.own || device.key == self.own || !is_valid(device) {
            return Err(ListError::Invalid);
        }
        let version = self
            .entries
            .get(&device.key)
            .into_iter()
            .flat_map(BTreeMap::values)
            .map(|(known, _)| known.version.saturating_add(1))
            .max()
            .unwrap_or(1);
        let device = Device {
            version,
            ..device.clone()
        };
        let statement = Statement::sign(key, ENTRY, &device)?;
        self.has_room(&device.key, &statement)?;
        self.insert(device.clone(), statement);
        Ok(device)
    }

    /// Keeps a device whose entry only a removed one had signed.
    pub fn keep(&mut self, key: &SecretKey, device: &PublicKey) -> Result<Device, ListError> {
        let device = self
            .known()
            .find(|known| known.key == *device)
            .cloned()
            .ok_or(ListError::Unknown)?;
        self.add(key, &device)
    }

    /// Takes a device out of the home for ever. The device itself does so to leave.
    pub fn remove(&mut self, key: &SecretKey, device: &PublicKey) -> Result<(), ListError> {
        if key.public() != self.own {
            return Err(ListError::Invalid);
        }
        if *device != self.own && !self.entries.contains_key(device) {
            return Err(ListError::Unknown);
        }
        let statement = Statement::sign(key, REMOVAL, &RemovedDevice { key: *device })?;
        self.removals
            .entry(*device)
            .or_default()
            .insert(self.own, statement);
        Ok(())
    }

    /// Takes in what another device of the home holds.
    pub fn merge(&mut self, received: &Statements) -> Changes {
        let before: BTreeMap<PublicKey, Device> =
            self.devices().map(|d| (d.key, d.clone())).collect();
        let entries = received
            .entries
            .iter()
            .take(MAX_STATEMENTS)
            .filter(|statement| !self.holds_entry(statement))
            .filter_map(|statement| Some((read_entry(statement)?, statement)))
            .collect::<Vec<_>>();
        let removals = received
            .removals
            .iter()
            .take(MAX_STATEMENTS)
            .filter(|statement| !self.holds_removal(statement))
            .filter_map(|statement| Some((read_removal(statement)?, statement)))
            .collect::<Vec<_>>();

        // The removals come last: what they say of a device must not keep away those that it
        // had added before, which others accepted then.
        let mut changed = false;
        let mut waiting = entries;
        loop {
            let vouched = self.vouched();
            let (accepted, refused): (Vec<_>, Vec<_>) = waiting
                .into_iter()
                .partition(|(_, statement)| self.may_add(&statement.by, &vouched));
            waiting = refused;
            if accepted.is_empty() {
                break;
            }
            for (device, statement) in accepted {
                if device.key != self.own && self.has_room(&device.key, statement).is_ok() {
                    changed |= self.insert(device, statement.clone());
                }
            }
        }
        for (key, statement) in removals {
            let is_known = key == self.own || self.entries.contains_key(&key);
            let held: usize = self.removals.values().map(BTreeMap::len).sum();
            if is_known && held < MAX_STATEMENTS && self.may_remove(&statement.by, &key) {
                self.removals
                    .entry(key)
                    .or_default()
                    .insert(statement.by, statement.clone());
                changed = true;
            }
        }

        let after: BTreeMap<PublicKey, Device> =
            self.devices().map(|d| (d.key, d.clone())).collect();
        Changes {
            added: difference(&after, &before),
            removed: difference(&before, &after)
                .into_iter()
                .filter(|device| self.is_removed(&device.key))
                .collect(),
            changed,
        }
    }

    /// The present entry of every device that ever was in the home, but for this one.
    fn known(&self) -> impl Iterator<Item = &Device> {
        self.entries.values().filter_map(|entries| {
            // An entry that only a removed device signed says less than any other.
            entries
                .iter()
                .max_by_key(|(by, (device, statement))| {
                    (!self.is_removed(by), device.version, &statement.signature)
                })
                .map(|(_, (device, _))| device)
        })
    }

    /// Those that signed an entry of a device.
    fn added_by(&self, key: &PublicKey) -> Vec<&Device> {
        let Some(entries) = self.entries.get(key) else {
            return Vec::new();
        };
        self.known()
            .filter(|device| entries.contains_key(&device.key))
            .collect()
    }

    /// The devices, this one included, that a console still in added, or that added
    /// themselves here by being paired.
    fn vouched(&self) -> BTreeSet<PublicKey> {
        let mut vouched: BTreeSet<PublicKey> = [Some(self.own), self.anchor]
            .into_iter()
            .flatten()
            .filter(|key| !self.is_removed(key))
            .chain(self.sole_removers())
            .collect();
        vouched.insert(self.own);
        loop {
            let more: Vec<PublicKey> = self
                .entries
                .iter()
                .filter(|(key, entries)| {
                    !vouched.contains(*key)
                        && !self.is_removed(key)
                        && entries.keys().any(|by| self.may_add(by, &vouched))
                })
                .map(|(key, _)| *key)
                .collect();
            if more.is_empty() {
                return vouched;
            }
            vouched.extend(more);
        }
    }

    /// The consoles that alone removed one that had added them. Their player has just decided
    /// there who stays, so they are not asked about. Where two did, one may be a thief's:
    /// the player says which.
    fn sole_removers(&self) -> impl Iterator<Item = PublicKey> {
        self.removals.iter().filter_map(|(removed, removals)| {
            let mut removers = removals.keys().filter(|by| *by != removed);
            let remover = *removers.next()?;
            let was_added_by_it = self
                .entries
                .get(&remover)
                .is_some_and(|entries| entries.contains_key(removed));
            (removers.next().is_none() && was_added_by_it && !self.is_removed(&remover))
                .then_some(remover)
        })
    }

    /// Whether an entry signed by `key` counts, when the devices `vouched` are in.
    fn may_add(&self, key: &PublicKey, vouched: &BTreeSet<PublicKey>) -> bool {
        vouched.contains(key)
            && (*key == self.own
                || self.anchor == Some(*key)
                || self.kind_ever(key) == Some(DeviceKind::Console))
    }

    /// Whether the removal of `device` signed by `key` counts: a device may leave, and
    /// consoles and home services remove others, even once they are out themselves.
    fn may_remove(&self, key: &PublicKey, device: &PublicKey) -> bool {
        key == device
            || *key == self.own
            || self.anchor == Some(*key)
            || self.kind_ever(key).is_some_and(DeviceKind::is_keeper)
    }

    fn kind_ever(&self, key: &PublicKey) -> Option<DeviceKind> {
        self.known()
            .find(|device| device.key == *key)
            .map(|device| device.kind)
    }

    fn holds_entry(&self, statement: &Statement) -> bool {
        self.entries.values().any(|entries| {
            entries
                .get(&statement.by)
                .is_some_and(|(_, known)| known == statement)
        })
    }

    fn holds_removal(&self, statement: &Statement) -> bool {
        self.removals
            .values()
            .any(|removals| removals.get(&statement.by) == Some(statement))
    }

    fn has_room(&self, device: &PublicKey, statement: &Statement) -> Result<(), ListError> {
        let replaces = self
            .entries
            .get(device)
            .is_some_and(|entries| entries.contains_key(&statement.by));
        let held: usize = self.entries.values().map(BTreeMap::len).sum();
        if replaces || held < MAX_STATEMENTS {
            Ok(())
        } else {
            Err(ListError::Full)
        }
    }

    /// Puts an entry in the place of an older one of the same device by the same signer.
    /// False when the one that is there stays.
    fn insert(&mut self, device: Device, statement: Statement) -> bool {
        let entries = self.entries.entry(device.key).or_default();
        let order = |device: &Device, statement: &Statement| (device.version, statement.signature);
        if entries
            .get(&statement.by)
            .is_some_and(|(known, held)| order(known, held) >= order(&device, &statement))
        {
            return false;
        }
        entries.insert(statement.by, (device, statement));
        true
    }
}

/// The devices of `these` that `others` does not have.
fn difference(
    these: &BTreeMap<PublicKey, Device>,
    others: &BTreeMap<PublicKey, Device>,
) -> Vec<Device> {
    these
        .iter()
        .filter(|(key, _)| !others.contains_key(key))
        .map(|(_, device)| device.clone())
        .collect()
}

fn read_entry(statement: &Statement) -> Option<Device> {
    statement.read(ENTRY).filter(is_valid)
}

fn read_removal(statement: &Statement) -> Option<PublicKey> {
    let removed: RemovedDevice = statement.read(REMOVAL)?;
    Some(removed.key)
}

fn is_valid(device: &Device) -> bool {
    is_device_name(&device.name) && device.key != device.transport
}

/// Whether a device can have this name: it shows on the other consoles.
pub fn is_device_name(name: &str) -> bool {
    let is_format = |c: char| matches!(c, '\u{200e}' | '\u{200f}' | '\u{61c}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    (1..=MAX_DEVICE_NAME).contains(&name.chars().count())
        && name.trim() == name
        && !name.contains(|c: char| c.is_control() || is_format(c))
}
