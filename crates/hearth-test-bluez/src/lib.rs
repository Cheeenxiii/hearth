//! A fake BlueZ on a private bus: adapters, devices in range that a search finds, and a
//! pairing that goes as each device's script says. Test support only: no product binary
//! depends on it.
//!
//! It answers as BlueZ 5.88 does by its documentation and source, for the part that
//! `hearth-wireless` uses.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use anyhow::bail;
use async_channel::{Receiver, Sender};
use async_io::{Timer, block_on};
use serde::Serialize;
use zbus::connection::Builder;
use zbus::fdo::{self, ObjectManager};
use zbus::message::Header;
use zbus::object_server::SignalEmitter;
use zbus::{Connection, DynamicType, OwnedObjectPath, OwnedVariant};

const BUS_NAME: &str = "org.bluez";
/// Longest wait for a state of the fake.
const TIMEOUT: Duration = Duration::from_secs(10);
pub const ADAPTER: &str = "/org/bluez/hci0";
pub const OTHER_ADAPTER: &str = "/org/bluez/hci1";
/// How long a removed device that is still in range takes to be found again.
const REDISCOVERY: Duration = Duration::from_millis(20);

/// How the next attempt to pair a device goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Script {
    JustWorks,
    /// It shows a code to compare.
    Confirm(u32),
    /// The player types a code on it, announced twice.
    Type(u32),
    /// It predates Secure Simple Pairing.
    PinCode,
    Refuses,
    DoesNotAnswer,
    /// It answers nothing until the pairing is cancelled.
    Hangs,
    /// It pairs, then refuses every connection.
    DoesNotConnect,
    /// It pairs, then BlueZ is busy connecting it whenever it is asked to, and succeeds after
    /// this many times.
    ConnectsLate(u32),
}

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.bluez.Error")]
enum Error {
    #[zbus(error)]
    Bus(zbus::Error),
    NotReady(String),
    AlreadyExists(String),
    AuthenticationCanceled(String),
    AuthenticationFailed(String),
    ConnectionAttemptFailed(String),
    DoesNotExist(String),
    Failed(String),
    InProgress(String),
}

fn text() -> String {
    "raw text for the log".to_owned()
}

#[derive(Debug, Clone)]
struct Remote {
    alias: &'static str,
    icon: &'static str,
    scripts: VecDeque<Script>,
    /// The script of the last attempt.
    current: Script,
    paired: bool,
    trusted: bool,
    connected: bool,
}

struct Radio {
    /// Whether it can be turned on.
    works: bool,
    powered: bool,
    pairable: bool,
    discovering: bool,
}

#[derive(Default)]
struct World {
    adapters: HashMap<&'static str, Radio>,
    /// The searches to refuse before one starts.
    refused_searches: u32,
    /// Those in range, in the order they are found.
    range: Vec<(&'static str, Remote)>,
    agent: Option<(String, OwnedObjectPath)>,
    default_agent: bool,
    capability: String,
    /// The pairings under way: `true` when the code is typed, `false` when cancelled.
    pairing: HashMap<&'static str, Sender<bool>>,
    calls: Vec<String>,
}

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<World>>);

impl Shared {
    fn world(&self) -> MutexGuard<'_, World> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn call(&self, method: &str, subject: &str) {
        self.world().calls.push(format!("{method} {subject}"));
    }

    /// Reads or changes an adapter, if it is there.
    fn radio<T: Default>(&self, path: &str, use_it: impl FnOnce(&mut Radio) -> T) -> T {
        let mut world = self.world();
        world.adapters.get_mut(path).map(use_it).unwrap_or_default()
    }

    /// Adds an adapter, which the agent that registers makes pairable.
    fn add_radio(&self, path: &'static str, works: bool) {
        let radio = Radio {
            works,
            powered: false,
            pairable: true,
            discovering: false,
        };
        self.world().adapters.insert(path, radio);
    }

    fn change<T>(&self, id: &str, change: impl FnOnce(&mut Remote) -> T) -> Result<T, Error> {
        self.world()
            .range
            .iter_mut()
            .find(|(known, _)| *known == id)
            .map(|(_, remote)| change(remote))
            .ok_or_else(|| Error::DoesNotExist(text()))
    }

    /// Calls the agent as BlueZ does, about the device `id`.
    async fn ask<B: Serialize + DynamicType>(
        &self,
        bus: &Connection,
        method: &str,
        body: &B,
    ) -> zbus::Result<zbus::Message> {
        let (owner, path) = self
            .world()
            .agent
            .clone()
            .ok_or(zbus::Error::InvalidReply)?;
        bus.call_method(Some(owner), path, Some("org.bluez.Agent1"), method, body)
            .await
    }
}

