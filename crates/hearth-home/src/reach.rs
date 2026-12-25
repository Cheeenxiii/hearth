//! Which addresses the service answers: those of its own network, and the ranges that its
//! owner names.
//!
//! This is asked before any key is looked at, once for each connection.

use std::collections::BTreeSet;
use std::fmt;
use std::fs;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::PathBuf;
use std::str::FromStr;

/// The IPv6 addresses of the machine. Unlike `/proc/net`, it is there too where a unit sees
/// nothing of `/proc` but the processes.
const INTERFACES: &str = "/proc/self/net/if_inet6";

/// The length of the prefix of a local IPv6 network. The address of a tunnel can come with a
/// shorter one, such as 16 for 6to4, which covers machines all over the Internet.
const LOCAL_PREFIX: u8 = 64;

/// Addresses that no router of the Internet passes on.
const LOCAL: [Network; 8] = [
    Network::v4(Ipv4Addr::new(10, 0, 0, 0), 8),
    Network::v4(Ipv4Addr::new(172, 16, 0, 0), 12),
    Network::v4(Ipv4Addr::new(192, 168, 0, 0), 16),
    Network::v4(Ipv4Addr::new(169, 254, 0, 0), 16),
    Network::v4(Ipv4Addr::new(127, 0, 0, 0), 8),
    Network::v6(Ipv6Addr::new(0xfc00, 0, 0, 0, 0, 0, 0, 0), 7),
    Network::v6(Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 0), 10),
    Network::v6(Ipv6Addr::LOCALHOST, 128),
];

/// A range of addresses, written as `10.8.0.0/24`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Network {
    address: IpAddr,
    prefix: u8,
}

/// Why a text is not a range of addresses.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum InvalidNetwork {
    #[error("a range of addresses is written as 10.8.0.0/24 or fd12:3456::/64")]
    Form,
    #[error("the number after the slash is at most {0} for such an address")]
    Prefix(u8),
    #[error("the range that holds this address is {0}")]
    Start(Network),
    #[error("write this range with its IPv4 addresses")]
    Mapped,
}

impl Network {
    const fn v4(address: Ipv4Addr, prefix: u8) -> Self {
        Self {
            address: IpAddr::V4(address),
            prefix,
        }
    }

    const fn v6(address: Ipv6Addr, prefix: u8) -> Self {
        Self {
            address: IpAddr::V6(address),
            prefix,
        }
    }

    /// The range of `prefix` bits that holds `address`.
    fn around(address: IpAddr, prefix: u8) -> Self {
        let address = match address {
            IpAddr::V4(address) => {
                let mask = u32::MAX.checked_shl(32 - u32::from(prefix)).unwrap_or(0);
                Ipv4Addr::from_bits(address.to_bits() & mask).into()
            }
            IpAddr::V6(address) => {
                let mask = u128::MAX.checked_shl(128 - u32::from(prefix)).unwrap_or(0);
                Ipv6Addr::from_bits(address.to_bits() & mask).into()
            }
        };
        Self { address, prefix }
    }

    fn contains(&self, address: IpAddr) -> bool {
        address.is_ipv4() == self.address.is_ipv4() && Self::around(address, self.prefix) == *self
    }
}

impl fmt::Display for Network {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.address, self.prefix)
    }
}

impl FromStr for Network {
    type Err = InvalidNetwork;

    /// Reads a range, or one address alone.
    fn from_str(text: &str) -> Result<Self, InvalidNetwork> {
        let (address, prefix) = match text.split_once('/') {
            Some((address, prefix)) => (address, Some(prefix)),
            None => (text, None),
        };
        let address: IpAddr = address.parse().map_err(|_| InvalidNetwork::Form)?;
        if address.to_canonical() != address {
            return Err(InvalidNetwork::Mapped);
        }
        let longest = if address.is_ipv4() { 32 } else { 128 };
        let prefix = match prefix {
            Some(prefix) => prefix.parse().map_err(|_| InvalidNetwork::Form)?,
            None => longest,
        };
        if prefix > longest {
            return Err(InvalidNetwork::Prefix(longest));
        }
        let network = Self::around(address, prefix);
        if network.address != address {
            return Err(InvalidNetwork::Start(network));
        }
        Ok(network)
    }
}

