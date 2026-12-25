//! Which addresses are of the network of the home.

use std::net::{IpAddr, Ipv6Addr};

use if_addrs::IfAddr;

/// Whether a device at `address` is in the home: a private or a link-local address, or one
/// of the prefix that an interface of this machine has, since every device of a home with
/// IPv6 has a public address.
pub(crate) fn is_of_the_home(address: IpAddr) -> bool {
    match address.to_canonical() {
        IpAddr::V4(v4) => v4.is_private() || v4.is_link_local() || v4.is_loopback(),
        IpAddr::V6(v6) => {
            v6.is_unique_local()
                || v6.is_unicast_link_local()
                || v6.is_loopback()
                || shares_a_prefix(v6)
        }
    }
}

fn shares_a_prefix(address: Ipv6Addr) -> bool {
    let interfaces = match if_addrs::get_if_addrs() {
        Ok(interfaces) => interfaces,
        Err(error) => {
            tracing::warn!(%error, "cannot read the addresses of this machine");
            return false;
        }
    };
    interfaces.iter().any(|interface| match &interface.addr {
        IfAddr::V6(own) => {
            let mask = u128::from(own.netmask);
            mask != 0 && u128::from(own.ip) & mask == u128::from(address) & mask
        }
        IfAddr::V4(_) => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn only_addresses_of_a_home_are_let_in() -> TestResult {
        for home in [
            "192.168.1.20",
            "10.0.0.3",
            "172.16.4.4",
            "169.254.7.7",
            "fe80::1",
            "fd12:3456::1",
            "::ffff:192.168.1.20",
        ] {
            assert!(is_of_the_home(home.parse()?), "{home}");
        }
        for elsewhere in [
            "8.8.8.8",
            "100.64.0.1",
            "2001:4860:4860::8888",
            "::ffff:8.8.8.8",
        ] {
            assert!(!is_of_the_home(elsewhere.parse()?), "{elsewhere}");
        }
        Ok(())
    }
}