pub fn path(id: &str) -> zbus::Result<OwnedObjectPath> {
    path_on(ADAPTER, id)
}

fn path_on(adapter: &str, id: &str) -> zbus::Result<OwnedObjectPath> {
    OwnedObjectPath::try_from(format!("{adapter}/{id}"))
}

struct Manager(Shared);

#[zbus::interface(name = "org.bluez.AgentManager1")]
impl Manager {
    fn register_agent(
        &self,
        #[zbus(header)] header: Header<'_>,
        agent: OwnedObjectPath,
        capability: String,
    ) -> Result<(), Error> {
        let mut world = self.0.world();
        if world.agent.is_some() {
            return Err(Error::AlreadyExists(text()));
        }
        world.agent = header.sender().map(|sender| (sender.to_string(), agent));
        world.capability = capability;
        Ok(())
    }

    fn request_default_agent(&self, agent: OwnedObjectPath) -> Result<(), Error> {
        let mut world = self.0.world();
        world.default_agent = world.agent.as_ref().is_some_and(|(_, path)| *path == agent);
        if world.default_agent {
            Ok(())
        } else {
            Err(Error::DoesNotExist(text()))
        }
    }
}

struct Adapter {
    path: &'static str,
    shared: Shared,
}

#[zbus::interface(name = "org.bluez.Adapter1")]
impl Adapter {
    #[zbus(property)]
    fn powered(&self) -> bool {
        self.shared.radio(self.path, |radio| radio.powered)
    }

    #[zbus(property)]
    fn set_powered(&self, powered: bool) -> zbus::Result<()> {
        self.shared.call("Powered", self.path);
        self.shared
            .radio(self.path, |radio| radio.powered = powered && radio.works);
        match self.powered() == powered {
            true => Ok(()),
            false => Err(fdo::Error::Failed(text()).into()),
        }
    }

    #[zbus(property)]
    fn pairable(&self) -> bool {
        self.shared.radio(self.path, |radio| radio.pairable)
    }

    #[zbus(property)]
    fn set_pairable(&self, pairable: bool) {
        self.shared.call("Pairable", &pairable.to_string());
        self.shared
            .radio(self.path, |radio| radio.pairable = pairable);
    }

    #[zbus(property)]
    fn discovering(&self) -> bool {
        self.shared.radio(self.path, |radio| radio.discovering)
    }

    fn set_discovery_filter(&self, _filter: HashMap<String, OwnedVariant>) -> Result<(), Error> {
        if self.powered() {
            Ok(())
        } else {
            Err(Error::NotReady(text()))
        }
    }

