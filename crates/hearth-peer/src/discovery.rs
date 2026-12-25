//! Finding the other devices with DNS-SD over multicast DNS (`_hearth._udp`).
//!
//! What is announced tells a stranger nothing but that a device of Hearth is there: its name
//! is random and new at each start, and the devices that know its transport key recognise it
//! by a [`Tag`], which says nothing to the others. Nothing here is proven: an address is only
//! somewhere to try, and the keys say who answers.

use std::collections::BTreeSet;
use std::net::{IpAddr, SocketAddr, SocketAddrV6};
use std::str::FromStr;

use hearth_save::Digest;
use mdns_sd::{Receiver, ResolvedService, ScopedIp, ServiceDaemon, ServiceEvent, ServiceInfo};

use crate::key::{KeyError, PublicKey};
use crate::pairing::Random;

const SERVICE: &str = "_hearth._udp.local.";

/// The version of what is announced, and of the protocol behind it.
const VERSION: &str = "1";

/// Addresses kept of one device.
const MAX_ADDRESSES: usize = 8;

const TAG_BYTES: usize = 16;

#[derive(Debug, thiserror::Error)]
pub(crate) enum DiscoveryError {
    #[error(transparent)]
    Mdns(#[from] mdns_sd::Error),
    #[error(transparent)]
    Key(#[from] KeyError),
}

/// How the devices that know a transport key recognise the one that has it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Tag {
    salt: [u8; TAG_BYTES],
    digest: [u8; TAG_BYTES],
}

impl Tag {
    fn new(salt: [u8; TAG_BYTES], transport: &PublicKey) -> Self {
        let text = [b"hearth-peer 1 tag\n", &salt[..], transport.as_bytes()].concat();
        Self {
            salt,
            digest: first_bytes(&Digest::of(&text)),
        }
    }

    pub(crate) fn is_of(&self, transport: &PublicKey) -> bool {
        Self::new(self.salt, transport) == *self
    }
}

impl std::fmt::Display for Tag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", Digest::from_bytes(joined(self.salt, self.digest)))
    }
}

impl FromStr for Tag {
    type Err = hearth_save::InvalidHexadecimal;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let bytes: Digest = text.parse()?;
        let mut digest = [0; TAG_BYTES];
        digest.copy_from_slice(&bytes.as_bytes()[TAG_BYTES..]);
        Ok(Self {
            salt: first_bytes(&bytes),
            digest,
        })
    }
}

fn first_bytes(digest: &Digest) -> [u8; TAG_BYTES] {
    let mut bytes = [0; TAG_BYTES];
    bytes.copy_from_slice(&digest.as_bytes()[..TAG_BYTES]);
    bytes
}

fn joined(first: [u8; TAG_BYTES], second: [u8; TAG_BYTES]) -> [u8; 2 * TAG_BYTES] {
    let mut bytes = [0; 2 * TAG_BYTES];
    bytes[..TAG_BYTES].copy_from_slice(&first);
    bytes[TAG_BYTES..].copy_from_slice(&second);
    bytes
}

fn random_bytes() -> Result<[u8; TAG_BYTES], KeyError> {
    Ok(first_bytes(&Random::generate()?.0))
}

/// A device of Hearth that announces itself.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Found {
    pub(crate) addresses: Vec<SocketAddr>,
    pub(crate) is_pairing: bool,
    pub(crate) tag: Tag,
}

impl Found {
    /// `None` for what no device of this version announces.
    fn read(service: &ResolvedService) -> Option<Self> {
        if service.get_property_val_str("v") != Some(VERSION) {
            return None;
        }
        let addresses: BTreeSet<SocketAddr> = service
            .get_addresses()
            .iter()
            .map(|address| with_port(address, service.get_port()))
            .collect();
        Some(Self {
            addresses: addresses.into_iter().take(MAX_ADDRESSES).collect(),
            is_pairing: service.get_property_val_str("adding") == Some("1"),
            tag: service.get_property_val_str("tag")?.parse().ok()?,
        })
    }
}

fn with_port(address: &ScopedIp, port: u16) -> SocketAddr {
    match (address, address.to_ip_addr()) {
        // A link-local address says nothing without the interface.
        (ScopedIp::V6(v6), IpAddr::V6(ip)) if ip.is_unicast_link_local() => {
            SocketAddrV6::new(ip, port, 0, v6.scope_id().index).into()
        }
        (_, ip) => SocketAddr::new(ip, port),
    }
}