/// The addresses that the service answers.
#[derive(Debug)]
pub struct Reach {
    allowed: Vec<Network>,
    interfaces: PathBuf,
}

impl Reach {
    /// Those of the machine's own network, and of the ranges in `allowed`.
    pub fn new(allowed: Vec<Network>) -> Self {
        Self {
            allowed,
            interfaces: INTERFACES.into(),
        }
    }

    /// Whether the service answers `address`.
    pub fn answers(&self, address: IpAddr) -> bool {
        // A socket for both versions of IP shows an IPv4 address inside an IPv6 one.
        let address = address.to_canonical();
        let within =
            |networks: &[Network]| networks.iter().any(|network| network.contains(address));
        within(&LOCAL) || within(&self.allowed) || address.is_ipv6() && within(&self.own_networks())
    }

    /// The ranges answered besides those that are private everywhere.
    pub fn others(&self) -> Vec<Network> {
        let mut networks = self.own_networks();
        networks.extend(&self.allowed);
        networks
    }

    /// The public IPv6 networks that the machine is in at this moment: a router gives another
    /// prefix from time to time.
    fn own_networks(&self) -> Vec<Network> {
        let addresses = match fs::read_to_string(&self.interfaces) {
            Ok(addresses) => addresses,
            // The machine has no IPv6.
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Vec::new(),
            Err(error) => {
                tracing::warn!("cannot read the IPv6 addresses of this machine: {error}");
                return Vec::new();
            }
        };
        let networks: BTreeSet<_> = addresses.lines().filter_map(interface_network).collect();
        networks
            .into_iter()
            .filter(|network| !LOCAL.iter().any(|local| local.contains(network.address)))
            .collect()
    }
}