    async fn start_discovery(
        &self,
        #[zbus(connection)] bus: &Connection,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> Result<(), Error> {
        self.shared.call("StartDiscovery", "");
        if !self.powered() {
            return Err(Error::NotReady(text()));
        }
        let range: Vec<&'static str> = {
            let mut world = self.shared.world();
            if world.refused_searches > 0 {
                world.refused_searches -= 1;
                return Err(Error::Failed(text()));
            }
            world.range.iter().map(|(id, _)| *id).collect()
        };
        let searches = |radio: &mut Radio| std::mem::replace(&mut radio.discovering, true);
        if self.shared.radio(self.path, searches) {
            return Err(Error::InProgress(text()));
        }
        self.discovering_changed(&emitter).await?;
        for id in range {
            find(&self.shared, bus, self.path, id).await?;
        }
        Ok(())
    }

    async fn stop_discovery(
        &self,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> Result<(), Error> {
        self.shared.call("StopDiscovery", "");
        self.shared
            .radio(self.path, |radio| radio.discovering = false);
        Ok(self.discovering_changed(&emitter).await?)
    }

    async fn remove_device(
        &self,
        #[zbus(connection)] bus: &Connection,
        device: OwnedObjectPath,
    ) -> Result<(), Error> {
        let id = device.rsplit_once('/').map_or("", |(_, id)| id).to_owned();
        self.shared.call("RemoveDevice", &id);
        if !bus.object_server().remove::<Device, _>(&device).await? {
            return Err(Error::DoesNotExist(text()));
        }
        let known = self
            .shared
            .world()
            .range
            .iter()
            .map(|(known, _)| *known)
            .find(|known| *known == id);
        if let Some(known) = known {
            self.shared.change(known, |remote| {
                remote.paired = false;
                remote.trusted = false;
                remote.connected = false;
            })?;
            let (shared, bus, adapter) = (self.shared.clone(), bus.clone(), self.path);
            std::thread::spawn(move || {
                block_on(async {
                    Timer::after(REDISCOVERY).await;
                    if shared.radio(adapter, |radio| radio.discovering) {
                        // The test may have ended.
                        let _ = find(&shared, &bus, adapter, known).await;
                    }
                });
            });
        }
        Ok(())
    }
}

/// Publishes a device in range, unless it is there.
async fn find(
    shared: &Shared,
    bus: &Connection,
    adapter: &'static str,
    id: &'static str,
) -> zbus::Result<()> {
    let device = Device {
        path: path_on(adapter, id)?,
        id,
        shared: shared.clone(),
    };
    let path = device.path.clone();
    bus.object_server().at(path, device).await?;
    Ok(())
}

struct Device {
    path: OwnedObjectPath,
    id: &'static str,
    shared: Shared,
}

impl Device {
    fn read<T: Default>(&self, read: impl FnOnce(&mut Remote) -> T) -> T {
        self.shared.change(self.id, read).unwrap_or_default()
    }

    /// Waits for the code to be typed, or for the pairing to be cancelled.
    async fn wait(&self, typed: &Receiver<bool>) -> Result<(), Error> {
        match typed.recv().await {
            Ok(true) => Ok(()),
            _ => Err(Error::AuthenticationCanceled(text())),
        }
    }

    async fn follow_script(
        &self,
        script: Script,
        bus: &Connection,
        typed: &Receiver<bool>,
    ) -> Result<(), Error> {
        let device = &self.path;
        let refused = |_| Error::AuthenticationFailed(text());
        match script {
            Script::JustWorks | Script::DoesNotConnect | Script::ConnectsLate(_) => Ok(()),
            Script::Confirm(passkey) => {
                self.shared
                    .ask(bus, "RequestConfirmation", &(device, passkey))
                    .await
                    .map_err(refused)?;
                Ok(())
            }
            Script::Type(passkey) => {
                for entered in 0..2_u16 {
                    self.shared
                        .ask(bus, "DisplayPasskey", &(device, passkey, entered))
                        .await
                        .map_err(refused)?;
                }
                self.wait(typed).await
            }
            Script::PinCode => {
                let reply = self
                    .shared
                    .ask(bus, "RequestPinCode", &(device,))
                    .await
                    .map_err(refused)?;
                match reply.body().deserialize::<String>()?.as_str() {
                    "0000" => Ok(()),
                    _ => Err(Error::AuthenticationFailed(text())),
                }
            }
            Script::Refuses => Err(Error::AuthenticationFailed(text())),
            Script::DoesNotAnswer => Err(Error::ConnectionAttemptFailed(text())),
            Script::Hangs => self.wait(typed).await,
        }
    }
}

