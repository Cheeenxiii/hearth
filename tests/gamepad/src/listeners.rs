//! Who listens on the console's network: nobody but its resolver, for the
//! console alone (docs/adr/0020-offline-first-and-player-engines.md).

use std::fs;
use std::io::ErrorKind;

use anyhow::{Context, Result, ensure};

/// The state of a TCP socket that listens, and of a UDP one that any peer reaches.
const TCP_LISTENS: &str = "0A";
const UDP_OPEN: &str = "07";

/// The flag of a Unix socket that listens.
const UNIX_LISTENS: u32 = 1 << 16;

/// systemd-resolved, on 127.0.0.53 and 127.0.0.54, as `/proc/net` writes them.
const RESOLVER: [&str; 2] = ["3500007F:0035", "3600007F:0035"];

/// DHCP clients.
const DHCP_PORTS: [u16; 2] = [68, 546];

/// The kernel gives the ports from here on to sockets that ask for none.
const FIRST_GIVEN_PORT: u16 = 32768;

pub fn ensure_none() -> Result<()> {
    let mut found = Vec::new();
    for protocol in ["tcp", "tcp6", "udp", "udp6"] {
        let table = read(protocol)?;
        for line in table.lines().skip(1) {
            if listens(protocol, line)? {
                found.push(format!("{protocol} {line}"));
            }
        }
    }
    let table = read("unix")?;
    for line in table.lines().skip(1) {
        if is_abstract_listener(line)? {
            found.push(format!("unix {line}"));
        }
    }
    ensure!(
        found.is_empty(),
        "something listens on the console:\n{}",
        found.join("\n")
    );
    println!("nothing listens on the console");
    Ok(())
}

/// The kernel's table of the sockets of `protocol`, empty without the protocol.
fn read(protocol: &str) -> Result<String> {
    let path = format!("/proc/net/{protocol}");
    match fs::read_to_string(&path) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(String::new()),
        table => table.with_context(|| format!("cannot read {path}")),
    }
}

fn listens(protocol: &str, line: &str) -> Result<bool> {
    let mut fields = line.split_whitespace().skip(1);
    let local = fields.next().context("a socket without an address")?;
    let state = fields.nth(1).context("a socket without a state")?;
    if RESOLVER.contains(&local) {
        return Ok(false);
    }
    if protocol.starts_with("tcp") {
        return Ok(state == TCP_LISTENS);
    }
    let port = local.rsplit(':').next().unwrap_or(local);
    let port = u16::from_str_radix(port, 16).with_context(|| format!("the port of {line}"))?;
    Ok(state == UDP_OPEN && port < FIRST_GIVEN_PORT && !DHCP_PORTS.contains(&port))
}

fn is_abstract_listener(line: &str) -> Result<bool> {
    let fields: Vec<&str> = line.split_whitespace().collect();
    let Some(name) = fields.get(7) else {
        return Ok(false);
    };
    let flags =
        u32::from_str_radix(fields[3], 16).with_context(|| format!("the flags of {line}"))?;
    Ok(name.starts_with('@') && flags & UNIX_LISTENS != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_waits_for_a_peer_listens() -> Result<()> {
        let socket =
            |local, state| format!("   0: {local} 00000000:0000 {state} 00000000:00000000");
        for (protocol, local, state, expected) in [
            ("tcp", "00000000:1F40", "0A", true),
            ("tcp", "0100007F:1F40", "0A", true),
            ("tcp", "3500007F:0035", "0A", false),
            ("tcp", "0F02000A:9C40", "01", false),
            ("udp", "00000000:14E9", "07", true),
            ("udp", "3600007F:0035", "07", false),
            ("udp", "0F02000A:0044", "07", false),
            ("udp", "00000000:9C40", "07", false),
        ] {
            assert_eq!(
                listens(protocol, &socket(local, state))?,
                expected,
                "{local}"
            );
        }
        Ok(())
    }

    #[test]
    fn a_socket_with_a_path_or_a_peer_is_no_abstract_listener() -> Result<()> {
        for (line, expected) in [
            (
                "0000: 00000002 00000000 00010000 0001 01 1234 @service",
                true,
            ),
            (
                "0000: 00000003 00000000 00000000 0001 03 1234 @client",
                false,
            ),
            (
                "0000: 00000002 00000000 00010000 0001 01 1234 /run/service",
                false,
            ),
            ("0000: 00000002 00000000 00010000 0001 01 1234", false),
        ] {
            assert_eq!(is_abstract_listener(line)?, expected, "{line}");
        }
        Ok(())
    }
}