/// The network of a line of `if_inet6`: the address, the number of the interface, the length
/// of the prefix, the scope, the flags, all in hexadecimal, and the name of the interface.
fn interface_network(line: &str) -> Option<Network> {
    let mut fields = line.split_ascii_whitespace();
    let address = u128::from_str_radix(fields.next()?, 16).ok()?;
    let prefix = u8::from_str_radix(fields.nth(1)?, 16).ok()?;
    (prefix <= 128).then(|| {
        Network::around(
            Ipv6Addr::from_bits(address).into(),
            prefix.max(LOCAL_PREFIX),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    type Outcome = Result<(), Box<dyn std::error::Error>>;

    /// A machine whose interfaces are those of `lines`.
    fn machine(
        lines: &str,
        allowed: &[&str],
    ) -> Result<(tempfile::TempDir, Reach), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let interfaces = directory.path().join("if_inet6");
        fs::write(&interfaces, lines)?;
        let allowed = allowed
            .iter()
            .map(|range| range.parse())
            .collect::<Result<_, _>>()?;
        let reach = Reach {
            allowed,
            interfaces,
        };
        Ok((directory, reach))
    }

    fn answered(reach: &Reach, addresses: &[&str]) -> Result<Vec<bool>, std::net::AddrParseError> {
        addresses
            .iter()
            .map(|address| Ok(reach.answers(address.parse()?)))
            .collect()
    }

    #[test]
    fn the_private_ranges_are_answered_up_to_their_ends() -> Outcome {
        let (_directory, reach) = machine("", &[])?;
        for address in [
            "10.0.0.0",
            "10.255.255.255",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.20",
            "169.254.7.7",
            "127.0.0.1",
            "::1",
            "fc00::1",
            "fdff:ffff::1",
            "fe80::1",
            "febf::1",
            "::ffff:192.168.1.20",
        ] {
            assert!(reach.answers(address.parse()?), "{address}");
        }
        for address in [
            "9.255.255.255",
            "11.0.0.0",
            "172.15.255.255",
            "172.32.0.0",
            "192.167.255.255",
            "192.169.0.0",
            "100.64.0.1",
            "0.0.0.0",
            "255.255.255.255",
            "::",
            "::2",
            "fbff::1",
            "fe00::1",
            "fec0::1",
            "ff02::1",
            "2001:db8::1",
            "::ffff:203.0.113.9",
            "::192.168.1.20",
        ] {
            assert!(!reach.answers(address.parse()?), "{address}");
        }
        Ok(())
    }

    #[test]
    fn the_prefix_of_an_interface_is_followed_when_it_changes() -> Outcome {
        let (_directory, reach) = machine(
            "00000000000000000000000000000001 01 80 10 80       lo\n\
             20010db8000100020211223344556677 02 40 00 00     eth0\n\
             fe800000000000000211223344556677 02 40 20 80     eth0\n",
            &[],
        )?;
        let addresses = ["2001:db8:1:2::9", "2001:db8:1:3::9"];
        assert_eq!(answered(&reach, &addresses)?, [true, false]);
        assert_eq!(reach.others(), ["2001:db8:1:2::/64".parse()?]);

        fs::write(
            &reach.interfaces,
            "20010db8000100030211223344556677 02 40 00 00     eth0\n",
        )?;
        assert_eq!(answered(&reach, &addresses)?, [false, true]);

        fs::remove_file(&reach.interfaces)?;
        assert_eq!(answered(&reach, &addresses)?, [false, false]);
        Ok(())
    }

    #[test]
    fn a_tunnel_does_not_open_more_than_a_local_network() -> Outcome {
        let (_directory, reach) = machine(
            "2002cb00710900000000000000000001 05 10 00 80     tun0\n\
             20010db8000000000000000000000007 06 80 00 80     eth1\n\
             not a line of the kernel\n",
            &[],
        )?;
        assert_eq!(
            answered(
                &reach,
                &[
                    "2002:cb00:7109::2",
                    "2002:cb00:710a::2",
                    "2001:db8::7",
                    "2001:db8::8"
                ]
            )?,
            [true, false, true, false]
        );
        Ok(())
    }

    #[test]
    fn the_ranges_of_the_owner_are_answered() -> Outcome {
        let (_directory, reach) =
            machine("", &["100.64.0.0/10", "2001:db8:5::/48", "203.0.113.7"])?;
        assert_eq!(
            answered(
                &reach,
                &[
                    "100.127.0.1",
                    "::ffff:100.64.0.1",
                    "100.128.0.1",
                    "2001:db8:5:9::1",
                    "203.0.113.7",
                    "203.0.113.8"
                ]
            )?,
            [true, true, false, true, true, false]
        );
        Ok(())
    }

    #[test]
    fn a_range_is_checked() -> Outcome {
        for text in ["10.8.0.0/24", "0.0.0.0/0", "::/0", "fd12:3456::/64"] {
            assert_eq!(text.parse::<Network>()?.to_string(), text);
        }
        for text in [
            "",
            "home",
            "10.8.0/24",
            "10.8.0.0/",
            "10.8.0.0/a",
            "10.8.0.0/256",
        ] {
            assert_eq!(text.parse::<Network>(), Err(InvalidNetwork::Form), "{text}");
        }
        assert_eq!(
            "10.8.0.0/33".parse::<Network>(),
            Err(InvalidNetwork::Prefix(32))
        );
        assert_eq!(
            "10.8.0.5/24".parse::<Network>(),
            Err(InvalidNetwork::Start("10.8.0.0/24".parse()?))
        );
        assert_eq!(
            "::ffff:10.8.0.0/120".parse::<Network>(),
            Err(InvalidNetwork::Mapped)
        );
        Ok(())
    }
}
