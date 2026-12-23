//! A fake NetworkManager on a private bus, with a Wi-Fi adapter and a wired port. It keeps its
//! objects as the properties that the real one publishes, and connects as `src/core` of
//! NetworkManager 1.58.1 does: the order of the signals, the fate of volatile profiles and the
//! reasons of the failures are its own. What it leaves out: timing, retries, autoconnection. Test
//! support only: no product binary depends on it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

use anyhow::{Context, Result};
use async_io::block_on;
use futures_util::StreamExt;
use serde::Serialize;
use zbus::connection::Builder;
use zbus::message::{Message, Type};
use zbus::{Connection, DynamicType, MessageStream, OwnedObjectPath, OwnedVariant, Variant};

type Properties = HashMap<String, OwnedVariant>;
/// The properties of an object, by interface.
type Interfaces = HashMap<String, Properties>;
/// The settings of a profile, by section.
type Settings = HashMap<String, Properties>;

pub const PSK: u32 = 0x100;
pub const EAP: u32 = 0x200;
pub const SAE: u32 = 0x400;

const MANAGER: &str = "org.freedesktop.NetworkManager";
const DEVICE: &str = "org.freedesktop.NetworkManager.Device";
const WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";
const WIRED: &str = "org.freedesktop.NetworkManager.Device.Wired";
const ACCESS_POINT: &str = "org.freedesktop.NetworkManager.AccessPoint";
const ACTIVE: &str = "org.freedesktop.NetworkManager.Connection.Active";
const PROFILE: &str = "org.freedesktop.NetworkManager.Settings.Connection";

const ROOT: &str = "/org/freedesktop";
const MANAGER_PATH: &str = "/org/freedesktop/NetworkManager";
const WIFI_DEVICE: &str = "/org/freedesktop/NetworkManager/Devices/2";
const WIRED_DEVICE: &str = "/org/freedesktop/NetworkManager/Devices/3";
const VOLATILE: u32 = 0x4;
const IN_MEMORY: u32 = 0x1;

/// What happens to who connects to a network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// It works, with this password if there is one.
    Works(Option<&'static str>),
    /// The device fails for this reason (`NMDeviceStateReason`).
    Fails(u32),
    /// The connection stays under way.
    Hangs,
}

#[derive(Default)]
struct World {
    objects: HashMap<OwnedObjectPath, Interfaces>,
    /// The settings of the profiles, secrets included.
    settings: HashMap<OwnedObjectPath, Settings>,
    outcomes: HashMap<Vec<u8>, Outcome>,
    /// The networks that do not announce their name, with their RSN security flags.
    hidden: HashMap<Vec<u8>, u32>,
    calls: Vec<String>,
    /// Methods that polkit does not allow.
    denied: Vec<&'static str>,
    /// Profiles that cannot be deleted.
    locked: Vec<OwnedObjectPath>,
    last_id: u32,
}

/// One run of NetworkManager, which goes on until [`FakeNetworkManager::stop`]. The next one can
/// be given its objects.
pub struct FakeNetworkManager {
    bus: Connection,
    world: Arc<Mutex<World>>,
}

