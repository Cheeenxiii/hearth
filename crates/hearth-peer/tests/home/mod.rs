//! A home for the tests of this crate: devices whose stores are kept in memory, but for the
//! bytes of files, and a relay that cuts what goes between two of them.

#![allow(dead_code, reason = "each test program uses a part of it")]

pub mod relay;
pub mod store;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use hearth_id::{GameId, ProfileId};
use hearth_peer::{
    Device, DeviceKind, Digits, Event, Friend, Introduction, Node, NodeSettings, PublicKey,
    SecretKey, Services,
};
use hearth_save::Digest;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::timeout;

use store::MemoryStore;

pub type Error = Box<dyn std::error::Error>;
pub type TestResult = Result<(), Error>;

/// How long anything may take. Nothing waits for it to pass unless a test fails.
pub const LIMIT: Duration = Duration::from_secs(30);

/// A device, whose node can stop and start again at the same address.
pub struct Member {
    pub key: SecretKey,
    pub transport: SecretKey,
    pub kind: DeviceKind,
    pub name: String,
    pub store: Arc<MemoryStore>,
    address: SocketAddr,
    is_announced: bool,
    running: Option<(Node, UnboundedReceiver<Event>)>,
}

impl Member {
    /// A console that is on.
    pub async fn console(name: &str) -> Result<Self, Error> {
        Self::new(name, DeviceKind::Console).await
    }

    pub async fn new(name: &str, kind: DeviceKind) -> Result<Self, Error> {
        let mut member = Self::off(name, kind)?;
        member.start().await?;
        Ok(member)
    }

    pub fn off(name: &str, kind: DeviceKind) -> Result<Self, Error> {
        let key = SecretKey::generate()?;
        Ok(Self {
            store: Arc::new(MemoryStore::new(key.public())?),
            key,
            transport: SecretKey::generate()?,
            kind,
            name: name.to_owned(),
            address: SocketAddr::from(([127, 0, 0, 1], 0)),
            is_announced: false,
            running: None,
        })
    }

    /// Makes it look for the others with DNS-SD once it is on.
    pub fn announced(mut self) -> Self {
        self.is_announced = true;
        self.address = SocketAddr::from(([0, 0, 0, 0], 0));
        self
    }