#[zbus::interface(name = "org.bluez.Device1")]
impl Device {
    #[zbus(property)]
    fn address(&self) -> String {
        self.id.trim_start_matches("dev_").replace('_', ":")
    }

    #[zbus(property)]
    fn alias(&self) -> String {
        self.read(|remote| remote.alias.to_owned())
    }

    #[zbus(property)]
    fn icon(&self) -> String {
        self.read(|remote| remote.icon.to_owned())
    }

    #[zbus(property)]
    fn paired(&self) -> bool {
        self.read(|remote| remote.paired)
    }

    #[zbus(property)]
    fn trusted(&self) -> bool {
        self.read(|remote| remote.trusted)
    }

    #[zbus(property)]
    fn set_trusted(&self, trusted: bool) {
        self.shared.call("Trusted", self.id);
        self.read(|remote| remote.trusted = trusted);
    }

    #[zbus(property)]
    fn connected(&self) -> bool {
        self.read(|remote| remote.connected)
    }

    #[zbus(property, name = "RSSI")]
    fn rssi(&self) -> i16 {
        -50
    }

    async fn pair(
        &self,
        #[zbus(connection)] bus: &Connection,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> Result<(), Error> {
        self.shared.call("Pair", self.id);
        let script = self.shared.change(self.id, |remote| {
            if remote.paired {
                return Err(Error::AlreadyExists(text()));
            }
            // Past the last one, the last one goes on.
            if let Some(next) = remote.scripts.pop_front() {
                remote.current = next;
            }
            Ok(remote.current)
        })??;
        let (typed, wait) = async_channel::bounded(1);
        self.shared.world().pairing.insert(self.id, typed);
        let result = self.follow_script(script, bus, &wait).await;
        self.shared.world().pairing.remove(self.id);
        result?;
        self.read(|remote| remote.paired = true);
        Ok(self.paired_changed(&emitter).await?)
    }

    fn cancel_pairing(&self) -> Result<(), Error> {
        self.shared.call("CancelPairing", self.id);
        match self.shared.world().pairing.remove(self.id) {
            Some(pairing) => {
                let _ = pairing.try_send(false);
                Ok(())
            }
            None => Err(Error::DoesNotExist(text())),
        }
    }

    async fn connect(
        &self,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> Result<(), Error> {
        self.shared.call("Connect", self.id);
        let result = self.shared.change(self.id, |remote| {
            let result = match &mut remote.current {
                Script::DoesNotConnect => return Err(Error::Failed(text())),
                Script::ConnectsLate(times) => {
                    *times = times.saturating_sub(1);
                    match *times {
                        0 => Err(Error::InProgress(text())),
                        _ => return Err(Error::InProgress(text())),
                    }
                }
                _ => Ok(()),
            };
            remote.connected = true;
            result
        })?;
        if self.connected() {
            self.connected_changed(&emitter).await?;
        }
        result
    }
}

pub struct FakeBluez {
    bus: Connection,
    shared: Shared,
}

impl FakeBluez {
    pub fn start(address: &str) -> zbus::Result<FakeBluez> {
        let shared = Shared::default();
        shared.add_radio(ADAPTER, true);
        let adapter = Adapter {
            path: ADAPTER,
            shared: shared.clone(),
        };
        let bus = block_on(
            Builder::address(address)
                .serve_at("/", ObjectManager)
                .serve_at("/org/bluez", Manager(shared.clone()))
                .serve_at(ADAPTER, adapter)
                .name(BUS_NAME)
                .build(),
        )?;
        Ok(FakeBluez { bus, shared })
    }

    pub fn stop(self) -> zbus::Result<()> {
        block_on(self.bus.close())
    }