/// What [`Discovery::next`] learnt of a device, which only its random name tells from another.
pub(crate) enum Sighting {
    Found(String, Found),
    Gone(String),
}

/// The announcement of this device, and the search for the others.
pub(crate) struct Discovery {
    daemon: ServiceDaemon,
    instance: String,
    port: u16,
    tag: Tag,
}

impl Discovery {
    pub(crate) fn start(
        port: u16,
        transport: &PublicKey,
    ) -> Result<(Self, Sightings), DiscoveryError> {
        let discovery = Self {
            daemon: ServiceDaemon::new()?,
            instance: random_bytes()?
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect(),
            port,
            tag: Tag::new(random_bytes()?, transport),
        };
        let own = format!("{}.{SERVICE}", discovery.instance);
        let events = discovery.daemon.browse(SERVICE)?;
        discovery.announce(false)?;
        Ok((discovery, Sightings { events, own }))
    }

    /// Announces this device, and whether its player adds one.
    pub(crate) fn announce(&self, is_pairing: bool) -> Result<(), DiscoveryError> {
        let tag = self.tag.to_string();
        let adding = if is_pairing { "1" } else { "0" };
        let service = ServiceInfo::new(
            SERVICE,
            &self.instance,
            &format!("{}.local.", self.instance),
            "",
            self.port,
            &[("v", VERSION), ("adding", adding), ("tag", tag.as_str())][..],
        )?
        .enable_addr_auto();
        Ok(self.daemon.register(service)?)
    }

    /// Says that this device leaves, and ends the thread behind this.
    pub(crate) fn stop(&self) {
        let own = format!("{}.{SERVICE}", self.instance);
        if let Err(error) = self
            .daemon
            .unregister(&own)
            .and_then(|_| self.daemon.shutdown())
        {
            tracing::debug!(%error, "cannot stop looking for devices");
        }
    }
}

pub(crate) struct Sightings {
    events: Receiver<ServiceEvent>,
    own: String,
}

impl Sightings {
    /// The next thing seen; `None` once this device has stopped looking.
    pub(crate) async fn next(&self) -> Option<Sighting> {
        loop {
            match self.events.recv_async().await.ok()? {
                ServiceEvent::ServiceResolved(service) if service.fullname != self.own => {
                    if let Some(found) = Found::read(&service) {
                        return Some(Sighting::Found(service.fullname, found));
                    }
                }
                ServiceEvent::ServiceRemoved(_, name) => return Some(Sighting::Gone(name)),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::key::SecretKey;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn a_tag_is_recognised_with_the_key_alone() -> TestResult {
        let key = SecretKey::generate()?.public();
        let tag = Tag::new(random_bytes()?, &key);
        let read: Tag = tag.to_string().parse()?;
        assert_eq!(read, tag);
        assert!(read.is_of(&key));
        assert!(!read.is_of(&SecretKey::generate()?.public()));
        // Two starts of a device have nothing in common.
        let other = Tag::new(random_bytes()?, &key);
        assert_ne!(other.salt, tag.salt);
        assert_ne!(other.digest, tag.digest);
        assert!("é".repeat(32).parse::<Tag>().is_err());
        Ok(())
    }

    #[test]
    fn only_what_a_device_of_this_version_announces_is_read() -> TestResult {
        let tag = Tag::new(random_bytes()?, &SecretKey::generate()?.public());
        let service = |properties: &[(&str, &str)]| {
            ServiceInfo::new(SERVICE, "a", "a.local.", "10.0.0.2", 4, properties)
                .map(ServiceInfo::as_resolved_service)
        };
        let tag_text = tag.to_string();
        let sound = [("v", "1"), ("adding", "1"), ("tag", tag_text.as_str())];
        let found = Found {
            addresses: vec!["10.0.0.2:4".parse()?],
            is_pairing: true,
            tag,
        };
        assert_eq!(Found::read(&service(&sound)?), Some(found));
        assert_eq!(Found::read(&service(&sound[1..])?), None);
        assert_eq!(Found::read(&service(&sound[..2])?), None);
        assert_eq!(
            Found::read(&service(&[("v", "2"), sound[1], sound[2]])?),
            None
        );
        Ok(())
    }
}
