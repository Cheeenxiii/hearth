//! Finding the computers of the home network, by asking with multicast DNS (RFC 6762).
//!
//! The question leaves from an ordinary port, so that the answers come straight back to it
//! and nothing listens on the console.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::time::{Duration, Instant};

use if_addrs::{IfAddr, Ifv4Addr};
use simple_dns::rdata::RData;
use simple_dns::{CLASS, Name, Packet, Question, TYPE};
use socket2::SockRef;

use crate::{Error, Result};

const SERVICE: &str = "_nvstream._tcp.local";
const GROUP: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(224, 0, 0, 251), 5353);
/// Where a computer answers in clear, unless its owner chose otherwise.
pub const DEFAULT_PORT: u16 = 47989;

/// How long answers are waited for after each time the question is asked: a packet may be
/// lost, above all over Wi-Fi.
const WAITS: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(1),
];
/// Most computers that are listened to: anything on the network can answer for any number.
const FOUND_LIMIT: usize = 32;
/// Largest packet of multicast DNS.
const PACKET_LIMIT: usize = 9000;

/// Where the computers that answer do so in clear.
pub(crate) fn find() -> Result<BTreeSet<SocketAddr>> {
    let question = question()?;
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    let networks = networks()?;
    let mut found = BTreeMap::new();
    let mut packet = [0; PACKET_LIMIT];
    for wait in WAITS {
        for network in &networks {
            if let Err(error) = SockRef::from(&socket)
                .set_multicast_if_v4(&network.ip)
                .and_then(|()| socket.send_to(&question, GROUP))
            {
                eprintln!("cannot ask from {}: {error}", network.ip);
            }
        }
        let end = Instant::now() + wait;
        while let Some(left) = end
            .checked_duration_since(Instant::now())
            .filter(|left| !left.is_zero())
        {
            socket.set_read_timeout(Some(left))?;
            match socket.recv_from(&mut packet) {
                Ok((length, from)) => {
                    for (name, port) in computers(&packet[..length]) {
                        if found.len() < FOUND_LIMIT {
                            let known = found.entry((name, from.ip())).or_insert(port);
                            *known = known.or(port);
                        }
                    }
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) => {}
                Err(error) => return Err(error.into()),
            }
        }
    }
    Ok(found
        .into_iter()
        .map(|((_, address), port)| SocketAddr::new(address, port.unwrap_or(DEFAULT_PORT)))
        .collect())
}

fn question() -> Result<Vec<u8>> {
    let mut packet = Packet::new_query(0);
    packet.questions.push(Question::new(
        Name::new_unchecked(SERVICE),
        TYPE::PTR.into(),
        CLASS::IN.into(),
        false,
    ));
    packet
        .build_bytes_vec()
        .map_err(|error| Error::Io(io::Error::other(error.to_string())))
}

/// The name on the network of each computer in an answer, and its port: a computer that has
/// just started does not always give it at first. Its address is the sender's: those
/// that the answer lists may be of networks that the console is not on.
fn computers(packet: &[u8]) -> Vec<(Vec<u8>, Option<u16>)> {
    // Anything on the network can write to the port.
    let Ok(packet) = Packet::parse(packet) else {
        return Vec::new();
    };
    let service = Name::new_unchecked(SERVICE);
    let records = || packet.answers.iter().chain(&packet.additional_records);
    records()
        .filter_map(|record| match &record.rdata {
            RData::PTR(instance) if record.name == service => Some(&instance.0),
            _ => None,
        })
        .filter_map(|instance| {
            let name = instance.as_bytes().next()?.to_vec();
            let port = records().find_map(|record| match &record.rdata {
                RData::SRV(service) if record.name == *instance => Some(service.port),
                _ => None,
            });
            Some((name, port))
        })
        .collect()
}

/// The networks that the console is on.
pub(crate) fn networks() -> Result<Vec<Ifv4Addr>> {
    let interfaces = if_addrs::get_if_addrs()?;
    Ok(interfaces
        .into_iter()
        .filter(|interface| !interface.is_loopback())
        .filter_map(|interface| match interface.addr {
            IfAddr::V4(address) => Some(address),
            IfAddr::V6(_) => None,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use simple_dns::ResourceRecord;
    use simple_dns::rdata::{PTR, SRV};

    use super::*;

    const INSTANCE: &str = "Office._nvstream._tcp.local";

    fn answer(port: Option<u16>) -> anyhow::Result<Vec<u8>> {
        let mut packet = Packet::new_reply(0);
        let record = |name, data| ResourceRecord::new(name, CLASS::IN, 10, data);
        let instance = Name::new_unchecked(INSTANCE);
        packet.answers.push(record(
            Name::new_unchecked(SERVICE),
            RData::PTR(PTR(instance.clone())),
        ));
        packet.additional_records.extend(port.map(|port| {
            let service = SRV {
                priority: 0,
                weight: 0,
                port,
                target: Name::new_unchecked("office.local"),
            };
            record(instance, RData::SRV(service))
        }));
        Ok(packet.build_bytes_vec()?)
    }

    #[test]
    fn a_computer_gives_its_name_and_its_port() -> anyhow::Result<()> {
        for port in [Some(5000), None] {
            assert_eq!(computers(&answer(port)?), [(b"Office".to_vec(), port)]);
        }
        Ok(())
    }

    #[test]
    fn other_packets_are_left() -> anyhow::Result<()> {
        assert_eq!(computers(b"not a packet"), []);
        assert_eq!(computers(&question()?), []);
        Ok(())
    }
}