    /// Brings a device in range, in pairing mode.
    pub fn bring(
        &self,
        id: &'static str,
        alias: &'static str,
        icon: &'static str,
        scripts: &[Script],
    ) -> zbus::Result<()> {
        let remote = Remote {
            alias,
            icon,
            scripts: scripts.iter().copied().collect(),
            current: Script::JustWorks,
            paired: false,
            trusted: false,
            connected: false,
        };
        self.shared.world().range.push((id, remote));
        for adapter in [ADAPTER, OTHER_ADAPTER] {
            if self.shared.radio(adapter, |radio| radio.discovering) {
                block_on(find(&self.shared, &self.bus, adapter, id))?;
            }
        }
        Ok(())
    }

    /// Brings a gamepad that this console paired, and that has lost the pairing since.
    pub fn bring_paired(&self, id: &'static str, alias: &'static str) -> zbus::Result<()> {
        self.bring(id, alias, "input-gaming", &[Script::JustWorks])?;
        let paired = self.shared.change(id, |remote| {
            remote.paired = true;
            remote.trusted = true;
        });
        paired.map_err(|_| zbus::Error::InvalidReply)?;
        block_on(find(&self.shared, &self.bus, ADAPTER, id))
    }

    /// The search sees a device again.
    pub fn sight(&self, id: &str) -> zbus::Result<()> {
        block_on(async {
            let server = self.bus.object_server();
            let device = server.interface::<_, Device>(path(id)?).await?;
            device
                .get()
                .await
                .r_s_s_i_changed(device.signal_emitter())
                .await
        })
    }

    pub fn refuse_searches(&self, count: u32) {
        self.shared.world().refused_searches = count;
    }

    /// The player types the code shown for `id`.
    pub fn type_code(&self, id: &str) {
        if let Some(pairing) = self.shared.world().pairing.get(id) {
            let _ = pairing.try_send(true);
        }
    }

    pub fn remove_adapter(&self) -> zbus::Result<()> {
        block_on(self.bus.object_server().remove::<Adapter, _>(ADAPTER))?;
        self.shared.world().adapters.remove(ADAPTER);
        Ok(())
    }

    /// Plugs an adapter, which can be turned on if it `works`.
    pub fn add_adapter(&self, path: &'static str, works: bool) -> zbus::Result<()> {
        self.shared.add_radio(path, works);
        let shared = self.shared.clone();
        block_on(self.bus.object_server().at(path, Adapter { path, shared }))?;
        Ok(())
    }

    /// The adapter that was plugged can be turned on from now on, or not any more.
    pub fn set_works(&self, path: &str, works: bool) {
        self.shared.radio(path, |radio| radio.works = works);
    }

    /// Whether the agent accepts `method` with `body`.
    pub fn asks<B: Serialize + DynamicType>(&self, method: &str, body: &B) -> bool {
        block_on(self.shared.ask(&self.bus, method, body)).is_ok()
    }

    /// How often `method` was called on `subject`.
    pub fn count(&self, method: &str, subject: &str) -> usize {
        let call = format!("{method} {subject}");
        self.shared
            .world()
            .calls
            .iter()
            .filter(|known| **known == call)
            .count()
    }

    /// The capability of the default agent, once there is one.
    pub fn wait_for_agent(&self) -> anyhow::Result<String> {
        self.wait(|world| world.default_agent.then(|| world.capability.clone()))
    }

    /// Waits until this adapter alone is pairable, or none.
    pub fn wait_pairable(&self, only: Option<&str>) -> anyhow::Result<()> {
        self.wait(|world| {
            let mut adapters = world.adapters.iter();
            adapters
                .all(|(path, radio)| radio.pairable == (Some(*path) == only))
                .then_some(())
        })
    }

    pub fn wait_for_call(&self, method: &str, subject: &str) -> anyhow::Result<()> {
        let call = format!("{method} {subject}");
        self.wait(|world| world.calls.contains(&call).then_some(()))
    }

    fn wait<T>(&self, state: impl Fn(&World) -> Option<T>) -> anyhow::Result<T> {
        let deadline = Instant::now() + TIMEOUT;
        while Instant::now() < deadline {
            if let Some(found) = state(&self.shared.world()) {
                return Ok(found);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        bail!("the fake BlueZ did not reach the state")
    }
}