    pub async fn start(&mut self) -> TestResult {
        // Where the others knew it before it stopped, once the port is free again.
        let freed = async {
            while std::net::UdpSocket::bind(self.address).is_err() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        timeout(LIMIT, freed).await?;
        let settings = NodeSettings {
            transport: SecretKey::from_pkcs8(self.transport.to_pkcs8())?,
            introduction: Introduction::new(
                &self.key,
                &self.transport.public(),
                self.kind,
                &self.name,
            ),
            address: self.address,
            is_announced: self.is_announced,
        };
        let services = Arc::new(Echo);
        let (node, events) = Node::start(settings, self.store.clone(), services).await?;
        self.address.set_port(node.port());
        self.running = Some((node, events));
        Ok(())
    }

    pub async fn stop(&mut self) {
        if let Some((node, _)) = self.running.take() {
            node.stop().await;
        }
    }

    pub fn node(&self) -> Result<&Node, Error> {
        let (node, _) = self.running.as_ref().ok_or("the device is off")?;
        Ok(node)
    }

    pub fn id(&self) -> PublicKey {
        self.key.public()
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    pub fn device(&self) -> Device {
        Device {
            key: self.id(),
            transport: self.transport.public(),
            kind: self.kind,
            name: self.name.clone(),
            version: 1,
        }
    }

    pub fn as_friend(&self) -> Friend {
        Friend {
            key: self.id(),
            transport: self.transport.public(),
            name: self.name.clone(),
        }
    }

    /// Signs the entry of another device, as its player confirmed it here.
    pub fn sign(&self, other: &Device) -> TestResult {
        self.store.with_devices(|list| list.add(&self.key, other))?;
        if let Ok(node) = self.node() {
            node.devices_changed();
        }
        Ok(())
    }

    pub fn remove(&self, other: &PublicKey) -> TestResult {
        self.store
            .with_devices(|list| list.remove(&self.key, other))?;
        if let Ok(node) = self.node() {
            node.devices_changed();
        }
        Ok(())
    }

    /// The first event that `pick` takes; those before it are dropped.
    pub async fn wait_for<T>(
        &mut self,
        what: &str,
        mut pick: impl FnMut(Event) -> Option<T>,
    ) -> Result<T, Error> {
        let name = &self.name;
        let (_, events) = self.running.as_mut().ok_or("the device is off")?;
        let waiting = async {
            while let Some(event) = events.recv().await {
                if let Some(picked) = pick(event) {
                    return Some(picked);
                }
            }
            None
        };
        let waited = timeout(LIMIT, waiting).await;
        waited
            .ok()
            .flatten()
            .ok_or_else(|| format!("{name}: {what} never came").into())
    }

    /// Waits until the store is as `is_so` wants, which only events change.
    pub async fn wait_until(
        &mut self,
        what: &str,
        mut is_so: impl FnMut(&MemoryStore) -> bool,
    ) -> TestResult {
        let store = self.store.clone();
        if is_so(&store) {
            return Ok(());
        }
        self.wait_for(what, |_| is_so(&store).then_some(())).await
    }

    pub async fn wait_online(&mut self, other: &PublicKey) -> TestResult {
        self.wait_for("the other device", |event| {
            matches!(event, Event::Online { device, .. } if device == *other).then_some(())
        })
        .await
    }

    pub async fn wait_offline(&mut self, other: &PublicKey) -> TestResult {
        self.wait_for("the end of the connection", |event| {
            matches!(event, Event::Offline { device } if device == *other).then_some(())
        })
        .await
    }

    pub async fn wait_digits(&mut self) -> Result<(Digits, Introduction), Error> {
        self.wait_for("the digits", |event| match event {
            Event::Compare { digits, with } => Some((digits, with)),
            _ => None,
        })
        .await
    }
}

/// Pairs two devices that are off, or on, without their players.
pub fn introduce(one: &Member, other: &Member) -> TestResult {
    one.sign(&other.device())?;
    other.sign(&one.device())
}

/// Connects two devices of a home that are on.
pub async fn connect(one: &mut Member, other: &mut Member) -> TestResult {
    one.node()?.pair_at(other.address());
    let (one_id, other_id) = (one.id(), other.id());
    one.wait_online(&other_id).await?;
    other.wait_online(&one_id).await
}

/// Two devices of a home that are connected.
pub async fn two_connected() -> Result<(Member, Member), Error> {
    let mut one = Member::console("One").await?;
    let mut other = Member::console("Other").await?;
    introduce(&one, &other)?;
    connect(&mut one, &mut other).await?;
    Ok((one, other))
}

/// The program `echo` says back what it is told, in capitals; `long` says too much.
struct Echo;

impl Services for Echo {
    fn answer(&self, _from: &PublicKey, service: &str, body: &str) -> Option<String> {
        match service {
            "echo" => Some(body.to_uppercase()),
            "long" => Some("x".repeat(hearth_peer::ASK_LIMIT + 1)),
            _ => None,
        }
    }
}

pub fn player() -> ProfileId {
    ProfileId::generate()
}

pub fn game(name: &str) -> GameId {
    GameId::from_digest(*Digest::of(name.as_bytes()).as_bytes())
}

/// Bytes that do not repeat, the same for one `seed`.
pub fn bytes(seed: u64, size: usize) -> Vec<u8> {
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut bytes = Vec::with_capacity(size + 8);
    while bytes.len() < size {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        bytes.extend_from_slice(&state.to_le_bytes());
    }
    bytes.truncate(size);
    bytes
}