/// An error reply: its name and text.
type Failed = (&'static str, String);

fn properties(list: Vec<(&str, Variant<'_>)>) -> Result<Properties> {
    list.into_iter()
        .map(|(name, value)| Ok((name.to_owned(), value.try_to_owned()?)))
        .collect()
}

fn no_path() -> OwnedObjectPath {
    OwnedObjectPath::default()
}

impl FakeNetworkManager {
    /// Starts NetworkManager with a Wi-Fi adapter and a wired port without a cable.
    pub fn start(address: &str) -> Result<FakeNetworkManager> {
        let device = |kind: u32, state: u32| {
            properties(vec![
                ("DeviceType", kind.into()),
                ("State", state.into()),
                ("ActiveConnection", no_path().into()),
            ])
        };
        let mut world = World::default();
        let manager = properties(vec![
            ("WirelessEnabled", true.into()),
            ("WirelessHardwareEnabled", true.into()),
        ])?;
        let access_points = Vec::<OwnedObjectPath>::new();
        for (path, interfaces) in [
            (MANAGER_PATH, vec![(MANAGER, manager)]),
            (
                WIFI_DEVICE,
                vec![
                    (DEVICE, device(2, 30)?),
                    (
                        WIRELESS,
                        properties(vec![("AccessPoints", access_points.into())])?,
                    ),
                ],
            ),
            (
                WIRED_DEVICE,
                vec![
                    (DEVICE, device(1, 20)?),
                    (WIRED, properties(vec![("Carrier", false.into())])?),
                ],
            ),
        ] {
            let interfaces = interfaces
                .into_iter()
                .map(|(name, properties)| (name.to_owned(), properties))
                .collect();
            world.objects.insert(path.try_into()?, interfaces);
        }
        FakeNetworkManager::run(address, Arc::new(Mutex::new(world)))
    }

    fn run(address: &str, world: Arc<Mutex<World>>) -> Result<FakeNetworkManager> {
        let mut calls = block_on(
            Builder::address(address)
                .name(MANAGER)
                .build_message_stream(),
        )?;
        let bus = Connection::from(&calls);
        let fake = FakeNetworkManager { bus, world };
        let served = FakeNetworkManager {
            bus: fake.bus.clone(),
            world: Arc::clone(&fake.world),
        };
        thread::spawn(move || served.serve(&mut calls));
        Ok(fake)
    }

    /// Stops this run; [`Stopped::start`] starts the next, with the same profiles, networks
    /// and connection.
    pub fn stop(self) -> Result<Stopped> {
        block_on(self.bus.clone().close())?;
        Ok(Stopped(Arc::clone(&self.world)))
    }

    fn world(&self) -> MutexGuard<'_, World> {
        self.world.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn serve(&self, calls: &mut MessageStream) {
        while let Some(Ok(call)) = block_on(calls.next()) {
            if call.message_type() == Type::MethodCall {
                // The connection may be closed by the test.
                let _ = self.answer(&call);
            }
        }
    }

    fn answer(&self, call: &Message) -> Result<()> {
        let header = call.header();
        let member = header.member().map(ToString::to_string).unwrap_or_default();
        let path = OwnedObjectPath::from(header.path().context("no path")?.to_owned());
        let world = &mut *self.world();
        if member != "GetManagedObjects" && member != "GetSettings" {
            world.calls.push(member.clone());
        }
        let locked = member == "Delete" && world.locked.contains(&path);
        if locked || world.denied.contains(&member.as_str()) {
            return self.refuse(
                call,
                (
                    "org.freedesktop.NetworkManager.PermissionDenied",
                    "Not authorized for the connection 'Home'".into(),
                ),
            );
        }
        let body = call.body();
        match member.as_str() {
            "GetManagedObjects" => self.reply(call, &world.objects),
            "GetSettings" => match world.settings.get(&path) {
                Some(settings) => {
                    let mut settings = settings.clone();
                    if let Some(security) = settings.get_mut("802-11-wireless-security") {
                        security.remove("psk");
                    }
                    self.reply(call, &settings)
                }
                None => self.unknown(call),
            },
            "Set" => {
                let (interface, name, value): (String, String, OwnedVariant) =
                    body.deserialize()?;
                self.reply(call, &())?;
                self.set(world, MANAGER_PATH, &interface, &name, value.into())
            }
            "RequestScan" => {
                let mut options: Properties = body.deserialize()?;
                self.reply(call, &())?;
                let ssids = options.remove("ssids").map(Vec::<Vec<u8>>::try_from);
                for ssid in ssids.transpose()?.unwrap_or_default() {
                    if let Some(security) = world.hidden.get(&ssid).copied() {
                        self.add_access_point(world, &ssid, 60, security)?;
                    }
                }
                self.set(world, WIFI_DEVICE, WIRELESS, "LastScan", 1_i64.into())
            }
            "ActivateConnection" => {
                let (profile, device, _): (OwnedObjectPath, OwnedObjectPath, OwnedObjectPath) =
                    body.deserialize()?;
                if !world.settings.contains_key(&profile) {
                    return self.unknown(call);
                }
                let active = self.begin(world, &device, &profile)?;
                self.reply(call, &active)?;
                self.conclude(world, &device, &active)
            }
            "AddAndActivateConnection2" => {
                let (settings, device, access_point, options): (
                    Settings,
                    OwnedObjectPath,
                    OwnedObjectPath,
                    Properties,
                ) = body.deserialize()?;
                let settings = match complete(world, settings, &access_point) {
                    Ok(settings) => settings,
                    Err(failed) => return self.refuse(call, failed),
                };
                let volatile = options
                    .get("persist")
                    .is_some_and(|persist| <&str>::try_from(persist).ok() == Some("volatile"));
                let flags = if volatile { VOLATILE | IN_MEMORY } else { 0 };
                let profile = self.add(world, settings, flags)?;
                let active = self.begin(world, &device, &profile)?;
                let result = HashMap::<&str, Variant<'_>>::new();
                self.reply(call, &(&profile, &active, result))?;
                self.conclude(world, &device, &active)
            }
            "DeactivateConnection" => {
                let active: OwnedObjectPath = body.deserialize()?;
                if !world.objects.contains_key(&active) {
                    return self.refuse(
                        call,
                        (
                            "org.freedesktop.NetworkManager.ConnectionNotActive",
                            "The connection was not active.".into(),
                        ),
                    );
                }
                self.reply(call, &())?;
                self.end(world, WIFI_DEVICE, 2)
            }
            "AddConnection2" => {
                let (settings, flags, _): (Settings, u32, Properties) = body.deserialize()?;
                let flags = if flags & 1 != 0 { 0 } else { IN_MEMORY };
                let profile = self.add(world, settings, flags)?;
                self.reply(call, &(profile, HashMap::<&str, Variant<'_>>::new()))
            }
            "Save" => {
                self.reply(call, &())?;
                self.set(world, &path, PROFILE, "Flags", 0_u32.into())
            }
            "Update2" => {
                let (mut settings, _, _): (Settings, u32, Properties) = body.deserialize()?;
                let Some(former) = world.settings.get_mut(&path) else {
                    return self.unknown(call);
                };
                // Settings without secrets keep those there are.
                let security = "802-11-wireless-security";
                let secret = former.get(security).and_then(|it| it.get("psk"));
                if let (Some(secret), Some(security)) = (secret, settings.get_mut(security)) {
                    security.entry("psk".into()).or_insert(secret.clone());
                }
                *former = settings;
                self.reply(call, &())?;
                self.emit(&path, PROFILE, "Updated", &())
            }
            "Delete" => {
                if !world.settings.contains_key(&path) {
                    self.unknown(call)?;
                    return self.remove(world, &path, PROFILE);
                }
                self.reply(call, &())?;
                for device in [WIFI_DEVICE, WIRED_DEVICE] {
                    if active_profile(world, device).as_ref() == Some(&path) {
                        self.end(world, device, 11)?;
                    }
                }
                self.remove(world, &path, PROFILE)
            }
            _ => self.unknown(call),
        }
    }

    fn reply<B: Serialize + DynamicType>(&self, call: &Message, body: &B) -> Result<()> {
        Ok(block_on(self.bus.reply(&call.header(), body))?)
    }

    fn refuse(&self, call: &Message, (name, text): Failed) -> Result<()> {
        Ok(block_on(self.bus.reply_error(&call.header(), name, &text))?)
    }

    fn unknown(&self, call: &Message) -> Result<()> {
        let name = "org.freedesktop.DBus.Error.UnknownMethod";
        self.refuse(call, (name, "No such object or method".into()))
    }

    fn emit<B: Serialize + DynamicType>(
        &self,
        path: &str,
        interface: &str,
        name: &str,
        body: &B,
    ) -> Result<()> {
        let destination = None::<&str>;
        block_on(
            self.bus
                .emit_signal(destination, path, interface, name, body),
        )?;
        Ok(())
    }

    fn set(
        &self,
        world: &mut World,
        path: &str,
        interface: &str,
        name: &str,
        value: Variant<'_>,
    ) -> Result<()> {
        let value = value.try_to_owned()?;
        world
            .objects
            .get_mut(&OwnedObjectPath::try_from(path)?)
            .and_then(|object| object.get_mut(interface))
            .context("no such object")?
            .insert(name.to_owned(), value.clone());
        self.emit(
            path,
            "org.freedesktop.DBus.Properties",
            "PropertiesChanged",
            &(
                interface,
                HashMap::from([(name, value)]),
                Vec::<String>::new(),
            ),
        )
    }

    fn publish(
        &self,
        world: &mut World,
        kind: &str,
        interface: &str,
        properties: Properties,
    ) -> Result<OwnedObjectPath> {
        world.last_id += 1;
        let path = format!("{MANAGER_PATH}/{kind}/{}", world.last_id);
        let path = OwnedObjectPath::try_from(path)?;
        let interfaces = HashMap::from([(interface.to_owned(), properties)]);
        world.objects.insert(path.clone(), interfaces.clone());
        self.emit(
            ROOT,
            "org.freedesktop.DBus.ObjectManager",
            "InterfacesAdded",
            &(&path, interfaces),
        )?;
        Ok(path)
    }

    fn remove(&self, world: &mut World, path: &OwnedObjectPath, interface: &str) -> Result<()> {
        world.objects.remove(path);
        world.settings.remove(path);
        self.emit(
            ROOT,
            "org.freedesktop.DBus.ObjectManager",
            "InterfacesRemoved",
            &(path, vec![interface]),
        )
    }

    fn add(&self, world: &mut World, settings: Settings, flags: u32) -> Result<OwnedObjectPath> {
        let flags = properties(vec![("Flags", flags.into())])?;
        let path = self.publish(world, "Settings", PROFILE, flags)?;
        world.settings.insert(path.clone(), settings);
        Ok(path)
    }

    /// Starts to connect a device, in place of its current connection.
    fn begin(
        &self,
        world: &mut World,
        device: &str,
        profile: &OwnedObjectPath,
    ) -> Result<OwnedObjectPath> {
        self.end(world, device, 3)?;
        let active = properties(vec![
            ("Connection", profile.clone().into()),
            ("State", 1_u32.into()),
        ])?;
        let active = self.publish(world, "ActiveConnection", ACTIVE, active)?;
        self.set(
            world,
            device,
            DEVICE,
            "ActiveConnection",
            active.clone().into(),
        )?;
        self.set(world, device, DEVICE, "State", 50_u32.into())?;
        Ok(active)
    }

    fn conclude(&self, world: &mut World, device: &str, active: &OwnedObjectPath) -> Result<()> {
        let profile = active_profile(world, device).context("no profile")?;
        let settings = world.settings.get(&profile).context("no settings")?;
        let ssid = ssid(settings).unwrap_or_default();
        let password = settings
            .get("802-11-wireless-security")
            .and_then(|security| <&str>::try_from(security.get("psk")?).ok());
        let reason = match world.outcomes.get(&ssid) {
            Some(Outcome::Works(expected)) if *expected == password => {
                self.set(world, device, DEVICE, "State", 100_u32.into())?;
                self.emit(active, ACTIVE, "StateChanged", &(2_u32, 1_u32))?;
                return self.set(world, active, ACTIVE, "State", 2_u32.into());
            }
            Some(Outcome::Works(_)) => 7,
            Some(Outcome::Fails(reason)) => *reason,
            Some(Outcome::Hangs) => return Ok(()),
            None => 53,
        };
        self.set(world, device, DEVICE, "State", 120_u32.into())?;
        self.emit(device, DEVICE, "StateChanged", &(120_u32, 50_u32, reason))?;
        self.end(world, device, 3)
    }

    /// Ends the connection of a device, for a reason (`NMActiveConnectionStateReason`).
    fn end(&self, world: &mut World, device: &str, reason: u32) -> Result<()> {
        let Some(profile) = active_profile(world, device) else {
            return Ok(());
        };
        let active = active(world, device).context("no active connection")?;
        self.emit(&active, ACTIVE, "StateChanged", &(4_u32, reason))?;
        self.set(world, &active, ACTIVE, "State", 4_u32.into())?;
        self.set(world, device, DEVICE, "State", 30_u32.into())?;
        self.set(world, device, DEVICE, "ActiveConnection", no_path().into())?;
        self.remove(world, &active, ACTIVE)?;
        if flags(world, &profile) & VOLATILE != 0 {
            self.remove(world, &profile, PROFILE)?;
        }
        Ok(())
    }

    /// Puts an access point in range, with these RSN security flags.
    pub fn access_point(&self, ssid: &str, strength: u8, security: u32) -> Result<OwnedObjectPath> {
        self.add_access_point(&mut self.world(), ssid.as_bytes(), strength, security)
    }

    /// Puts a network in range that only a search by its name finds.
    pub fn hide(&self, ssid: &str, security: u32) {
        self.world().hidden.insert(ssid.into(), security);
    }

    /// Takes all the access points out of range.
    pub fn clear_access_points(&self) -> Result<()> {
        let world = &mut *self.world();
        for path in access_points(world) {
            self.remove(world, &path, ACCESS_POINT)?;
        }
        let none = Vec::<OwnedObjectPath>::new();
        self.set(world, WIFI_DEVICE, WIRELESS, "AccessPoints", none.into())
    }

    fn add_access_point(
        &self,
        world: &mut World,
        ssid: &[u8],
        strength: u8,
        security: u32,
    ) -> Result<OwnedObjectPath> {
        let access_point = properties(vec![
            ("Ssid", ssid.to_vec().into()),
            ("Strength", strength.into()),
            ("Mode", 2_u32.into()),
            ("Flags", u32::from(security != 0).into()),
            ("WpaFlags", 0_u32.into()),
            ("RsnFlags", security.into()),
        ])?;
        let path = self.publish(world, "AccessPoint", ACCESS_POINT, access_point)?;
        let mut all = access_points(world);
        all.push(path.clone());
        self.set(world, WIFI_DEVICE, WIRELESS, "AccessPoints", all.into())?;
        Ok(path)
    }

    pub fn set_strength(&self, access_point: &OwnedObjectPath, strength: u8) -> Result<()> {
        let world = &mut *self.world();
        self.set(
            world,
            access_point,
            ACCESS_POINT,
            "Strength",
            strength.into(),
        )
    }

    pub fn set_outcome(&self, ssid: &str, outcome: Outcome) {
        self.world().outcomes.insert(ssid.into(), outcome);
    }

    /// Answers nothing until what it gives is dropped.
    pub fn pause(&self) -> Pause<'_> {
        Pause {
            _world: self.world(),
        }
    }

    pub fn deny(&self, method: &'static str) {
        self.world().denied.push(method);
    }

    /// Saves this many copies of the only profile.
    pub fn copy_profile(&self, copies: usize) -> Result<Vec<OwnedObjectPath>> {
        let world = &mut *self.world();
        let settings = world
            .settings
            .values()
            .next()
            .context("no profile")?
            .clone();
        (0..copies)
            .map(|_| self.add(world, settings.clone(), 0))
            .collect()
    }

    /// Something else deletes a profile. The news comes with the answer to the next call about
    /// it.
    pub fn lose_profile(&self, profile: &OwnedObjectPath) {
        self.world().settings.remove(profile);
    }

    pub fn lock_profile(&self, profile: &OwnedObjectPath) {
        self.world().locked.push(profile.clone());
    }

    /// Makes NetworkManager connect to its only profile by itself, if it is allowed to.
    pub fn autoconnect(&self) -> Result<()> {
        if self.setting("connection", "autoconnect") == Some(false) {
            return Ok(());
        }
        let world = &mut *self.world();
        let profile = world.settings.keys().next().context("no profile")?.clone();
        let active = self.begin(world, WIFI_DEVICE, &profile)?;
        self.conclude(world, WIFI_DEVICE, &active)
    }

    /// Ends the wait of a connection that hangs.
    pub fn resume(&self, ssid: &str, outcome: Outcome) -> Result<()> {
        self.set_outcome(ssid, outcome);
        let world = &mut *self.world();
        let active = active(world, WIFI_DEVICE).context("nothing under way")?;
        self.conclude(world, WIFI_DEVICE, &active)
    }

    /// Turns the hardware switch of the radio.
    pub fn set_hardware_switch(&self, on: bool) -> Result<()> {
        let world = &mut *self.world();
        let name = "WirelessHardwareEnabled";
        self.set(world, MANAGER_PATH, MANAGER, name, on.into())
    }

    /// Plugs a cable, which connects if a profile says so.
    pub fn plug_cable(&self) -> Result<()> {
        let world = &mut *self.world();
        self.set(world, WIRED_DEVICE, WIRED, "Carrier", true.into())?;
        self.set(world, WIRED_DEVICE, DEVICE, "State", 30_u32.into())?;
        let wired = world
            .settings
            .iter()
            .find(|(_, settings)| settings.contains_key("802-3-ethernet"))
            .map(|(path, _)| path.clone());
        if let Some(profile) = wired {
            world.outcomes.insert(Vec::new(), Outcome::Works(None));
            let active = self.begin(world, WIRED_DEVICE, &profile)?;
            self.conclude(world, WIRED_DEVICE, &active)?;
        }
        Ok(())
    }

    /// The saved and volatile profiles, each as its password and whether it is saved.
    pub fn profiles(&self) -> Vec<(Option<String>, bool)> {
        let world = self.world();
        world
            .settings
            .iter()
            .map(|(path, settings)| {
                let password = settings
                    .get("802-11-wireless-security")
                    .and_then(|security| <&str>::try_from(security.get("psk")?).ok());
                (password.map(str::to_owned), flags(&world, path) == 0)
            })
            .collect()
    }

    /// The only profile's value of a key.
    pub fn setting<T: TryFrom<OwnedVariant>>(&self, section: &str, key: &str) -> Option<T> {
        let world = self.world();
        let value = world.settings.values().next()?.get(section)?.get(key)?;
        T::try_from(value.clone()).ok()
    }

    /// How many times a method was called.
    pub fn calls(&self, method: &str) -> usize {
        let world = self.world();
        world.calls.iter().filter(|call| *call == method).count()
    }
}

/// NetworkManager while it answers nothing.
pub struct Pause<'a> {
    _world: MutexGuard<'a, World>,
}

/// NetworkManager between two runs.
pub struct Stopped(Arc<Mutex<World>>);

impl Stopped {
    pub fn start(self, address: &str) -> Result<FakeNetworkManager> {
        FakeNetworkManager::run(address, self.0)
    }
}

fn property<T: TryFrom<OwnedVariant>>(
    world: &World,
    path: &str,
    interface: &str,
    name: &str,
) -> Option<T> {
    let path = OwnedObjectPath::try_from(path).ok()?;
    let value = world.objects.get(&path)?.get(interface)?.get(name)?;
    T::try_from(value.clone()).ok()
}

fn flags(world: &World, profile: &str) -> u32 {
    property(world, profile, PROFILE, "Flags").unwrap_or_default()
}

fn access_points(world: &World) -> Vec<OwnedObjectPath> {
    property(world, WIFI_DEVICE, WIRELESS, "AccessPoints").unwrap_or_default()
}

fn active(world: &World, device: &str) -> Option<OwnedObjectPath> {
    property(world, device, DEVICE, "ActiveConnection").filter(|active| *active != no_path())
}

fn active_profile(world: &World, device: &str) -> Option<OwnedObjectPath> {
    property(world, &active(world, device)?, ACTIVE, "Connection")
}

fn ssid(settings: &Settings) -> Option<Vec<u8>> {
    let ssid = settings.get("802-11-wireless")?.get("ssid")?;
    Vec::<u8>::try_from(ssid.clone()).ok()
}

/// Completes the settings of a new profile from its access point, or checks that they say
/// enough without one (`nm_wifi_utils_complete_connection`).
fn complete(
    world: &World,
    mut settings: Settings,
    access_point: &OwnedObjectPath,
) -> std::result::Result<Settings, Failed> {
    let invalid = |text: &str| {
        let name = "org.freedesktop.NetworkManager.Settings.Connection.InvalidProperty";
        (name, text.to_owned())
    };
    let secured = settings.get("802-11-wireless-security");
    let key_management = secured
        .and_then(|security| <&str>::try_from(security.get("key-mgmt")?).ok())
        .map(str::to_owned);
    if *access_point == no_path() {
        let hidden = settings
            .get("802-11-wireless")
            .is_some_and(|wireless| wireless.contains_key("hidden"));
        return if hidden && secured.is_some() == key_management.is_some() {
            Ok(settings)
        } else {
            Err(invalid("not enough without an access point"))
        };
    }
    if property::<Vec<u8>>(world, access_point, ACCESS_POINT, "Ssid") != ssid(&settings) {
        return Err(invalid("connection does not match access point"));
    }
    let security: u32 = property(world, access_point, ACCESS_POINT, "RsnFlags").unwrap_or_default();
    if secured.is_some() != (security != 0) {
        return Err(invalid("security does not match access point"));
    }
    if key_management.as_deref() == Some("wpa-psk") && security & PSK == 0 {
        return Err(invalid("access point does not support PSK"));
    }
    if let Some(secured) = settings.get_mut("802-11-wireless-security") {
        let sae = security & PSK == 0 || key_management.as_deref() == Some("sae");
        let key_management = if sae { "sae" } else { "wpa-psk" };
        let value = Variant::from(key_management)
            .try_to_owned()
            .map_err(|error| invalid(&error.to_string()))?;
        secured.insert("key-mgmt".into(), value);
    }
    Ok(settings)
}
